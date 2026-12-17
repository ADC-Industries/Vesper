//! `/transept/sound…`: Vesper Transept's stream mix ([`crate::transept_sound`]). Reads: any
//! paired client. Faders, mutes and solos: operators (not audited: a fader moves many times a
//! second). Which sources are in the mix: admins (audited, `transept.sound.sources`). Live
//! meters come as `transeptSoundLevels` events.
//!
//! | Route | |
//! |---|---|
//! | `GET   /transept/sound` | `TranseptStreamMix`: the sources (each with a `problem` while it carries no sound) and the master |
//! | `PUT   /transept/sound/sources` | `PutTranseptSoundSources` (admins) → `TranseptStreamMix`; `400` with the field |
//! | `PATCH /transept/sound/sources/{id}` | `PatchTranseptSoundLevel` (operators) → `TranseptStreamMix`; `404` no such source |
//! | `PATCH /transept/sound/master` | `PatchTranseptSoundLevel` without `solo` (operators) → `TranseptStreamMix` |
//! | `PUT   /transept/sound/cantor-vertical-bus` | `PutTranseptCantorVerticalBus` (admins) → `TranseptStreamMix`; `400` not a desk bus |
//!
//! While Vesper Cantor mixes the stream (`streamMix.cantor`), the strip's `PATCH`es move the
//! desk: `desk:N` a channel's send into the stream bus, the master the stream bus's fader
//! (operators, as on the desk); a solo is `409` (solo on the desk).
//! | `GET   /transept/sound/monitor` | WebSocket (operators, the video socket's sign-in): the monitor as binary `TranseptMonitorHeader` + 16-bit PCM chunks |

use super::transept::{Who, run};
use super::*;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use protocol::SiteRole;
use protocol::{
    PatchTranseptSoundLevel, PutTranseptCantorVerticalBus, PutTranseptSoundSources,
    TranseptStreamMix,
};
use serde_json::json;
use std::time::Instant;
use tokio::sync::broadcast::error::RecvError;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/sound", get(mix))
        .route("/transept/sound/sources", axum::routing::put(put_sources))
        .route(
            "/transept/sound/sources/{id}",
            axum::routing::patch(patch_source),
        )
        .route("/transept/sound/master", axum::routing::patch(patch_master))
        .route(
            "/transept/sound/cantor-vertical-bus",
            axum::routing::put(put_cantor_vertical_bus),
        )
        .route("/transept/sound/monitor", get(monitor))
}

async fn mix(State(app): State<AppState>) -> ApiResult<TranseptStreamMix> {
    ok(app.shared.transept.status().stream_mix)
}

async fn put_sources(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    let b: PutTranseptSoundSources = parse_body(&body)?;
    let detail = json!({
        "sources": b.sources.iter().map(|s| json!({"kind": s.kind, "target": s.target})).collect::<Vec<_>>(),
    });
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.sound.sources",
        detail,
        true,
        move |t, sh| {
            let mix = t.set_sound_sources(b)?;
            sh.transept_sound.apply(&mix);
            Ok(mix)
        },
    )
    .await?;
    ok(r)
}

async fn put_cantor_vertical_bus(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    let b: PutTranseptCantorVerticalBus = parse_body(&body)?;
    let detail = json!({"bus": b.bus});
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.sound.cantorVerticalBus",
        detail,
        true,
        move |t, sh| {
            t.set_cantor_vertical_bus(b.bus)?;
            sh.transept_sound.follow_cantor(true);
            Ok(t.status().stream_mix)
        },
    )
    .await?;
    ok(r)
}

async fn patch_source(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    let b: PatchTranseptSoundLevel = parse_body(&body)?;
    level(app, access, peer, Some(id), b).await
}

async fn patch_master(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    let b: PatchTranseptSoundLevel = parse_body(&body)?;
    level(app, access, peer, None, b).await
}

async fn level(
    app: AppState,
    access: Access,
    peer: SocketAddr,
    id: Option<String>,
    b: PatchTranseptSoundLevel,
) -> ApiResult<TranseptStreamMix> {
    let detail = json!({"source": id.as_deref().unwrap_or("master")});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.sound.level",
        detail,
        false,
        move |t, sh| {
            if sh.transept_sound.in_cantor() {
                // Mixed in Cantor: the strip moves the desk.
                sh.cantor.stream_level(id.as_deref(), &b)?;
                sh.transept_sound.follow_cantor(true);
                return Ok(t.status().stream_mix);
            }
            let mix = t.set_sound_level(id.as_deref(), b)?;
            sh.transept_sound.apply(&mix);
            Ok(mix)
        },
    )
    .await?;
    ok(r)
}

/// `GET /transept/sound/monitor`: the monitor for an operator's headphones, as the video
/// socket signs in (`?token=` or `Authorization`, a site session as `?session=`; viewers
/// `403`, audited as `transept.monitor`). While connected the key and the role are checked again
/// as the video socket's are: a key revoked, a sign-out, an expired session or a PC set to
/// viewer closes it (`4003`).
/// The server sends a binary chunk per program frame while the mix runs; the client sends
/// nothing but pings. A slow client loses chunks (the header's `sequence` jumps).
async fn monitor(
    State(app): State<AppState>,
    axum::Extension(mut access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    ws: WebSocketUpgrade,
    req: Request,
) -> Response {
    if let Access::Paired(c) = &mut access
        && c.session.is_none()
    {
        c.session = super::transept_video::query_session(req.uri().query());
    }
    if let Err(e) = crate::codex::api::at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.monitor",
        &json!({}),
    )
    .await
    {
        return e.into_response();
    }
    let token = ws::paired_token(&access, &req);
    ws.on_upgrade(move |socket| monitor_connection(app, socket, access, peer, token))
}

async fn monitor_connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let mut chunks = app.shared.transept_sound.monitor();
    let (mut sink, mut stream) = socket.split();
    let mut shutdown = app.shutdown.clone();
    let mut recheck = tokio::time::interval(ws::RECHECK);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut alive = tokio::time::interval(app.ws_ping);
    alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    // A paired caller (with a key, a session or both) is checked again while connected.
    let recheck_on = token.is_some() || matches!(access, Access::Paired(_));
    if *shutdown.borrow() {
        return;
    }
    loop {
        tokio::select! {
            c = chunks.recv() => match c {
                Ok(c) => {
                    if sink.send(Message::Binary(c.as_slice().to_vec().into())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            m = stream.next() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => last_heard = Instant::now(),
            },
            // (`changed`, not `wait_for`: its `watch::Ref` isn't `Send` across the awaits below.)
            r = shutdown.changed() => {
                if r.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = alive.tick() => {
                if last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Transept monitor client stopped answering: dropped");
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            _ = recheck.tick(), if recheck_on => {
                if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
                    tracing::info!(
                        "a key was revoked or the operator role lost: its Transept monitor socket closes"
                    );
                    let _ = sink
                        .send(Message::Close(Some(CloseFrame {
                            code: ws::CLOSE_UNAUTHORIZED,
                            reason: Utf8Bytes::from_static("no longer allowed"),
                        })))
                        .await;
                    break;
                }
            }
        }
    }
}

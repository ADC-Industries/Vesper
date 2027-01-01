//! `/transept/sound…`: Vesper Transept's stream mix ([`crate::sound`]). Reads: any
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
//! | `PUT   /transept/sound/output-limiter` | `OutputLimiter` (admins) → `TranseptStreamMix`; `400` a ceiling out of range |
//! | `GET   /transept/sound/monitor` | WebSocket (operators, the video socket's sign-in): the monitor as binary `TranseptMonitorHeader` + 16-bit PCM chunks |
//!
//! While Vesper Cantor mixes the stream (`streamMix.cantor`), the strip's `PATCH`es move the
//! desk: `desk:N` a channel's send into the stream bus, the master the stream bus's fader
//! (operators, as on the desk); a solo is `409` (solo on the desk).

use super::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    OutputLimiter, PatchTranseptSoundLevel, PutTranseptCantorVerticalBus, PutTranseptSoundSources,
    TranseptStreamMix,
};
use tokio::sync::broadcast::error::RecvError;

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/sound", get(mix))
        .route("/transept/sound/sources", put(put_sources))
        .route("/transept/sound/sources/{id}", patch(patch_source))
        .route("/transept/sound/master", patch(patch_master))
        .route(
            "/transept/sound/cantor-vertical-bus",
            put(put_cantor_vertical_bus),
        )
        .route("/transept/sound/output-limiter", put(put_output_limiter))
        .route("/transept/sound/monitor", get(monitor))
}

async fn mix(State(api): State<Api>) -> ApiResult<TranseptStreamMix> {
    api.run(|s| Ok(s.transept.status().stream_mix)).await
}

async fn put_sources(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamMix> {
    let b: PutTranseptSoundSources = parse_body(&body)?;
    api.run(move |s| {
        let mix = s.transept.set_sound_sources(b)?;
        s.sound.apply(&mix);
        Ok(mix)
    })
    .await
}

async fn put_cantor_vertical_bus(
    State(api): State<Api>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    let b: PutTranseptCantorVerticalBus = parse_body(&body)?;
    api.run(move |s| {
        s.transept.set_cantor_vertical_bus(b.bus)?;
        s.sound.follow_cantor(true);
        Ok(s.transept.status().stream_mix)
    })
    .await
}

async fn put_output_limiter(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamMix> {
    let b: OutputLimiter = parse_body(&body)?;
    api.run(move |s| s.transept.set_output_limiter(b)).await
}

async fn patch_source(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptStreamMix> {
    level(api, Some(id), &body).await
}

async fn patch_master(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamMix> {
    level(api, None, &body).await
}

async fn level(api: Api, id: Option<String>, body: &[u8]) -> ApiResult<TranseptStreamMix> {
    let b: PatchTranseptSoundLevel = parse_body(body)?;
    api.run(move |s| {
        if s.sound.in_cantor()
            && let Some(desk) = s.transept.desk()
        {
            // Mixed in Cantor: the strip moves the desk.
            desk.stream_level(id.as_deref(), &b)?;
            s.sound.follow_cantor(true);
            return Ok(s.transept.status().stream_mix);
        }
        let mix = s.transept.set_sound_level(id.as_deref(), b)?;
        s.sound.apply(&mix);
        Ok(mix)
    })
    .await
}

/// `GET /transept/sound/monitor`: the monitor for an operator's headphones. The server sends a
/// binary chunk per program frame while the mix runs; the client sends nothing but pings. A
/// slow client loses chunks (the header's `sequence` jumps).
async fn monitor(State(api): State<Api>, who: Caller, ws: WebSocketUpgrade) -> Response {
    let open = api.sockets.open(&who);
    ws.on_upgrade(move |socket| monitor_connection(api.service.clone(), socket, open))
}

async fn monitor_connection(service: Arc<Service>, socket: WebSocket, open: Open) {
    let mut chunks = service.sound.monitor();
    let (mut sink, mut stream) = socket.split();
    let mut k = Keep::new("Transept monitor", open);
    if k.stopped() {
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
                Some(Ok(_)) => k.heard(),
            },
            t = k.turn() => if !k.act(t, &mut sink, &mut stream).await {
                break;
            },
        }
    }
}

//! `GET /transept/video`: Vesper Transept's preview video socket ([`crate::transept_video`]),
//! a WebSocket beside `/ws` so a large keyframe never queues a cut or an event behind it. For
//! anyone who may see Transept: operators and admins (a viewer is refused `403`, audited as
//! `transept.video`), with the same sign-in as `/ws` (`?token=` or `Authorization`, and a
//! site session as `?session=` or its header, since a browser's WebSocket can't send one). While
//! it stays open the key and the role are checked again (with the same session, every
//! [`ws::RECHECK`]): a key revoked, a sign-out, an expired session or a PC set to viewer closes
//! it (`4003`).
//!
//! The client sends `TranseptVideoRequest` text messages; the server sends
//! `TranseptVideoMessage` text messages and binary pictures (`TranseptVideoHeader` + an H.264
//! access unit or a JPEG). Each stream's `stream` message precedes its first picture of each
//! generation and format on this socket.
//!
//! A stream subscribed as `idn` gets no pictures here: it is answered with `idnSource`, the
//! switcher engine's IDN source to receive it from ([`crate::transept::Transept::media_source`]),
//! held while it stays subscribed so on this socket (the multiview is sent only while held), or
//! with `streamError` saying why there is none.

use super::*;
use crate::transept_video::{ClientRx, ClientTx, Ctl, VideoHub};
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    SiteRole, TranseptVideoFormat, TranseptVideoMessage, TranseptVideoRequest, TranseptVideoStream,
};
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/transept/video", get(socket))
}

async fn socket(
    State(app): State<AppState>,
    axum::Extension(mut access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    ws: WebSocketUpgrade,
    req: Request,
) -> Response {
    // A browser's WebSocket can't send headers: its session comes as `?session=` (never
    // logged or audited, like `?token=`).
    if let Access::Paired(c) = &mut access
        && c.session.is_none()
    {
        c.session = query_session(req.uri().query());
    }
    if let Err(e) = crate::codex::api::at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.video",
        &json!({}),
    )
    .await
    {
        return e.into_response();
    }
    let token = ws::paired_token(&access, &req);
    ws.on_upgrade(move |socket| connection(app, socket, access, peer, token))
}

/// A site session's token from `?session=`, checked as the header's is (1–64 characters).
pub(super) fn query_session(query: Option<&str>) -> Option<String> {
    query_param(query, "session")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .map(str::to_owned)
}

fn text(m: &TranseptVideoMessage) -> Message {
    Message::Text(Utf8Bytes::from(
        serde_json::to_string(m).unwrap_or_else(|_| "{}".into()),
    ))
}

/// Whether the caller still may see Transept: its key still holds (when it gave one) and, with
/// the same session, it is still an operator or admin (checked without making the session
/// active again).
pub(super) async fn still_allowed(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    token: Option<&str>,
) -> bool {
    let (a, access, token) = (app.clone(), access.clone(), token.map(str::to_owned));
    tokio::task::spawn_blocking(move || {
        if let Some(t) = &token
            && !ws::still_paired(&a, t)
        {
            return false;
        }
        let site = &a.shared.site;
        let actor = site.actor_now(&access, peer.ip());
        site.require(&actor, crate::site::idn_role(SiteRole::Operator))
            .is_ok()
    })
    .await
    .unwrap_or(true)
}

async fn connection(
    app: AppState,
    socket: WebSocket,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let hub: Arc<VideoHub> = app.shared.transept_video.clone();
    let (client, rx) = hub.client();
    let (sink, mut stream) = socket.split();
    let (out_tx, out_rx) = mpsc::channel::<Message>(16);
    let writer = tokio::spawn(writer(sink, rx, out_rx, app.ws_ping));
    let mut shutdown = app.shutdown.clone();
    let mut recheck = tokio::time::interval(ws::RECHECK);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut alive = tokio::time::interval(app.ws_ping);
    alive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_heard = Instant::now();
    let mut recheck_due = false;
    // A paired caller (with a key, a session or both) is checked again while connected.
    let recheck_on = token.is_some() || matches!(access, Access::Paired(_));
    // The streams subscribed as IDN media: the engine's sources held for this client.
    let mut held: HashMap<TranseptVideoStream, crate::transept::MediaHold> = HashMap::new();
    // The held sources looked at: one gone (the engine stopped or started again, Transept
    // turned off) is let go and told as `streamError`, so the app asks again.
    let mut media_check = tokio::time::interval(MEDIA_CHECK);
    media_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut media_due = false;
    loop {
        let msg = tokio::select! {
            m = stream.next() => m,
            _ = shutdown.wait_for(|s| *s) => break,
            _ = media_check.tick(), if !held.is_empty() => {
                media_due = true;
                None
            }
            _ = alive.tick() => {
                if last_heard.elapsed() >= app.ws_ping * 3 {
                    tracing::info!("Transept video client stopped answering: dropped");
                    break;
                }
                continue;
            }
            _ = recheck.tick(), if recheck_on => {
                recheck_due = true;
                None
            }
            // (`shutdown.wait_for` holds a `watch::Ref`: nothing awaits inside the select.)
        };
        if std::mem::take(&mut media_due) {
            let mut closed = false;
            for m in media_gone(&app, &mut held) {
                if out_tx.send(text(&m)).await.is_err() {
                    closed = true;
                    break;
                }
            }
            if closed {
                break;
            }
            continue;
        }
        if std::mem::take(&mut recheck_due) {
            if !still_allowed(&app, &access, peer, token.as_deref()).await {
                tracing::info!(
                    "a key was revoked or the operator role lost: its Transept video socket closes"
                );
                let _ = out_tx
                    .send(Message::Close(Some(CloseFrame {
                        code: ws::CLOSE_UNAUTHORIZED,
                        reason: Utf8Bytes::from_static("no longer allowed"),
                    })))
                    .await;
                break;
            }
            continue;
        }
        let Some(Ok(msg)) = msg else { break };
        last_heard = Instant::now();
        let replies = match msg {
            Message::Text(t) => handle(&app, &hub, &client, &mut held, t.as_str()).await,
            Message::Binary(_) => vec![TranseptVideoMessage::Error {
                message: "binary messages are not accepted".to_string(),
            }],
            Message::Close(_) => break,
            _ => Vec::new(),
        };
        let mut closed = false;
        for m in replies {
            if out_tx.send(text(&m)).await.is_err() {
                closed = true;
                break;
            }
        }
        if closed {
            break;
        }
    }
    // The IDN sources let go before the pictures (the multiview stops with its last hold).
    drop(held);
    hub.leave(&client);
    drop(out_tx);
    let _ = writer.await;
}

/// How often the IDN sources a client holds are looked at ([`media_gone`]).
const MEDIA_CHECK: Duration = Duration::from_secs(1);

/// The held IDN sources that are gone, let go: a `streamError` for each saying why.
fn media_gone(
    app: &AppState,
    held: &mut HashMap<TranseptVideoStream, crate::transept::MediaHold>,
) -> Vec<TranseptVideoMessage> {
    let transept = &app.shared.transept;
    let gone: Vec<(TranseptVideoStream, String)> = held
        .iter()
        .filter_map(|(s, h)| transept.media_gone(h).map(|why| (*s, why)))
        .collect();
    gone.into_iter()
        .map(|(stream, message)| {
            held.remove(&stream);
            TranseptVideoMessage::StreamError {
                stream,
                message,
                code: None,
            }
        })
        .collect()
}

/// Runs a client's message; what to send back (an error, the IDN sources asked for).
async fn handle(
    app: &AppState,
    hub: &VideoHub,
    client: &ClientTx,
    held: &mut HashMap<TranseptVideoStream, crate::transept::MediaHold>,
    text: &str,
) -> Vec<TranseptVideoMessage> {
    match serde_json::from_str::<TranseptVideoRequest>(text) {
        Ok(TranseptVideoRequest::Subscribe { streams, format }) => {
            let format = format.unwrap_or(TranseptVideoFormat::H264);
            if format == TranseptVideoFormat::Idn {
                return idn_sources(app, hub, client, held, streams).await;
            }
            for s in streams {
                held.remove(&s);
                hub.subscribe(client, s, format);
            }
            Vec::new()
        }
        Ok(TranseptVideoRequest::Unsubscribe { streams }) => {
            for s in streams {
                held.remove(&s);
                hub.unsubscribe(client, s);
            }
            Vec::new()
        }
        Err(e) => vec![TranseptVideoMessage::Error {
            message: format!("invalid message: {e}"),
        }],
    }
}

/// `streams` subscribed as IDN media: their pictures on this socket stop, and each is
/// answered with its IDN source (held from now on) or why there is none.
async fn idn_sources(
    app: &AppState,
    hub: &VideoHub,
    client: &ClientTx,
    held: &mut HashMap<TranseptVideoStream, crate::transept::MediaHold>,
    streams: Vec<TranseptVideoStream>,
) -> Vec<TranseptVideoMessage> {
    for &s in &streams {
        hub.unsubscribe(client, s);
    }
    let transept = app.shared.transept.clone();
    // A hold already there is kept while the new one is taken (the multiview stays on).
    let found = tokio::task::spawn_blocking(move || {
        streams
            .into_iter()
            .map(|s| (s, transept.media_source(s)))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    found
        .into_iter()
        .map(|(stream, r)| match r {
            Ok((source, hold)) => {
                held.insert(stream, hold);
                TranseptVideoMessage::IdnSource {
                    stream,
                    source: source.source,
                    port: source.port,
                }
            }
            Err(message) => {
                held.remove(&stream);
                TranseptVideoMessage::StreamError {
                    stream,
                    message,
                    code: None,
                }
            }
        })
        .collect()
}

/// Owns the socket's sending half: pictures (each stream's `stream` message first when it
/// changed), stream errors, replies, pings. Ends when the reader lets go of `out`.
async fn writer(
    mut sink: futures_util::stream::SplitSink<WebSocket, Message>,
    mut rx: ClientRx,
    mut out: mpsc::Receiver<Message>,
    ping: std::time::Duration,
) {
    let mut sent_info: [Option<Arc<TranseptVideoMessage>>; 5] = Default::default();
    // Per stream: pictures of an earlier epoch (taken before a pause told) are dropped.
    let mut min_epoch = [0u64; 5];
    let mut pings = tokio::time::interval(ping);
    pings.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    pings.tick().await;
    let [p, v, i, vp, vv] = &mut rx.frames;
    loop {
        let (stream, item) = tokio::select! {
            m = rx.ctl.recv() => {
                match m {
                    Some(Ctl::Reset(stream)) => sent_info[stream.wire() as usize] = None,
                    Some(Ctl::Paused(stream, epoch)) => min_epoch[stream.wire() as usize] = epoch,
                    Some(Ctl::Message(m)) => {
                        // A stream without pictures: its next picture gets its `stream`
                        // message.
                        if let TranseptVideoMessage::StreamError { stream, .. } = &m {
                            sent_info[stream.wire() as usize] = None;
                        }
                        if sink.send(text(&m)).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
                continue;
            }
            m = out.recv() => {
                let Some(m) = m else { break };
                let close = matches!(m, Message::Close(_));
                if sink.send(m).await.is_err() || close {
                    break;
                }
                continue;
            }
            _ = pings.tick() => {
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
                continue;
            }
            Some(item) = p.recv() => (TranseptVideoStream::Program, item),
            Some(item) = v.recv() => (TranseptVideoStream::Preview, item),
            Some(item) = i.recv() => (TranseptVideoStream::Inputs, item),
            Some(item) = vp.recv() => (TranseptVideoStream::VertProgram, item),
            Some(item) = vv.recv() => (TranseptVideoStream::VertPreview, item),
        };
        // A reset or error queued before this picture is read before it is sent.
        while let Ok(c) = rx.ctl.try_recv() {
            match c {
                Ctl::Reset(s) => sent_info[s.wire() as usize] = None,
                Ctl::Paused(s, epoch) => min_epoch[s.wire() as usize] = epoch,
                Ctl::Message(m) => {
                    if let TranseptVideoMessage::StreamError { stream, .. } = &m {
                        sent_info[stream.wire() as usize] = None;
                    }
                    if sink.send(text(&m)).await.is_err() {
                        return;
                    }
                }
            }
        }
        if item.epoch < min_epoch[stream.wire() as usize] {
            continue; // from before the stop the client was just told of
        }
        let last = &mut sent_info[stream.wire() as usize];
        if !last.as_ref().is_some_and(|l| Arc::ptr_eq(l, &item.info)) {
            if sink.send(text(&item.info)).await.is_err() {
                break;
            }
            *last = Some(item.info.clone());
        }
        if sink.send(Message::Binary(item.message())).await.is_err() {
            break;
        }
    }
    let _ = sink.close().await;
}

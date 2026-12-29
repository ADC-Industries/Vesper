//! `GET /transept/video`: Vesper Transept's preview video socket ([`crate::video`]),
//! a WebSocket beside `/ws` so a large keyframe never queues a cut or an event behind it. For
//! anyone who may see Transept: operators and admins, who sign in as on `/ws` (`?token=` or
//! `Authorization`, and a site session as `?session=` or its header, since a browser's
//! WebSocket can't send one). The server checks that, and again while it is open: a key
//! revoked, a sign-out, an expired session or a PC set to viewer closes it (`4003`).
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
use crate::transept::MediaHold;
use crate::video::{ClientRx, ClientTx, Ctl, VideoHub};
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    TranseptVideoFormat, TranseptVideoMessage, TranseptVideoRequest, TranseptVideoStream,
};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;
use vesper_core::passed::{CLOSE_UNAUTHORIZED, CLOSES, NO_LONGER, Turn};

pub(super) fn routes() -> Router<Api> {
    Router::new().route("/transept/video", get(socket))
}

async fn socket(State(api): State<Api>, who: Caller, ws: WebSocketUpgrade) -> Response {
    let open = api.sockets.open(&who);
    ws.on_upgrade(move |socket| connection(api, socket, open))
}

fn text(m: &TranseptVideoMessage) -> Message {
    Message::Text(Utf8Bytes::from(
        serde_json::to_string(m).unwrap_or_else(|_| "{}".into()),
    ))
}

async fn connection(api: Api, socket: WebSocket, open: Open) {
    let mut k = Keep::new("Transept video", open);
    if k.stopped() {
        return;
    }
    let service = api.service.clone();
    let hub: Arc<VideoHub> = service.video.clone();
    let (client, rx) = hub.client();
    let (sink, mut stream) = socket.split();
    let (out_tx, out_rx) = mpsc::channel::<Message>(16);
    let writer = tokio::spawn(writer(sink, rx, out_rx, api.sockets.ping()));
    // The streams subscribed as IDN media: the engine's sources held for this client.
    let mut held: HashMap<TranseptVideoStream, MediaHold> = HashMap::new();
    // The held sources looked at: one gone (the engine stopped or started again, Transept
    // turned off) is let go and told as `streamError`, so the app asks again.
    let mut media_check = tokio::time::interval(MEDIA_CHECK);
    media_check.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut refused = false;
    loop {
        let replies = tokio::select! {
            m = stream.next() => {
                let Some(Ok(msg)) = m else { break };
                k.heard();
                match msg {
                    Message::Text(t) => {
                        handle(&service, &hub, &client, &mut held, t.as_str()).await
                    }
                    Message::Binary(_) => vec![TranseptVideoMessage::Error {
                        message: "binary messages are not accepted".to_string(),
                    }],
                    Message::Close(_) => break,
                    _ => Vec::new(),
                }
            }
            _ = media_check.tick(), if !held.is_empty() => media_gone(&service, &mut held),
            t = k.turn() => match t {
                // (The writer pings.)
                Turn::Nothing | Turn::Ping => Vec::new(),
                Turn::End => break,
                Turn::Refused => {
                    refused = true;
                    break;
                }
            },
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
    if refused {
        k.refused();
        let frame = CloseFrame {
            code: CLOSE_UNAUTHORIZED,
            reason: Utf8Bytes::from_static(NO_LONGER),
        };
        // Read on until the other side has it: a connection dropped with something unread is
        // reset, and the reason can be lost with it.
        let answered = async {
            if out_tx.send(Message::Close(Some(frame))).await.is_ok() {
                while let Some(Ok(_)) = stream.next().await {}
            }
        };
        let _ = tokio::time::timeout(CLOSES, answered).await;
    }
    drop(out_tx);
    let _ = writer.await;
}

/// How often the IDN sources a client holds are looked at ([`media_gone`]).
const MEDIA_CHECK: Duration = Duration::from_secs(1);

/// The held IDN sources that are gone, let go: a `streamError` for each saying why.
fn media_gone(
    service: &Service,
    held: &mut HashMap<TranseptVideoStream, MediaHold>,
) -> Vec<TranseptVideoMessage> {
    let transept = &service.transept;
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
    service: &Service,
    hub: &VideoHub,
    client: &ClientTx,
    held: &mut HashMap<TranseptVideoStream, MediaHold>,
    text: &str,
) -> Vec<TranseptVideoMessage> {
    match serde_json::from_str::<TranseptVideoRequest>(text) {
        Ok(TranseptVideoRequest::Subscribe { streams, format }) => {
            let format = format.unwrap_or(TranseptVideoFormat::H264);
            if format == TranseptVideoFormat::Idn {
                return idn_sources(service, hub, client, held, streams).await;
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
    service: &Service,
    hub: &VideoHub,
    client: &ClientTx,
    held: &mut HashMap<TranseptVideoStream, MediaHold>,
    streams: Vec<TranseptVideoStream>,
) -> Vec<TranseptVideoMessage> {
    for &s in &streams {
        hub.unsubscribe(client, s);
    }
    let transept = service.transept.clone();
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

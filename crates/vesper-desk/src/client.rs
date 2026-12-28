//! The server's side of the desk as a program of its own ([`crate::serve`]): what the server
//! calls itself, the apps' requests and sockets passed on ([`Client::forward`]), and the desk's
//! buses as sound ([`Client::tap_buses`]).
//!
//! The way there is the caller's: a function that opens a connection to wherever the desk
//! answers now, and the headers every request carries (the key). Each call has a connection of
//! its own, so none waits behind another, and a time it may take at most: a desk that hangs or
//! is gone never holds up the server. Its answer is then `unavailable`.

use crate::markers::ShowCue;
use crate::serve::{CueSaid, DeskStatus, Look, StreamMeters, StreamMove, Taken};
use crate::stream::TakenBuses;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body_util::{BodyExt, Limited};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use idn_open_protocol::input::{Input, InputConfig, InputEvent};
use idn_open_protocol::secure::SecureConfig;
use protocol::{ApiError, ErrorCode, ErrorResponse, PatchTranseptSoundLevel, TranseptCantorMix};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use vesper_core::http::Error;

/// How long a connection may take to be made: it is on this machine.
const CONNECT: Duration = Duration::from_secs(3);

/// How long a call that only asks or moves something may take.
const QUICK: Duration = Duration::from_secs(5);

/// How long a call may take that joins the site, or stops and starts the desk.
const LONG: Duration = Duration::from_secs(60);

/// How long the answer to an app's request may take to begin (looking for plugins again reads
/// every one on the machine).
const FORWARD: Duration = Duration::from_secs(300);

/// The largest answer to a call.
const ANSWER: usize = 16 << 20;

/// A connection to the desk.
pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

type Opening = Pin<Box<dyn Future<Output = std::io::Result<Box<dyn Io>>> + Send>>;

/// The way to the desk in another program. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    connect: Arc<dyn Fn() -> Opening + Send + Sync>,
    headers: HeaderMap,
}

fn away(why: impl std::fmt::Display) -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        format!(
            "Cantor's desk can't be reached now ({why}); if it stopped, it is started again by itself"
        ),
    )
}

impl Client {
    /// `connect` opens a connection to where the desk answers now; `headers` go with every
    /// request (the key of the programs' connection).
    pub fn new<F, Fut, S>(connect: F, headers: HeaderMap) -> Client
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = std::io::Result<S>> + Send + 'static,
        S: Io + 'static,
    {
        Client {
            connect: Arc::new(move || {
                let opening = connect();
                Box::pin(async move { Ok(Box::new(opening.await?) as Box<dyn Io>) })
            }),
            headers,
        }
    }

    // ---- what the server calls itself ----

    pub async fn status(&self) -> Result<DeskStatus, ApiError> {
        self.get("/desk/status").await
    }

    /// The show's cue, which happened at `at` ([`crate::Cantor::show_cue`]).
    pub async fn show_cue(&self, cue: ShowCue, at: Instant) -> Result<(), ApiError> {
        let ago_ms = at.elapsed().as_millis() as u64;
        self.post("/desk/show-cue", &CueSaid { cue, ago_ms }, QUICK)
            .await
    }

    /// The stream mix strip ([`crate::Cantor::stream_view`]).
    pub async fn stream_view(&self, bus: &str) -> Result<Option<TranseptCantorMix>, ApiError> {
        if crate::stream::bus_pair(bus).is_none() {
            return Err(ApiError::invalid(
                "bus",
                format!("{bus} isn't a bus of the desk"),
            ));
        }
        self.get(&format!("/desk/stream?verticalBus={bus}")).await
    }

    /// A move on it ([`crate::Cantor::stream_level`]).
    pub async fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        let body = StreamMove {
            id: id.map(str::to_owned),
            patch: patch.clone(),
        };
        self.post("/desk/stream", &body, QUICK).await
    }

    /// Each desk channel's meters ([`crate::Cantor::stream_meters`]).
    pub async fn stream_meters(&self) -> Result<Vec<(String, f64, f64)>, ApiError> {
        let db = |v: Option<f64>| v.unwrap_or(f64::NEG_INFINITY);
        let all: StreamMeters = self.get("/desk/stream/meters").await?;
        Ok(all
            .into_iter()
            .map(|(id, p, r)| (id, db(p), db(r)))
            .collect())
    }

    /// The outputs carrying each of `buses` ([`crate::Cantor::bus_outputs`]).
    pub async fn bus_outputs(&self, buses: &[String]) -> Result<Option<Vec<[usize; 2]>>, ApiError> {
        self.post("/desk/buses/outputs", &buses, QUICK).await
    }

    pub async fn reload_restored(&self) -> Result<(), ApiError> {
        self.post("/desk/reload-restored", &(), LONG).await
    }

    pub async fn follow_site(&self) -> Result<(), ApiError> {
        self.post("/desk/follow-site", &(), LONG).await
    }

    pub async fn follow_library(&self) -> Result<(), ApiError> {
        self.post("/desk/follow-library", &(), QUICK).await
    }

    pub async fn look_again(&self, streaming: bool) -> Result<(), ApiError> {
        self.post("/desk/look-again", &Look { streaming }, LONG)
            .await
    }

    /// Whether the app's socket numbered `id` ([`crate::api::Caller::socket`]) is open.
    pub async fn socket_open(&self, id: &str) -> Result<bool, ApiError> {
        self.get(&format!("/desk/sockets/{id}")).await
    }

    /// Closes it: its caller may no longer have it. `false`: none is open.
    pub async fn end_socket(&self, id: &str) -> Result<bool, ApiError> {
        self.post(&format!("/desk/sockets/{id}/end"), &(), QUICK)
            .await
    }

    // ---- the buses' sound ----

    /// The desk's `buses` as sound in this program, received from the desk's IDN source on this
    /// machine (shared memory). `f` gets each block as [`crate::Cantor::tap_buses`]'s does, on
    /// a thread of the tap's own. `secure`: the machine's encryption when the desk sends with
    /// it (its IDN Node's).
    pub async fn tap_buses(
        &self,
        buses: &[String],
        secure: Option<SecureConfig>,
        f: impl Fn(&[[&[f32]; 2]], u32) + Send + 'static,
    ) -> Result<RemoteTap, ApiError> {
        let Taken { taken, port } = self.post("/desk/buses/take", &buses, QUICK).await?;
        let pairs = channels_of(&taken.outputs);
        let tap = open_tap(&taken, port, secure).and_then(|input| {
            let life = Arc::new(Life::default());
            let l = life.clone();
            std::thread::Builder::new()
                .name("desk-buses".into())
                .spawn(move || receive(&input, &pairs, &l, &f))
                .map_err(|e| e.to_string())?;
            Ok(life)
        });
        match tap {
            Ok(life) => Ok(RemoteTap {
                buses: taken.buses.clone(),
                outputs: taken.outputs.clone(),
                taken,
                client: self.clone(),
                life,
            }),
            Err(e) => {
                let _: Result<(), _> = self.post("/desk/buses/free", &taken, QUICK).await;
                Err(away(e))
            }
        }
    }

    // ---- the apps' requests ----

    /// Passes an app's request on (its path as the app asked it, `/api/v1/cantor…`; who asks in
    /// its [`CALLER_HEADER`](crate::api::CALLER_HEADER)) and gives the desk's answer; a
    /// WebSocket's bytes are carried both ways until either side closes. `503` while the desk
    /// can't be reached.
    pub async fn forward(&self, req: Request) -> Response {
        match self.pass(req).await {
            Ok(r) => r,
            Err(e) => Error(e).into_response(),
        }
    }

    async fn pass(&self, mut req: Request) -> Result<Response, ApiError> {
        let ours = req.extensions_mut().remove::<OnUpgrade>();
        let (parts, body) = req.into_parts();
        let mut to = Request::new(body);
        *to.method_mut() = parts.method;
        *to.uri_mut() = parts.uri;
        *to.headers_mut() = parts.headers;
        let mut res = tokio::time::timeout(FORWARD, self.send(to))
            .await
            .map_err(|_| away("it doesn't answer"))??;
        if res.status() == StatusCode::SWITCHING_PROTOCOLS {
            let ours = ours.ok_or_else(|| away("it opened a socket nobody asked for"))?;
            let theirs = hyper::upgrade::on(&mut res);
            tokio::spawn(async move {
                let (Ok(ours), Ok(theirs)) = tokio::join!(ours, theirs) else {
                    return;
                };
                let (mut ours, mut theirs) = (TokioIo::new(ours), TokioIo::new(theirs));
                let _ = tokio::io::copy_bidirectional(&mut ours, &mut theirs).await;
            });
        }
        let (parts, body) = res.into_parts();
        let mut answer = Response::new(Body::new(body));
        *answer.status_mut() = parts.status;
        *answer.headers_mut() = parts.headers;
        Ok(answer)
    }

    // ---- the connection ----

    async fn send(&self, mut req: Request) -> Result<Response<hyper::body::Incoming>, ApiError> {
        let io = tokio::time::timeout(CONNECT, (self.connect)())
            .await
            .map_err(|_| away("no connection in time"))?
            .map_err(away)?;
        let (mut to, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(away)?;
        tokio::spawn(conn.with_upgrades());
        let h = req.headers_mut();
        for (name, value) in &self.headers {
            h.insert(name, value.clone());
        }
        if !h.contains_key(header::HOST) {
            h.insert(header::HOST, HeaderValue::from_static("vesper"));
        }
        to.send_request(req).await.map_err(away)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.call(Method::GET, path, Bytes::new(), QUICK).await
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
        limit: Duration,
    ) -> Result<T, ApiError> {
        let body = serde_json::to_vec(body)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        self.call(Method::POST, path, body.into(), limit).await
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Bytes,
        limit: Duration,
    ) -> Result<T, ApiError> {
        let asked = async {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .map_err(away)?;
            let res = self.send(req).await?;
            let status = res.status();
            let bytes = Limited::new(res.into_body(), ANSWER)
                .collect()
                .await
                .map_err(away)?
                .to_bytes();
            if !status.is_success() {
                return Err(serde_json::from_slice::<ErrorResponse>(&bytes)
                    .map_or_else(|_| away(status), |e| e.error));
            }
            serde_json::from_slice(&bytes).map_err(away)
        };
        tokio::time::timeout(limit, asked)
            .await
            .unwrap_or_else(|_| Err(away("it doesn't answer")))
    }
}

/// Without a block for this long the desk is taken for stopped: it sends its output all the
/// time while it runs.
const SILENT: Duration = Duration::from_secs(1);

/// How long the first block may take.
const FIRST: Duration = Duration::from_secs(5);

struct Life {
    start: Instant,
    stop: AtomicBool,
    /// When a block last came, ms after `start` (0: none yet).
    heard: AtomicU64,
}

impl Default for Life {
    fn default() -> Life {
        Life {
            start: Instant::now(),
            stop: AtomicBool::new(false),
            heard: AtomicU64::new(0),
        }
    }
}

impl Life {
    fn alive(&self) -> bool {
        let limit = match self.heard.load(Ordering::Relaxed) {
            0 => FIRST,
            ms => Duration::from_millis(ms) + SILENT,
        };
        self.start.elapsed() < limit
    }
}

/// The channels of the desk's IDN source that carry `outputs`: the desk counts its outputs
/// from 1, IDN a source's channels from 0.
fn channels_of(outputs: &[[usize; 2]]) -> Vec<[u16; 2]> {
    outputs.iter().map(|p| p.map(|o| (o - 1) as u16)).collect()
}

/// Where in a block source channel `ch` is: `held`, the source channels the block holds
/// (`None`: every one, in order).
fn place(held: Option<&[u16]>, ch: u16) -> Option<usize> {
    match held {
        Some(l) => l.iter().position(|c| *c == ch),
        None => Some(ch.into()),
    }
}

fn open_tap(taken: &TakenBuses, port: u16, secure: Option<SecureConfig>) -> Result<Input, String> {
    let channels = channels_of(&taken.outputs).into_iter().flatten().collect();
    Input::open(InputConfig {
        receiver_name: "Vesper".into(),
        receive_video: false,
        audio_channels: Some(channels),
        secure,
        // One that is lost is opened anew: a desk that starts again may be on another port.
        reconnect: false,
        ..InputConfig::new(&format!("127.0.0.1:{port}"))
    })
    .map_err(|e| e.to_string())
}

fn receive(input: &Input, pairs: &[[u16; 2]], life: &Life, f: &impl Fn(&[[&[f32]; 2]], u32)) {
    let mut warned = false;
    while !life.stop.load(Ordering::Relaxed) {
        match input.recv(Duration::from_millis(100)) {
            Some(InputEvent::Audio(a)) => {
                let ms = life.start.elapsed().as_millis().max(1) as u64;
                life.heard.store(ms, Ordering::Relaxed);
                let held = a.source_channels();
                let ch = |c: u16| {
                    place(held.as_deref(), c)
                        .and_then(|i| a.channels.get(i))
                        .map_or(&[][..], |c| &c[..])
                };
                let got: Vec<[&[f32]; 2]> = pairs.iter().map(|p| p.map(ch)).collect();
                f(&got, a.header.sample_rate);
            }
            Some(InputEvent::Error(e)) if !warned => {
                warned = true;
                tracing::warn!("Cantor's buses: {e}");
            }
            _ => {}
        }
    }
}

/// The desk's buses received in this program ([`Client::tap_buses`]); drop it to stop.
pub struct RemoteTap {
    /// The buses, in the order asked.
    pub buses: Vec<String>,
    /// The desk's outputs (from 1, left and right) each is taken from.
    pub outputs: Vec<[usize; 2]>,
    taken: TakenBuses,
    client: Client,
    life: Arc<Life>,
}

impl RemoteTap {
    /// The desk's sound still comes; else let go of it and tap again.
    pub fn alive(&self) -> bool {
        self.life.alive()
    }

    /// Stops and frees the outputs patched for it. (Dropped without it, or with the server gone
    /// the hard way, they stay patched: the next to take the same buses finds them there.)
    pub async fn release(self) -> Result<(), ApiError> {
        self.life.stop.store(true, Ordering::Relaxed);
        self.client
            .post("/desk/buses/free", &self.taken, QUICK)
            .await
    }
}

impl Drop for RemoteTap {
    fn drop(&mut self) {
        self.life.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bus_is_found_in_a_block_of_all_channels_or_some() {
        let channels = channels_of(&[[63, 64], [1, 2]]);
        assert_eq!(channels, [[62, 63], [0, 1]]);
        // The source sent only what was asked, in its own order; or every channel.
        let some = [0, 1, 62, 63];
        assert_eq!(
            channels[0].map(|c| place(Some(&some), c)),
            [Some(2), Some(3)]
        );
        assert_eq!(channels[0].map(|c| place(None, c)), [Some(62), Some(63)]);
        assert_eq!(place(Some(&some), 7), None);
    }
}

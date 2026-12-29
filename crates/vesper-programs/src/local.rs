//! The private connection between the server's programs: HTTP/1 on a Unix socket only this
//! account can open (Linux), on 127.0.0.1 elsewhere. Every request carries the starter's key
//! ([`Key`]); one without it is refused. A program serves an ordinary axum router
//! ([`Listener::serve`]); another calls it ([`Client`]).
//!
//! - **A call** ([`Client::call`]) sends and gets JSON, with a limit on how long it may take: a
//!   program that doesn't answer never holds up the one that asks. An answer other than 2xx is
//!   a [`Refusal`] with its words; none at all is an error of the connection's.
//! - **A stream** ([`Client::open`], served with [`stream`]) is a request that becomes bytes
//!   both ways (HTTP's `Upgrade`).
//! - **A talk** ([`talk`]) is messages both ways over a stream, in order.
//! - **Events** ([`Client::follow`], served with [`Events`]) are a stream of JSON lines from
//!   the program, opened again whenever it is lost; a line at least every [`BEAT`] says it is
//!   alive.

use crate::talk::{Key, Place};
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue, Method, Response, StatusCode, header};
use axum::response::IntoResponse;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// The header every request carries the key in.
const KEY: &str = "x-vesper-program-key";
/// The protocol a request asks to become.
const STREAM: &str = "vesper-stream";
/// How long a connection may take to be made: it is on this machine.
const CONNECT: Duration = Duration::from_secs(2);
/// The largest answer taken.
const ANSWER: usize = 16 << 20;
/// How often the events say that the program is alive.
pub const BEAT: Duration = Duration::from_secs(2);
/// Without a word for this long the events are taken for lost.
const SILENT: Duration = Duration::from_secs(8);

/// Where a program answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Address {
    Unix(PathBuf),
    Tcp(SocketAddr),
}

/// A program's own end of the connection, listening.
pub struct Listener {
    socket: Socket,
    address: Address,
    key: Key,
}

enum Socket {
    #[cfg(unix)]
    Unix(tokio::net::UnixListener),
    Tcp(tokio::net::TcpListener),
}

impl Listener {
    /// Listens at `place` (within a tokio runtime). A socket left by a program that crashed is
    /// replaced.
    pub fn bind(place: &Place, key: Key) -> io::Result<Listener> {
        let (socket, address) = match place {
            #[cfg(unix)]
            Place::Unix(path) => {
                use std::os::unix::fs::PermissionsExt;
                match std::fs::remove_file(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
                // (Its folder is this account's only, before the mode is set too.)
                let l = tokio::net::UnixListener::bind(path)?;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
                (Socket::Unix(l), Address::Unix(path.clone()))
            }
            #[cfg(not(unix))]
            Place::Unix(_) => return Err(io::ErrorKind::Unsupported.into()),
            Place::Loopback => {
                let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
                l.set_nonblocking(true)?;
                let l = tokio::net::TcpListener::from_std(l)?;
                let at = l.local_addr()?;
                (Socket::Tcp(l), Address::Tcp(at))
            }
        };
        Ok(Listener {
            socket,
            address,
            key,
        })
    }

    pub fn address(&self) -> Address {
        self.address.clone()
    }

    /// Serves `routes` to whoever has the key, until `stop`. Open streams aren't waited for.
    pub async fn serve(self, routes: Router, stop: impl Future<Output = ()>) -> io::Result<()> {
        let key = Arc::new(self.key);
        let routes = routes.layer(axum::middleware::from_fn(
            move |req: Request, next: axum::middleware::Next| {
                let key = key.clone();
                async move {
                    let given = req.headers().get(KEY).map(|v| v.as_bytes());
                    if given.is_some_and(|g| key.is(g)) {
                        next.run(req).await
                    } else {
                        StatusCode::FORBIDDEN.into_response()
                    }
                }
            },
        ));
        let served = async {
            match self.socket {
                #[cfg(unix)]
                Socket::Unix(l) => axum::serve(l, routes).await,
                Socket::Tcp(l) => axum::serve(l, routes).await,
            }
        };
        tokio::select! {
            r = served => r,
            _ = stop => Ok(()),
        }
    }
}

/// What a program answers when it doesn't do what it was asked: words, and the kind of an
/// `io::Error` where the caller goes by it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
}

/// The kinds that go across by name; any other is `Other`.
const KINDS: &[(&str, io::ErrorKind)] = &[
    ("notConnected", io::ErrorKind::NotConnected),
    ("notFound", io::ErrorKind::NotFound),
    ("permissionDenied", io::ErrorKind::PermissionDenied),
    ("connectionRefused", io::ErrorKind::ConnectionRefused),
    ("connectionReset", io::ErrorKind::ConnectionReset),
    ("timedOut", io::ErrorKind::TimedOut),
    ("unsupported", io::ErrorKind::Unsupported),
    ("invalidInput", io::ErrorKind::InvalidInput),
];

impl From<io::Error> for Refusal {
    fn from(e: io::Error) -> Refusal {
        Refusal {
            text: e.to_string(),
            kind: (KINDS.iter().find(|(_, k)| *k == e.kind())).map(|(n, _)| n.to_string()),
        }
    }
}

impl From<String> for Refusal {
    fn from(text: String) -> Refusal {
        Refusal { text, kind: None }
    }
}

impl From<Refusal> for io::Error {
    fn from(r: Refusal) -> io::Error {
        let kind = r
            .kind
            .and_then(|n| KINDS.iter().find(|(k, _)| *k == n))
            .map_or(io::ErrorKind::Other, |(_, k)| *k);
        io::Error::new(kind, r.text)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> axum::response::Response {
        (StatusCode::CONFLICT, axum::Json(self)).into_response()
    }
}

/// Why a call has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The program said no.
    Refused(Refusal),
    /// It isn't running, didn't answer in time, or went away meanwhile: whether it did what it
    /// was asked isn't known.
    Away(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Refused(r) => f.write_str(&r.text),
            CallError::Away(why) => f.write_str(why),
        }
    }
}

impl From<CallError> for io::Error {
    fn from(e: CallError) -> io::Error {
        match e {
            CallError::Refused(r) => r.into(),
            CallError::Away(why) => io::Error::new(io::ErrorKind::NotConnected, why),
        }
    }
}

/// Bytes both ways between two programs.
pub type Stream = TokioIo<Upgraded>;

/// The way to another program, wherever it answers at the time. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    key: Key,
    at: Arc<dyn Fn() -> Option<Address> + Send + Sync>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("at", &(self.at)()).finish()
    }
}

impl Client {
    /// `at` says where the program answers now (`None`: it doesn't).
    pub fn new(key: Key, at: impl Fn() -> Option<Address> + Send + Sync + 'static) -> Client {
        Client {
            key,
            at: Arc::new(at),
        }
    }

    /// Asks `path` with `body` as JSON (`None`: a `GET`, else a `POST`) and gives the answer's
    /// JSON (`null` for an empty one), within `limit` in all.
    pub async fn call(
        &self,
        path: &str,
        body: Option<&Value>,
        limit: Duration,
    ) -> Result<Value, CallError> {
        let asked = async {
            let res = self.send(path, body, false).await?;
            let status = res.status();
            let bytes = Limited::new(res.into_body(), ANSWER)
                .collect()
                .await
                .map_err(|e| CallError::Away(format!("its answer broke off: {e}")))?
                .to_bytes();
            if !status.is_success() {
                return Err(CallError::Refused(refusal(status, &bytes)));
            }
            if bytes.is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_slice(&bytes)
                .map_err(|e| CallError::Away(format!("its answer can't be read: {e}")))
        };
        tokio::time::timeout(limit, asked)
            .await
            .unwrap_or_else(|_| Err(CallError::Away("it didn't answer in time".into())))
    }

    /// Opens the stream at `path`, within `limit`.
    pub async fn open(&self, path: &str, limit: Duration) -> io::Result<Stream> {
        let opened = async {
            let res = self.send(path, None, true).await?;
            let status = res.status();
            if status != StatusCode::SWITCHING_PROTOCOLS {
                let bytes = Limited::new(res.into_body(), ANSWER).collect().await;
                let bytes = bytes.map(|b| b.to_bytes()).unwrap_or_default();
                return Err(refusal(status, &bytes).into());
            }
            let up = hyper::upgrade::on(res).await.map_err(io::Error::other)?;
            Ok(TokioIo::new(up))
        };
        tokio::time::timeout(limit, opened)
            .await
            .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, NO_ANSWER)))
    }

    /// A connection to where the program answers now, for a caller that speaks HTTP on it
    /// itself: each of its requests carries [`Client::key`].
    pub async fn connect(&self) -> Result<Connection, CallError> {
        let away = |e: &dyn std::fmt::Display| CallError::Away(format!("it can't be reached: {e}"));
        let at = (self.at)().ok_or_else(|| CallError::Away("it isn't running now".into()))?;
        let connected = tokio::time::timeout(CONNECT, connect(&at)).await;
        connected.map_err(|e| away(&e))?.map_err(|e| away(&e))
    }

    /// The header every request carries ([`Client::connect`]).
    pub fn key(&self) -> (HeaderName, HeaderValue) {
        let mut key = HeaderValue::from_str(self.key.as_str()).expect("a key is plain letters");
        key.set_sensitive(true);
        (HeaderName::from_static(KEY), key)
    }

    async fn send(
        &self,
        path: &str,
        body: Option<&Value>,
        upgrade: bool,
    ) -> Result<Response<hyper::body::Incoming>, CallError> {
        let away = |e: &dyn std::fmt::Display| CallError::Away(format!("it can't be reached: {e}"));
        let io = self.connect().await?;
        let (mut to, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(|e| away(&e))?;
        tokio::spawn(conn.with_upgrades());
        let mut req = Request::builder()
            .uri(path)
            .header(header::HOST, "vesper")
            .header(KEY, self.key.as_str());
        if upgrade {
            req = req
                .header(header::CONNECTION, "upgrade")
                .header(header::UPGRADE, STREAM);
        }
        let body = match body {
            Some(v) => {
                req = req
                    .method(Method::POST)
                    .header(header::CONTENT_TYPE, "application/json");
                Bytes::from(v.to_string())
            }
            None => Bytes::new(),
        };
        let req = req.body(Full::new(body)).map_err(|e| away(&e))?;
        to.send_request(req)
            .await
            .map_err(|e| CallError::Away(format!("it went away: {e}")))
    }

    /// Follows the events at `path` for good, giving each to `on`; opened again soon after
    /// they are lost. Ends when `on` says so (`false`).
    pub async fn follow(self, path: &str, mut on: impl FnMut(Heard) -> bool) {
        let mut up = false;
        let mut said = String::new();
        loop {
            let why = match self.open(path, Duration::from_secs(5)).await {
                Err(e) => e.to_string(),
                Ok(s) => {
                    let mut lines = BufReader::new(s).lines();
                    loop {
                        match tokio::time::timeout(SILENT, lines.next_line()).await {
                            Ok(Ok(Some(l))) if l.is_empty() => {}
                            Ok(Ok(Some(l))) => {
                                up = true;
                                if let Ok(v) = serde_json::from_str(&l)
                                    && !on(Heard::Event(v))
                                {
                                    return;
                                }
                            }
                            Ok(Ok(None)) => break "it went away".to_owned(),
                            Ok(Err(e)) => break e.to_string(),
                            Err(_) => break WENT_SILENT.to_owned(),
                        }
                    }
                }
            };
            // (Once for each reason, not at every try.)
            if up || said != why {
                up = false;
                said.clone_from(&why);
                if !on(Heard::Lost(why)) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// What [`Client::follow`] heard.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Event(Value),
    /// The program can't be heard, and why; its next event says it is back.
    Lost(String),
}

fn refusal(status: StatusCode, body: &[u8]) -> Refusal {
    serde_json::from_slice(body).unwrap_or_else(|_| Refusal {
        text: format!("the program answered {status}"),
        kind: None,
    })
}

/// Bytes both ways.
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// A connection to a program ([`Client::connect`]).
pub type Connection = Box<dyn Duplex>;

async fn connect(at: &Address) -> io::Result<Connection> {
    match at {
        #[cfg(unix)]
        Address::Unix(p) => Ok(Box::new(tokio::net::UnixStream::connect(p).await?)),
        #[cfg(not(unix))]
        Address::Unix(_) => Err(io::ErrorKind::Unsupported.into()),
        Address::Tcp(a) => {
            let s = tokio::net::TcpStream::connect(a).await?;
            s.set_nodelay(true)?;
            Ok(Box::new(s))
        }
    }
}

/// Answers `req` ([`Client::open`]) by turning it into a stream, which `with` then has.
pub fn stream<F>(
    mut req: Request,
    with: impl FnOnce(Stream) -> F + Send + 'static,
) -> Response<Body>
where
    F: Future<Output = ()> + Send,
{
    if req.headers().get(header::UPGRADE).map(|v| v.as_bytes()) != Some(STREAM.as_bytes()) {
        return StatusCode::UPGRADE_REQUIRED.into_response();
    }
    let on = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        match on.await {
            Ok(up) => with(TokioIo::new(up)).await,
            Err(e) => tracing::debug!("a stream between programs didn't open: {e}"),
        }
    });
    let mut res = StatusCode::SWITCHING_PROTOCOLS.into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONNECTION,
        header::HeaderValue::from_static("upgrade"),
    );
    h.insert(header::UPGRADE, header::HeaderValue::from_static(STREAM));
    res
}

/// The writing end of [`Client::follow`].
pub struct Events(Stream);

impl Events {
    pub fn on(s: Stream) -> Events {
        Events(s)
    }

    /// Sends what `next` gives until it gives nothing more or the other end is gone, and a
    /// sign of life in between.
    pub async fn send(mut self, mut next: tokio::sync::mpsc::Receiver<Value>) {
        let mut beat = tokio::time::interval(BEAT);
        loop {
            let line = tokio::select! {
                v = next.recv() => match v {
                    Some(v) => format!("{v}\n"),
                    None => return,
                },
                _ = beat.tick() => "\n".to_owned(),
            };
            let sent = async {
                self.0.write_all(line.as_bytes()).await?;
                self.0.flush().await
            };
            // (A reader that takes nothing any more is gone too.)
            if !matches!(tokio::time::timeout(SILENT, sent).await, Ok(Ok(()))) {
                return;
            }
        }
    }
}

/// Why a stream didn't open ([`Client::open`]) when the program is there but doesn't answer.
pub const NO_ANSWER: &str = "the program didn't answer in time";

/// Why a [`talk`] ended, or what is followed was lost, when the other end is there but says
/// nothing.
pub const WENT_SILENT: &str = "it went silent";

/// Without a word for this long the other end of a [`talk`] is taken for gone.
const GONE: Duration = Duration::from_secs(15);

/// Talks over `s` until either end stops: what comes from `out` goes across in order, each a
/// line of JSON, and what comes from the other side is given to `on`, in order (`false` ends
/// it). A sign of life goes across in between. Returns why it ended.
///
/// Nothing is ever left out: a message that can't be written down or read ends the
/// connection, and the next one starts over.
pub async fn talk<I, O>(
    s: Stream,
    out: &mut tokio::sync::mpsc::UnboundedReceiver<O>,
    mut on: impl FnMut(I) -> bool,
) -> String
where
    I: serde::de::DeserializeOwned,
    O: Serialize,
{
    let (r, mut w) = tokio::io::split(s);
    let said = async {
        let mut beat = tokio::time::interval(BEAT);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            tokio::select! {
                m = out.recv() => {
                    let Some(mut m) = m else { return "this end stopped".to_owned() };
                    // (What waits already goes in one piece, so far as it is small.)
                    loop {
                        if let Err(e) = serde_json::to_writer(&mut buf, &m) {
                            return format!("a message can't be written down: {e}");
                        }
                        buf.push(b'\n');
                        if buf.len() > 64 << 10 {
                            break;
                        }
                        match out.try_recv() {
                            Ok(next) => m = next,
                            Err(_) => break,
                        }
                    }
                }
                _ = beat.tick() => buf.push(b'\n'),
            }
            let sent = async {
                w.write_all(&buf).await?;
                w.flush().await
            };
            match tokio::time::timeout(GONE, sent).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return format!("it went away: {e}"),
                Err(_) => return "it takes nothing any more".to_owned(),
            }
        }
    };
    let heard = async {
        let mut r = BufReader::with_capacity(64 << 10, r);
        let mut line = Vec::new();
        loop {
            line.clear();
            match tokio::time::timeout(GONE, r.read_until(b'\n', &mut line)).await {
                Ok(Ok(_)) if line.last() != Some(&b'\n') => return "it went away".to_owned(),
                Ok(Ok(1)) => {}
                Ok(Ok(_)) => match serde_json::from_slice(&line) {
                    Ok(m) => {
                        if !on(m) {
                            return "this end stopped".to_owned();
                        }
                    }
                    Err(e) => return format!("a message can't be read: {e}"),
                },
                Ok(Err(e)) => return format!("it went away: {e}"),
                Err(_) => return WENT_SILENT.to_owned(),
            }
        }
    };
    tokio::select! {
        why = said => why,
        why = heard => why,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use serde_json::json;
    use std::sync::Mutex;

    fn routes() -> Router {
        Router::new()
            .route("/echo", post(|b: axum::Json<Value>| async move { b }))
            .route(
                "/no",
                get(|| async {
                    Refusal::from(io::Error::new(io::ErrorKind::NotFound, "no such thing"))
                }),
            )
            .route("/hang", get(std::future::pending::<()>))
            .route(
                "/shout",
                get(|req: Request| async {
                    stream(req, |s| async move {
                        // Until the other end has sent all: half closed, then answered.
                        let (mut r, mut w) = tokio::io::split(s);
                        let mut all = Vec::new();
                        tokio::io::AsyncReadExt::read_to_end(&mut r, &mut all)
                            .await
                            .unwrap();
                        all.make_ascii_uppercase();
                        w.write_all(&all).await.unwrap();
                        w.shutdown().await.unwrap();
                    })
                }),
            )
            .route(
                "/talk",
                get(|req: Request| async {
                    stream(req, |s| async move {
                        // Says everything back.
                        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
                        talk(s, &mut rx, move |v: Value| tx.send(v).is_ok()).await;
                    })
                }),
            )
            .route(
                "/events",
                get(|req: Request| async {
                    stream(req, |s| async move {
                        let (tx, rx) = tokio::sync::mpsc::channel(4);
                        tx.send(json!({"n": 1})).await.unwrap();
                        tx.send(json!({"n": 2})).await.unwrap();
                        drop(tx);
                        Events::on(s).send(rx).await;
                    })
                }),
            )
    }

    fn places() -> Vec<(Option<tempfile::TempDir>, Place)> {
        let mut all = vec![(None, Place::Loopback)];
        if cfg!(unix) {
            let d = tempfile::tempdir().unwrap();
            let p = Place::Unix(d.path().join("p.sock"));
            all.push((Some(d), p));
        }
        all
    }

    async fn served(place: &Place) -> (Client, Address, tokio::sync::oneshot::Sender<()>) {
        let key = Key::random();
        let l = Listener::bind(place, key.clone()).unwrap();
        let at = l.address();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(l.serve(routes(), async {
            let _ = stopped.await;
        }));
        let a = at.clone();
        (Client::new(key, move || Some(a.clone())), at, stop)
    }

    const S: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn calls_streams_and_refusals_go_across() {
        for (_dir, place) in places() {
            let (c, at, stop) = served(&place).await;
            let v = json!({"a": [1, "ü"]});
            assert_eq!(c.call("/echo", Some(&v), S).await, Ok(v));
            let e = c.call("/no", None, S).await.unwrap_err();
            assert_eq!(e.to_string(), "no such thing");
            assert_eq!(io::Error::from(e).kind(), io::ErrorKind::NotFound);

            // One that doesn't answer holds nobody up.
            let t0 = std::time::Instant::now();
            let e = c.call("/hang", None, Duration::from_millis(200)).await;
            assert!(matches!(e, Err(CallError::Away(_))), "{e:?}");
            assert!(t0.elapsed() < Duration::from_secs(2));

            // Bytes both ways, each side ended on its own.
            let mut s = c.open("/shout", S).await.unwrap();
            s.write_all(b"hello").await.unwrap();
            s.shutdown().await.unwrap();
            let mut got = String::new();
            tokio::io::AsyncReadExt::read_to_string(&mut s, &mut got)
                .await
                .unwrap();
            assert_eq!(got, "HELLO");
            let e = c.open("/no", S).await.err().unwrap();
            assert_eq!(e.kind(), io::ErrorKind::NotFound);

            // Not without the key.
            let other = Client::new(Key::random(), move || Some(at.clone()));
            let e = other.call("/echo", Some(&json!(1)), S).await.unwrap_err();
            assert!(e.to_string().contains("403"), "{e}");
            assert!(other.open("/shout", S).await.is_err());

            drop(stop);
            tokio::time::sleep(Duration::from_millis(100)).await;
            let e = c.call("/echo", Some(&json!(1)), S).await;
            assert!(matches!(e, Err(CallError::Away(_))), "{e:?}");
        }
    }

    /// Both ends say much at once: nothing waits for the other, nothing is lost or swapped.
    #[tokio::test]
    async fn a_talk_keeps_the_order_both_ways() {
        for (_dir, place) in places() {
            let (c, _, _stop) = served(&place).await;
            let s = c.open("/talk", S).await.unwrap();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let big = "x\n".repeat(200_000);
            for n in 0..50 {
                let text = if n % 10 == 0 { big.as_str() } else { "" };
                tx.send(json!({ "n": n, "text": text })).unwrap();
            }
            let mut got = Vec::new();
            let talked = talk(s, &mut rx, |v: Value| {
                got.push((v["n"].as_u64().unwrap(), v["text"].as_str().unwrap().len()));
                got.len() < 50
            });
            let why = tokio::time::timeout(S, talked).await.unwrap();
            assert_eq!(why, "this end stopped");
            let want = (0..50).map(|n| (n, if n % 10 == 0 { big.len() } else { 0 }));
            assert!(got.into_iter().eq(want));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_socket_is_this_accounts_only_and_replaces_a_stale_one() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("p.sock");
        std::fs::write(&path, "left by a crash").unwrap();
        let (c, _, _stop) = served(&Place::Unix(path.clone())).await;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(c.call("/echo", Some(&json!(1)), S).await.is_ok());
    }

    /// The events are opened again whenever they end, wherever the program answers then.
    #[tokio::test]
    async fn events_are_followed_through_a_restart() {
        let key = Key::random();
        let at = Arc::new(Mutex::new(None));
        let a = at.clone();
        let c = Client::new(key.clone(), move || a.lock().unwrap().clone());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            c.follow("/events", |h| tx.send(h).is_ok()).await;
        });
        assert!(matches!(rx.recv().await, Some(Heard::Lost(_))), "not there");
        for _ in 0..2 {
            let l = Listener::bind(&Place::Loopback, key.clone()).unwrap();
            *at.lock().unwrap() = Some(l.address());
            let run = tokio::spawn(l.serve(routes(), std::future::pending()));
            loop {
                match rx.recv().await.unwrap() {
                    Heard::Event(v) if v == json!({"n": 2}) => break,
                    _ => {}
                }
            }
            run.abort();
            *at.lock().unwrap() = None;
            while !matches!(rx.recv().await, Some(Heard::Lost(_))) {}
        }
    }
}

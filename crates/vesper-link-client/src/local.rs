//! The machine's Node's link through its local API (idn-node.md §N.46), for a Launcher on a
//! machine whose Node another Vesper program hosts (a Vesper server, Vesper Mosaic Display):
//! one Node per machine, so one site clock and one listener (`vesper_idn_host`, "The
//! machine's link"). The Node's API is on loopback (`127.0.0.1:29208`) with a bearer token in
//! the Node's state folder (`<data>/idn-node/api.token`, readable by administrators and the
//! service only: the Launcher runs as one).
//!
//! - `POST /join` `{"token"}`: joins the site with the pairing's enrolment token;
//! - `GET /status`: the link now;
//! - `GET /streams/{service}?class=realtime|normal|bulk`: a WebSocket to a site service,
//!   opened over the link in that class, binary messages carrying the bytes both ways, made a
//!   byte stream here ([`LocalApi::open`]) for the proxy; a text message `{"class": …}`
//!   moves the bytes sent after it to another class (IDN v0.4.29-Beta64+).
//!
//! Blocking: [`LocalApi::enrol`] and [`LocalApi::status`] wait; call them from
//! `spawn_blocking` or a thread of their own.

use crate::node::LinkState;
use crate::proxy::Duplex;
use futures_util::{SinkExt as _, StreamExt as _};
use idn_link::stream::Class;
use std::io::{self, Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadBuf};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest as _};

/// How long one of the API's calls may take (an enrolment waits for the site's answer).
const CALL: Duration = Duration::from_secs(40);
/// Bytes read from the proxy's side into one WebSocket message at most.
const CHUNK: usize = 64 * 1024;

/// A Node's local API: where it listens and its token.
#[derive(Clone)]
pub struct LocalApi {
    addr: SocketAddr,
    token: String,
}

impl std::fmt::Debug for LocalApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalApi")
            .field("addr", &self.addr)
            .finish()
    }
}

impl LocalApi {
    /// The API at `addr` (a loopback address only: `InvalidInput` otherwise) with `token`.
    pub fn new(addr: SocketAddr, token: &str) -> io::Result<LocalApi> {
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("a Node's local API is on this machine only, not {addr}"),
            ));
        }
        let token = token.trim();
        if token.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the Node's API token is empty",
            ));
        }
        Ok(LocalApi {
            addr,
            token: token.to_string(),
        })
    }

    /// The API at `addr`, its token read from `token_file` (`api.token`).
    pub fn from_token_file(addr: SocketAddr, token_file: &Path) -> io::Result<LocalApi> {
        let t = std::fs::read_to_string(token_file).map_err(|e| {
            io::Error::new(
                e.kind(),
                format!(
                    "the machine's IDN Node's API token {}: {e}",
                    token_file.display()
                ),
            )
        })?;
        LocalApi::new(addr, &t)
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// One call: `(status, body)`. HTTP/1.0, so the answer ends with the connection.
    fn call(&self, method: &str, path: &str, body: Option<&[u8]>) -> io::Result<(u16, Vec<u8>)> {
        let mut c =
            TcpStream::connect_timeout(&self.addr, Duration::from_secs(3)).map_err(not_yet)?;
        c.set_read_timeout(Some(CALL))?;
        c.set_write_timeout(Some(CALL))?;
        let body = body.unwrap_or_default();
        let head = format!(
            "{method} {path} HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.addr,
            self.token,
            body.len()
        );
        c.write_all(head.as_bytes())?;
        c.write_all(body)?;
        let mut answer = Vec::new();
        c.read_to_end(&mut answer)?;
        parse_answer(&answer)
    }

    /// Joins the site with enrolment token `token` (`POST /join {"token"}`). A link not
    /// started yet (the Node just started) is `NotConnected`.
    pub fn enrol(&self, token: &str) -> io::Result<()> {
        let body = serde_json::to_vec(&serde_json::json!({ "token": token }))?;
        let (status, answer) = self.call("POST", "/join", Some(&body))?;
        match status {
            200..=299 => Ok(()),
            _ => Err(refusal(status, &answer)),
        }
    }

    /// The link now (`GET /status`).
    pub fn status(&self) -> io::Result<LinkState> {
        Ok(state_of(&self.status_json()?))
    }

    /// `GET /status` as the Node answered it.
    pub fn status_json(&self) -> io::Result<serde_json::Value> {
        let (status, answer) = self.call("GET", "/status", None)?;
        if !(200..300).contains(&status) {
            return Err(refusal(status, &answer));
        }
        serde_json::from_slice(&answer).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    /// Opens site service `service` over the Node's link in `class` (`GET
    /// /streams/{service}?class=…`) as a byte stream: what is written goes as binary messages,
    /// what comes is read; [`Duplex::set_class`] moves what is written after it to another
    /// class (a text message `{"class"}`, the bytes' order kept). A refusal before the
    /// WebSocket opens comes back as the Node gave it (`503`: `NotConnected`).
    pub async fn open(&self, service: &str, class: Class) -> io::Result<Box<dyn Duplex>> {
        let url = format!(
            "ws://{}/streams/{service}?class={}",
            self.addr,
            class_name(class)
        );
        let mut req = url.into_client_request().map_err(io::Error::other)?;
        req.headers_mut().insert(
            "Authorization",
            format!("Bearer {}", self.token)
                .parse()
                .map_err(io::Error::other)?,
        );
        let (ws, _) = match tokio_tungstenite::connect_async(req).await {
            Ok(x) => x,
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
                let body = r.body().clone().unwrap_or_default();
                return Err(refusal(r.status().as_u16(), &body));
            }
            Err(tokio_tungstenite::tungstenite::Error::Io(e)) => return Err(not_yet(e)),
            Err(e) => return Err(io::Error::other(e)),
        };
        let (mine, theirs) = tokio::io::duplex(CHUNK * 2);
        let (classes, changes) = mpsc::unbounded_channel();
        tokio::spawn(bridge(ws, theirs, changes));
        Ok(Box::new(LocalStream {
            side: mine,
            classes,
        }))
    }
}

/// The class's name as the Node's local API takes it.
fn class_name(c: Class) -> &'static str {
    match c {
        Class::Realtime => "realtime",
        Class::Normal => "normal",
        Class::Bulk => "bulk",
    }
}

/// A stream through the Node's local API: its bytes, and its class changes for the bridge.
struct LocalStream {
    side: tokio::io::DuplexStream,
    classes: mpsc::UnboundedSender<Class>,
}

impl AsyncRead for LocalStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.side).poll_read(cx, buf)
    }
}

impl AsyncWrite for LocalStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.side).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.side).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.side).poll_shutdown(cx)
    }
}

impl Duplex for LocalStream {
    fn set_class(&self, class: Class) {
        // The bridge gone: the stream ended, nothing more to send.
        let _ = self.classes.send(class);
    }
}

/// Copies between the WebSocket and the proxy's side until either ends; a class change goes
/// as a text message `{"class"}` before the bytes read after it.
async fn bridge<S>(
    ws: tokio_tungstenite::WebSocketStream<S>,
    side: tokio::io::DuplexStream,
    mut classes: mpsc::UnboundedReceiver<Class>,
) where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut tx, mut rx) = ws.split();
    let (mut r, mut w) = tokio::io::split(side);
    let up = async {
        let mut buf = vec![0u8; CHUNK];
        let mut classes_open = true;
        loop {
            let msg = tokio::select! {
                // A class change first: it counts for the bytes read after it.
                biased;
                c = classes.recv(), if classes_open => match c {
                    Some(c) => Message::Text(
                        serde_json::json!({"class": class_name(c)}).to_string().into(),
                    ),
                    None => {
                        classes_open = false;
                        continue;
                    }
                },
                n = r.read(&mut buf) => match n {
                    Ok(0) | Err(_) => break,
                    Ok(n) => Message::Binary(buf[..n].to_vec().into()),
                },
            };
            if tx.send(msg).await.is_err() {
                break;
            }
        }
        let _ = tx.send(Message::Close(None)).await;
    };
    let down = async {
        while let Some(m) = rx.next().await {
            let bytes = match m {
                Ok(Message::Binary(b)) => b.to_vec(),
                Ok(Message::Text(t)) => t.as_bytes().to_vec(),
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => continue,
            };
            if w.write_all(&bytes).await.is_err() {
                break;
            }
        }
        let _ = w.shutdown().await;
    };
    // Either way ending ends both: a half-open HTTP connection has nothing more to say.
    tokio::select! {
        _ = up => {}
        _ = down => {}
    }
}

/// The link's state from the API's `GET /status`: the Node's status, whose `link` is IDN's
/// link status (`enrolled`, `connected`, `transport`, `address`, `last_error`; null while
/// the link isn't running: then nothing is enrolled or connected). The status's own
/// `connected` is the Node's trust connection to the site, not the link's.
fn state_of(v: &serde_json::Value) -> LinkState {
    let v = &v["link"];
    let text = |k: &str| v[k].as_str().map(str::to_owned);
    LinkState {
        enrolled: v["enrolled"].as_bool().unwrap_or(false),
        connected: v["connected"].as_bool().unwrap_or(false),
        transport: text("transport"),
        address: text("address"),
        error: text("last_error"),
        waiting: text("waiting"),
        waiting_error: text("waiting_error"),
    }
}

/// Nothing listening on the API's port (the Node's link, which serves it, starts after the
/// Node, and the program hosting it may be starting or updating): `NotConnected`, waited
/// for like a link that is down.
fn not_yet(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::ConnectionRefused {
        io::Error::new(
            io::ErrorKind::NotConnected,
            format!("the machine's IDN Node's API isn't listening (yet): {e}"),
        )
    } else {
        e
    }
}

/// An HTTP answer's status and body.
fn parse_answer(a: &[u8]) -> io::Result<(u16, Vec<u8>)> {
    let bad = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the Node's API answered no HTTP",
        )
    };
    let end = a
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(bad)?;
    let head = std::str::from_utf8(&a[..end]).map_err(|_| bad())?;
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(bad)?;
    Ok((status, a[end + 4..].to_vec()))
}

/// A refusal as an error: `503` (the link down or not started) is `NotConnected`, `401` and
/// `403` `PermissionDenied`, `404` `NotFound`; the Node's `{"error"}` in the text.
fn refusal(status: u16, body: &[u8]) -> io::Error {
    let why = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).trim().to_string());
    let kind = match status {
        503 => io::ErrorKind::NotConnected,
        401 | 403 => io::ErrorKind::PermissionDenied,
        404 => io::ErrorKind::NotFound,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(
        kind,
        format!("the machine's IDN Node answered {status}: {why}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_and_refusals() {
        let (s, b) = parse_answer(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        assert_eq!((s, b.as_slice()), (200, &b"{}"[..]));
        assert!(parse_answer(b"garbage").is_err());
        let e = refusal(503, br#"{"ok":false,"error":"the link isn't started yet"}"#);
        assert_eq!(e.kind(), io::ErrorKind::NotConnected);
        assert!(e.to_string().contains("isn't started yet"), "{e}");
        assert_eq!(refusal(401, b"").kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(refusal(404, b"no").kind(), io::ErrorKind::NotFound);
        let e = not_yet(io::Error::from(io::ErrorKind::ConnectionRefused));
        assert_eq!(e.kind(), io::ErrorKind::NotConnected);
        assert_eq!(
            not_yet(io::Error::from(io::ErrorKind::TimedOut)).kind(),
            io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn the_link_in_the_nodes_status() {
        let link = serde_json::json!({
            "enrolled": true, "name": "lobby-pc", "connected": true, "transport": "quic",
            "address": "192.0.2.10:29206", "queued": 0, "last_error": null
        });
        // The Node's status: its own `connected` (the trust connection) isn't the link's.
        let v = serde_json::json!({"node_version": "0.4.27", "state": "enrolled", "connected": false, "link": link});
        assert_eq!(
            state_of(&v),
            LinkState {
                enrolled: true,
                connected: true,
                transport: Some("quic".into()),
                address: Some("192.0.2.10:29206".into()),
                error: None,
                waiting: None,
                waiting_error: None,
            }
        );
        // A join with a token that waits: asking, then refused.
        let asking = serde_json::json!({"link": {"enrolled": false, "waiting": "Main"}});
        assert_eq!(state_of(&asking).waiting.as_deref(), Some("Main"));
        let refused = serde_json::json!({"link": {"enrolled": false, "waiting_error": "refused"}});
        assert_eq!(state_of(&refused).waiting_error.as_deref(), Some("refused"));
        // The link not running: nothing enrolled or connected, whatever the Node says.
        let off = serde_json::json!({"state": "enrolled", "connected": true, "link": null});
        assert_eq!(state_of(&off), LinkState::default());
    }

    #[test]
    fn loopback_only_and_a_token() {
        let e = LocalApi::new(([192, 0, 2, 1], 29208).into(), "t").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        let e = LocalApi::new(([127, 0, 0, 1], 29208).into(), " \n").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        let dir = std::env::temp_dir().join(format!("vesper-local-api-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("api.token");
        std::fs::write(&f, "SECRETTOKEN\n").unwrap();
        let api = LocalApi::from_token_file(([127, 0, 0, 1], 29208).into(), &f).unwrap();
        assert_eq!(api.token, "SECRETTOKEN");
        assert!(
            !format!("{api:?}").contains("SECRET"),
            "the token isn't shown"
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            LocalApi::from_token_file(([127, 0, 0, 1], 29208).into(), &f).is_err(),
            "no file"
        );
    }
}

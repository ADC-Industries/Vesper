//! The local proxy: `127.0.0.1:<port>`, each TCP connection an app opens carried over one
//! stream to the server's Vesper API ([`protocol::LINK_API_SERVICE`]), bytes copied both
//! ways until either side ends; keep-alive, chunked bodies and WebSocket upgrades pass as they
//! are, and the server answers them in-process. Each request goes in its class
//! ([`crate::class::class_of`]: realtime for the live sockets, bulk for files, normal
//! otherwise): the stream is opened in its first request's class and moved to each later
//! request's as that request starts ([`crate::class::Requests`], [`Duplex::set_class`]), so
//! a pooled connection carries an upload in bulk and the next call normal again.
//!
//! While the link is down (`NotConnected`) a new connection waits for it up to
//! [`Proxy::start`]'s `wait`, trying again every [`RETRY`]; any other refusal, or the wait
//! over, answers `503 Service Unavailable` with why (as plain text) and closes.

use crate::class;
use idn_link::stream::Class;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadBuf};
use tokio::net::{TcpListener, TcpStream};

/// A stream to the Vesper API: a link stream ([`Classed`]), one through the machine's Node's
/// local API (`crate::local`), or one with no class (tests).
pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {
    /// Sends this side's bytes in `class` from now on (nothing where the stream has none).
    fn set_class(&self, _class: Class) {}
}

impl Duplex for tokio::io::DuplexStream {}

/// A stream with a class: its bytes, and how its class is set (a link stream's
/// `set_class`).
pub struct Classed<S> {
    stream: S,
    set: fn(&S, Class),
}

impl<S> Classed<S> {
    /// `stream`, whose class `set` sets.
    pub fn new(stream: S, set: fn(&S, Class)) -> Classed<S> {
        Classed { stream, set }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Classed<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Classed<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + AsyncWrite + Send + Unpin> Duplex for Classed<S> {
    fn set_class(&self, class: Class) {
        (self.set)(&self.stream, class)
    }
}

/// The boxed future an [`Opener`] gives.
pub type Opening = Pin<Box<dyn Future<Output = io::Result<Box<dyn Duplex>>> + Send>>;

/// Opens one stream to the Vesper API in a class ([`crate::node::LinkNode::opener`]).
pub type Opener = Arc<dyn Fn(Class) -> Opening + Send + Sync>;

/// How often a connection made while the link is down tries again.
pub const RETRY: Duration = Duration::from_millis(250);

/// How long a connection waits for the link by default.
pub const WAIT: Duration = Duration::from_secs(15);

/// The running proxy; stopped when dropped (open connections run on until they end).
pub struct Proxy {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy").field("addr", &self.addr).finish()
    }
}

impl Proxy {
    /// Listens on `listen` (a loopback address only: `InvalidInput` otherwise; port 0: any
    /// free one) and carries each connection over a stream from `open`.
    pub async fn start(listen: SocketAddr, open: Opener, wait: Duration) -> io::Result<Proxy> {
        if !listen.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the link's proxy listens on this machine only, not {listen}"),
            ));
        }
        let listener = TcpListener::bind(listen).await?;
        let addr = listener.local_addr()?;
        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((tcp, from)) => {
                        let open = open.clone();
                        tokio::spawn(async move {
                            if let Err(e) = carry(tcp, open, wait).await {
                                tracing::debug!(%from, "the link's proxy: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        tracing::warn!("the link's proxy: accepting: {e}");
                        tokio::time::sleep(RETRY).await;
                    }
                }
            }
        });
        tracing::info!(%addr, "the link's proxy listens");
        Ok(Proxy { addr, task })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Its base URL for the apps (`http://127.0.0.1:<port>`).
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The most the proxy writes onto (or off) a link stream at a time.
pub const LINK_WRITE_MAX: usize = 64 * 1024;

/// Opens a stream in `class`, waiting for the link while it is down (at most `wait`).
pub async fn open_waiting(
    open: &Opener,
    class: Class,
    wait: Duration,
) -> io::Result<Box<dyn Duplex>> {
    let until = Instant::now() + wait;
    loop {
        match open(class).await {
            Ok(s) => return Ok(s),
            Err(e) if e.kind() == io::ErrorKind::NotConnected && Instant::now() < until => {
                tokio::time::sleep(RETRY).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Reads the start of a connection until its first request's head is whole (or the
/// tracking ends: a head too long, bytes that aren't HTTP; or the app's end): those bytes,
/// taken by `requests`. `None`: the app sent nothing.
async fn first_request(
    tcp: &mut TcpStream,
    requests: &mut class::Requests,
) -> io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::with_capacity(1024);
    let mut piece = [0u8; 4096];
    while !requests.started() {
        let n = tcp.read(&mut piece).await?;
        if n == 0 {
            break;
        }
        requests.feed(&piece[..n]);
        buf.extend_from_slice(&piece[..n]);
    }
    Ok((!buf.is_empty()).then_some(buf))
}

fn class_code(c: Class) -> u8 {
    match c {
        Class::Realtime => 0,
        Class::Normal => 1,
        Class::Bulk => 2,
    }
}

fn class_of_code(c: u8) -> Class {
    match c {
        0 => Class::Realtime,
        2 => Class::Bulk,
        _ => Class::Normal,
    }
}

/// The app's side: each request it sends found ([`class::Requests`], shared with [`Onto`],
/// which shows it the server's answers), its class noted for [`Onto`] before its bytes are
/// handed on.
struct FromApp {
    tcp: TcpStream,
    requests: Arc<Mutex<class::Requests>>,
    class: Arc<AtomicU8>,
}

impl AsyncRead for FromApp {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let before = buf.filled().len();
        let r = Pin::new(&mut me.tcp).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = r {
            let mut q = lock(&me.requests);
            q.feed(&buf.filled()[before..]);
            me.class.store(class_code(q.class()), Ordering::Relaxed);
        }
        r
    }
}

fn lock(m: &Mutex<class::Requests>) -> std::sync::MutexGuard<'_, class::Requests> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AsyncWrite for FromApp {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.tcp).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

/// The link's side: moved to the class [`FromApp`] noted before each write onto it; the
/// server's answers shown to the requests (whether an upgrade was taken).
struct Onto {
    link: Box<dyn Duplex>,
    requests: Arc<Mutex<class::Requests>>,
    class: Arc<AtomicU8>,
    now: u8,
}

impl AsyncRead for Onto {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = &mut *self;
        let before = buf.filled().len();
        let r = Pin::new(&mut me.link).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = r {
            let mut q = lock(&me.requests);
            q.answer(&buf.filled()[before..]);
            me.class.store(class_code(q.class()), Ordering::Relaxed);
        }
        r
    }
}

impl AsyncWrite for Onto {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let want = self.class.load(Ordering::Relaxed);
        if want != self.now {
            self.link.set_class(class_of_code(want));
            self.now = want;
        }
        Pin::new(&mut self.link).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.link).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.link).poll_shutdown(cx)
    }
}

async fn carry(mut tcp: TcpStream, open: Opener, wait: Duration) -> io::Result<()> {
    let _ = tcp.set_nodelay(true);
    let mut requests = class::Requests::default();
    let Some(first) = first_request(&mut tcp, &mut requests).await? else {
        return Ok(());
    };
    let class = requests.class();
    let mut link = match open_waiting(&open, class, wait).await {
        Ok(s) => s,
        Err(e) => {
            let why = format!("the site's link: {e}");
            let answer = format!(
                "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{why}",
                why.len()
            );
            let _ = tcp.write_all(answer.as_bytes()).await;
            let _ = tcp.shutdown().await;
            return Err(e);
        }
    };
    link.write_all(&first).await?;
    let noted = Arc::new(AtomicU8::new(class_code(class)));
    let requests = Arc::new(Mutex::new(requests));
    let mut app = FromApp {
        tcp,
        requests: requests.clone(),
        class: noted.clone(),
    };
    let mut onto = Onto {
        link,
        requests,
        class: noted,
        now: class_code(class),
    };
    // Each write onto the link at most 64 KiB (a large upload goes in pieces), so the
    // link's realtime streams (the headphones, talkback) get a turn between them.
    tokio::io::copy_bidirectional_with_sizes(&mut app, &mut onto, LINK_WRITE_MAX, LINK_WRITE_MAX)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// An opener whose first `down` opens fail `NotConnected`, then echo streams.
    fn echo_after(down: usize) -> (Opener, Arc<AtomicUsize>) {
        let tries = Arc::new(AtomicUsize::new(0));
        let t = tries.clone();
        let open: Opener = Arc::new(move |_class| -> Opening {
            let n = t.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n < down {
                    return Err(io::Error::new(io::ErrorKind::NotConnected, "link down"));
                }
                let (a, b) = tokio::io::duplex(1024);
                tokio::spawn(async move {
                    let (mut r, mut w) = tokio::io::split(b);
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
                Ok(Box::new(a) as Box<dyn Duplex>)
            })
        });
        (open, tries)
    }

    async fn round_trip(addr: SocketAddr, msg: &[u8]) -> Vec<u8> {
        let mut c = TcpStream::connect(addr).await.unwrap();
        c.write_all(msg).await.unwrap();
        let mut got = vec![0; msg.len()];
        c.read_exact(&mut got).await.unwrap();
        got
    }

    #[tokio::test]
    async fn bytes_cross_and_a_down_link_is_waited_for() {
        let (open, tries) = echo_after(3);
        let p = Proxy::start(([127, 0, 0, 1], 0).into(), open, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(p.url().starts_with("http://127.0.0.1:"));
        assert_eq!(
            round_trip(p.addr(), b"GET / HTTP/1.1\r\n\r\n").await,
            b"GET / HTTP/1.1\r\n\r\n"
        );
        assert_eq!(tries.load(Ordering::SeqCst), 4, "three refusals waited out");
        assert_eq!(round_trip(p.addr(), b"again").await, b"again");
    }

    /// An echo stream noting each class it is moved to.
    struct Noting(tokio::io::DuplexStream, Arc<std::sync::Mutex<Vec<Class>>>);

    impl AsyncRead for Noting {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    impl AsyncWrite for Noting {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<io::Result<usize>> {
            Pin::new(&mut self.0).poll_write(cx, buf)
        }
        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }
        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }

    impl Duplex for Noting {
        fn set_class(&self, class: Class) {
            self.1.lock().unwrap().push(class);
        }
    }

    #[tokio::test]
    async fn each_request_goes_in_its_class() {
        let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
        let moved = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (o, m) = (opened.clone(), moved.clone());
        let open: Opener = Arc::new(move |class| -> Opening {
            o.lock().unwrap().push(class);
            let m = m.clone();
            Box::pin(async move {
                let (a, b) = tokio::io::duplex(1 << 16);
                tokio::spawn(async move {
                    let (mut r, mut w) = tokio::io::split(b);
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
                Ok(Box::new(Noting(a, m)) as Box<dyn Duplex>)
            })
        });
        let p = Proxy::start(([127, 0, 0, 1], 0).into(), open, WAIT)
            .await
            .unwrap();
        let phones = b"GET /api/v1/cantor/headphones?token=k HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        assert_eq!(round_trip(p.addr(), phones).await, phones);
        // One kept connection: a call, an upload's chunk (its body in two pieces), a call.
        let mut c = TcpStream::connect(p.addr()).await.unwrap();
        let call: &[u8] = b"GET /api/v1/state HTTP/1.1\r\nHost: x\r\n\r\n";
        let upload: &[u8] =
            b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhel";
        for send in [call, upload, b"lo".as_slice(), call] {
            c.write_all(send).await.unwrap();
            let mut got = vec![0; send.len()];
            c.read_exact(&mut got).await.unwrap();
            assert_eq!(got, send);
        }
        // Not HTTP: not waited on, normal.
        assert_eq!(round_trip(p.addr(), b"again").await, b"again");
        assert_eq!(
            *opened.lock().unwrap(),
            [Class::Realtime, Class::Normal, Class::Normal]
        );
        assert_eq!(*moved.lock().unwrap(), [Class::Bulk, Class::Normal]);
    }

    /// The classes a stream was opened in, or moved to.
    type Classes = Arc<std::sync::Mutex<Vec<Class>>>;

    /// A server that answers the first request with `first`, then echoes: the opener, the
    /// classes opened in, those moved to.
    fn answering(first: &'static [u8]) -> (Opener, Classes, Classes) {
        let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
        let moved = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (o, m) = (opened.clone(), moved.clone());
        let open: Opener = Arc::new(move |class| -> Opening {
            o.lock().unwrap().push(class);
            let m = m.clone();
            Box::pin(async move {
                let (a, b) = tokio::io::duplex(1 << 16);
                tokio::spawn(async move {
                    let (mut r, mut w) = tokio::io::split(b);
                    let mut head = [0u8; 4096];
                    let _ = r.read(&mut head).await;
                    let _ = w.write_all(first).await;
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
                Ok(Box::new(Noting(a, m)) as Box<dyn Duplex>)
            })
        });
        (open, opened, moved)
    }

    /// Bug run 4 X3-2: an upgrade the server refuses leaves the connection normal (an upload
    /// after it never rides realtime); one it takes stays realtime.
    #[tokio::test]
    async fn a_refused_upgrade_leaves_the_connection_normal() {
        let ws: &[u8] = b"GET /api/v1/cantor/headphones HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
        let upload: &[u8] =
            b"PUT /api/v1/codex/uploads/7 HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\n\r\nhi";
        for (answer, after) in [
            (
                b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n".as_slice(),
                vec![Class::Normal],
            ),
            (
                b"HTTP/1.1 101 Switching Protocols\r\n\r\n".as_slice(),
                vec![],
            ),
        ] {
            let (open, opened, moved) = answering(answer);
            let p = Proxy::start(([127, 0, 0, 1], 0).into(), open, WAIT)
                .await
                .unwrap();
            let mut c = TcpStream::connect(p.addr()).await.unwrap();
            c.write_all(ws).await.unwrap();
            let mut got = vec![0; answer.len()];
            c.read_exact(&mut got).await.unwrap();
            c.write_all(upload).await.unwrap();
            let mut got = vec![0; upload.len()];
            c.read_exact(&mut got).await.unwrap();
            assert_eq!(got, upload);
            assert_eq!(*opened.lock().unwrap(), [Class::Realtime]);
            assert_eq!(
                *moved.lock().unwrap(),
                after,
                "after {:?}",
                String::from_utf8_lossy(answer)
            );
        }
    }

    #[tokio::test]
    async fn a_link_down_too_long_answers_503() {
        let (open, _) = echo_after(usize::MAX);
        let p = Proxy::start(([127, 0, 0, 1], 0).into(), open, Duration::from_millis(600))
            .await
            .unwrap();
        let mut c = TcpStream::connect(p.addr()).await.unwrap();
        c.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        let mut text = String::new();
        c.read_to_string(&mut text).await.unwrap();
        assert!(text.starts_with("HTTP/1.1 503 "), "{text}");
        assert!(text.contains("link down"), "{text}");
    }

    #[tokio::test]
    async fn only_on_loopback() {
        let (open, _) = echo_after(0);
        let e = Proxy::start(([0, 0, 0, 0], 0).into(), open, WAIT)
            .await
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }
}

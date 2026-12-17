//! Serving the box's routers (the HTTPS port and the loopback port) with limits, so clients
//! that connect and then send nothing, or trickle, can't pile up: a cap on connections open
//! at once and on those from one address, a time limit on the TLS handshake and on each
//! request's headers, and an idle limit on a connection that moves no bytes.
//!
//! Connections are accepted at once and counted (none wait in the kernel's backlog behind
//! junk ones). One over the cap for its address is closed. One over the cap overall takes the
//! place of the oldest connection that hasn't shown a valid site token yet (a [`Trust`] the
//! router grants), so idle or junk connections from the LAN can't lock the site's server out:
//! its new connection gets in, and one that showed a token is never the one closed. With
//! every place held by trusted connections, the new one is closed.

use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, watch};

/// Serves `router` as HTTP/1.1 on one stream the site's server opened over the link to the
/// box's [`protocol::LINK_MOSAIC_SERVICE`] (`docs/REMOTE-ACCESS-PLAN.md`, L3b), until either
/// side ends it. The link is the machine's own and authenticated by IDN: no TLS on it; the
/// router still asks every call for a site token, as on the HTTPS port.
pub async fn serve_link_stream<S>(io: S, router: axum::Router)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(Limits::NETWORK.header_read);
    let conn = builder.serve_connection(TokioIo::new(io), TowerToHyperService::new(router));
    if let Err(e) = conn.await {
        tracing::debug!("the box API over the link: {e}");
    }
}

/// A port's limits ([module docs](self)).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Connections open at once.
    pub connections: usize,
    /// Connections open at once from one address.
    pub per_peer: usize,
    /// The TLS handshake (or whatever the port does first).
    pub handshake: Duration,
    /// A request's headers, from the first byte the connection waits for.
    pub header_read: Duration,
    /// A connection that moves no bytes this long is closed (once a request in flight has
    /// its answer, or [`Limits::handshake`] later at the latest).
    pub idle: Duration,
}

impl Limits {
    /// The HTTPS port on the network (the site's server, a few calls at once; 8 from one
    /// address leaves it plenty, and one host on the LAN can't take every place).
    pub const NETWORK: Limits = Limits {
        connections: 64,
        per_peer: 8,
        handshake: Duration::from_secs(10),
        header_read: Duration::from_secs(10),
        idle: Duration::from_secs(60),
    };
    /// The loopback port (`join CODE` on this machine; every connection from one address).
    pub const LOOPBACK: Limits = Limits {
        connections: 16,
        per_peer: 16,
        handshake: Duration::from_secs(10),
        header_read: Duration::from_secs(10),
        idle: Duration::from_secs(60),
    };
}

/// A connection's trust, in every request's extensions: granted once a request showed a
/// valid site token (`api::require_token`), after which the connection is never closed to
/// make room for another.
#[derive(Clone, Debug, Default)]
pub struct Trust(Arc<AtomicBool>);

impl Trust {
    /// Marks the connection as one that showed a valid token.
    pub fn grant(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether it did.
    pub fn granted(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// An open connection, as counted.
struct Conn {
    ip: IpAddr,
    trust: Trust,
    /// Closes it (to make room for a newer one).
    shed: Arc<Notify>,
}

/// The connections open on a port, oldest first.
#[derive(Default)]
struct Open {
    next: u64,
    conns: BTreeMap<u64, Conn>,
}

impl Open {
    /// Counts a new connection from `ip`, closing the oldest untrusted one when the port is
    /// full; `None`: refused (its address's cap, or every place trusted).
    fn admit(&mut self, ip: IpAddr, limits: &Limits) -> Option<(u64, Trust, Arc<Notify>)> {
        if self.conns.values().filter(|c| c.ip == ip).count() >= limits.per_peer.max(1) {
            return None;
        }
        if self.conns.len() >= limits.connections.max(1) {
            let oldest = self
                .conns
                .iter()
                .find(|(_, c)| !c.trust.granted())
                .map(|(id, _)| *id)?;
            if let Some(c) = self.conns.remove(&oldest) {
                c.shed.notify_one();
            }
        }
        let id = self.next;
        self.next += 1;
        let (trust, shed) = (Trust::default(), Arc::new(Notify::new()));
        self.conns.insert(
            id,
            Conn {
                ip,
                trust: trust.clone(),
                shed: shed.clone(),
            },
        );
        Some((id, trust, shed))
    }
}

fn lock(m: &Mutex<Open>) -> std::sync::MutexGuard<'_, Open> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Uncounts a connection when its task ends.
struct Counted {
    open: Arc<Mutex<Open>>,
    id: u64,
}

impl Drop for Counted {
    fn drop(&mut self) {
        lock(&self.open).conns.remove(&self.id);
    }
}

/// Serves `router` on `listener` until `stop` fires; `handshake` turns each accepted TCP
/// connection into the stream HTTP runs over (TLS, or the connection itself).
pub async fn serve<H, F, S>(
    listener: TcpListener,
    handshake: H,
    router: axum::Router,
    limits: Limits,
    mut stop: watch::Receiver<bool>,
) where
    H: Fn(TcpStream) -> F + Send + Sync + 'static,
    F: Future<Output = io::Result<S>> + Send + 'static,
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let open = Arc::new(Mutex::new(Open::default()));
    let handshake = Arc::new(handshake);
    loop {
        let (tcp, peer) = tokio::select! {
            r = listener.accept() => match r {
                Ok(c) => c,
                Err(e) => {
                    tracing::debug!("accept: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            _ = stop.changed() => return,
        };
        let Some((id, trust, shed)) = lock(&open).admit(peer.ip().to_canonical(), &limits) else {
            tracing::debug!("connection from {peer}: over the cap, closed");
            continue;
        };
        let counted = Counted {
            open: open.clone(),
            id,
        };
        let handshake = handshake.clone();
        let router = router.clone().layer(axum::Extension(trust));
        tokio::spawn(async move {
            let _counted = counted;
            let stream = tokio::select! {
                r = tokio::time::timeout(limits.handshake, handshake(tcp)) => match r {
                    Ok(Ok(s)) => s,
                    Ok(Err(e)) => {
                        tracing::debug!("handshake with {peer}: {e}");
                        return;
                    }
                    Err(_) => return,
                },
                _ = shed.notified() => return,
            };
            let started = Instant::now();
            let last = Arc::new(AtomicU64::new(0));
            let io = Watched {
                io: stream,
                started,
                last: last.clone(),
            };
            let mut builder = hyper::server::conn::http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .header_read_timeout(limits.header_read);
            let conn = builder.serve_connection(TokioIo::new(io), TowerToHyperService::new(router));
            tokio::pin!(conn);
            let idle_for = || {
                started
                    .elapsed()
                    .saturating_sub(Duration::from_millis(last.load(Ordering::Relaxed)))
            };
            let mut closing = false;
            loop {
                tokio::select! {
                    r = conn.as_mut() => {
                        if let Err(e) = r {
                            tracing::debug!("connection with {peer}: {e}");
                        }
                        return;
                    }
                    _ = shed.notified() => {
                        tracing::debug!("connection with {peer}: closed for a newer one");
                        return;
                    }
                    _ = tokio::time::sleep(limits.idle.min(Duration::from_secs(1))) => {
                        let idle = idle_for();
                        if idle >= limits.idle + limits.handshake {
                            tracing::debug!("connection with {peer}: idle, dropped");
                            return;
                        }
                        if idle >= limits.idle && !closing {
                            closing = true;
                            conn.as_mut().graceful_shutdown();
                        }
                    }
                }
            }
        });
    }
}

/// A stream that notes when it last moved bytes (milliseconds after `started`).
struct Watched<S> {
    io: S,
    started: Instant,
    last: Arc<AtomicU64>,
}

impl<S> Watched<S> {
    fn moved(&self) {
        self.last
            .store(self.started.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Watched<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let r = Pin::new(&mut self.io).poll_read(cx, buf);
        if matches!(r, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            self.moved();
        }
        r
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Watched<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let r = Pin::new(&mut self.io).poll_write(cx, buf);
        if matches!(r, Poll::Ready(Ok(n)) if n > 0) {
            self.moved();
        }
        r
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let r = Pin::new(&mut self.io).poll_write_vectored(cx, bufs);
        if matches!(r, Poll::Ready(Ok(n)) if n > 0) {
            self.moved();
        }
        r
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

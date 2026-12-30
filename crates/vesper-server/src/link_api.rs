//! The Vesper API over IDN's link (remote access, `docs/REMOTE-ACCESS-PLAN.md`): a machine of
//! the site opens a stream to the link service `vesper.api` ([`protocol::LINK_API_SERVICE`])
//! and speaks HTTP/1.1 on it (WebSocket upgrades too); the server's own router answers it
//! in-process, with no TCP hop.
//!
//! Only machines tagged `vesper-pc` (a PC enrolled at its Launcher's pairing,
//! [`protocol::LINK_PC_TAG`]) may open it. A request over the link is never the server
//! machine's own: its peer address is a stand-in made from its machine
//! ([`crate::site::remote::link_peer_address`], a unique-local IPv6 address, never loopback),
//! so `--trust-localhost` never applies, it needs a paired client's key like any other, and
//! the per-address limits (pairing, passwords) count per machine. Which machine's link it came
//! over is in the request's [`LinkPeer`] extension.
//!
//! Each answer is sent in its request's class (`vesper_link_client::class::class_of`, the same
//! table the PC's proxy uses): the stream is moved to it as the request arrives, so on a kept
//! connection a download goes bulk and the next call's answer normal again.
//!
//! **On the server's own PC** ([`with_pc_door`]) the Launcher reaches the same handler without a
//! link: a connection to the API's port on loopback, upgraded at [`protocol::PC_DOOR_PATH`].
//! The machine's Node is the site's own there and has no link to it.
//!
//! **The pairing routes alone** ([`pairing_handler`]): machines tagged `vesper-offsite-join`
//! (joined with an off-site join token, not paired yet, [`protocol::LINK_OFFSITE_TAG`]) may open
//! only [`protocol::LINK_PAIRING_SERVICE`] (IDN refuses them `vesper.api` by its tag). On it each
//! request is looked at before the router sees it: one of the pairing routes
//! ([`crate::site::offsite_may_reach`]: `GET /server`, `POST /pair`, `GET` / `DELETE
//! /pair/{id}`) goes on, marked [`crate::site::remote::ViaPairingService`]; anything else,
//! whatever key it shows, is answered `403` here and never reaches a route.

use crate::site::remote::LinkPeer;
use axum::extract::ConnectInfo;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use idn_site_manager::link::server::{StreamHandler, StreamIncoming};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tower::ServiceExt as _;
use vesper_link_client::class::{Class, class_of};

/// The handler for the site's link ([`crate::site::Site::set_link_api`]): each stream is
/// served on `rt` (the server's runtime, where its API runs). Who is asking is found per
/// request from the key it carries, as over TCP: nothing is looked up per stream.
pub fn handler(router: axum::Router, rt: tokio::runtime::Handle) -> StreamHandler {
    Arc::new(move |inc: StreamIncoming| {
        let router = router.clone();
        rt.spawn(async move {
            let peer = LinkPeer {
                machine: inc.machine,
                name: inc.name,
            };
            tracing::debug!(machine = %peer.machine, name = %peer.name, "the Vesper API over the link");
            serve(router, inc.stream, peer, |s, c| s.set_class(c)).await;
        });
    })
}

/// The handler for [`protocol::LINK_PAIRING_SERVICE`]: as [`handler`], with every request
/// that isn't one of the pairing routes refused before the router ([`pairing_only`]).
pub fn pairing_handler(router: axum::Router, rt: tokio::runtime::Handle) -> StreamHandler {
    handler(pairing_only(router), rt)
}

/// `router` behind a gate that lets through only the pairing routes
/// ([`crate::site::offsite_may_reach`]), each marked
/// [`crate::site::remote::ViaPairingService`]; any other request (another route, a web page, a
/// WebSocket) is answered `403` without reaching `router`.
pub fn pairing_only(router: axum::Router) -> axum::Router {
    use axum::response::IntoResponse as _;
    axum::Router::new().fallback_service(tower::service_fn(
        move |mut req: axum::extract::Request| {
            let router = router.clone();
            async move {
                let upgrade = req.headers().contains_key(axum::http::header::UPGRADE);
                if upgrade || !crate::site::offsite_may_reach(req.method().as_str(), req.uri().path())
                {
                    tracing::info!(method = %req.method(), path = %req.uri().path(), "refused over the link's pairing service: this machine joined with an off-site join token and isn't paired yet");
                    let e = protocol::ApiError::new(
                        protocol::ErrorCode::Forbidden,
                        "this PC joined the site's link with an off-site join token and isn't paired yet: until a person approves it (Vesper Site Manager ▸ Devices) or it pairs with a code, it reaches the pairing routes only",
                    );
                    return Ok::<_, std::convert::Infallible>(
                        (
                            axum::http::StatusCode::FORBIDDEN,
                            axum::Json(serde_json::json!({ "error": e })),
                        )
                            .into_response(),
                    );
                }
                req.extensions_mut()
                    .insert(crate::site::remote::ViaPairingService);
                router.oneshot(req).await
            }
        },
    ))
}

/// `router` with the door for the apps of the server's own PC ([`protocol::PC_DOOR_PATH`]): its
/// Launcher upgrades a loopback connection there, and what comes over it is served as over the
/// link ([`serve`]): from machine `server_id`, never trusted as the server machine's own, with
/// a paired client's key like any other. Only programs on this machine open it (loopback, a
/// local host name, no web page), and only here, not over the link.
pub fn with_pc_door(router: axum::Router, server_id: &str) -> axum::Router {
    use axum::http::{HeaderValue, StatusCode, header};
    use axum::response::IntoResponse as _;
    let inner = router.clone();
    let peer = LinkPeer {
        machine: hex_of(server_id),
        name: "this PC".to_string(),
    };
    let door = move |ConnectInfo(from): ConnectInfo<SocketAddr>,
                     mut req: axum::extract::Request| {
        let (router, peer) = (inner.clone(), peer.clone());
        async move {
            let asked = req
                .headers()
                .get(header::UPGRADE)
                .is_some_and(|u| u == protocol::PC_DOOR_UPGRADE);
            let passed_on = [
                "forwarded",
                "x-forwarded-for",
                "x-real-ip",
                "cf-connecting-ip",
            ]
            .iter()
            .any(|h| req.headers().contains_key(*h));
            if !asked || passed_on || !crate::api::machine_request(from, &req) {
                let e = protocol::ApiError::new(
                    protocol::ErrorCode::Forbidden,
                    "only the Vesper Launcher on the server's own PC connects here",
                );
                return (
                    StatusCode::FORBIDDEN,
                    axum::Json(serde_json::json!({ "error": e })),
                )
                    .into_response();
            }
            let upgrade = hyper::upgrade::on(&mut req);
            tokio::spawn(async move {
                match upgrade.await {
                    Ok(io) => serve(router, TokioIo::new(io), peer, |_, _| {}).await,
                    Err(e) => tracing::debug!("this PC's apps: the connection: {e}"),
                }
            });
            (
                StatusCode::SWITCHING_PROTOCOLS,
                [
                    (header::CONNECTION, HeaderValue::from_static("upgrade")),
                    (
                        header::UPGRADE,
                        HeaderValue::from_static(protocol::PC_DOOR_UPGRADE),
                    ),
                ],
            )
                .into_response()
        }
    };
    axum::Router::new()
        .route(protocol::PC_DOOR_PATH, axum::routing::get(door))
        .fallback_service(router)
}

/// A machine's name for [`crate::site::remote::link_peer_address`] from a server's ID (a UUID):
/// its hex digits.
fn hex_of(id: &str) -> String {
    id.chars().filter(char::is_ascii_hexdigit).collect()
}

/// The most written onto a link stream at a time: a large answer (a media file, a backup)
/// goes out in pieces this size, so the link's realtime streams (the headphones) get a turn
/// between them.
pub const LINK_WRITE_MAX: usize = 64 * 1024;

/// A link stream whose writes take at most [`LINK_WRITE_MAX`] bytes each, each sent in the
/// class its request noted in `class` ([`code`]) last.
struct Capped<S> {
    io: Pin<Box<S>>,
    class: Arc<AtomicU8>,
    now: u8,
    set: fn(&S, Class),
}

/// A class as a number (an `AtomicU8`'s), [`NONE`] for none yet.
fn code(c: Class) -> u8 {
    match c {
        Class::Realtime => 0,
        Class::Normal => 1,
        Class::Bulk => 2,
    }
}

/// No class noted yet: the stream stays in its opener's.
const NONE: u8 = u8::MAX;

impl<S: AsyncRead> AsyncRead for Capped<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.io.as_mut().poll_read(cx, buf)
    }
}

impl<S: AsyncWrite> AsyncWrite for Capped<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let want = self.class.load(Ordering::Relaxed);
        if want != self.now && want != NONE {
            let c = match want {
                0 => Class::Realtime,
                2 => Class::Bulk,
                _ => Class::Normal,
            };
            (self.set)(&*self.io, c);
            self.now = want;
        }
        let n = buf.len().min(LINK_WRITE_MAX);
        self.io.as_mut().poll_write(cx, &buf[..n])
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.io.as_mut().poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.io.as_mut().poll_shutdown(cx)
    }
}

/// Serves HTTP/1.1 on `io` (a link stream, whose class `set_class` sets) with `router` until
/// either side ends it, each answer in its request's class.
pub async fn serve<S>(router: axum::Router, io: S, peer: LinkPeer, set_class: fn(&S, Class))
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let class = Arc::new(AtomicU8::new(NONE));
    let io = Box::pin(Capped {
        io: Box::pin(io),
        class: class.clone(),
        now: NONE,
        set: set_class,
    });
    let machine = peer.machine.clone();
    let svc = router.map_request(move |mut req: axum::http::Request<hyper::body::Incoming>| {
        let headers: Vec<(&str, &str)> = req
            .headers()
            .iter()
            .filter_map(|(n, v)| Some((n.as_str(), v.to_str().ok()?)))
            .collect();
        let target = req
            .uri()
            .path_and_query()
            .map_or(req.uri().path(), |p| p.as_str());
        class.store(
            code(class_of(req.method().as_str(), target, &headers)),
            Ordering::Relaxed,
        );
        let x = req.extensions_mut();
        x.insert(ConnectInfo(SocketAddr::new(
            crate::site::remote::link_peer_address(&peer.machine),
            0,
        )));
        x.insert(peer.clone());
        req
    });
    let conn = hyper::server::conn::http1::Builder::new()
        // hyper gathers a body's pieces into one buffer before writing: keep it at most a
        // piece's size, so each write onto the link is one.
        .max_buf_size(LINK_WRITE_MAX)
        .serve_connection(TokioIo::new(io), TowerToHyperService::new(svc))
        .with_upgrades();
    if let Err(e) = conn.await {
        tracing::debug!(%machine, "the Vesper API over the link: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt as _;

    /// Records the size of each write it is handed, and each class it is moved to.
    #[derive(Default)]
    struct Sizes(Vec<usize>, std::sync::Mutex<Vec<Class>>);

    impl AsyncRead for Sizes {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for Sizes {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
            buf: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            self.0.push(buf.len());
            Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    fn capped(class: Arc<AtomicU8>) -> Capped<Sizes> {
        Capped {
            io: Box::pin(Sizes::default()),
            class,
            now: NONE,
            set: |s, c| s.1.lock().unwrap().push(c),
        }
    }

    #[tokio::test]
    async fn a_large_answer_goes_onto_the_link_in_64_kib_pieces() {
        let mut c = capped(Arc::new(AtomicU8::new(NONE)));
        c.write_all(&vec![7u8; 1 << 20]).await.unwrap();
        c.write_all(&[1, 2, 3]).await.unwrap();
        assert!(c.io.1.lock().unwrap().is_empty(), "the opener's class kept");
        let sizes = &c.io.0;
        assert_eq!(sizes.len(), 17, "{sizes:?}");
        assert!(sizes.iter().all(|n| *n <= LINK_WRITE_MAX));
        assert_eq!(sizes.iter().sum::<usize>(), (1 << 20) + 3);
    }

    #[tokio::test]
    async fn each_answer_goes_in_the_class_its_request_noted() {
        let noted = Arc::new(AtomicU8::new(NONE));
        let mut c = capped(noted.clone());
        for class in [Class::Normal, Class::Normal, Class::Bulk, Class::Normal] {
            noted.store(code(class), Ordering::Relaxed);
            c.write_all(b"an answer").await.unwrap();
        }
        assert_eq!(
            *c.io.1.lock().unwrap(),
            [Class::Normal, Class::Bulk, Class::Normal]
        );
    }
}

//! The in-ear phones' port: the desk's network side that a musician's in-ear receiver (IDN's
//! `idn_iem::receiver`, `idn iem listen`) needs, served by Vesper for the desk it hosts
//! (protocol README, "Cantor ▸ Phones"). IDN's hosted desk (`idn_mixer::Console`) runs the
//! in-ear flow's UDP side itself, but its HTTP side is the hosting program's to serve
//! (MEDIA-API.md §2, "Embedding": a network front of the host's own with the desk's
//! `token_check`, `events_as` and the shared engine front).
//!
//! - **Where:** HTTPS on [`protocol::CANTOR_PHONE_PORT`] (IDN's desk network port, 29215),
//!   on every address. Its certificate is the one the site signed for Cantor's own site
//!   membership ([`super::Cantor::membership`]; `idn_web::lan::server_config`), so the phone
//!   pins the site CA (its session gives it, `POST /phones/session`). The flow's audio is the desk's
//!   own UDP port (29224, and multicast 29253).
//! - **Who:** a site token for the desk with the scope `iem:<mix>` alone, checked by the
//!   desk's token check (the site's keys through Cantor's membership, the users' "not
//!   before" times: an archived phone's tokens stop at once). No token: `401`; any other
//!   scope (`control`, `read`, a bus): `403`. Nothing is taken on the caller's word.
//! - **What:** [`PAGES`] only, run by the desk itself as that token's holder
//!   (`idn_web::engine::handle_as`, the push channel by `Console::events_as`): the flow's
//!   description, the token's own mix and the IEM channels (state, meters, limits, schema),
//!   and `iem_mix` on its own mix (the desk refuses another mix, `403`). Every other page:
//!   `403`. The state's long poll (`?after=`) isn't offered (the push channel carries it).
//! - **While the desk doesn't run** (Cantor off, a restart): `503`. A push channel ends
//!   within about a second when its desk stops, so the stopping desk is let go.

use super::{Cantor, Desk};
use crate::lock;
use idn_open_protocol::access::Membership;
use idn_open_protocol::trust::token::Scope;
use idn_web::{Request, Response};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

/// The pages an `iem:<mix>` token is served: (method, path).
pub const PAGES: &[(&str, &str)] = &[
    ("GET", "/api/v1/iem"),
    ("GET", "/api/v1/events"),
    ("GET", "/api/v1/state"),
    ("GET", "/api/v1/meters"),
    ("GET", "/api/v1/controls"),
    ("GET", "/api/v1/schema"),
    ("POST", "/api/v1/iem_mix"),
];

/// The name the port's own (self-signed) certificate is kept under, used only while Cantor
/// isn't a member of a site.
const CERT_NAME: &str = "cantor-phones";

/// The phones' port, serving until dropped.
pub struct PhonePort {
    /// The port bound.
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for PhonePort {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Starts the port on `port` (0: any free one) for `cantor`'s desk, its certificate from
/// `membership` (the self-signed one kept in `dir` meanwhile).
pub fn start(
    cantor: Weak<Cantor>,
    dir: &Path,
    port: u16,
    membership: Membership,
) -> io::Result<PhonePort> {
    std::fs::create_dir_all(dir)?;
    let listener = TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)))
        .or_else(|_| TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))))?;
    let port = listener.local_addr()?.port();
    let (tls, own) = idn_web::lan::server_config(dir, CERT_NAME, membership)?;
    let stop = Arc::new(AtomicBool::new(false));
    let handler: idn_web::Handler = Arc::new(move |r| answer(&cantor, r));
    idn_web::Server {
        tls: Some(tls),
        ..idn_web::Server::default()
    }
    .start(listener, handler, stop.clone())?;
    tracing::info!(
        port,
        own_certificate = %own,
        "Cantor: the in-ear phones' port (HTTPS; the site's certificate while Cantor is a member of the site)"
    );
    Ok(PhonePort { port, stop })
}

/// Whether `iem:<mix>` tokens are served `method` `path`.
pub fn served(method: &str, path: &str) -> bool {
    PAGES.iter().any(|(m, p)| *m == method && *p == path)
}

fn refuse(status: &'static str, why: &str) -> Response {
    Response::json_err(status, why)
}

/// One request on the port.
fn answer(cantor: &Weak<Cantor>, r: Request) -> Response {
    let Some(c) = cantor.upgrade() else {
        return refuse("503 Service Unavailable", "the server is stopping");
    };
    let Some(desk) = lock(&c.inner).desk.clone() else {
        return refuse(
            "503 Service Unavailable",
            "Cantor's desk doesn't run on this server now",
        );
    };
    drop(c);
    let Some(check) = desk.console.token_check() else {
        return refuse(
            "503 Service Unavailable",
            "Cantor can't check site tokens yet (not a member of this server's site)",
        );
    };
    let who = match check.who(&r) {
        None => {
            return refuse(
                "401 Unauthorized",
                "not logged in: an in-ear mix's site token is needed (Authorization: Bearer)",
            );
        }
        Some(Err(e)) => return idn_web::auth::refused(&e),
        Some(Ok(w)) => w,
    };
    if !matches!(who.scope, Scope::Iem(_)) {
        return refuse(
            "403 Forbidden",
            "this port serves in-ear phones only: an iem:<mix> token",
        );
    }
    if !served(&r.method, &r.path) {
        return refuse(
            "403 Forbidden",
            &format!(
                "not for an in-ear phone: {} {} (outside this token's IEM mix)",
                r.method, r.path
            ),
        );
    }
    if r.path == "/api/v1/state" && r.param("after").is_some() {
        return refuse(
            "400 Bad Request",
            "the state's long poll isn't offered here: use the push channel (GET /api/v1/events)",
        );
    }
    if r.path == "/api/v1/events" {
        return push_channel(&desk, &r, who);
    }
    idn_web::engine::handle_as(&desk.console, r, who)
}

/// The push channel: the desk's own, for this token's holder, ended when its desk stops.
fn push_channel(desk: &Arc<Desk>, r: &Request, who: idn_web::Who) -> Response {
    let console = desk.console.clone();
    let weak = Arc::downgrade(desk);
    Response::websocket(r, move |ws| console.events_as(ws, who)).while_allowed(Arc::new(
        move || {
            weak.upgrade()
                .is_some_and(|d| !d.stop.load(Ordering::Relaxed))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_in_ear_pages_are_served() {
        assert!(served("GET", "/api/v1/iem"));
        assert!(served("GET", "/api/v1/events"));
        assert!(served("POST", "/api/v1/iem_mix"));
        assert!(!served("POST", "/api/v1/channel"));
        assert!(!served("POST", "/api/v1/iem_mix_add"));
        assert!(!served("GET", "/api/v1/routing"));
        assert!(!served("GET", "/api/v1/audit"));
        assert!(!served("GET", "/api/v1/iem_mix"));
    }
}

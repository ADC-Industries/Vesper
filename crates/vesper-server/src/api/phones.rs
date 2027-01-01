//! `/phones…`: the site's phones (README, "The site's phones"; [`crate::phones`]). They answer
//! whether the sound desk runs or not.
//!
//! | Route | |
//! |---|---|
//! | `GET    /phones` | `Phone[]`, by name, archived ones too, with what the desk gives each |
//! | `POST   /phones` | `AddPhone {name?}` (operators): a new phone, waiting for its code → `PhonePairing`; `409` the site has as many as it takes |
//! | `PATCH  /phones/{id}` | `PatchPhone {name?, expiresMs?, onExpiry?}` (admins) → `Phone` |
//! | `DELETE /phones/{id}` | (admins) removed from the site, and so from every program → `204` |
//! | `POST   /phones/{id}/archive` | (admins) off and kept → `Phone`; `…/reactivate` on again with the credential it had → `Phone` (`409` not archived, or not paired) |
//! | `POST   /phones/{id}/code` | (admins; one that never paired, operators) a new pairing code; the phone paired before is no longer → `PhonePairing` |
//! | `POST   /phones/enrol` | `PhoneEnrol {code, model?}` (the phone, no key) → `PhoneEnrolled`; `403` a wrong or expired code, `429` too many |
//! | `GET    /phones/packs` | WebSocket (the device, `?token=<credential>`): its mix page, the in-ear packs it may set ([`packs`]); closed `4003` not a paired device (any more), `4004` the sound desk isn't there |
//! | `POST   /phones/session` | (the phone, `Authorization: Bearer <credential>`) → `PhoneSession`; `401` not a paired phone |
//!
//! Every change is in the site's audit (`phone/…`) and told with `siteChanged phones`.

use super::cantor::Desk;
use super::passing::Behind;
use super::*;
use crate::cantor::voice::bare_host;
use crate::site::{Actor, Site};
use axum::extract::FromRequestParts;
use axum::extract::ws::{CloseFrame, Message, WebSocketUpgrade};
use axum::routing::{get, patch, post};
use protocol::{
    AddPhone, PACK_CLOSE_NO_DESK, PatchPhone, Phone, PhoneEnrol, PhoneEnrolled, PhonePairing,
    PhoneSession,
};
use serde::Serialize;
use std::net::IpAddr;
use vesper_core::passed::{CALLER_HEADER, CLOSE_UNAUTHORIZED, Caller, NO_LONGER};

pub(super) fn routes(app: &AppState) -> Router<AppState> {
    let desk = Desk::of(app);
    Router::new()
        .route(
            "/phones/packs",
            get(move |State(app): State<AppState>, req: Request| packs(app, desk, req)),
        )
        .route("/phones", get(list).post(add))
        .route("/phones/{id}", patch(change).delete(remove))
        .route("/phones/{id}/archive", post(archive))
        .route("/phones/{id}/reactivate", post(reactivate))
        .route("/phones/{id}/code", post(new_code))
        .route("/phones/enrol", post(enrol))
        .route("/phones/session", post(session))
}

type Who = (axum::Extension<Access>, axum::Extension<SocketAddr>);

/// Runs `f` on the site for whoever asks, off the async threads.
async fn run<T: Serialize + Send + 'static>(
    app: &AppState,
    (access, peer): Who,
    f: impl FnOnce(&Site, &Actor) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    let site = app.shared.site.clone();
    blocking(move || f(&site, &site.actor(&access, peer.ip()))).await
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
        .map_err(Error)
}

/// The address the caller reached this server by (`Host`).
fn server_address(headers: &HeaderMap, app: &AppState) -> String {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.len() <= 255 && !h.contains(['/', '&', '?', '#', ' ']))
        .map(str::to_string)
        .unwrap_or_else(|| listens(app).map_or_else(String::new, |a| a.to_string()))
}

/// Where this server listens.
fn listens(app: &AppState) -> Option<SocketAddr> {
    app.shared.listening.get().copied()
}

/// `address`, or for one that only this machine reaches (an app on the server machine itself)
/// this machine's address on the network and the port the server listens on. Blocking.
fn from_a_phone(address: String, listens: Option<SocketAddr>) -> String {
    let host = bare_host(&address).trim_matches(['[', ']']);
    let own = host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    match listens {
        // (A server that listens on this machine alone has no other.)
        Some(at) if own && !at.ip().is_loopback() => crate::machine::lan_ipv4()
            .first()
            .map_or(address, |ip| format!("{ip}:{}", at.port())),
        _ => address,
    }
}

async fn list(State(app): State<AppState>) -> ApiResult<Vec<Phone>> {
    let sh = app.shared.clone();
    ok(blocking(move || Ok(crate::phones::all(&sh))).await?)
}

async fn add(
    State(app): State<AppState>,
    who: Who,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<PhonePairing> {
    // (Nothing to say about it: no body.)
    let b: AddPhone = if body.is_empty() {
        AddPhone::default()
    } else {
        parse_body(&body)?
    };
    let (at, listens) = (server_address(&headers, &app), listens(&app));
    ok(run(&app, who, move |s, a| {
        s.add_phone(a, &b, &from_a_phone(at, listens))
    })
    .await?)
}

async fn new_code(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult<PhonePairing> {
    let (at, listens) = (server_address(&headers, &app), listens(&app));
    ok(run(&app, who, move |s, a| {
        s.new_phone_code(a, &id, &from_a_phone(at, listens))
    })
    .await?)
}

/// Phone `changed` with what the desk gives it, as the list has it.
async fn listed(app: &AppState, changed: Phone) -> ApiResult<Phone> {
    let sh = app.shared.clone();
    ok(blocking(move || {
        let all = crate::phones::all(&sh);
        Ok(all
            .into_iter()
            .find(|p| p.id == changed.id)
            .unwrap_or(changed))
    })
    .await?)
}

async fn change(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<Phone> {
    let b: PatchPhone = parse_body(&body)?;
    let p = run(&app, who, move |s, a| s.patch_phone(a, &id, &b)).await?;
    listed(&app, p).await
}

async fn archive(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
) -> ApiResult<Phone> {
    let p = run(&app, who, move |s, a| s.archive_phone(a, &id)).await?;
    listed(&app, p).await
}

async fn reactivate(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
) -> ApiResult<Phone> {
    let p = run(&app, who, move |s, a| s.reactivate_phone(a, &id)).await?;
    listed(&app, p).await
}

async fn remove(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    run(&app, who, move |s, a| s.remove_phone(a, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The phone's pairing: no key (the code is the proof); wrong codes counted per address.
async fn enrol(
    State(app): State<AppState>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<PhoneEnrolled> {
    let b: PhoneEnrol = parse_body(&body)?;
    let site = app.shared.site.clone();
    ok(blocking(move || site.enrol_phone(peer.ip(), &b)).await?)
}

/// The phone's session, for its credential: the site's part, then what the desk gives it.
async fn session(State(app): State<AppState>, headers: HeaderMap) -> ApiResult<PhoneSession> {
    let credential = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let (site, c) = (app.shared.site.clone(), credential.clone());
    let mut s = blocking(move || site.phone_session(&c)).await?;
    let host = server_address(&headers, &app);
    s.desk = app.shared.cantor.phone(&s.phone_id, &host).await;
    if let Some(e) = s.desk.iem_expires_ms {
        s.expires_ms = s.expires_ms.min(e);
    }
    let site = app.shared.site.clone();
    blocking(move || site.phone_still(&credential)).await?;
    ok(s)
}

/// The device's mix page ([`crate::cantor::packs`]), for its credential, which stays here. The
/// socket ends at once when the site ends the device. A browser is told nothing of a refused
/// upgrade, so a refusal is a socket closed with why.
async fn packs(app: AppState, desk: Desk, req: Request) -> Response {
    let credential = bearer(&req).unwrap_or_default();
    let mut news = app.shared.site.phones_watch();
    let (site, c) = (app.shared.site.clone(), credential.clone());
    let phone = match blocking(move || site.phone_of(&c)).await {
        Ok(p) => p,
        Err(_) => return refused(req, CLOSE_UNAUTHORIZED, NO_LONGER).await,
    };
    if !desk.is_there() {
        return refused(req, PACK_CLOSE_NO_DESK, "the sound desk isn't running").await;
    }
    let socket = uuid::Uuid::new_v4().to_string();
    let caller = Caller {
        by: phone.name,
        client: String::new(),
        socket: Some(socket.clone()),
        new_id: None,
        titles_only: false,
    };
    let (mut parts, body) = req.into_parts();
    parts.uri = match format!("/desk/phones/{}/packs", phone.id).parse() {
        Ok(uri) => uri,
        Err(e) => return err(ErrorCode::Internal, format!("the path: {e}")).into_response(),
    };
    parts.headers.remove(header::AUTHORIZATION);
    parts.headers.insert(CALLER_HEADER, caller.header());
    // Made anew, as `passing` does: what this server's routes left on the request is theirs.
    let upgrade = parts.extensions.remove::<hyper::upgrade::OnUpgrade>();
    let mut on = Request::new(body);
    *on.method_mut() = parts.method;
    *on.uri_mut() = parts.uri;
    *on.headers_mut() = parts.headers;
    if let Some(u) = upgrade {
        on.extensions_mut().insert(u);
    }
    let answer = desk.own(on).await;
    if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
        let site = app.shared.site.clone();
        tokio::spawn(async move {
            loop {
                let (s, c) = (site.clone(), credential.clone());
                let ended = blocking(move || s.phone_of(&c)).await.is_err();
                if ended {
                    desk.end_socket(&socket).await;
                }
                if !desk.socket_open(&socket).await {
                    return;
                }
                tokio::select! {
                    r = news.changed(), if !ended => if r.is_err() { return },
                    _ = tokio::time::sleep(ws::RECHECK) => {}
                }
            }
        });
    }
    answer
}

/// A mix page's socket taken, and closed with `code` and `why`.
async fn refused(req: Request, code: u16, why: &'static str) -> Response {
    let (mut parts, _) = req.into_parts();
    match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(ws) => ws.on_upgrade(move |mut socket| async move {
            let close = CloseFrame {
                code,
                reason: why.into(),
            };
            let _ = socket.send(Message::Close(Some(close))).await;
            // (Until the other side has it: see `vesper_core::passed::close`.)
            let answered = async { while let Some(Ok(_)) = socket.recv().await {} };
            let _ = tokio::time::timeout(vesper_core::passed::CLOSES, answered).await;
        }),
        Err(e) => e.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_is_never_sent_to_this_machines_own_address() {
        let on = |s: &str| Some(s.parse().unwrap());
        // As the app reached the server, when a phone can too.
        let at = from_a_phone("192.0.2.10:5555".into(), on("0.0.0.0:5555"));
        assert_eq!(at, "192.0.2.10:5555");
        // A server that only listens on this machine has no other address to give.
        let at = from_a_phone("127.0.0.1:5555".into(), on("127.0.0.1:5555"));
        assert_eq!(at, "127.0.0.1:5555");
        for own in ["localhost:80", "127.0.0.1:80", "[::1]:80"] {
            let at = from_a_phone(own.into(), on("0.0.0.0:5555"));
            // (A machine on no network keeps what it was asked at.)
            let lan = crate::machine::lan_ipv4();
            let want = lan.first().map_or(own.into(), |ip| format!("{ip}:5555"));
            assert_eq!(at, want);
        }
    }
}

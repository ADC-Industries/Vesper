//! Passing requests on to another of Vesper's programs: the sound desk's ([`super::cantor`])
//! and the switcher's ([`super::transept`]) routes trust whoever calls them. Here each request
//! is checked with the program's own table of what it needs ([`Behind::needs`]), a refusal and
//! every change the table says audited, then passed on with who asks
//! ([`vesper_core::passed::Caller`]). A socket's caller is checked again every [`ws::RECHECK`]
//! while it is open: a key revoked, a sign-out, an expired session or the role lost ends it
//! (`4003`).

use super::*;
use axum::extract::{FromRequest, RawPathParams};
use axum::routing::{MethodFilter, on};
use hyper::upgrade::OnUpgrade;
use protocol::SiteRole;
use std::future::Future;
use vesper_core::passed::{CALLER_HEADER, Caller, Need};

/// The largest answer looked into for the audit (an error's is far smaller).
const ANSWER: usize = 64 << 10;

/// A program's routes under `/api/v1`, each with its methods.
pub(super) type Table = &'static [(&'static str, &'static [Method])];

/// A request as a program's table is asked about it.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub method: &'a Method,
    /// As the table names it.
    pub route: &'static str,
    /// The values in its path.
    pub params: &'a [&'a str],
    pub query: Option<&'a str>,
    pub body: &'a [u8],
}

/// What a request needs, and what is passed on with it.
pub(super) struct Needs {
    pub need: Need,
    /// See [`Caller::new_id`].
    pub new_id: Option<String>,
    /// See [`Caller::titles_only`].
    pub titles_only: bool,
}

impl From<Need> for Needs {
    fn from(need: Need) -> Needs {
        Needs {
            need,
            new_id: None,
            titles_only: false,
        }
    }
}

/// The program requests are passed on to, wherever it runs.
pub(super) trait Behind: Clone + Send + Sync + 'static {
    /// Its answer; `req`'s path is without the API's prefix.
    fn answer(&self, req: Request) -> impl Future<Output = Response> + Send;

    /// Whether socket `id` is open (one of a program that is away isn't).
    fn socket_open(&self, id: &str) -> impl Future<Output = bool> + Send;

    /// Closes socket `id`: its caller may no longer have it.
    fn end_socket(&self, id: &str) -> impl Future<Output = ()> + Send;

    /// Whether `route` is a WebSocket.
    fn is_socket(&self, route: &str) -> bool;

    /// What a request needs of whoever asks (`Err`: one that can't be, told before who asks
    /// is checked).
    fn needs(&self, asked: Asked<'_>) -> Result<Needs, ApiError>;

    /// The credential of a request on `route` is the program's to check: it is passed on.
    fn checks_key(&self, _route: &str) -> bool {
        false
    }
}

/// `table`'s routes, passed on to `to`.
pub(super) fn routes<B: Behind>(table: Table, to: &B) -> Router<AppState> {
    let mut all = Router::new();
    for &(route, methods) in table {
        for method in methods {
            let filter = MethodFilter::try_from(method.clone()).expect("a method axum routes");
            let to = to.clone();
            all = all.route(
                route,
                on(
                    filter,
                    move |State(app): State<AppState>,
                          axum::Extension(access): axum::Extension<Access>,
                          axum::Extension(peer): axum::Extension<SocketAddr>,
                          params: RawPathParams,
                          req: Request| async move {
                        let params: Vec<String> =
                            params.iter().map(|(_, v)| v.to_string()).collect();
                        pass(app, to, route, access, peer, params, req)
                            .await
                            .unwrap_or_else(IntoResponse::into_response)
                    },
                ),
            );
        }
    }
    all
}

/// The address the caller reached this server by (`Host`), for the pairing QR code.
fn server_address(headers: &HeaderMap, app: &AppState) -> String {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.len() <= 255 && !h.contains(['/', '&', '?', '#', ' ']))
        .map(str::to_string)
        .unwrap_or_else(|| {
            app.shared
                .listening
                .get()
                .map_or_else(String::new, |a| a.to_string())
        })
}

/// Checks a request and passes it on, naming who asks.
async fn pass<B: Behind>(
    app: AppState,
    to: B,
    route: &'static str,
    mut access: Access,
    peer: SocketAddr,
    params: Vec<String>,
    mut req: Request,
) -> Result<Response, Error> {
    let socket = to.is_socket(route);
    let token = ws::paired_token(&access, &req);
    let upgrade = req.extensions_mut().remove::<OnUpgrade>();
    let (method, uri) = (req.method().clone(), req.uri().clone());
    let mut headers = req.headers().clone();
    let body = if socket {
        // A browser's WebSocket can't send headers: a site session as `?session=` too.
        if let Access::Paired(c) = &mut access
            && c.session.is_none()
        {
            c.session = query_session(uri.query());
        }
        Bytes::new()
    } else {
        match Bytes::from_request(req, &app).await {
            Ok(b) => b,
            Err(e) => return Ok(e.into_response()),
        }
    };

    // A `HEAD` is its `GET` without the body.
    let asked = if method == Method::HEAD {
        &Method::GET
    } else {
        &method
    };
    let params: Vec<&str> = params.iter().map(String::as_str).collect();
    let Needs {
        need,
        new_id,
        titles_only,
    } = to
        .needs(Asked {
            method: asked,
            route,
            params: &params,
            query: uri.query(),
            body: &body,
        })
        .map_err(Error)?;
    let mut audited = None;
    let actor = match need {
        // (Nothing it asks for names it; looking who it is would keep its session awake.)
        Need::Nothing => None,
        Need::Role {
            role,
            action,
            detail,
            audited: told,
        } => {
            let actor =
                crate::codex::api::at_least(&app, &access, peer, role, action, &detail).await?;
            if told {
                audited = Some((actor.clone(), action, detail));
            }
            Some(actor)
        }
    };

    let caller = Caller {
        by: actor
            .as_ref()
            .map(|a| a.user.clone().unwrap_or_else(|| a.client.clone()))
            .unwrap_or_default(),
        client: actor.map(|a| a.client).unwrap_or_default(),
        address: peer.ip(),
        server: server_address(&headers, &app),
        socket: socket.then(|| uuid::Uuid::new_v4().to_string()),
        new_id,
        titles_only,
    };
    // The caller's key stays here.
    if !to.checks_key(route) {
        headers.remove(header::AUTHORIZATION);
    }
    headers.insert(CALLER_HEADER, caller.header());
    // Made anew: what this server's routes left on the request is theirs.
    let mut on = Request::new(Body::from(body));
    *on.method_mut() = method;
    *on.uri_mut() = program_uri(&uri)?;
    *on.headers_mut() = headers;
    if let Some(u) = upgrade.filter(|_| socket) {
        on.extensions_mut().insert(u);
    }
    let answer = to.answer(on).await;

    if let Some(id) = caller.socket
        && answer.status() == axum::http::StatusCode::SWITCHING_PROTOCOLS
        && (token.is_some() || matches!(access, Access::Paired(_)))
    {
        tokio::spawn(check_again(app, to, id, access, peer, token));
        return Ok(answer);
    }
    let Some((actor, action, detail)) = audited else {
        return Ok(answer);
    };
    if answer.status().is_success() {
        crate::codex::api::audit(&app, &actor, action, detail, None).await;
        return Ok(answer);
    }
    let (parts, body) = answer.into_parts();
    let body = axum::body::to_bytes(body, ANSWER).await.unwrap_or_default();
    let why = serde_json::from_slice::<protocol::ErrorResponse>(&body)
        .map_or_else(|_| parts.status.to_string(), |e| e.error.message);
    crate::codex::api::audit(&app, &actor, action, detail, Some(why)).await;
    Ok(Response::from_parts(parts, Body::from(body)))
}

/// The path and query without the API's prefix, as the program's router has its routes (nested
/// in `/api/v1`, this server's has taken it off already), and without the caller's key.
fn program_uri(uri: &axum::http::Uri) -> Result<axum::http::Uri, Error> {
    let path = uri.path();
    let path = path.strip_prefix(protocol::API_PREFIX).unwrap_or(path);
    let query: Vec<&str> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|kv| !kv.is_empty() && !kv.starts_with("token=") && !kv.starts_with("session="))
        .collect();
    let to = if query.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", query.join("&"))
    };
    to.parse()
        .map_err(|e| err(ErrorCode::BadRequest, format!("the path: {e}")))
}

/// While socket `id` is open: ends it once its caller may no longer have it.
async fn check_again<B: Behind>(
    app: AppState,
    to: B,
    id: String,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let mut every = tokio::time::interval(ws::RECHECK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if !to.socket_open(&id).await {
            return;
        }
        if !still_allowed(&app, &access, peer, token.as_deref()).await {
            to.end_socket(&id).await;
            if !to.socket_open(&id).await {
                return;
            }
        }
    }
}

/// A site session's token from `?session=`, checked as the header's is (1–64 characters).
fn query_session(query: Option<&str>) -> Option<String> {
    query_param(query, "session")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .map(str::to_owned)
}

/// Whether the caller may still have a socket: its key still holds (when it gave one) and, with
/// the same session, it is still an operator or admin (checked without making the session
/// active again).
async fn still_allowed(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_never_sees_a_callers_key() {
        let to = |s: &str| program_uri(&s.parse().unwrap()).ok().unwrap().to_string();
        assert_eq!(to("/cantor/meters?token=k&session=s"), "/cantor/meters");
        assert_eq!(
            to("/api/v1/cantor/headphones?token=k&format=idn"),
            "/cantor/headphones?format=idn"
        );
        assert_eq!(
            to("/cantor/recordings/Sunday%20%2F%3F"),
            "/cantor/recordings/Sunday%20%2F%3F"
        );
    }
}

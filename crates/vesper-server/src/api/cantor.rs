//! `/api/v1/cantor…`: Vesper Cantor. Its routes and sockets are the desk's
//! (`vesper_desk::api` lists them); here is who may use them. Each request is checked with the
//! desk's own table of what it needs (`vesper_desk::access`), a refusal and every admin's
//! change audited (`cantor.*`), then passed on with who asks. A socket's caller is checked again
//! every [`ws::RECHECK`] while it is open: a key revoked or the role lost ends it (`4003`).
//! The desk is in this process or a program of its own ([`crate::desk_link`]); while that one is
//! away, the state says so and everything else is `503`.

use super::*;
use crate::cantor::access::{self, Need};
use crate::cantor::api::{Api, CALLER_HEADER, Caller as Asker};
use crate::desk_link::{DeskLink, RemoteDesk};
use axum::Json;
use axum::extract::{FromRequest, RawPathParams};
use axum::http::HeaderMap;
use axum::routing::{MethodFilter, on};
use hyper::upgrade::OnUpgrade;

/// The largest answer looked into for the audit (an error's is far smaller).
const ANSWER: usize = 64 << 10;

/// Where the desk answers.
#[derive(Clone)]
enum Desk {
    Here(Api),
    There(Arc<RemoteDesk>),
}

impl Desk {
    /// `req`'s path is without the API's prefix.
    async fn answer(&self, mut req: Request) -> Response {
        let d = match self {
            Desk::Here(api) => {
                let Ok(r) = api.router().oneshot(req).await;
                return r;
            }
            Desk::There(d) => d,
        };
        let state = req.uri().path() == "/cantor" && req.method() == Method::GET;
        match format!("{}{}", protocol::API_PREFIX, req.uri()).parse() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(e) => return err(ErrorCode::BadRequest, format!("the path: {e}")).into_response(),
        }
        let answer = d.client().forward(req).await;
        if state && answer.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE {
            // An app that opens now shows why there is no desk, and goes on when it is back.
            return Json(protocol::CantorState {
                status: d.away_status(),
                desk: serde_json::Value::Null,
                bus_sources: crate::cantor::routing::bus_sources(),
                desk_frames: 0,
            })
            .into_response();
        }
        answer
    }

    /// Whether socket `id` is open (one of a desk that is away isn't).
    async fn socket_open(&self, id: &str) -> bool {
        match self {
            Desk::Here(api) => api.socket_open(id),
            // (One that doesn't answer in time may still have it: asked again.)
            Desk::There(d) => match d.client().socket_open(id).await {
                Ok(open) => open,
                Err(_) => d.is_there(),
            },
        }
    }

    async fn end_socket(&self, id: &str) {
        match self {
            Desk::Here(api) => {
                api.end_socket(id);
            }
            Desk::There(d) => {
                if let Err(e) = d.client().end_socket(id).await {
                    tracing::warn!("a socket of the desk's couldn't be closed: {}", e.message);
                }
            }
        }
    }
}

pub(super) fn routes(app: &AppState) -> Router<AppState> {
    let desk = match &*app.shared.cantor {
        DeskLink::Here(c) => Desk::Here(Api::new(c.clone(), app.shutdown.clone(), app.ws_ping)),
        DeskLink::There(d) => Desk::There(d.clone()),
    };
    let mut all = Router::new();
    for (route, methods) in access::ROUTES {
        let route: &'static str = route;
        for method in *methods {
            let filter = MethodFilter::try_from(method.clone()).expect("a method axum routes");
            let desk = desk.clone();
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
                        pass(app, desk, route, access, peer, params, req)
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

/// Checks a request and passes it on to the desk, naming who asks.
async fn pass(
    app: AppState,
    desk: Desk,
    route: &'static str,
    mut access: Access,
    peer: SocketAddr,
    params: Vec<String>,
    mut req: Request,
) -> Result<Response, Error> {
    let socket = access::is_socket(route);
    let token = ws::paired_token(&access, &req);
    let upgrade = req.extensions_mut().remove::<OnUpgrade>();
    let (method, uri) = (req.method().clone(), req.uri().clone());
    let mut headers = req.headers().clone();
    let body = if socket {
        // A browser's WebSocket can't send headers: a site session as `?session=` too.
        if let Access::Paired(c) = &mut access
            && c.session.is_none()
        {
            c.session = super::transept_video::query_session(uri.query());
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
    let need = access::need(asked, route, &params, uri.query(), &body).map_err(Error)?;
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

    let asker = Asker {
        by: actor
            .as_ref()
            .map(|a| a.user.clone().unwrap_or_else(|| a.client.clone()))
            .unwrap_or_default(),
        client: actor.map(|a| a.client).unwrap_or_default(),
        address: peer.ip(),
        server: server_address(&headers, &app),
        socket: socket.then(|| uuid::Uuid::new_v4().to_string()),
    };
    // The caller's key stays here (a phone's credential is the desk's to check).
    if route != access::PHONE_SESSION {
        headers.remove(header::AUTHORIZATION);
    }
    headers.insert(CALLER_HEADER, asker.header());
    // Made anew: what this server's routes left on the request is theirs.
    let mut to = Request::new(Body::from(body));
    *to.method_mut() = method;
    *to.uri_mut() = desk_uri(&uri)?;
    *to.headers_mut() = headers;
    if let Some(u) = upgrade.filter(|_| socket) {
        to.extensions_mut().insert(u);
    }
    let answer = desk.answer(to).await;

    if let Some(id) = asker.socket
        && answer.status() == axum::http::StatusCode::SWITCHING_PROTOCOLS
        && (token.is_some() || matches!(access, Access::Paired(_)))
    {
        tokio::spawn(check_again(app, desk, id, access, peer, token));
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

/// The path and query without the API's prefix, as the desk's router has its routes (nested
/// in `/api/v1`, this server's has taken it off already), and without the caller's key.
fn desk_uri(uri: &axum::http::Uri) -> Result<axum::http::Uri, Error> {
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
async fn check_again(
    app: AppState,
    desk: Desk,
    id: String,
    access: Access,
    peer: SocketAddr,
    token: Option<String>,
) {
    let mut every = tokio::time::interval(ws::RECHECK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        if !desk.socket_open(&id).await {
            return;
        }
        if !super::transept_video::still_allowed(&app, &access, peer, token.as_deref()).await {
            desk.end_socket(&id).await;
            if !desk.socket_open(&id).await {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_never_sees_a_callers_key() {
        let to = |s: &str| desk_uri(&s.parse().unwrap()).ok().unwrap().to_string();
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

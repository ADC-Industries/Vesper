//! `/api/v1/transept…`: Vesper Transept, the livestream switcher, and `/api/v1/streaming…`,
//! `/api/v1/recording/…`: recording and streaming a Vesper screen. The routes and sockets are the
//! switcher's ([`crate::switcher::api`] lists them); who may use them says its table
//! ([`crate::switcher::access`]). Each request is checked with it, refusals and changes audited
//! (`transept.*`, `screen.*`), then passed on ([`super::passing`]).
//! The switcher is in this process or a program of its own ([`crate::switcher_link`]); while
//! that one is away, its status and the streams' say so and everything else is `503`; while
//! Transept and the screens are both turned off and it doesn't run, it is `409`
//! ([`crate::services`]).

use super::passing::{self, Asked, Behind, Needs};
use super::*;
use crate::services;
use crate::switcher::access;
use crate::switcher::api::Api;
use crate::switcher_link::{RemoteSwitcher, SwitcherLink};
use axum::Json;
use protocol::{ServiceId, StreamingStatus, TranseptInputSource};

/// How long the switcher program may take for its status, and for anything while it isn't
/// heard.
const SLOW: std::time::Duration = std::time::Duration::from_secs(2);

/// The statuses, which are answered while the switcher program is away too.
const STATUS: [&str; 3] = ["/transept", "/transept/streams/status", "/streaming/status"];

/// Where the switcher answers.
#[derive(Clone)]
enum Switcher {
    Here(Api, Arc<Shared>),
    There(Arc<RemoteSwitcher>, Arc<Shared>),
}

impl Behind for Switcher {
    async fn answer(&self, mut req: Request) -> Response {
        let get = req.method() == Method::GET;
        let path = req.uri().path().to_owned();
        let set = path == "/transept" && req.method() == Method::PUT;
        let (r, sh) = match self {
            Switcher::Here(api, sh) => {
                let here = |r| async {
                    let Ok(r) = api.router().oneshot(r).await;
                    r
                };
                if !set {
                    return here(req).await;
                }
                let answer = services::passed_on(sh, ServiceId::Transept, req, here).await;
                return answer
                    .unwrap_or_else(|| Error(services::off(ServiceId::Transept)).into_response());
            }
            Switcher::There(r, sh) => (r, sh),
        };
        match format!("{}{}", protocol::API_PREFIX, req.uri()).parse() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(e) => return err(ErrorCode::BadRequest, format!("the path: {e}")).into_response(),
        }
        // (One that hangs is found out in a few seconds; the apps see how it was until then.)
        let status = get && STATUS.contains(&path.as_str());
        if !status && !set && sh.services.is_off(protocol::ProgramRole::Switcher) {
            let id = if path.starts_with("/transept") {
                ServiceId::Transept
            } else {
                ServiceId::Screens
            };
            return Error(services::off(id)).into_response();
        }
        if set {
            // (Its `enabled` is the service's switch.)
            let on = |q| async { r.way().forward(q).await };
            let answer = services::passed_on(sh, ServiceId::Transept, req, on).await;
            return answer.unwrap_or_else(|| Json(r.status()).into_response());
        }
        let answer = if status || !r.is_there() {
            let limited = tokio::time::timeout(SLOW, r.way().forward(req));
            (limited.await).unwrap_or_else(|_| {
                Error(r.way().away("it doesn't answer in time")).into_response()
            })
        } else {
            r.way().forward(req).await
        };
        if get && answer.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE {
            // An app that opens now shows why there is no switcher, and goes on when it is
            // back.
            match path.as_str() {
                "/transept" => return Json(r.status()).into_response(),
                "/transept/streams/status" => return Json(r.streams_status()).into_response(),
                // (No screen is recorded or streamed meanwhile.)
                "/streaming/status" => return Json(StreamingStatus::default()).into_response(),
                _ => {}
            }
        }
        answer
    }

    async fn socket_open(&self, id: &str) -> bool {
        match self {
            Switcher::Here(api, _) => api.sockets().is_open(id),
            // (One that doesn't answer in time may still have it: asked again.)
            Switcher::There(r, _) => match r.socket_open(id).await {
                Ok(open) => open,
                Err(_) => r.is_there(),
            },
        }
    }

    async fn end_socket(&self, id: &str) {
        match self {
            Switcher::Here(api, _) => {
                api.sockets().end(id);
            }
            Switcher::There(r, _) => {
                if let Err(e) = r.end_socket(id).await {
                    tracing::warn!(
                        "a socket of the switcher's couldn't be closed: {}",
                        e.message
                    );
                }
            }
        }
    }

    fn is_socket(&self, route: &str) -> bool {
        access::is_socket(route)
    }

    fn needs(&self, a: Asked<'_>) -> Result<Needs, ApiError> {
        // (Made here, so that the audit names what is made.)
        let new_id = access::new_id(a.method, a.route);
        let asked = access::Asked {
            method: a.method,
            route: a.route,
            params: a.params,
            body: a.body,
            new_id: new_id.as_deref().unwrap_or_default(),
        };
        let needs = access::need(asked, |input| match self {
            Switcher::Here(api, _) => (api.service().transept.input(input))
                .is_ok_and(|i| matches!(i.input.source, TranseptInputSource::Title { .. })),
            Switcher::There(r, _) => r.is_title(input),
        })?;
        Ok(Needs {
            need: needs.need,
            new_id,
            titles_only: needs.titles_only,
        })
    }
}

pub(super) fn routes(app: &AppState) -> Router<AppState> {
    let to = match &app.shared.switcher {
        SwitcherLink::Here(s) => {
            let api = Api::new(s.clone(), app.shutdown.clone(), app.ws_ping);
            Switcher::Here(api, app.shared.clone())
        }
        SwitcherLink::There(r) => Switcher::There(r.clone(), app.shared.clone()),
    };
    passing::routes(access::ROUTES, &to)
}

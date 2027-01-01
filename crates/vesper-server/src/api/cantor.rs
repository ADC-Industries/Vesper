//! `/api/v1/cantor…`: Vesper Cantor. Its routes and sockets are the desk's
//! (`vesper_desk::api` lists them); who may use them says its table (`vesper_desk::access`).
//! Each request is checked with it, a refusal and every admin's change audited (`cantor.*`),
//! then passed on ([`super::passing`]).
//! The desk is in this process or a program of its own ([`crate::desk_link`]); while that one is
//! away, the state says so and everything else is `503`; while Cantor is turned off and that
//! program doesn't run, it is `409` ([`crate::services`]).

use super::passing::{self, Asked, Behind, Needs};
use super::*;
use crate::cantor::access;
use crate::cantor::api::Api;
use crate::desk_link::{DeskLink, RemoteDesk};
use crate::services;
use axum::Json;
use protocol::ServiceId;

/// Where the desk answers.
#[derive(Clone)]
pub(super) enum Desk {
    Here(Api, Arc<Shared>),
    There(Arc<RemoteDesk>, Arc<Shared>),
}

/// The state while the desk program doesn't answer.
fn away(d: &RemoteDesk) -> Response {
    Json(protocol::CantorState {
        status: d.away_status(),
        desk: serde_json::Value::Null,
        bus_sources: crate::cantor::routing::bus_sources(),
        desk_frames: 0,
    })
    .into_response()
}

impl Behind for Desk {
    async fn answer(&self, mut req: Request) -> Response {
        let its = req.uri().path() == "/cantor";
        let state = its && req.method() == Method::GET;
        let set = its && req.method() == Method::PUT;
        let (d, sh) = match self {
            Desk::Here(api, sh) => {
                let here = |r| async {
                    let Ok(r) = api.router().oneshot(r).await;
                    r
                };
                if !set {
                    return here(req).await;
                }
                let answer = services::passed_on(sh, ServiceId::Cantor, req, here).await;
                return answer
                    .unwrap_or_else(|| Error(services::off(ServiceId::Cantor)).into_response());
            }
            Desk::There(d, sh) => (d, sh),
        };
        if !set && sh.services.is_off(protocol::ProgramRole::Desk) {
            return match req.uri().path() {
                _ if state => away(d),
                "/cantor/recordings" => Json(protocol::CantorRecordings {
                    problem: Some(services::off(ServiceId::Cantor).message),
                    ..Default::default()
                })
                .into_response(),
                _ => Error(services::off(ServiceId::Cantor)).into_response(),
            };
        }
        match format!("{}{}", protocol::API_PREFIX, req.uri()).parse() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(e) => return err(ErrorCode::BadRequest, format!("the path: {e}")).into_response(),
        }
        if set {
            // (Its `enabled` is the service's switch.)
            let on = |r| async { d.client().forward(r).await };
            let answer = services::passed_on(sh, ServiceId::Cantor, req, on).await;
            return answer.unwrap_or_else(|| away(d));
        }
        let answer = d.client().forward(req).await;
        if state && answer.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE {
            // An app that opens now shows why there is no desk, and goes on when it is back.
            return away(d);
        }
        answer
    }

    async fn socket_open(&self, id: &str) -> bool {
        match self {
            Desk::Here(api, _) => api.sockets().is_open(id),
            // (One that doesn't answer in time may still have it: asked again.)
            Desk::There(d, _) => match d.client().socket_open(id).await {
                Ok(open) => open,
                Err(_) => d.is_there(),
            },
        }
    }

    async fn end_socket(&self, id: &str) {
        match self {
            Desk::Here(api, _) => {
                api.sockets().end(id);
            }
            Desk::There(d, _) => {
                if let Err(e) = d.client().end_socket(id).await {
                    tracing::warn!("a socket of the desk's couldn't be closed: {}", e.message);
                }
            }
        }
    }

    fn is_socket(&self, route: &str) -> bool {
        access::is_socket(route)
    }

    fn needs(&self, a: Asked<'_>) -> Result<Needs, ApiError> {
        access::need(a.method, a.route, a.params, a.query, a.body).map(Needs::from)
    }
}

impl Desk {
    pub(super) fn of(app: &AppState) -> Desk {
        match &*app.shared.cantor {
            DeskLink::Here(c) => Desk::Here(
                Api::new(c.clone(), app.shutdown.clone(), app.ws_ping),
                app.shared.clone(),
            ),
            DeskLink::There(d) => Desk::There(d.clone(), app.shared.clone()),
        }
    }

    /// A program that is away has no sockets.
    pub(super) fn is_there(&self) -> bool {
        match self {
            Desk::Here(..) => true,
            Desk::There(d, sh) => d.is_there() && !sh.services.is_off(protocol::ProgramRole::Desk),
        }
    }

    /// Passes on `req`, whose path is one of the desk's own (`/desk/…`,
    /// [`crate::cantor::serve`]): the caller checked who asks.
    pub(super) async fn own(&self, req: Request) -> Response {
        match self {
            Desk::Here(api, _) => {
                let Ok(r) = crate::cantor::serve::routes(api).oneshot(req).await;
                r
            }
            Desk::There(d, _) => d.client().forward(req).await,
        }
    }
}

pub(super) fn routes(app: &AppState) -> Router<AppState> {
    passing::routes(access::ROUTES, &Desk::of(app))
}

//! `/api/v1/cantor…`: Vesper Cantor. Its routes and sockets are the desk's
//! (`vesper_desk::api` lists them); who may use them says its table (`vesper_desk::access`).
//! Each request is checked with it, a refusal and every admin's change audited (`cantor.*`),
//! then passed on ([`super::passing`]).
//! The desk is in this process or a program of its own ([`crate::desk_link`]); while that one is
//! away, the state says so and everything else is `503`.

use super::passing::{self, Asked, Behind, Needs};
use super::*;
use crate::cantor::access;
use crate::cantor::api::Api;
use crate::desk_link::{DeskLink, RemoteDesk};
use axum::Json;

/// Where the desk answers.
#[derive(Clone)]
enum Desk {
    Here(Api),
    There(Arc<RemoteDesk>),
}

impl Behind for Desk {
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

    async fn socket_open(&self, id: &str) -> bool {
        match self {
            Desk::Here(api) => api.sockets().is_open(id),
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
                api.sockets().end(id);
            }
            Desk::There(d) => {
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

    /// (A phone's credential is the desk's to check.)
    fn checks_key(&self, route: &str) -> bool {
        route == access::PHONE_SESSION
    }
}

pub(super) fn routes(app: &AppState) -> Router<AppState> {
    let desk = match &*app.shared.cantor {
        DeskLink::Here(c) => Desk::Here(Api::new(c.clone(), app.shutdown.clone(), app.ws_ping)),
        DeskLink::There(d) => Desk::There(d.clone()),
    };
    passing::routes(access::ROUTES, &desk)
}

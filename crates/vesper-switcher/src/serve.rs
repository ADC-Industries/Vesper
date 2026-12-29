//! The switcher as a program of its own: its routes and sockets ([`crate::api`], under
//! `/api/v1` as the apps know them) and what the server calls itself (under `/switcher`), for a
//! listener on the private connection between the server's programs. Whoever reaches it is
//! trusted; who asks for one of the apps' routes comes with the request
//! ([`vesper_core::passed::Caller`]).
//!
//! | Route | |
//! |---|---|
//! | `…    /api/v1/transept…`, `/streaming…`, `/recording/…` | [`crate::api`] |
//! | `POST /switcher/capture` | a capture action of the show ([`model::CaptureOperation`]) |
//! | `POST /switcher/reload-restored` | takes the settings a restore wrote |
//! | `GET  /switcher/sockets/{id}` | whether a socket of the apps' is open |
//! | `POST /switcher/sockets/{id}/end` | closes it: its caller may no longer have it |

use crate::api::Api;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::{ApiError, ErrorCode};
use vesper_core::http::{ApiResult, Error, ok};

/// Everything of it, for a listener that serves a router.
pub fn routes(api: &Api) -> Router {
    let own = Router::new()
        .route("/capture", post(capture))
        .route("/reload-restored", post(reload_restored))
        .route("/sockets/{id}", get(socket_open))
        .route("/sockets/{id}/end", post(end_socket))
        .with_state(api.clone());
    Router::new()
        .nest("/switcher", own)
        .nest(protocol::API_PREFIX, api.router())
}

/// Runs `f` off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, Error> {
    let done = tokio::task::spawn_blocking(f).await;
    done.map_err(|e| Error(ApiError::new(ErrorCode::Internal, e.to_string())))
}

async fn capture(State(api): State<Api>, Json(op): Json<model::CaptureOperation>) -> ApiResult<()> {
    let s = api.service().clone();
    ok(blocking(move || s.gateways.run(&op))
        .await?
        .map_err(Error)?)
}

async fn reload_restored(State(api): State<Api>) -> ApiResult<()> {
    let s = api.service().clone();
    ok(blocking(move || s.reload_restored()).await?)
}

async fn socket_open(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<bool> {
    ok(api.sockets().is_open(&id))
}

async fn end_socket(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<bool> {
    ok(api.sockets().end(&id))
}

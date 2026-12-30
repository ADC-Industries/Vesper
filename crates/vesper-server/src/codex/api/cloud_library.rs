//! `/api/v1/site/cloud-library` (admins, audited): the media library kept in the cloud
//! ([`vesper_codex::cloud_library`]).

use super::{admin, audited};
use crate::api::{AppState, Error, err, parse_body};
use crate::auth::Access;
use crate::codex::cloud_library;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use protocol::{ApiError, CloudLibrary, CloudLibraryPut, ErrorCode};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

type Who = (
    State<AppState>,
    axum::Extension<Access>,
    axum::Extension<SocketAddr>,
);

/// The routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/site/cloud-library", get(status).put(change))
        .route("/site/cloud-library/delete-copies", post(delete_copies))
        .route("/site/cloud-library/take-over", post(take_over))
}

/// `f` as the admin asking, audited as `action`.
async fn done(
    (State(app), axum::Extension(access), axum::Extension(peer)): Who,
    action: &str,
    detail: Value,
    f: impl FnOnce(&Arc<dyn vesper_codex::Server>, &str) -> Result<CloudLibrary, ApiError>
    + Send
    + 'static,
) -> Response {
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let by = actor.user.clone().unwrap_or_else(|| actor.client.clone());
    let r = tokio::task::spawn_blocking(move || f(&sh, &by))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    match audited(&app, &actor, action, detail, r.map_err(Into::into)).await {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn status((State(app), access, peer): Who) -> Response {
    if let Err(e) = admin(&app, &access.0, peer.0, "cloudLibrary.read", &json!({})).await {
        return e.into_response();
    }
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || cloud_library::status(&*sh)).await {
        Ok(Ok(s)) => axum::Json(s).into_response(),
        Ok(Err(e)) => Error(e).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn change(who: Who, body: Bytes) -> Response {
    let want: CloudLibraryPut = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = serde_json::to_value(&want).unwrap_or_default();
    done(who, "cloudLibrary", detail, move |sh, _| {
        cloud_library::put(&**sh, want)
    })
    .await
}

async fn delete_copies(who: Who) -> Response {
    done(who, "cloudLibraryDeleteCopies", json!({}), |sh, _| {
        cloud_library::delete_copies(sh)
    })
    .await
}

async fn take_over(who: Who) -> Response {
    done(who, "cloudLibraryTakeOver", json!({}), |sh, by| {
        cloud_library::take_over(&**sh, by)
    })
    .await
}

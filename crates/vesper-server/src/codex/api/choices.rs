//! Documents waiting for a person's choice, and the collections' sync for a delete's scope
//! (`/api/v1/codex/content/...`, [`crate::codex::content_choices`],
//! [`crate::codex::content_deletes`]). On a show box, forwarded to the Codex box.
//!
//! | Route | |
//! |---|---|
//! | `GET /codex/content/choices` | `ContentChoices`: per collection with any, the documents waiting for a choice (both sides) and those held |
//! | `GET /codex/content/synced` | `CollectionSync[]`: every collection, whether it is synced with another campus and with which |
//! | `POST /codex/documents/{kind}/{id}/choose` | `ChooseContent {take, collection?}` → `ContentChoices` with `replaced {kind, id, version}` after a choice of `theirs` (the history version its Undo restores) (a content edit: any paired client) |

use crate::api::{AppState, Error, err, forwarded_collection, parse_body};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use model::DocumentKind;
use protocol::ErrorCode;
use serde_json::json;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/content/choices", get(choices))
        .route("/codex/content/synced", get(synced))
        .route("/codex/documents/{kind}/{id}/choose", post(choose))
}

fn target(kind: &str, id: &str) -> Result<(DocumentKind, uuid::Uuid), Error> {
    let kind: DocumentKind = serde_json::from_value(json!(kind))
        .ok()
        .filter(|k| *k != DocumentKind::Unknown)
        .ok_or_else(|| err(ErrorCode::NotFound, format!("unknown kind {kind:?}")))?;
    let id = id
        .parse::<uuid::Uuid>()
        .map_err(|_| err(ErrorCode::BadRequest, format!("id {id:?} is not a UUID")))?;
    Ok((kind, id))
}

/// `GET /codex/content/choices` (any paired client).
async fn choices(State(app): State<AppState>) -> Response {
    let sh = app.shared.codex_server();
    match tokio::task::spawn_blocking(move || crate::codex::content_choices::list(&*sh)).await {
        Ok(c) => axum::Json(c).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

/// `GET /codex/content/synced` (any paired client).
async fn synced(State(app): State<AppState>) -> Response {
    let sh = app.shared.codex_server();
    match tokio::task::spawn_blocking(move || crate::codex::content_deletes::sync_of(&*sh)).await {
        Ok(c) => axum::Json(c).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

/// `POST /codex/documents/{kind}/{id}/choose` (a content edit: anyone who may edit the
/// collection, i.e. any paired client).
async fn choose(
    State(app): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let parsed = target(&kind, &id).and_then(|t| {
        let b: protocol::ChooseContent = parse_body(&body)?;
        Ok((t, b))
    });
    let ((kind, id), body) = match parsed {
        Ok(p) => p,
        Err(e) => return e.into_response(),
    };
    let collection = body
        .collection
        .or_else(forwarded_collection)
        .unwrap_or(app.shared.codex().active);
    let sh = app.shared.codex_server();
    let done =
        crate::codex::content_choices::choose(&sh, &app.show, collection, kind, id, body.take)
            .await;
    let replaced = match done {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    match tokio::task::spawn_blocking(move || crate::codex::content_choices::list(&*sh)).await {
        Ok(mut c) => {
            c.replaced = replaced;
            axum::Json(c).into_response()
        }
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

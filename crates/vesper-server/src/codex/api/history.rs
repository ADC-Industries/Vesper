//! Per-document version history (`/api/v1/codex/history/...`, [`crate::codex::history`]):
//! on the box's active collection (on a show box the list, a version and a restore are
//! forwarded to the Codex, which keeps the history; the settings answer `409 codexElsewhere`).
//! Presentations and playlists have versions (the history settings), themes and libraries
//! (shelves) their last 20 copies ([`crate::codex::history::COPIES`]), listed and restored the
//! same way (the Undo of a choice between campuses); any other kind answers `400` (macros keep
//! copies for undo only, with no route here).
//!
//! | Route | |
//! |---|---|
//! | `GET`, `PUT /codex/history/settings` | `HistorySettings` (any paired client); `UpdateHistorySettings` (admins, audited `codex.historySettings`) → `HistorySettings` |
//! | `GET /codex/history/{kind}/{id}` | `DocumentVersions`, newest first (`presentation`, `playlistNode`, `theme`, `library`) |
//! | `GET /codex/history/{kind}/{id}/{version}` | `DocumentVersionContent` |
//! | `POST /codex/history/{kind}/{id}/{version}/restore` | `VersionRestored` (a content edit: any paired client) |

use crate::api::{AppState, Error, err, parse_body};
use crate::auth::Access;
use crate::codex::api::{admin, audit};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use model::DocumentKind;
use protocol::ErrorCode;
use serde_json::json;
use std::net::SocketAddr;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/history/settings", get(settings).put(put_settings))
        .route("/codex/history/{kind}/{id}", get(versions))
        .route("/codex/history/{kind}/{id}/{version}", get(version))
        .route(
            "/codex/history/{kind}/{id}/{version}/restore",
            post(restore),
        )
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

async fn settings(State(app): State<AppState>) -> Response {
    axum::Json(app.shared.codex_writer.history_settings(&app.codex)).into_response()
}

async fn put_settings(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let action = "codex.historySettings";
    let req: protocol::UpdateHistorySettings = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = json!(req);
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = app
        .shared
        .codex_writer
        .set_history_settings(&app.codex, req)
        .await;
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn versions(
    State(app): State<AppState>,
    Path((kind, id)): Path<(String, String)>,
) -> Response {
    let (kind, id) = match target(&kind, &id) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    match app.shared.codex_writer.versions(&app.codex, kind, id).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn version(
    State(app): State<AppState>,
    Path((kind, id, version)): Path<(String, String, String)>,
) -> Response {
    let (kind, id) = match target(&kind, &id) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    match app
        .shared
        .codex_writer
        .version(&app.codex, kind, id, version)
        .await
    {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn restore(
    State(app): State<AppState>,
    Path((kind, id, version)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let (kind, id) = match target(&kind, &id) {
        Ok(t) => t,
        Err(e) => return e.into_response(),
    };
    let client = headers
        .get("x-client-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().chars().take(80).collect::<String>())
        .filter(|s| !s.is_empty());
    let by = crate::api::change_by(&app.shared);
    match app
        .shared
        .codex_writer
        .restore_version(&app.codex, &app.show, kind, id, version, client, by)
        .await
    {
        Ok(r) => axum::Json(r).into_response(),
        Err(e) => e.into_response(),
    }
}

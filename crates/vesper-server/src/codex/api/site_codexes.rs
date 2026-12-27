//! Several Codexes in one site ([`crate::codex::site_codexes`]): the site's Codexes, the Codex
//! each box shows (Vesper Site Manager ▸ Devices), and what Open from can pick in a collection.
//!
//! | Route | |
//! |---|---|
//! | `GET /codex/site` | `SiteCodexes`: the site server's Codex and those of the boxes showing their own (a box asks the site's server; outside a site, this server's own) |
//! | `GET /codex/box-codex` | `BoxCodex[]`: the site's Vesper boxes and the Codex each shows (the site's server; a show box answers `409 codexElsewhere`) |
//! | `PUT /codex/box-codex/{fingerprint}` | `SetBoxCodex` (admins, audited `codex.boxCodex`) → `BoxCodex[]`; the box takes it at once when online |
//! | `GET /codex/collections/{id}/items` | `CollectionItems`: its presentations and playlists by name (Open from's picker) |
//! | `GET /codex/link-library` | `LinkLibrary`: whose media library the site offers over its link, and what it can be (the site's server; elsewhere `409`) |
//! | `PUT /codex/link-library` | `LinkLibrarySet` (admins, audited `codex.linkLibrary`) → `LinkLibrary`; applied at once ([`crate::codex::link_library`]) |

use crate::api::{AppState, Error, err, parse_body};
use crate::auth::Access;
use crate::codex::api::{admin, audit};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use protocol::ErrorCode;
use serde_json::json;
use std::net::SocketAddr;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/site", get(site))
        .route("/codex/box-codex", get(boxes))
        .route("/codex/box-codex/{fingerprint}", put(set_box))
        .route("/codex/collections/{id}/items", get(items))
        .route(
            "/codex/link-library",
            get(link_library).put(set_link_library),
        )
}

async fn link_library(State(app): State<AppState>) -> Response {
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::link_library::get(&sh)).await {
        Ok(Ok(l)) => axum::Json(l).into_response(),
        Ok(Err(e)) => Error(e).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn set_link_library(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::LinkLibrarySet = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.linkLibrary";
    let detail = json!({"serverId": req.server_id});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let r = tokio::task::spawn_blocking(move || {
        crate::codex::link_library::set(&sh, req.server_id.as_deref())?;
        crate::codex::link_library::get(&sh)
    })
    .await
    .unwrap_or_else(|e| Err(protocol::ApiError::new(ErrorCode::Internal, e.to_string())));
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(l) => axum::Json(l).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn site(State(app): State<AppState>) -> Response {
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::site_codexes::list(&sh)).await {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn boxes(State(app): State<AppState>) -> Response {
    if !crate::codex::site_codexes::is_site_server(&app.codex) {
        return err(
            ErrorCode::Conflict,
            "the boxes' Codex is set on the site's server",
        )
        .into_response();
    }
    axum::Json(crate::codex::site_codexes::boxes(&app.codex)).into_response()
}

async fn set_box(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(fingerprint): Path<String>,
    body: Bytes,
) -> Response {
    let req: protocol::SetBoxCodex = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.boxCodex";
    let detail = json!({"box": fingerprint, "codex": req.codex});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let fp = fingerprint.clone();
    let r =
        tokio::task::spawn_blocking(move || crate::codex::site_codexes::set(&sh, &fp, &req.codex))
            .await
            .unwrap_or_else(|e| Err(protocol::ApiError::new(ErrorCode::Internal, e.to_string())));
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(()) => {
            crate::codex::writer::codex_changed(&app.codex, &[protocol::CodexPart::Status], None);
            axum::Json(crate::codex::site_codexes::boxes(&app.codex)).into_response()
        }
        Err(e) => Error(e).into_response(),
    }
}

async fn items(State(app): State<AppState>, Path(id): Path<String>) -> Response {
    let Ok(id) = id.parse::<model::CollectionId>() else {
        return err(
            ErrorCode::BadRequest,
            format!("collection id {id:?} is not a UUID"),
        )
        .into_response();
    };
    match crate::codex::package::items(&app.codex, id) {
        Ok(i) => axum::Json(i).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

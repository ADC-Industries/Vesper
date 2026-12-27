//! Two-way sync of a collection of a box's own Codex with one of the site server's
//! ([`crate::codex::sync_run`]), on the box showing its own Codex.
//!
//! | Route | |
//! |---|---|
//! | `GET /codex/sync-links` | `SyncLinkInfo[]` |
//! | `POST /codex/sync-links` | `CreateSyncLink` → `201 SyncLinkInfo` (admins, audited `codex.syncLink`; `409` off a box showing its own Codex in a site, or for a collection synced already; `400` with `field` for a collection that isn't there) |
//! | `DELETE /codex/sync-links/{id}` | `204`: unlinked, nothing changes in either collection (admins, audited `codex.syncUnlink`) |
//! | `POST /codex/sync-links/{id}/run` | `SyncRun`: a run now (operators; `503` while the site's Codex can't be reached) |
//! | `POST /codex/sync-links/{id}/dismiss` | `SyncLinkInfo`: its conflicts dismissed (operators) |

use crate::api::{AppState, Error, err, parse_body};
use crate::auth::Access;
use crate::codex::api::{admin, at_least, audit};
use crate::codex::sync_run;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use protocol::{ApiError, ErrorCode, SiteRole};
use serde_json::json;
use std::net::SocketAddr;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/sync-links", get(list).post(create))
        .route("/codex/sync-links/{id}", delete(unlink))
        .route("/codex/sync-links/{id}/run", post(run))
        .route("/codex/sync-links/{id}/dismiss", post(dismiss))
}

/// A link's ID from the path; else the `400` to answer.
fn id_of(id: &str) -> Result<uuid::Uuid, Box<Response>> {
    id.parse().map_err(|_| {
        Box::new(
            err(
                ErrorCode::BadRequest,
                format!("sync link id {id:?} is not a UUID"),
            )
            .into_response(),
        )
    })
}

async fn list(State(app): State<AppState>) -> Response {
    let sh = app.codex.clone();
    let name = String::new();
    let links = sync_run::links(&*sh);
    axum::Json(
        links
            .links
            .iter()
            .map(|l| sync_run::info(&*sh, l, &name))
            .collect::<Vec<_>>(),
    )
    .into_response()
}

async fn create(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::CreateSyncLink = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.syncLink";
    let detail = json!({"collection": req.collection, "remoteCollection": req.remote_collection});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let r = tokio::task::spawn_blocking(move || -> Result<protocol::SyncLinkInfo, ApiError> {
        if !crate::codex::site_codexes::serves_own(&*sh) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "a collection is synced from a box showing its own Codex in a site",
            ));
        }
        if sh.codex().collection(req.collection).is_none() {
            return Err(ApiError::invalid(
                "collection",
                "not a collection of this Codex",
            ));
        }
        let hello = sh.mirror().site_hello()?;
        let Some(remote) = hello
            .collections
            .iter()
            .find(|c| c.collection.id == req.remote_collection)
        else {
            return Err(ApiError::invalid(
                "remoteCollection",
                "not a collection of the site server's Codex",
            ));
        };
        let remote_name = remote.collection.name.clone();
        let made = sync_run::change(&*sh, |l| {
            l.link(
                req.collection,
                &hello.server_id,
                &hello.server_name,
                req.remote_collection,
            )
            .map(|x| {
                let mut x = x.clone();
                x.remote_name = remote_name.clone();
                x
            })
        })?
        .map_err(|e| ApiError::new(ErrorCode::Conflict, e))?;
        sync_run::change(&*sh, |l| {
            if let Some(x) = l.links.iter_mut().find(|x| x.id == made.id) {
                x.remote_name = remote_name;
            }
        })?;
        let made = sync_run::links(&*sh)
            .links
            .into_iter()
            .find(|x| x.id == made.id)
            .unwrap_or(made);
        crate::codex::writer::codex_changed(&sh, &[protocol::CodexPart::Collections], None);
        Ok(sync_run::info(&*sh, &made, &hello.server_name))
    })
    .await
    .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(i) => (StatusCode::CREATED, axum::Json(i)).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn unlink(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let id = match id_of(&id) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let action = "codex.syncUnlink";
    let detail = json!({"link": id});
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = sync_run::change(&*app.codex, |l| l.unlink(id)).and_then(|x| {
        x.map(|_| ())
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such sync link"))
    });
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
            crate::codex::writer::codex_changed(
                &app.codex,
                &[protocol::CodexPart::Collections],
                None,
            );
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => Error(e).into_response(),
    }
}

async fn run(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let id = match id_of(&id) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let detail = json!({"link": id});
    if let Err(e) = at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "codex.syncRun",
        &detail,
    )
    .await
    {
        return e.into_response();
    }
    let sh = app.codex.clone();
    let name = String::new();
    let r = tokio::task::spawn_blocking(move || -> Result<protocol::SyncRun, ApiError> {
        let (channel, fp) = sh.mirror().channel()?;
        let o = sync_run::run_link(&sh, &channel, &fp, id)?;
        let link = sync_run::links(&*sh)
            .links
            .into_iter()
            .find(|l| l.id == id)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such sync link"))?;
        Ok(protocol::SyncRun {
            link: sync_run::info(&*sh, &link, &name),
            to_here: o.to_here as u32,
            to_there: o.to_there as u32,
            trashed_here: o.trashed_here as u32,
            trashed_there: o.trashed_there as u32,
            failed: o.failed,
        })
    })
    .await
    .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    match r {
        Ok(x) => axum::Json(x).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn dismiss(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let id = match id_of(&id) {
        Ok(i) => i,
        Err(r) => return *r,
    };
    let detail = json!({"link": id});
    if let Err(e) = at_least(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "codex.syncDismiss",
        &detail,
    )
    .await
    {
        return e.into_response();
    }
    let sh = app.codex.clone();
    match sync_run::change(&*sh, |l| l.dismiss(id)) {
        Ok(true) => {
            let link = sync_run::links(&*sh).links.into_iter().find(|l| l.id == id);
            crate::codex::writer::codex_changed(&sh, &[protocol::CodexPart::Collections], None);
            match link {
                Some(l) => axum::Json(sync_run::info(&*sh, &l, "")).into_response(),
                None => err(ErrorCode::NotFound, "no such sync link").into_response(),
            }
        }
        Ok(false) => err(ErrorCode::NotFound, "no such sync link").into_response(),
        Err(e) => Error(e).into_response(),
    }
}

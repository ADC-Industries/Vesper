//! Looks: create, read, update, duplicate, delete (`GET /looks` lists them, in `library.rs`);
//! masks likewise (`/masks`). Edits go through the screen configuration path
//! ([`crate::config`]). Another program's looks and masks: `POST /looks/import` (compared
//! with this server's) and `…/import/apply` ([`crate::look_import`]; the role that may import
//! packages, audited `looks.import`).

use super::screens::{configure, json_body};
use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/looks", axum::routing::post(create_look))
        .route("/looks/import", post(import_preview))
        .route("/looks/import/apply", post(import_apply))
        .route(
            "/looks/{id}",
            axum::routing::get(look)
                .put(update_look)
                .delete(delete_look),
        )
        .route("/looks/{id}/duplicate", axum::routing::post(duplicate_look))
        .route("/masks", axum::routing::get(masks_list).post(create_mask))
        .route(
            "/masks/{id}",
            axum::routing::get(mask)
                .put(update_mask)
                .delete(delete_mask),
        )
        .route("/masks/{id}/duplicate", axum::routing::post(duplicate_mask))
}

async fn masks_list(State(app): State<AppState>) -> ApiResult<Vec<protocol::MaskEntry>> {
    ok(app
        .shared
        .data()
        .masks
        .iter()
        .map(crate::config::mask_entry)
        .collect())
}

async fn mask(State(app): State<AppState>, Path(id): Path<String>) -> Result<Response, Error> {
    let id: model::MaskId = parse_id(&id, "mask id")?;
    let d = app.shared.data();
    let m = d
        .masks
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| err(ErrorCode::NotFound, format!("mask {} not found", id.0)))?;
    let e = crate::config::mask_entry(m);
    Ok(with_etag(StatusCode::OK, &e.revision.clone(), e))
}

async fn create_mask(State(app): State<AppState>, body: Bytes) -> Response {
    let body = if body.is_empty() {
        Ok(serde_json::json!({}))
    } else {
        json_body(&body)
    };
    match body {
        Ok(v) => configure(&app, ConfigOp::CreateMask(v), true).await,
        Err(e) => e.into_response(),
    }
}

async fn update_mask(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = (|| {
        Ok::<_, Error>((
            parse_id::<model::MaskId>(&id, "mask id")?,
            json_body(&body)?,
        ))
    })();
    match r {
        Ok((id, body)) => {
            let op = ConfigOp::UpdateMask {
                id,
                body,
                if_match: if_match(&headers),
            };
            configure(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

async fn duplicate_mask(
    State(app): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let r = (|| {
        let id = parse_id::<model::MaskId>(&id, "mask id")?;
        let req: protocol::DuplicateLook = if body.is_empty() {
            Default::default()
        } else {
            parse_body(&body)?
        };
        Ok::<_, Error>((id, req))
    })();
    match r {
        Ok((id, req)) => {
            let op = ConfigOp::DuplicateMask { id, name: req.name };
            configure(&app, op, true).await
        }
        Err(e) => e.into_response(),
    }
}

async fn delete_mask(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let detach = q.as_deref().is_some_and(|q| {
        q.split('&')
            .any(|kv| kv == "detach=true" || kv == "detach=1")
    });
    match parse_id::<model::MaskId>(&id, "mask id") {
        Ok(id) => {
            let op = ConfigOp::DeleteMask {
                id,
                if_match: if_match(&headers),
                detach,
            };
            configure(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

async fn look(State(app): State<AppState>, Path(id): Path<String>) -> Result<Response, Error> {
    let id: model::LookId = parse_id(&id, "look id")?;
    let d = app.shared.data();
    let l = d
        .looks
        .iter()
        .find(|l| l.id == id)
        .ok_or_else(|| err(ErrorCode::NotFound, format!("look {} not found", id.0)))?;
    let e = crate::config::look_entry(l);
    Ok(with_etag(StatusCode::OK, &e.revision.clone(), e))
}

async fn create_look(State(app): State<AppState>, body: Bytes) -> Response {
    let body = if body.is_empty() {
        Ok(serde_json::json!({}))
    } else {
        json_body(&body)
    };
    match body {
        Ok(v) => configure(&app, ConfigOp::CreateLook(v), true).await,
        Err(e) => e.into_response(),
    }
}

async fn update_look(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = (|| {
        Ok::<_, Error>((
            parse_id::<model::LookId>(&id, "look id")?,
            json_body(&body)?,
        ))
    })();
    match r {
        Ok((id, body)) => {
            let op = ConfigOp::UpdateLook {
                id,
                body,
                if_match: if_match(&headers),
            };
            configure(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

async fn duplicate_look(
    State(app): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let r = (|| {
        let id = parse_id::<model::LookId>(&id, "look id")?;
        let req: protocol::DuplicateLook = if body.is_empty() {
            Default::default()
        } else {
            parse_body(&body)?
        };
        Ok::<_, Error>((id, req))
    })();
    match r {
        Ok((id, req)) => {
            let op = ConfigOp::DuplicateLook { id, name: req.name };
            configure(&app, op, true).await
        }
        Err(e) => e.into_response(),
    }
}

async fn delete_look(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match parse_id::<model::LookId>(&id, "look id") {
        Ok(id) => {
            let op = ConfigOp::DeleteLook {
                id,
                if_match: if_match(&headers),
            };
            configure(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

/// The caller may import looks here: the least role that may import packages (operators by
/// default; the site's admin chooses). Those settings are the site's Codex's: a show box asks
/// the box holding it ([`host_import_role`]).
async fn importer(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    action: &str,
    detail: &serde_json::Value,
) -> Result<crate::site::Actor, Error> {
    let role = if app.shared.codex().config.role == model::CodexRole::Client {
        host_import_role(app).await
    } else {
        app.shared.codex_writer.package_settings(&app.codex).import
    };
    crate::codex::api::at_least(app, access, peer, role, action, detail).await
}

/// On a show box: the import role of the Codex box's package settings (`GET
/// /codex/package-settings` forwarded there; the box keeps none of its own). The Codex box
/// can't be reached (or answers otherwise): admins only, until it can.
async fn host_import_role(app: &AppState) -> protocol::SiteRole {
    let req = axum::http::Request::get(format!("{}/codex/package-settings", protocol::API_PREFIX))
        .extension(Access::Local)
        .body(axum::body::Body::empty());
    let Ok(req) = req else {
        return protocol::SiteRole::Admin;
    };
    let r = crate::codex::write_through::forward(&app.codex, req).await;
    if !r.status().is_success() {
        tracing::info!(
            "the Codex box's package settings: answered {}; looks import for admins only",
            r.status()
        );
        return protocol::SiteRole::Admin;
    }
    match axum::body::to_bytes(r.into_body(), 64 * 1024).await {
        Ok(b) => serde_json::from_slice::<protocol::PackageSettings>(&b)
            .map(|s| s.import)
            .unwrap_or(protocol::SiteRole::Admin),
        Err(_) => protocol::SiteRole::Admin,
    }
}

async fn import_preview(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::LookImport = match parse_body(&body) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = importer(
        &app,
        &access,
        peer,
        "looks.importPreview",
        &serde_json::json!({}),
    )
    .await
    {
        return e.into_response();
    }
    axum::Json(crate::look_import::preview(&app.shared.data(), &req)).into_response()
}

async fn import_apply(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::LookImport = match parse_body(&body) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    let action = "looks.import";
    let detail = serde_json::json!({"looks": req.looks.len(), "masks": req.masks.len(), "audioInputs": req.audio_inputs.len()});
    let actor = match importer(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = app
        .show
        .configure(ConfigOp::ImportLooks(Box::new(req)))
        .await;
    let (detail, error) = match &r {
        Ok(ConfigResult::LooksImported(i)) => (
            serde_json::json!({"added": i.added, "replaced": i.replaced, "keptBoth": i.kept_both, "skipped": i.skipped.len()}),
            None,
        ),
        Ok(_) => (detail, None),
        Err(e) => (detail, Some(e.error.message.clone())),
    };
    crate::codex::api::audit(&app, &actor, action, detail, error).await;
    match r {
        Ok(r) => super::screens::config_response(r, false),
        Err(e) => e.into_response(),
    }
}

//! Vesper packages (`/api/v1/codex/packages`, `/api/v1/codex/package-imports`,
//! [`crate::codex::package`]): a collection or a playlist with its media in one file. On the
//! Codex box only (a show box answers `409 codexElsewhere`). Making a collection's package
//! (audited `codex.package`) and importing a package (audited `codex.packageUpload`,
//! `codex.packageImport`) need the least site role in `PackageSettings` (operators by default;
//! the site's admin chooses, audited `codex.packageSettings`); a playlist's package, or one of
//! picked items (Open from), any paired client's. A refusal for the import role names the role needed.
//!
//! | Route | |
//! |---|---|
//! | `GET`, `PUT /codex/package-settings` | `PackageSettings` (any paired client); `UpdatePackageSettings` (admins) → `PackageSettings` |
//! | `POST /codex/packages` | `CreatePackage` → `201 PackageInfo` |
//! | `GET /codex/packages/{id}/file` | the file (a download; kept an hour) |
//! | `POST /codex/package-imports` | the file as the body → `201 PackagePreview` |
//! | `GET /codex/package-imports/{id}?collection=` | `PackagePreview` against that collection |
//! | `DELETE /codex/package-imports/{id}` | `204` |
//! | `POST /codex/package-imports/{id}/apply` | `ApplyPackage` (the collision choices) → `PackageImported` |
//! | `POST /codex/media/have` | `MediaHave` → `MediaHad` (the import role): the media files the library has, for Send to |
//! | `GET /codex/import-sources?collection=` | `ImportSources`: the other programs' libraries imported into the collection (Import ▸ ProPresenter Library…) |

use crate::api::{AppState, Error, err, parse_body};
use crate::auth::Access;
use crate::codex::api::{admin, at_least, audit};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use protocol::ErrorCode;
use serde_json::json;
use std::net::SocketAddr;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/package-settings", get(settings).put(put_settings))
        .route("/codex/packages", post(create))
        .route("/codex/packages/{id}/file", get(file))
        .route(
            "/codex/package-imports",
            post(upload).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route(
            "/codex/package-imports/{id}",
            get(preview).delete(drop_upload),
        )
        .route("/codex/package-imports/{id}/apply", post(apply))
        .route("/codex/media/have", post(media_have))
        .route("/codex/import-sources", get(import_sources))
}

/// `GET /codex/import-sources?collection=`: the other programs' libraries imported into a
/// collection (any paired client).
async fn import_sources(
    State(app): State<AppState>,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let collection = match collection_query(q.as_deref()) {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    match crate::codex::package::import_sources(&app.codex, collection) {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

/// `?collection=<id>` (none or empty: `None`; `400` with `field` when it isn't an ID).
fn collection_query(q: Option<&str>) -> Result<Option<model::CollectionId>, Error> {
    let collection = q.and_then(|q| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix("collection="))
            .map(str::to_string)
    });
    match collection.filter(|c| !c.is_empty()) {
        Some(c) => match c.parse::<uuid::Uuid>() {
            Ok(u) => Ok(Some(model::CollectionId(u))),
            Err(_) => Err(Error(protocol::ApiError::invalid(
                "collection",
                format!("{c:?} is not a collection ID"),
            ))),
        },
        None => Ok(None),
    }
}

async fn settings(State(app): State<AppState>) -> Response {
    axum::Json(app.shared.codex_writer.package_settings(&app.codex)).into_response()
}

async fn put_settings(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let action = "codex.packageSettings";
    let req: protocol::UpdatePackageSettings = match parse_body(&body) {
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
        .set_package_settings(&app.codex, req)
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

/// The least role importing a package needs now.
fn import_role(app: &AppState) -> protocol::SiteRole {
    app.shared.codex_writer.package_settings(&app.codex).import
}

/// The caller may import packages here (the role the package settings name); a refusal of a
/// signed-in user names the role needed ("Importing packages on this Codex needs the
/// operator role (you are a site viewer)").
async fn importer(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    action: &str,
    detail: &serde_json::Value,
) -> Result<crate::site::Actor, Error> {
    let role = import_role(app);
    at_least(app, access, peer, role, action, detail)
        .await
        .map_err(|Error(mut e)| {
            if let Some(you) = e.message.strip_prefix("a site ")
                && let Some(you) = you.strip_suffix(" may not do this")
            {
                let need = match role {
                    protocol::SiteRole::Admin => "admin",
                    _ => "operator",
                };
                e.message = format!(
                    "Importing packages on this Codex needs the {need} role (you are a site {you})"
                );
            }
            Error(e)
        })
}

async fn media_have(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::MediaHave = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = importer(&app, &access, peer, "codex.mediaHave", &json!({})).await {
        return e.into_response();
    }
    match crate::codex::package::media_have(&app.codex, &req) {
        Ok(h) => axum::Json(h).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn create(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let req: protocol::CreatePackage = if body.iter().all(u8::is_ascii_whitespace) {
        protocol::CreatePackage::default()
    } else {
        match parse_body(&body) {
            Ok(b) => b,
            Err(e) => return e.into_response(),
        }
    };
    let action = "codex.package";
    let detail =
        json!({"collection": req.collection, "playlist": req.playlist, "items": req.items.len()});
    // A whole collection needs the role the settings name; a playlist or picked items (Open
    // from) anyone's who can read them.
    let actor = if req.playlist.is_none() && req.items.is_empty() {
        let role = app.shared.codex_writer.package_settings(&app.codex).backup;
        match at_least(&app, &access, peer, role, action, &detail).await {
            Ok(a) => Some(a),
            Err(e) => return e.into_response(),
        }
    } else {
        None
    };
    let r = crate::codex::package::create(&app.codex, req).await;
    if let Some(actor) = actor {
        let detail = match &r {
            Ok(i) => json!({
                "collection": i.manifest.source.id,
                "documents": i.manifest.documents.len(),
                "media": i.manifest.media.len(),
                "bytes": i.size,
            }),
            Err(_) => detail,
        };
        audit(
            &app,
            &actor,
            action,
            detail,
            r.as_ref().err().map(|e| e.message.clone()),
        )
        .await;
    }
    match r {
        Ok(i) => (StatusCode::CREATED, axum::Json(i)).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn file(State(app): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let (path, name) = match crate::codex::package::file(&app.codex, &id) {
        Ok(f) => f,
        Err(e) => return Error(e).into_response(),
    };
    // ServeFile answers Range requests (a download that broke off resumes).
    use tower::ServiceExt;
    match tower_http::services::ServeFile::new(path)
        .oneshot(req)
        .await
    {
        Ok(r) => {
            let mut r = r.map(Body::new);
            let ascii: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_graphic() || c == ' ' {
                        c
                    } else {
                        '_'
                    }
                })
                .filter(|c| *c != '"' && *c != '\\')
                .collect();
            if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{ascii}\"")) {
                r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            );
            r
        }
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn upload(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    let action = "codex.packageUpload";
    let length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let actor = match importer(&app, &access, peer, action, &json!({})).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let r = crate::codex::package::upload(&app.codex, body, length).await;
    let detail = match &r {
        Ok(p) => {
            json!({"import": p.id, "kind": p.manifest.kind, "documents": p.manifest.documents.len(), "media": p.manifest.media.len()})
        }
        Err(_) => json!({}),
    };
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    match r {
        Ok(p) => (StatusCode::CREATED, axum::Json(p)).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn preview(
    State(app): State<AppState>,
    Path(id): Path<String>,
    axum::extract::RawQuery(q): axum::extract::RawQuery,
) -> Response {
    let collection = match collection_query(q.as_deref()) {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    match crate::codex::package::preview(&app.codex, &id, collection).await {
        Ok(p) => axum::Json(p).into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn drop_upload(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = importer(
        &app,
        &access,
        peer,
        "codex.packageDrop",
        &json!({"import": id}),
    )
    .await
    {
        return e.into_response();
    }
    match crate::codex::package::drop_upload(&app.codex, &id) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => Error(e).into_response(),
    }
}

async fn apply(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let req: protocol::ApplyPackage = if body.iter().all(u8::is_ascii_whitespace) {
        protocol::ApplyPackage::default()
    } else {
        match parse_body(&body) {
            Ok(b) => b,
            Err(e) => return e.into_response(),
        }
    };
    let action = "codex.packageImport";
    let detail = json!({"import": id, "collection": req.collection,
        "decisions": req.decisions.len(), "conflicts": req.conflicts, "sameName": req.same_name});
    let actor = match importer(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let by = crate::api::change_by(&app.shared);
    let r = crate::codex::package::apply(&app.codex, &app.show, &id, req, by).await;
    let detail = match &r {
        Ok(i) => {
            json!({"import": id, "collection": i.collection, "created": i.created, "added": i.added, "replaced": i.replaced, "updated": i.updated, "keptBoth": i.kept_both, "media": i.media})
        }
        Err(_) => detail,
    };
    audit(
        &app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.error.message.clone()),
    )
    .await;
    match r {
        Ok(i) => axum::Json(i).into_response(),
        Err(e) => e.into_response(),
    }
}

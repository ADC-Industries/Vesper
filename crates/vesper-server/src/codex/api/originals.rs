//! An imported presentation's original file (the `.pptx` it came from, kept in the media
//! library by [`crate::codex::pptx`]), merged into the Codex's routes. On a show box both
//! answer `409 codexElsewhere` ([`crate::codex::write_through`]): the file is on the box
//! hosting the library. Where it stands on a box: `GET /presentations/{id}/original`
//! (`crate::api`, every box).
//!
//! | Route | |
//! |---|---|
//! | `GET /codex/collections/{c}/presentations/{p}/original` | the file (any paired client), as a download |
//! | `DELETE /codex/collections/{c}/presentations/{p}/original` | the presentation no longer keeps it; its library item into the library's trash unless another document names it (admins, audited) → `OriginalRemoved` |

use super::*;
use crate::content::ContentOp;
use model::{OriginalFile, PresentationId};
use protocol::OriginalRemoved;

/// The routes, merged into the Codex's.
pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/codex/collections/{c}/presentations/{p}/original",
        get(download).delete(remove),
    )
}

/// The collection and the presentation named in the path, and the original it keeps.
fn original_of(
    app: &AppState,
    c: &str,
    p: &str,
) -> Result<(CollectionId, PresentationId, OriginalFile), Error> {
    let collection = parse_collection(c)?;
    let presentation: PresentationId = p.parse().map_err(|_| {
        err(
            ErrorCode::BadRequest,
            format!("presentation id {p:?} is not a UUID"),
        )
    })?;
    let content = app.shared.collection_content(collection).ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("collection {} is not in the Codex", collection.0),
        )
    })?;
    let doc = content.presentation(presentation).ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("presentation {} not found", presentation.0),
        )
    })?;
    let file = doc.original_file.clone().ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            "this presentation keeps no original file",
        )
    })?;
    Ok((collection, presentation, file))
}

/// The type a download of `name` says.
fn content_type(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppsx" => "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
        "potx" => "application/vnd.openxmlformats-officedocument.presentationml.template",
        "pptm" => "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
        "ppsm" => "application/vnd.ms-powerpoint.slideshow.macroEnabled.12",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// `GET …/original`: the file, streamed from the media library, named as when imported.
async fn download(State(app): State<AppState>, Path((c, p)): Path<(String, String)>) -> Response {
    let (_, _, file) = match original_of(&app, &c, &p) {
        Ok(x) => x,
        Err(e) => return e.into_response(),
    };
    // (The library's map: an item not on this box, or no longer in the library, is said so.)
    let path = match app.shared.library.resolve(&file.item) {
        Ok(p) => p,
        Err(_) if app.shared.library.copying(&file.item) => {
            app.shared
                .library
                .bring_first(std::slice::from_ref(&file.item));
            return err(
                ErrorCode::Conflict,
                format!(
                    "the original file “{}” isn't on this server now. It is on its way back: try again in a minute",
                    file.name
                ),
            )
            .into_response();
        }
        Err(why) => {
            return err(
                ErrorCode::Conflict,
                format!("the original file “{}” can't be read: {why}", file.name),
            )
            .into_response();
        }
    };
    use tower::ServiceExt;
    let res = match tower_http::services::ServeFile::new(&path)
        .oneshot(axum::extract::Request::new(axum::body::Body::empty()))
        .await
    {
        Ok(r) => r,
        Err(e) => return err(ErrorCode::Internal, e.to_string()).into_response(),
    };
    if !res.status().is_success() {
        return err(
            ErrorCode::Conflict,
            format!(
                "the original file “{}” is not on this box any more",
                file.name
            ),
        )
        .into_response();
    }
    let (mut parts, body) = res.into_parts();
    parts.headers.remove(axum::http::header::LAST_MODIFIED);
    for (k, v) in crate::api::download_headers(content_type(&file.name), &file.name) {
        parts.headers.insert(k, v);
    }
    Response::from_parts(parts, axum::body::Body::new(body))
}

/// `DELETE …/original` (admins): the presentation forgets it (a content edit through the
/// writer, on that collection), then its library item goes into the library's trash unless a
/// document still names it.
async fn remove(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((c, p)): Path<(String, String)>,
) -> Response {
    let action = "codex.removeOriginal";
    let (collection, presentation, file) = match original_of(&app, &c, &p) {
        Ok(x) => x,
        Err(e) => return e.into_response(),
    };
    let detail = json!({
        "collection": collection,
        "presentation": presentation,
        "item": file.item,
        "name": file.name,
    });
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = crate::codex::writer::writable(&app.codex) {
        return Error(e).into_response();
    }
    let by = crate::api::change_by(&app.shared);
    let fwd = crate::api::Forwarded {
        access,
        machine: app.shared.auth.identity().id.to_string(),
        collection,
    };
    let edited = crate::api::as_forwarded(
        fwd,
        crate::codex::server::content(
            &app.shared,
            &app.show,
            ContentOp::RemoveOriginal(presentation),
            None,
            by,
        ),
    )
    .await;
    if let Err(e) = edited {
        audit(&app, &actor, action, detail, Some(e.error.message.clone())).await;
        return e.into_response();
    }
    let who = match &actor.user {
        Some(u) if actor.signed_in => format!("{} ({u})", actor.client),
        _ => actor.client.clone(),
    };
    let deleted = app
        .shared
        .codex_writer
        .delete_unused_item(&app.codex, &file.item, &who)
        .await;
    match deleted {
        Ok(deleted) => {
            let mut detail = detail;
            detail["deleted"] = json!(deleted);
            audit(&app, &actor, action, detail, None).await;
            tracing::info!(presentation = %presentation.0, item = %file.item, deleted, "Codex: a presentation's original file removed");
            axum::Json(OriginalRemoved {
                presentation,
                deleted,
            })
            .into_response()
        }
        Err(e) => {
            // The presentation forgot it; the library kept the file (it stays unused there).
            let why = format!(
                "the presentation no longer keeps it, but the media library refused to delete it: {e}"
            );
            audit(&app, &actor, action, detail, Some(why.clone())).await;
            err(ErrorCode::Conflict, why).into_response()
        }
    }
}

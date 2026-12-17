//! `/transept/scenes/{id}/thumbnail` and `/transept/multiview`: Transept's scene thumbnails
//! drawn by the engine and the multiview's layout chosen ([`crate::transept`]'s `thumbs` and
//! `multiview`; capability `transeptThumbs`). Thumbnails: any paired client (a `token` in the
//! query for an `<img>`). The layout: admins, audited (`transept.multiview`).
//!
//! | Route | |
//! |---|---|
//! | `GET  /transept/scenes/{id}/thumbnail` | the scene's picture, JPEG 320 wide; `ETag`, `304` on `If-None-Match`; `404` no such scene, `409` the engine isn't running |
//! | `PUT  /transept/multiview` | `PutMultiviewLayout {layout}` (admins) → `TranseptStatus` |

use super::transept::{Who, run};
use super::*;
use protocol::{PutMultiviewLayout, TranseptStatus};
use serde_json::json;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/scenes/{id}/thumbnail", get(thumbnail))
        .route("/transept/multiview", axum::routing::put(put_layout))
}

async fn thumbnail(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    let t = app.shared.transept.clone();
    let thumb = tokio::task::spawn_blocking(move || t.scene_thumbnail(&id))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
        .map_err(Error)?;
    let cache = [
        (
            header::ETAG,
            HeaderValue::from_str(&thumb.etag).unwrap_or(HeaderValue::from_static("\"\"")),
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
    ];
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == thumb.etag));
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, cache).into_response());
    }
    Ok((
        cache,
        [(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"))],
        Body::from(thumb.jpeg.as_ref().clone()),
    )
        .into_response())
}

async fn put_layout(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStatus> {
    let b: PutMultiviewLayout = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.multiview",
        json!(b),
        true,
        move |t, _| t.set_multiview_layout(b.layout),
    )
    .await?;
    ok(r)
}

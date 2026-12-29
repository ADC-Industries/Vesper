//! `/transept/scenes/{id}/thumbnail` and `/transept/multiview`: Transept's scene thumbnails
//! drawn by the engine and the multiview's layout chosen ([`crate::transept`]'s `thumbs` and
//! `multiview`; capability `transeptThumbs`). Thumbnails: any paired client (a `token` in the
//! query for an `<img>`). The layout: admins, audited (`transept.multiview`).
//!
//! | Route | |
//! |---|---|
//! | `GET  /transept/scenes/{id}/thumbnail` | the scene's picture, JPEG 320 wide; `ETag`, `304` on `If-None-Match`; `404` no such scene, `409` the engine isn't running |
//! | `PUT  /transept/multiview` | `PutMultiviewLayout {layout}` (admins) → `TranseptStatus` |

use super::*;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, header};
use protocol::{PutMultiviewLayout, TranseptStatus};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/scenes/{id}/thumbnail", get(thumbnail))
        .route("/transept/multiview", put(put_layout))
}

async fn thumbnail(
    State(api): State<Api>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    let thumb = api.call(move |s| s.transept.scene_thumbnail(&id)).await?;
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

async fn put_layout(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStatus> {
    let b: PutMultiviewLayout = parse_body(&body)?;
    api.run(move |s| s.transept.set_multiview_layout(b.layout))
        .await
}

//! Live network video sources (see [`crate::live_sources`]): the list and bin thumbnails.

use super::*;
use crate::wire::{Ask, Jpeg, Sources};
use protocol::LiveSourceList;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sources", get(sources))
        .route("/sources/thumbnail", get(source_thumbnail))
}

async fn sources(State(app): State<AppState>) -> ApiResult<LiveSourceList> {
    if app.shared.display.is_off() {
        // (The screens look for them: none are looked for.)
        return ok(LiveSourceList::default());
    }
    let now: Sources = app.shared.display.ask(Ask::Sources).await?;
    ok(LiveSourceList { sources: now.list })
}

#[derive(serde::Deserialize)]
struct ThumbQuery {
    source: String,
    #[serde(default)]
    w: Option<u32>,
}

/// `GET /sources/thumbnail?source=…&w=…`: the newest picture of a source as JPEG (`204` while
/// a thumbnail receiver is still connecting).
async fn source_thumbnail(
    State(app): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<ThumbQuery>,
) -> Result<Response, Error> {
    if q.source.trim().is_empty() {
        return Err(err(ErrorCode::BadRequest, "give `source`"));
    }
    let width = q.w.unwrap_or(320).clamp(16, 640);
    let ask = Ask::SourcePicture {
        source: q.source.trim().to_string(),
        width,
    };
    let jpeg: Option<Jpeg> = app.shared.display.ask(ask).await?;
    Ok(match jpeg {
        Some(j) => (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            Body::from(j.0),
        )
            .into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

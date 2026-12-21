//! Preview copies' routes ([`crate::codex::previews`]): small copies of the library's videos for
//! looking at them (Oriel's Library); outputs always play the originals.
//!
//! | Route | Does |
//! |---|---|
//! | `GET /codex/previews` | `PreviewCopies`: the setting, the maker's state, the copies' space |
//! | `PUT /codex/previews` | `UpdatePreviewCopies {on}` (admins, audited) → `PreviewCopies` |
//! | `GET`, `HEAD /codex/library/{id}/preview` | item `id`'s preview copy, `video/mp4` with byte ranges (IDN's `proxy::file_answer`: without a `Range` the whole file, `200`; with one `206`, at most 8 MiB an answer; `416`; `404` while it has none) |
//!
//! On a show box the settings answer `409 codexElsewhere` ([`crate::codex::write_through`]);
//! a copy is fetched from the Codex's library at the first `GET` (a `HEAD` before it is
//! answered from the library's word on the item, fetching nothing).

use super::*;
use protocol::UpdatePreviewCopies;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/previews", get(status).put(set))
        // `get` answers `HEAD` too (axum drops the body; IDN's answer says the length).
        .route("/codex/library/{id}/preview", get(copy))
}

/// `GET /codex/previews` (any paired client).
async fn status(State(app): State<AppState>) -> Response {
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::previews::status(&*sh)).await {
        Ok(Some(p)) => axum::Json(p).into_response(),
        Ok(None) => err(
            ErrorCode::Unavailable,
            app.shared
                .library
                .problem()
                .unwrap_or_else(|| "the media library isn't open on this box".into()),
        )
        .into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

/// `PUT /codex/previews` (the site's admins).
async fn set(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let body: UpdatePreviewCopies = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.previewCopies";
    let detail = json!({ "on": body.on });
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let r = match tokio::task::spawn_blocking(move || crate::codex::previews::set(&*sh, body.on))
        .await
    {
        Ok(r) => r,
        Err(e) => Err(e.to_string()),
    };
    audit(&app, &actor, action, detail, r.as_ref().err().cloned()).await;
    match r {
        Ok(p) => {
            // Everyone's Codex status shows the new state.
            let _ = app.shared.events.send(std::sync::Arc::new(
                protocol::ServerMessage::CodexChanged {
                    parts: vec![protocol::CodexPart::Status],
                    collection: None,
                },
            ));
            axum::Json(p).into_response()
        }
        Err(e) => err(ErrorCode::Unavailable, e).into_response(),
    }
}

/// `GET`/`HEAD /codex/library/{id}/preview` (any paired client; a `<video>` sends its token in
/// the query): the copy with byte ranges. A show box fetches a copy for a `GET` only.
async fn copy(State(app): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    use crate::codex::previews::{Found, NoCopy};
    let method = req.method().as_str().to_string();
    let head = *req.method() == axum::http::Method::HEAD;
    let range = req
        .headers()
        .get(axum::http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let sh = app.codex.clone();
    let answer = tokio::task::spawn_blocking(move || {
        Ok::<_, NoCopy>(match crate::codex::previews::copy(&*sh, &id, head)? {
            Found::Here(path) => from_idn(idn_library::proxy::file_answer(
                &method,
                range.as_deref(),
                &path,
                "video/mp4",
                idn_library::proxy::CHUNK,
            )),
            Found::AtCodex(len) => head_at_codex(len),
        })
    })
    .await;
    match answer {
        Ok(Ok(a)) => a,
        Ok(Err(NoCopy::None(why))) => err(ErrorCode::NotFound, why).into_response(),
        Ok(Err(NoCopy::Unavailable(why))) => err(ErrorCode::Unavailable, why).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

/// A show box's `HEAD` of a copy it hasn't fetched, answered from the Codex's library's word:
/// there, `len` bytes, ranges taken (as IDN's answer for a file says).
fn head_at_codex(len: u64) -> Response {
    use axum::http::{HeaderValue, header};
    let mut r = Response::new(axum::body::Body::empty());
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// IDN's web answer (`idn_web::Response`: a status line such as `206 Partial Content`, its
/// content type, headers, body, and for a `HEAD` the length a `GET` would have) as axum's.
pub(crate) fn from_idn(a: idn_web::Response) -> Response {
    use axum::http::{HeaderName, HeaderValue, header};
    let code = a
        .status
        .split_whitespace()
        .next()
        .and_then(|c| c.parse::<u16>().ok())
        .and_then(|c| StatusCode::from_u16(c).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    // A `HEAD`'s answer says the length a `GET`'s body would have (and carries none); a `GET`'s
    // length is its body's.
    let head_len = a.length.filter(|_| a.body.is_empty());
    let mut r = Response::new(axum::body::Body::from(a.body));
    *r.status_mut() = code;
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(a.ctype) {
        h.insert(header::CONTENT_TYPE, v);
    }
    for (k, v) in &a.headers {
        if let (Ok(k), Ok(v)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            h.insert(k, v);
        }
    }
    if let Some(len) = head_len {
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    } else {
        h.remove(header::CONTENT_LENGTH);
    }
    // A copy is made again under the same item when its file or the settings change.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

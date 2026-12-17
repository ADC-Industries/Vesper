//! Sharing media between campuses ([`crate::codex::campuses`]):
//!
//! | Route | Does |
//! |---|---|
//! | `GET /codex/library/sharing` | `LibrarySharing`: the settings, the shared collections' state, collections other campuses offer (any paired client: nothing in it is secret, and Oriel polls it while Settings ▸ Campuses is open) |
//! | `PUT /codex/library/sharing` | `LibrarySharingSettings` (admins, audited) → `LibrarySharing` |
//! | `POST /codex/library/sharing/attach` | `AttachSharedSet` (admins, audited) → `LibrarySharing` |
//! | `GET /codex/library/ready?playlist=` / `?collection=` | `MediaReadiness`: per box, how many of the media are here (any paired client) |
//! | `POST /codex/library/fetch` | `FetchMedia` → `FetchStarted`: copies them now, in the background (operators; a refusal audited) |
//! | `POST /codex/library/pin` | `PinMedia` → `PinnedMedia`: items pinned by hand on the Codex box, or no longer (operators; a refusal audited) |

use super::*;
use protocol::{AttachSharedSet, FetchMedia, LibrarySharingSettings, PinMedia};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/codex/library/sharing", get(sharing).put(set_sharing))
        .route("/codex/library/sharing/attach", post(attach))
        .route("/codex/library/ready", get(ready))
        .route("/codex/library/fetch", post(fetch))
        .route("/codex/library/pin", post(pin))
}

fn refusal((field, why): (String, String)) -> Response {
    if field.is_empty() {
        err(ErrorCode::Internal, why).into_response()
    } else {
        Error(protocol::ApiError::invalid(&field, why)).into_response()
    }
}

/// `GET /codex/library/sharing` (any paired client; changing it is the admins').
async fn sharing(State(app): State<AppState>) -> Response {
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::campuses::sharing_status(&*sh)).await {
        Ok(s) => axum::Json(s).into_response(),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn set_sharing(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let body: LibrarySharingSettings = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.setLibrarySharing";
    let detail = serde_json::to_value(&body).unwrap_or_default();
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    let r =
        tokio::task::spawn_blocking(move || crate::codex::campuses::set_sharing(&*sh, body)).await;
    match r {
        Ok(Ok(s)) => {
            audit(&app, &actor, action, detail, None).await;
            axum::Json(s).into_response()
        }
        Ok(Err(e)) => {
            audit(&app, &actor, action, detail, Some(e.1.clone())).await;
            refusal(e)
        }
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn attach(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    use crate::codex::campuses::AttachRefusal;
    let body: AttachSharedSet = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let action = "codex.attachSharedCollection";
    let detail = serde_json::to_value(&body).unwrap_or_default();
    let actor = match admin(&app, &access, peer, action, &detail).await {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let sh = app.codex.clone();
    match crate::codex::campuses::attach(&sh, body).await {
        Ok(c) => {
            let mut d = detail.clone();
            d["attachedTo"] = json!(c.to_string());
            audit(&app, &actor, action, d, None).await;
            let sh = app.codex.clone();
            match tokio::task::spawn_blocking(move || crate::codex::campuses::sharing_status(&*sh))
                .await
            {
                Ok(s) => axum::Json(s).into_response(),
                Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
            }
        }
        Err(e) => {
            let (code, why) = match e {
                AttachRefusal::NotFound(w) => (ErrorCode::NotFound, w),
                AttachRefusal::Conflict(w) => (ErrorCode::Conflict, w),
                AttachRefusal::Failed(w) => (ErrorCode::Internal, w),
            };
            audit(&app, &actor, action, detail, Some(why.clone())).await;
            err(code, why).into_response()
        }
    }
}

async fn ready(
    State(app): State<AppState>,
    query: Result<
        axum::extract::Query<std::collections::HashMap<String, String>>,
        axum::extract::rejection::QueryRejection,
    >,
) -> Response {
    let Ok(axum::extract::Query(mut q)) = query else {
        return err(ErrorCode::BadRequest, "the query string can't be read").into_response();
    };
    let playlist = q.remove("playlist").filter(|p| !p.is_empty());
    let collection = match q.remove("collection").filter(|c| !c.is_empty()) {
        None => None,
        Some(c) => match parse_collection(&c) {
            Ok(c) => Some(c),
            Err(e) => return e.into_response(),
        },
    };
    let sh = app.codex.clone();
    let r = tokio::task::spawn_blocking(move || {
        crate::codex::campuses::readiness(&*sh, playlist.as_deref(), collection)
    })
    .await;
    match r {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => refusal(e),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn fetch(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let body: FetchMedia = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = serde_json::to_value(&body).unwrap_or_default();
    if let Err(e) = at_least(
        &app,
        &access,
        peer,
        protocol::SiteRole::Operator,
        "codex.fetchMedia",
        &detail,
    )
    .await
    {
        return e.into_response();
    }
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::campuses::fetch(&*sh, &body)).await {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => refusal(e),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

async fn pin(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let body: PinMedia = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = serde_json::to_value(&body).unwrap_or_default();
    if let Err(e) = at_least(
        &app,
        &access,
        peer,
        protocol::SiteRole::Operator,
        "codex.pinMedia",
        &detail,
    )
    .await
    {
        return e.into_response();
    }
    let sh = app.codex.clone();
    match tokio::task::spawn_blocking(move || crate::codex::campuses::pin(&*sh, &body)).await {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => refusal(e),
        Err(e) => err(ErrorCode::Internal, e.to_string()).into_response(),
    }
}

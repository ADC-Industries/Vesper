//! `/transept/streams…`, `/transept/recording…`: Vesper Transept's streams and recording
//! ([`crate::transept_streams`]). Reads: any paired client. Going live, stopping, recording,
//! pausing: operators. Destinations (with their stream keys) and the recording settings:
//! admins. Every change and refusal is audited (`transept.stream.*`, `transept.recording.*`),
//! never with a key or URL: a destination's audit entry carries its name and service only.
//!
//! | Route | |
//! |---|---|
//! | `GET  /transept/streams` | `TranseptStreamsSettings`: destinations (keys never shown), recording settings, the recordings folder, the encoder |
//! | `GET  /transept/streams/status` | `TranseptStreamsStatus`: live streams, the recording, the disk, alerts |
//! | `POST /transept/streams/destinations` | `PutTranseptDestination` (admins) → `201 TranseptDestination` |
//! | `PUT/DELETE /transept/streams/destinations/{id}` | (admins) → `TranseptDestination` / `204`; `409` while it is live |
//! | `POST /transept/streams/live` | optional `TranseptGoLive {destinations?}` (operators): absent, every selected destination → `TranseptStreamsStatus` |
//! | `POST /transept/streams/stop` | optional `TranseptGoLive {destinations?}` (operators): absent, every live one → `TranseptStreamsStatus` |
//! | `PUT  /transept/recording/settings` | `TranseptRecordingSettings` (admins) → `TranseptStreamsSettings` |
//! | `POST /transept/recording/start`, `…/stop` | (operators) → `TranseptStreamsStatus`; start: `409` already recording or Transept off, `507` too little free space |
//! | `POST /transept/recording/pause` | `TranseptPause {paused}` (operators) → `TranseptStreamsStatus` |
//! | `GET  /transept/recordings` | `TranseptRecordingFile[]`: the recordings folder's files, newest first |

use super::*;
use crate::transept_streams::TranseptStreams;
use protocol::{
    PutTranseptDestination, SiteRole, TranseptDestination, TranseptGoLive, TranseptPause,
    TranseptRecordingFile, TranseptRecordingSettings, TranseptStreamsSettings,
    TranseptStreamsStatus,
};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/streams", get(settings))
        .route("/transept/streams/status", get(status))
        .route("/transept/streams/destinations", post(add_destination))
        .route(
            "/transept/streams/destinations/{id}",
            axum::routing::put(put_destination).delete(delete_destination),
        )
        .route("/transept/streams/live", post(go_live))
        .route("/transept/streams/stop", post(stop_streams))
        .route(
            "/transept/recording/settings",
            axum::routing::put(put_recording),
        )
        .route("/transept/recording/start", post(start_recording))
        .route("/transept/recording/stop", post(stop_recording))
        .route("/transept/recording/pause", post(pause_recording))
        .route("/transept/recordings", get(recordings))
}

/// Checks the role (a refusal is audited), runs `f` off the async threads and audits the
/// outcome.
async fn run<T: Send + 'static>(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    role: SiteRole,
    action: &str,
    detail: Value,
    f: impl FnOnce(&TranseptStreams) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    let actor = crate::codex::api::at_least(app, access, peer, role, action, &detail).await?;
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || f(&sh.transept_streams))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    crate::codex::api::audit(
        app,
        &actor,
        action,
        detail,
        r.as_ref().err().map(|e| e.message.clone()),
    )
    .await;
    r.map_err(Error)
}

/// A body that may be empty (`{}` then).
fn optional_body<T: serde::de::DeserializeOwned + Default>(body: &Bytes) -> Result<T, Error> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        parse_body(body)
    }
}

/// What a destination's audit entry says: never its URL or key.
fn destination_detail(id: &str, b: &PutTranseptDestination) -> Value {
    json!({"id": id, "name": b.name, "service": b.service, "keyChanged": b.key.is_some()})
}

async fn settings(State(app): State<AppState>) -> ApiResult<TranseptStreamsSettings> {
    let sh = app.shared.clone();
    let s = tokio::task::spawn_blocking(move || sh.transept_streams.settings())
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(s)
}

async fn status(State(app): State<AppState>) -> ApiResult<TranseptStreamsStatus> {
    let sh = app.shared.clone();
    let s = tokio::task::spawn_blocking(move || sh.transept_streams.status())
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(s)
}

async fn recordings(State(app): State<AppState>) -> ApiResult<Vec<TranseptRecordingFile>> {
    let sh = app.shared.clone();
    let s = tokio::task::spawn_blocking(move || sh.transept_streams.recordings())
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(s)
}

async fn add_destination(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: PutTranseptDestination = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = destination_detail("", &b);
    match run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "transept.stream.destination.add",
        detail,
        move |s| s.add_destination(b),
    )
    .await
    {
        Ok(d) => (StatusCode::CREATED, axum::Json(d)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn put_destination(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptDestination> {
    let b: PutTranseptDestination = parse_body(&body)?;
    let detail = destination_detail(&id, &b);
    let d = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "transept.stream.destination.update",
        detail,
        move |s| s.update_destination(&id, b),
    )
    .await?;
    ok(d)
}

async fn delete_destination(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    match run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "transept.stream.destination.remove",
        json!({"id": id}),
        move |s| s.delete_destination(&id),
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn go_live(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptGoLive = optional_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.stream.live",
        json!(b),
        move |s| s.go_live(b.destinations),
    )
    .await?;
    ok(r)
}

async fn stop_streams(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptGoLive = optional_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.stream.stop",
        json!(b),
        move |s| s.stop_streams(b.destinations),
    )
    .await?;
    ok(r)
}

async fn put_recording(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamsSettings> {
    let b: TranseptRecordingSettings = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Admin,
        "transept.recording.settings",
        json!(b),
        move |s| s.set_recording(b),
    )
    .await?;
    ok(r)
}

async fn start_recording(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<TranseptStreamsStatus> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.recording.start",
        json!({}),
        |s| s.start_recording(),
    )
    .await?;
    ok(r)
}

async fn stop_recording(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<TranseptStreamsStatus> {
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.recording.stop",
        json!({}),
        |s| s.stop_recording(),
    )
    .await?;
    ok(r)
}

async fn pause_recording(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptPause = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        SiteRole::Operator,
        "transept.recording.pause",
        json!(b),
        move |s| s.pause_recording(b.paused),
    )
    .await?;
    ok(r)
}

//! Recording and streaming (see [`crate::gateways`], `docs/RECORD-STREAM-PLAN.md`).

use super::*;
use crate::wire::{Ask, Capture};
use protocol::{RecordingSettings, StartGateway, StreamTarget, StreamingSettings, StreamingStatus};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/streaming", get(settings))
        .route("/streaming/status", get(status))
        .route("/streaming/recording", axum::routing::put(set_recording))
        .route("/streaming/targets", post(add_target))
        .route(
            "/streaming/targets/{id}",
            axum::routing::put(update_target).delete(delete_target),
        )
        .route("/streaming/targets/{id}/start", post(start_stream))
        .route("/streaming/targets/{id}/stop", post(stop_stream))
        .route("/recording/start", post(start_recording))
        .route("/recording/stop", post(stop_recording))
        .route("/recording/split", post(split_recording))
}

/// Asks the display, which records and streams.
async fn capture<T: serde::de::DeserializeOwned>(app: &AppState, c: Capture) -> Result<T, Error> {
    Ok(app.shared.display.ask(Ask::Capture(c)).await?)
}

/// An optional JSON body (empty means none).
fn optional_body<T: serde::de::DeserializeOwned + Default>(body: &[u8]) -> Result<T, Error> {
    if body.iter().all(u8::is_ascii_whitespace) {
        Ok(T::default())
    } else {
        parse_body(body)
    }
}

async fn settings(State(app): State<AppState>) -> ApiResult<StreamingSettings> {
    ok(capture(&app, Capture::Settings).await?)
}

async fn status(State(app): State<AppState>) -> ApiResult<StreamingStatus> {
    ok(capture(&app, Capture::Status).await?)
}

async fn set_recording(State(app): State<AppState>, body: Bytes) -> ApiResult<StreamingSettings> {
    let r: RecordingSettings = parse_body(&body)?;
    ok(capture(&app, Capture::SetRecording(r)).await?)
}

async fn add_target(State(app): State<AppState>, body: Bytes) -> ApiResult<StreamTarget> {
    let t: StreamTarget = parse_body(&body)?;
    ok(capture(&app, Capture::AddTarget(t)).await?)
}

async fn update_target(
    State(app): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<StreamTarget> {
    let t: StreamTarget = parse_body(&body)?;
    ok(capture(&app, Capture::UpdateTarget(id, t)).await?)
}

async fn delete_target(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    capture::<()>(&app, Capture::DeleteTarget(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_stream(
    State(app): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<StreamingStatus> {
    let b: StartGateway = optional_body(&body)?;
    ok(capture(&app, Capture::StartStream(id, b.screen)).await?)
}

async fn stop_stream(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<StreamingStatus> {
    ok(capture(&app, Capture::StopStream(id)).await?)
}

async fn start_recording(State(app): State<AppState>, body: Bytes) -> ApiResult<StreamingStatus> {
    let b: StartGateway = optional_body(&body)?;
    ok(capture(&app, Capture::StartRecording(b.screen)).await?)
}

async fn stop_recording(State(app): State<AppState>) -> ApiResult<StreamingStatus> {
    ok(capture(&app, Capture::StopRecording).await?)
}

async fn split_recording(State(app): State<AppState>) -> ApiResult<StreamingStatus> {
    ok(capture(&app, Capture::SplitRecording).await?)
}

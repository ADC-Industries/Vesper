//! `/streaming…`, `/recording/…`: recording and streaming a Vesper screen ([`crate::gateways`],
//! `docs/RECORD-STREAM-PLAN.md`), with or without Transept. Starting, stopping,
//! splitting and removing a target: operators, audited (`screen.*`); the rest: any paired client.
//! Stream keys are never sent back.
//!
//! | Route | |
//! |---|---|
//! | `GET  /streaming` | `StreamingSettings`: the recording's settings, the targets, the folder, the encoders |
//! | `GET  /streaming/status` | `StreamingStatus`: the recording and the running streams |
//! | `PUT  /streaming/recording` | `RecordingSettings` → `StreamingSettings` |
//! | `POST /streaming/targets`, `PUT/DELETE …/{id}` | `StreamTarget` → `StreamTarget` / `204` |
//! | `POST /streaming/targets/{id}/start`, `…/stop` | optional `StartGateway` → `StreamingStatus` |
//! | `POST /recording/start`, `…/stop`, `…/split` | optional `StartGateway` → `StreamingStatus` |

use super::*;
use access::optional;
use protocol::{RecordingSettings, StartGateway, StreamTarget, StreamingSettings, StreamingStatus};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/streaming", get(settings))
        .route("/streaming/status", get(status))
        .route("/streaming/recording", put(set_recording))
        .route("/streaming/targets", post(add_target))
        .route(
            "/streaming/targets/{id}",
            put(update_target).delete(delete_target),
        )
        .route("/streaming/targets/{id}/start", post(start_stream))
        .route("/streaming/targets/{id}/stop", post(stop_stream))
        .route("/recording/start", post(start_recording))
        .route("/recording/stop", post(stop_recording))
        .route("/recording/split", post(split_recording))
}

async fn settings(State(api): State<Api>) -> ApiResult<StreamingSettings> {
    api.run(|s| Ok(s.gateways.settings())).await
}

async fn status(State(api): State<Api>) -> ApiResult<StreamingStatus> {
    api.run(|s| Ok(s.gateways.status())).await
}

async fn set_recording(State(api): State<Api>, body: Bytes) -> ApiResult<StreamingSettings> {
    let r: RecordingSettings = parse_body(&body)?;
    api.run(move |s| s.gateways.set_recording(r)).await
}

async fn add_target(State(api): State<Api>, body: Bytes) -> ApiResult<StreamTarget> {
    let t: StreamTarget = parse_body(&body)?;
    api.run(move |s| s.gateways.add_target(t)).await
}

async fn update_target(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<StreamTarget> {
    let t: StreamTarget = parse_body(&body)?;
    api.run(move |s| s.gateways.update_target(&id, t)).await
}

async fn delete_target(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.gateways.delete_target(&id)).await
}

async fn start_stream(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<StreamingStatus> {
    let b: StartGateway = optional(&body).map_err(Error)?;
    api.run(move |s| s.gateways.start_stream(&id, b.screen))
        .await
}

async fn stop_stream(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<StreamingStatus> {
    api.run(move |s| {
        s.gateways.stop_stream(&id)?;
        Ok(s.gateways.status())
    })
    .await
}

async fn start_recording(State(api): State<Api>, body: Bytes) -> ApiResult<StreamingStatus> {
    let b: StartGateway = optional(&body).map_err(Error)?;
    api.run(move |s| s.gateways.start_recording(b.screen)).await
}

async fn stop_recording(State(api): State<Api>) -> ApiResult<StreamingStatus> {
    api.run(|s| {
        s.gateways.stop_recording()?;
        Ok(s.gateways.status())
    })
    .await
}

async fn split_recording(State(api): State<Api>) -> ApiResult<StreamingStatus> {
    api.run(|s| s.gateways.split_recording()).await
}

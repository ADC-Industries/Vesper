//! `/transept/streams…`, `/transept/recording…`: Vesper Transept's streams and recording
//! ([`crate::streams`]). Reads: any paired client. Going live, stopping, recording,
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
use protocol::{
    PutTranseptDestination, TranseptDestination, TranseptGoLive, TranseptPause,
    TranseptRecordingFile, TranseptRecordingSettings, TranseptStreamsSettings,
    TranseptStreamsStatus,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/streams", get(settings))
        .route("/transept/streams/status", get(status))
        .route("/transept/streams/destinations", post(add_destination))
        .route(
            "/transept/streams/destinations/{id}",
            put(put_destination).delete(delete_destination),
        )
        .route("/transept/streams/live", post(go_live))
        .route("/transept/streams/stop", post(stop_streams))
        .route("/transept/recording/settings", put(put_recording))
        .route("/transept/recording/start", post(start_recording))
        .route("/transept/recording/stop", post(stop_recording))
        .route("/transept/recording/pause", post(pause_recording))
        .route("/transept/recordings", get(recordings))
}

async fn settings(State(api): State<Api>) -> ApiResult<TranseptStreamsSettings> {
    api.run(|s| Ok(s.streams.settings())).await
}

async fn status(State(api): State<Api>) -> ApiResult<TranseptStreamsStatus> {
    api.run(|s| Ok(s.streams.status())).await
}

async fn recordings(State(api): State<Api>) -> ApiResult<Vec<TranseptRecordingFile>> {
    api.run(|s| Ok(s.streams.recordings())).await
}

async fn add_destination(State(api): State<Api>, body: Bytes) -> Made<TranseptDestination> {
    let b: PutTranseptDestination = parse_body(&body)?;
    api.made(move |s| s.streams.add_destination(b)).await
}

async fn put_destination(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptDestination> {
    let b: PutTranseptDestination = parse_body(&body)?;
    api.run(move |s| s.streams.update_destination(&id, b)).await
}

async fn delete_destination(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.streams.delete_destination(&id)).await
}

async fn go_live(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptGoLive = access::optional(&body).map_err(Error)?;
    api.run(move |s| s.streams.go_live(b.destinations)).await
}

async fn stop_streams(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptGoLive = access::optional(&body).map_err(Error)?;
    api.run(move |s| s.streams.stop_streams(b.destinations))
        .await
}

async fn put_recording(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamsSettings> {
    let b: TranseptRecordingSettings = parse_body(&body)?;
    api.run(move |s| s.streams.set_recording(b)).await
}

async fn start_recording(State(api): State<Api>) -> ApiResult<TranseptStreamsStatus> {
    api.run(|s| s.streams.start_recording()).await
}

async fn stop_recording(State(api): State<Api>) -> ApiResult<TranseptStreamsStatus> {
    api.run(|s| s.streams.stop_recording()).await
}

async fn pause_recording(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStreamsStatus> {
    let b: TranseptPause = parse_body(&body)?;
    api.run(move |s| s.streams.pause_recording(b.paused)).await
}

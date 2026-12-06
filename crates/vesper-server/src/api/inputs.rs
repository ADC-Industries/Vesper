//! Logical video inputs and this box's bindings of them (see [`crate::inputs`]):
//! `GET/POST /video-inputs`, `GET/PUT/DELETE /video-inputs/{id}`; audio inputs likewise (see
//! [`crate::audio_inputs`]): `GET/POST /audio-inputs`, `GET/PUT/DELETE /audio-inputs/{id}`,
//! and the machine's capture devices, `GET /audio-input-devices`.

use super::*;
use crate::audio_inputs::{AudioInputOp, AudioInputResult};
use crate::inputs::{InputOp, InputResult};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/video-inputs", get(list).post(create))
        .route("/video-inputs/{id}", get(one).put(update).delete(remove))
        .route("/audio-inputs", get(audio_list).post(audio_create))
        .route(
            "/audio-inputs/{id}",
            get(audio_one).put(audio_update).delete(audio_remove),
        )
        .route("/audio-input-devices", get(audio_devices))
}

async fn run(app: &AppState, op: InputOp, created: bool) -> Response {
    match app.show.inputs(op).await {
        Ok(InputResult::Input(e)) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            with_etag(status, &e.revision.clone(), *e)
        }
        Ok(InputResult::Deleted) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn list(State(app): State<AppState>) -> ApiResult<Vec<protocol::VideoInputEntry>> {
    ok(crate::inputs::entries(&app.shared.data()))
}

async fn one(State(app): State<AppState>, Path(id): Path<String>) -> Result<Response, Error> {
    let id: model::VideoInputId = parse_id(&id, "video input id")?;
    let d = app.shared.data();
    let v = d.video_inputs.iter().find(|v| v.id == id).ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("video input {} not found", id.0),
        )
    })?;
    let e = crate::inputs::entry(v, crate::inputs::binding_of(&d, id));
    Ok(with_etag(StatusCode::OK, &e.revision.clone(), e))
}

async fn create(State(app): State<AppState>, body: Bytes) -> Response {
    let body = if body.is_empty() {
        Ok(serde_json::json!({}))
    } else {
        parse_body::<serde_json::Value>(&body)
    };
    match body {
        Ok(v) => run(&app, InputOp::Create(v), true).await,
        Err(e) => e.into_response(),
    }
}

async fn update(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = (|| {
        Ok::<_, Error>((
            parse_id::<model::VideoInputId>(&id, "video input id")?,
            parse_body::<serde_json::Value>(&body)?,
        ))
    })();
    match r {
        Ok((id, body)) => {
            let op = InputOp::Update {
                id,
                body,
                if_match: if_match(&headers),
            };
            run(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

async fn remove(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match parse_id::<model::VideoInputId>(&id, "video input id") {
        Ok(id) => {
            let op = InputOp::Delete {
                id,
                if_match: if_match(&headers),
            };
            run(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

// ---- audio inputs ----------------------------------------------------------------------------

async fn audio_run(app: &AppState, op: AudioInputOp, created: bool) -> Response {
    match app.show.audio_inputs(op).await {
        Ok(AudioInputResult::Input(e)) => {
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            with_etag(status, &e.revision.clone(), *e)
        }
        Ok(AudioInputResult::Deleted) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn audio_list(State(app): State<AppState>) -> ApiResult<Vec<protocol::AudioInputEntry>> {
    ok(crate::audio_inputs::entries(&app.shared.data()))
}

async fn audio_one(State(app): State<AppState>, Path(id): Path<String>) -> Result<Response, Error> {
    let id: model::AudioInputId = parse_id(&id, "audio input id")?;
    let d = app.shared.data();
    let v = d.audio_inputs.iter().find(|v| v.id == id).ok_or_else(|| {
        err(
            ErrorCode::NotFound,
            format!("audio input {} not found", id.0),
        )
    })?;
    let e = crate::audio_inputs::entry(v, crate::audio_inputs::binding_of(&d, id));
    Ok(with_etag(StatusCode::OK, &e.revision.clone(), e))
}

async fn audio_create(State(app): State<AppState>, body: Bytes) -> Response {
    let body = if body.is_empty() {
        Ok(serde_json::json!({}))
    } else {
        parse_body::<serde_json::Value>(&body)
    };
    match body {
        Ok(v) => audio_run(&app, AudioInputOp::Create(v), true).await,
        Err(e) => e.into_response(),
    }
}

async fn audio_update(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let r = (|| {
        Ok::<_, Error>((
            parse_id::<model::AudioInputId>(&id, "audio input id")?,
            parse_body::<serde_json::Value>(&body)?,
        ))
    })();
    match r {
        Ok((id, body)) => {
            let op = AudioInputOp::Update {
                id,
                body,
                if_match: if_match(&headers),
            };
            audio_run(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

async fn audio_remove(
    State(app): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match parse_id::<model::AudioInputId>(&id, "audio input id") {
        Ok(id) => {
            let op = AudioInputOp::Delete {
                id,
                if_match: if_match(&headers),
            };
            audio_run(&app, op, false).await
        }
        Err(e) => e.into_response(),
    }
}

/// `GET /audio-input-devices`: the capture devices of this machine (listed, not opened).
async fn audio_devices(
    State(_app): State<AppState>,
) -> ApiResult<Vec<protocol::AudioInputDeviceInfo>> {
    tokio::task::spawn_blocking(crate::audio_inputs::Runtime::devices)
        .await
        .map(ok)
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
}

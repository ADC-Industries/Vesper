//! Live captions: the box's configuration, lines from another captioner, the models
//! (see [`crate::captions`]).

use super::*;
use crate::wire::Ask;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/captions/config", get(config).put(put_config))
        .route("/captions/lines", axum::routing::post(push_line))
        .route("/captions/models", get(models))
        .route("/captions/gpus", get(gpus))
}

/// `GET /captions/config`: this box's captions configuration.
async fn config(State(app): State<AppState>) -> ApiResult<model::CaptionsConfig> {
    ok(app.shared.display.ask(Ask::CaptionsConfig).await?)
}

/// `PUT /captions/config`: stores and applies the configuration (the engine restarts only
/// when its source, model, language or words changed).
async fn put_config(State(app): State<AppState>, body: Bytes) -> ApiResult<model::CaptionsConfig> {
    let cfg: model::CaptionsConfig = parse_body(&body)?;
    let ask = Ask::SaveCaptions(Box::new(cfg));
    let saved = app.shared.display.ask(ask).await?;
    ok(saved)
}

/// `POST /captions/lines`: a caption line from another captioner (`204`). `409` while
/// captions are off.
async fn push_line(State(app): State<AppState>, body: Bytes) -> Result<StatusCode, Error> {
    let line: protocol::PushCaption = parse_body(&body)?;
    if line.text.chars().count() > 500 {
        return Err(err(
            ErrorCode::BadRequest,
            "a caption line is at most 500 characters",
        ));
    }
    if !app.shared.display.status().captions.enabled {
        return Err(err(ErrorCode::Conflict, "captions are off"));
    }
    let ask = Ask::CaptionLine {
        text: line.text,
        is_final: line.is_final,
    };
    app.shared.display.ask::<()>(ask).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /captions/models`: the speech models offered, and which are on this box.
async fn models(State(app): State<AppState>) -> ApiResult<Vec<protocol::CaptionModel>> {
    ok(app.shared.display.ask(Ask::CaptionModels).await?)
}

/// `GET /captions/gpus`: the GPUs the speech worker can use here, best first (empty without
/// GPU captions in this build). Starts a worker to ask, so it takes a moment.
async fn gpus(State(app): State<AppState>) -> ApiResult<Vec<protocol::CaptionGpu>> {
    ok(app.shared.display.ask(Ask::CaptionGpus).await?)
}

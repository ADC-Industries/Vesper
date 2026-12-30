//! `/transcripts…`: transcripts of recordings, made on this server when a person asks
//! ([`crate::transcripts`]). Everything about a recording needs an operator, as the desk's
//! recordings do; making, deleting and downloading are audited (`transcripts.*`). A show box
//! answers `409 codexElsewhere`: they are made and kept where the media library is.
//!
//! | Route | |
//! |---|---|
//! | `GET /transcripts` | `TranscriptsStatus`: whether they can be made, why not right now, the speech models, a download, the jobs |
//! | `GET /transcripts/items/{item}` | `TranscriptItem`: its tracks and the transcripts kept |
//! | `GET /transcripts/items/{item}/transcript[?language=L][&track=T][&format=txt\|srt]` | `RecordingTranscript`, or the file; `404` none |
//! | `POST /transcripts/items/{item}/transcript` | `MakeTranscript` → `202` with its `TranscriptJob`, or `204` when one is kept already; `409` while a service is on, or the speech model isn't here |
//! | `DELETE /transcripts/items/{item}/transcript[?language=L][&track=T]` | deleted → `TranscriptItem` |
//! | `GET /transcripts/items/{item}/sound` | `TranscriptSound`: its sound (a video's too) to listen to on the client's computer |
//! | `GET /transcripts/items/{item}/sound/{index}[?track=T]` | a piece of it, a sound file of its own: Ogg Opus of a desk recording, WAV of a file |
//! | `DELETE /transcripts/jobs/{job}` | stopped (`204`) |
//! | `POST`, `DELETE /transcripts/models/{name}` | a speech model downloaded; its download stopped (`204`) |

use super::*;
use crate::transcripts;
use protocol::{
    MakeTranscript, RecordingTranscript, SiteRole, TranscriptItem, TranscriptSound,
    TranscriptsStatus,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transcripts", get(status))
        .route("/transcripts/items/{item}", get(item))
        .route(
            "/transcripts/items/{item}/transcript",
            get(read).post(make).delete(remove),
        )
        .route("/transcripts/items/{item}/sound", get(sound))
        .route("/transcripts/items/{item}/sound/{index}", get(piece))
        .route("/transcripts/jobs/{job}", axum::routing::delete(cancel))
        .route(
            "/transcripts/models/{name}",
            post(download).delete(stop_download),
        )
}

/// Who asks.
type Who = (axum::Extension<Access>, axum::Extension<SocketAddr>);

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Format {
    Txt,
    Srt,
}

/// Which transcript.
#[derive(Default, Deserialize)]
struct Which {
    language: Option<String>,
    track: Option<u32>,
    format: Option<Format>,
}

/// Runs `f` off the async threads for an operator (a refusal is audited, the outcome too when
/// `audited`); `f` gets the person's name.
async fn run<T: Send + 'static>(
    app: &AppState,
    (access, peer): Who,
    action: &str,
    detail: Value,
    audited: bool,
    f: impl FnOnce(&Shared, &str) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    let actor =
        crate::codex::api::at_least(app, &access, peer.0, SiteRole::Operator, action, &detail)
            .await?;
    let sh = app.shared.clone();
    let by = actor.user.clone().unwrap_or_else(|| actor.client.clone());
    let r = tokio::task::spawn_blocking(move || f(&sh, &by))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    if audited {
        let failed = r.as_ref().err().map(|e| e.message.clone());
        crate::codex::api::audit(app, &actor, action, detail, failed).await;
    }
    r.map_err(Error)
}

async fn status(State(app): State<AppState>) -> ApiResult<TranscriptsStatus> {
    let sh = app.shared.clone();
    let st = tokio::task::spawn_blocking(move || sh.transcripts.status(&sh))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(st)
}

async fn item(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
) -> ApiResult<TranscriptItem> {
    let detail = json!({"item": id});
    let r = run(
        &app,
        who,
        "transcripts.read",
        detail,
        false,
        move |sh, _| transcripts::item(sh, &id),
    )
    .await?;
    ok(r)
}

async fn read(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<Which>,
) -> Result<Response, Error> {
    let detail = json!({"item": id});
    let format = q.format;
    let (title, t): (String, RecordingTranscript) = run(
        &app,
        who,
        "transcripts.read",
        detail,
        false,
        move |sh, _| transcripts::read(sh, &id, q.track, q.language.as_deref()),
    )
    .await?;
    let (body, ending, kind) = match format {
        None => return Ok(axum::Json(t).into_response()),
        Some(Format::Txt) => (
            transcripts::text(&t.lines),
            "txt",
            "text/plain; charset=utf-8",
        ),
        Some(Format::Srt) => (
            transcripts::srt(&t.lines),
            "srt",
            "application/x-subrip; charset=utf-8",
        ),
    };
    let file: String = title
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | ' ' | '-' | '.' => c,
            _ => '_',
        })
        .collect();
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&format!("attachment; filename=\"{file}.{ending}\""))
                    .unwrap_or(HeaderValue::from_static("attachment")),
            ),
        ],
        body,
    )
        .into_response())
}

async fn make(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, Error> {
    let ask: MakeTranscript = parse_body(&body)?;
    let detail = json!({"item": id, "language": ask.language, "model": ask.model, "track": ask.track, "again": ask.again});
    let job = run(
        &app,
        who,
        "transcripts.make",
        detail,
        true,
        move |sh, by| sh.transcripts.make(sh, &id, &ask, by),
    )
    .await?;
    Ok(match job {
        Some(j) => (StatusCode::ACCEPTED, axum::Json(j)).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    })
}

async fn remove(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<Which>,
) -> ApiResult<TranscriptItem> {
    let detail = json!({"item": id, "language": q.language, "track": q.track});
    let r = run(
        &app,
        who,
        "transcripts.delete",
        detail,
        true,
        move |sh, _| transcripts::remove(sh, &id, q.track, q.language.as_deref()),
    )
    .await?;
    ok(r)
}

async fn sound(
    State(app): State<AppState>,
    who: Who,
    Path(id): Path<String>,
) -> ApiResult<TranscriptSound> {
    let detail = json!({"item": id});
    let r = run(
        &app,
        who,
        "transcripts.listen",
        detail,
        false,
        move |sh, _| transcripts::sound(sh, &id),
    )
    .await?;
    ok(r)
}

async fn piece(
    State(app): State<AppState>,
    who: Who,
    Path((id, index)): Path<(String, u32)>,
    axum::extract::Query(q): axum::extract::Query<Which>,
) -> Result<Response, Error> {
    let detail = json!({"item": id});
    let r = run(
        &app,
        who,
        "transcripts.listen",
        detail,
        false,
        move |sh, _| transcripts::piece(sh, &id, q.track, index),
    )
    .await?;
    Ok(crate::codex::api::previews::from_idn(r))
}

async fn cancel(
    State(app): State<AppState>,
    who: Who,
    Path(job): Path<u64>,
) -> Result<StatusCode, Error> {
    let detail = json!({"job": job});
    run(
        &app,
        who,
        "transcripts.cancel",
        detail,
        false,
        move |sh, _| transcripts::cancel(sh, job),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn download(
    State(app): State<AppState>,
    who: Who,
    Path(name): Path<String>,
) -> Result<StatusCode, Error> {
    let detail = json!({"model": name});
    run(
        &app,
        who,
        "transcripts.download",
        detail,
        true,
        move |sh, _| sh.transcripts.download(sh, &name),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_download(
    State(app): State<AppState>,
    who: Who,
    Path(name): Path<String>,
) -> Result<StatusCode, Error> {
    let detail = json!({"model": name});
    run(
        &app,
        who,
        "transcripts.download",
        detail,
        false,
        move |sh, _| {
            sh.transcripts.stop_download(&name);
            Ok(())
        },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

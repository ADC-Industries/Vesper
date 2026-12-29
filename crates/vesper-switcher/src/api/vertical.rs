//! `/transept/vertical…` and `/transept/scenes/{id}/vertical`: Transept's vertical version
//! ([`crate::transept`]'s `vertical`; capability `transeptVertical`). Turning it on or off:
//! admins, audited. Placing a scene's layers in it: operators (scenes are theirs), audited. Its buses, cut, take and transition:
//! operators (the transition audited, as the program's is).
//!
//! | Route | |
//! |---|---|
//! | `GET  /transept/vertical` | `VerticalStatus` |
//! | `PUT  /transept/vertical` | `PutTranseptVertical {enabled, mode?}` (admins) → `VerticalStatus`; `409` while live or recording |
//! | `PUT  /transept/vertical/transition` | `TranseptTransition` (operators) → `TranseptTransition` |
//! | `POST /transept/vertical/preview`, `…/program` | `PutBus {scene}` (operators): that scene's vertical framing on the bus → `VerticalStatus` |
//! | `POST /transept/vertical/cut`, `…/take` | (operators) → `VerticalStatus`; `409` the vertical version isn't made or follows program |
//! | `PUT  /transept/scenes/{id}/vertical` | `PutVerticalFraming {layers?}` (operators: it is the scene's) → `TranseptScene` |

use super::*;
use protocol::{
    PutBus, PutTranseptVertical, PutVerticalFraming, TranseptScene, TranseptTransition,
    VerticalStatus,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/vertical", get(status).put(put_vertical))
        .route("/transept/vertical/transition", put(put_transition))
        .route("/transept/vertical/preview", post(preview))
        .route("/transept/vertical/program", post(program))
        .route("/transept/vertical/cut", post(cut))
        .route("/transept/vertical/take", post(take))
        .route("/transept/scenes/{id}/vertical", put(put_framing))
}

async fn status(State(api): State<Api>) -> ApiResult<VerticalStatus> {
    api.run(|s| Ok(s.transept.status().vertical)).await
}

async fn put_vertical(State(api): State<Api>, body: Bytes) -> ApiResult<VerticalStatus> {
    let b: PutTranseptVertical = parse_body(&body)?;
    api.run(move |s| {
        // The format lock: never under a stream or a recording.
        let v = s.transept.status().vertical;
        let changes = v.enabled != b.enabled || b.mode.is_some_and(|m| m != v.mode);
        if s.busy() && changes {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "Transept is live or recording: stop the streams and the recording before turning the vertical version on or off or changing its mode",
            ));
        }
        s.transept.set_vertical(b.enabled, b.mode)
    })
    .await
}

async fn put_transition(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptTransition> {
    let b: TranseptTransition = parse_body(&body)?;
    api.run(move |s| s.transept.set_vertical_transition(b))
        .await
}

async fn preview(State(api): State<Api>, body: Bytes) -> ApiResult<VerticalStatus> {
    let b: PutBus = parse_body(&body)?;
    api.run(move |s| s.transept.vertical_preview(&b.scene))
        .await
}

async fn program(State(api): State<Api>, body: Bytes) -> ApiResult<VerticalStatus> {
    let b: PutBus = parse_body(&body)?;
    api.run(move |s| s.transept.vertical_program(&b.scene))
        .await
}

async fn cut(State(api): State<Api>) -> ApiResult<VerticalStatus> {
    api.run(|s| s.transept.vertical_cut()).await
}

async fn take(State(api): State<Api>) -> ApiResult<VerticalStatus> {
    api.run(|s| s.transept.vertical_take()).await
}

async fn put_framing(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let b: PutVerticalFraming = parse_body(&body)?;
    api.run(move |s| s.transept.set_vertical_framing(&id, b))
        .await
}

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

use super::transept::{Who, run};
use super::*;
use protocol::{
    PutBus, PutTranseptVertical, PutVerticalFraming, TranseptScene, TranseptTransition,
    VerticalStatus,
};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/vertical", get(status).put(put_vertical))
        .route(
            "/transept/vertical/transition",
            axum::routing::put(put_transition),
        )
        .route("/transept/vertical/preview", post(preview))
        .route("/transept/vertical/program", post(program))
        .route("/transept/vertical/cut", post(cut))
        .route("/transept/vertical/take", post(take))
        .route(
            "/transept/scenes/{id}/vertical",
            axum::routing::put(put_framing),
        )
}

async fn status(State(app): State<AppState>) -> ApiResult<VerticalStatus> {
    ok(app.shared.transept.status().vertical)
}

/// An operator's switch on the vertical version, not audited (a show does it often).
async fn switch(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    action: &str,
    detail: Value,
    f: impl FnOnce(&Arc<crate::transept::Transept>) -> Result<VerticalStatus, ApiError> + Send + 'static,
) -> ApiResult<VerticalStatus> {
    let r = run(
        app,
        access,
        peer,
        Who::Operator,
        action,
        detail,
        false,
        move |t, _| f(t),
    )
    .await?;
    ok(r)
}

async fn put_vertical(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<VerticalStatus> {
    let b: PutTranseptVertical = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.vertical",
        json!(b),
        true,
        move |t, sh| {
            // The format lock: never under a stream or a recording.
            let v = t.status().vertical;
            let changes = v.enabled != b.enabled || b.mode.is_some_and(|m| m != v.mode);
            if sh.transept_streams.busy() && changes {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "Transept is live or recording: stop the streams and the recording before turning the vertical version on or off or changing its mode",
                ));
            }
            t.set_vertical(b.enabled, b.mode)
        },
    )
    .await?;
    ok(r)
}

async fn put_transition(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptTransition> {
    let b: TranseptTransition = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.vertical.transition",
        json!(b),
        true,
        move |t, _| t.set_vertical_transition(b),
    )
    .await?;
    ok(r)
}

async fn preview(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<VerticalStatus> {
    let b: PutBus = parse_body(&body)?;
    let detail = json!({"scene": b.scene});
    switch(
        &app,
        &access,
        peer,
        "transept.vertical.preview",
        detail,
        move |t| t.vertical_preview(&b.scene),
    )
    .await
}

async fn program(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<VerticalStatus> {
    let b: PutBus = parse_body(&body)?;
    let detail = json!({"scene": b.scene});
    switch(
        &app,
        &access,
        peer,
        "transept.vertical.program",
        detail,
        move |t| t.vertical_program(&b.scene),
    )
    .await
}

async fn cut(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<VerticalStatus> {
    switch(
        &app,
        &access,
        peer,
        "transept.vertical.cut",
        json!({}),
        |t| t.vertical_cut(),
    )
    .await
}

async fn take(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<VerticalStatus> {
    switch(
        &app,
        &access,
        peer,
        "transept.vertical.take",
        json!({}),
        |t| t.vertical_take(),
    )
    .await
}

async fn put_framing(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let b: PutVerticalFraming = parse_body(&body)?;
    let detail = json!({
        "scene": id,
        "layers": b.layers.as_ref().map(Vec::len),
    });
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.vertical",
        detail,
        true,
        move |t, _| t.set_vertical_framing(&id, b),
    )
    .await?;
    ok(r)
}

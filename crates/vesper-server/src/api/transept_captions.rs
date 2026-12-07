//! `/transept/captions…`: Transept's captions ([`crate::transept`]'s `captions`; capability
//! `transeptCaptions`). Reads: any paired client. The setup: admins, audited
//! (`transept.captions.set`). On and off: operators, audited (`transept.captions.on`). A line
//! typed: operators, not audited (the text never is).
//!
//! | Route | |
//! |---|---|
//! | `GET/PUT /transept/captions` | `TranseptCaptionsStatus`; `TranseptCaptions` (admins) → `TranseptCaptionsStatus` |
//! | `PUT  /transept/captions/on` | `PutTranseptCaptionsOn {on}` (operators) → `TranseptCaptionsStatus` |
//! | `POST /transept/captions/line` | `TranseptCaptionLine {text}` (operators) → `TranseptCaptionsStatus` |

use super::transept::{Who, run};
use super::*;
use protocol::{
    PutTranseptCaptionsOn, TranseptCaptionLine, TranseptCaptions, TranseptCaptionsStatus,
};
use serde_json::json;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/captions", get(status).put(put_setup))
        .route("/transept/captions/on", axum::routing::put(put_on))
        .route("/transept/captions/line", post(line))
}

async fn status(State(app): State<AppState>) -> ApiResult<TranseptCaptionsStatus> {
    ok(app.shared.transept.captions_status())
}

async fn put_setup(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptCaptionsStatus> {
    let b: TranseptCaptions = parse_body(&body)?;
    let d = serde_json::to_value(&b).unwrap_or_default();
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.captions.set",
        d,
        true,
        move |t, _| t.set_captions(b),
    )
    .await?;
    ok(r)
}

async fn put_on(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptCaptionsStatus> {
    let b: PutTranseptCaptionsOn = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.captions.on",
        json!({"on": b.on}),
        true,
        move |t, _| t.set_captions_on(b.on),
    )
    .await?;
    ok(r)
}

async fn line(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptCaptionsStatus> {
    let b: TranseptCaptionLine = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.captions.line",
        json!({"chars": b.text.chars().count()}),
        false,
        move |t, _| t.type_caption(&b.text),
    )
    .await?;
    ok(r)
}

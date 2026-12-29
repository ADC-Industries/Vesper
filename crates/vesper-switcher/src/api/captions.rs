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

use super::*;
use protocol::{
    PutTranseptCaptionsOn, TranseptCaptionLine, TranseptCaptions, TranseptCaptionsStatus,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/captions", get(status).put(put_setup))
        .route("/transept/captions/on", put(put_on))
        .route("/transept/captions/line", post(line))
}

async fn status(State(api): State<Api>) -> ApiResult<TranseptCaptionsStatus> {
    api.run(|s| Ok(s.transept.captions_status())).await
}

async fn put_setup(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptCaptionsStatus> {
    let b: TranseptCaptions = parse_body(&body)?;
    api.run(move |s| s.transept.set_captions(b)).await
}

async fn put_on(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptCaptionsStatus> {
    let b: PutTranseptCaptionsOn = parse_body(&body)?;
    api.run(move |s| s.transept.set_captions_on(b.on)).await
}

async fn line(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptCaptionsStatus> {
    let b: TranseptCaptionLine = parse_body(&body)?;
    api.run(move |s| s.transept.type_caption(&b.text)).await
}

//! What is wrong on a machine now, and which of its programs keep crashing ([`crate::faults`]).
//!
//! | Route | |
//! |---|---|
//! | `GET /server/faults` | `MachineFaults` of this server's machine (any paired client) |
//! | `GET /site/devices/{fingerprint}/faults` | on the site's server: of another Vesper server of the site, asked over the site's link now (`404`: not a Vesper server; `409`: not asked on the site's server; `501`: its Vesper is too old to say; `503`: out of reach) |

use super::services::{is_this, known};
use super::*;
use crate::faults;
use protocol::MachineFaults;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/server/faults", get(own))
        .route("/site/devices/{fp}/faults", get(others))
}

async fn blocking(
    app: &AppState,
    f: impl FnOnce(&Shared) -> Result<MachineFaults, protocol::ApiError> + Send + 'static,
) -> ApiResult<MachineFaults> {
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || f(&sh))
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?;
    ok(r.map_err(Error)?)
}

async fn own(State(app): State<AppState>) -> ApiResult<MachineFaults> {
    blocking(&app, |sh| Ok(faults::now(sh))).await
}

async fn others(State(app): State<AppState>, Path(fp): Path<String>) -> ApiResult<MachineFaults> {
    if is_this(&app, &fp).await {
        return own(State(app)).await;
    }
    known(&app, &fp).await?;
    blocking(&app, move |sh| faults::ask_other(sh, &fp)).await
}

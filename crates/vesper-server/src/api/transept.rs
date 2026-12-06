//! `/transept/…`: Vesper Transept, the livestream switcher's engine in this server, and its PTZ
//! cameras ([`crate::transept`]). Reads: any paired client. Moving cameras, recalling, storing
//! and naming presets: operators. The setting, a restart, adding, changing and removing
//! cameras: admins. Refusals and every change but the moves and recalls themselves are
//! audited (`transept.*`).
//!
//! | Route | |
//! |---|---|
//! | `GET  /transept` | `TranseptStatus`: the setting, the engine, every camera with its status |
//! | `PUT  /transept` | `PutTransept {enabled}` (admins): saved, the engine started or stopped → `TranseptStatus` |
//! | `POST /transept/restart` | (admins) the engine stopped and started again → `TranseptStatus`; `409` while off |
//! | `GET/POST /transept/cameras` | `TranseptCameraEntry[]`; `PutTranseptCamera` (admins) → `201 TranseptCameraEntry` |
//! | `GET/PUT/DELETE /transept/cameras/{id}` | one camera; `PutTranseptCamera`, whole (admins); delete (admins) → `204` |
//! | `POST /transept/cameras/{id}/move` | `CameraMove` (operators) → `TranseptCameraEntry` |
//! | `POST /transept/cameras/{id}/presets/{n}/recall`, `…/store` | (operators; recall takes an optional `RecallPreset {speed}`) → `TranseptCameraEntry` |
//! | `PUT  /transept/cameras/{id}/presets/{n}` | `RenamePreset {name}` (operators) → `TranseptCameraEntry` |

use super::*;
use crate::transept::Transept;
use protocol::{
    CameraMove, PutTransept, PutTranseptCamera, RecallPreset, RenamePreset, SiteRole,
    TranseptCameraEntry, TranseptStatus,
};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept", get(status).put(put_setting))
        .route("/transept/restart", post(restart))
        .route("/transept/cameras", get(cameras).post(add_camera))
        .route(
            "/transept/cameras/{id}",
            get(camera).put(put_camera).delete(delete_camera),
        )
        .route("/transept/cameras/{id}/move", post(move_camera))
        .route(
            "/transept/cameras/{id}/presets/{n}",
            axum::routing::put(rename_preset),
        )
        .route(
            "/transept/cameras/{id}/presets/{n}/recall",
            post(recall_preset),
        )
        .route(
            "/transept/cameras/{id}/presets/{n}/store",
            post(store_preset),
        )
}

/// Who may do what (see the module docs).
#[derive(Clone, Copy)]
enum Who {
    Operator,
    Admin,
}

/// Checks the role (a refusal is audited), runs `f` off the async threads and audits the
/// outcome when `audited`.
#[allow(clippy::too_many_arguments)]
async fn run<T: Send + 'static>(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    who: Who,
    action: &str,
    detail: Value,
    audited: bool,
    f: impl FnOnce(&Arc<Transept>, &Shared) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, Error> {
    let role = match who {
        Who::Operator => SiteRole::Operator,
        Who::Admin => SiteRole::Admin,
    };
    let actor = crate::codex::api::at_least(app, access, peer, role, action, &detail).await?;
    let sh = app.shared.clone();
    let r = tokio::task::spawn_blocking(move || f(&sh.transept, &sh))
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())));
    if audited {
        crate::codex::api::audit(
            app,
            &actor,
            action,
            detail,
            r.as_ref().err().map(|e| e.message.clone()),
        )
        .await;
    }
    r.map_err(Error)
}

fn preset_no(s: &str) -> Result<u8, Error> {
    s.parse::<u8>()
        .ok()
        .filter(|n| (1..=protocol::TRANSEPT_PRESETS).contains(n))
        .ok_or_else(|| {
            err(
                ErrorCode::BadRequest,
                format!("presets are numbered 1–{}", protocol::TRANSEPT_PRESETS),
            )
        })
}

async fn status(State(app): State<AppState>) -> ApiResult<TranseptStatus> {
    ok(app.shared.transept.status())
}

async fn put_setting(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<TranseptStatus> {
    let b: PutTransept = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.settings",
        json!({"enabled": b.enabled}),
        true,
        move |t, sh| t.set_enabled(b.enabled, &sh.transept_discovery()),
    )
    .await?;
    ok(r)
}

async fn restart(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<TranseptStatus> {
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.restart",
        json!({}),
        true,
        move |t, sh| t.restart(&sh.transept_discovery()),
    )
    .await?;
    ok(r)
}

async fn cameras(State(app): State<AppState>) -> ApiResult<Vec<TranseptCameraEntry>> {
    ok(app.shared.transept.status().cameras)
}

async fn camera(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<TranseptCameraEntry> {
    app.shared
        .transept
        .camera(&id)
        .map(axum::Json)
        .map_err(Error)
}

async fn add_camera(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: PutTranseptCamera = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    // Its ID is made here, so the audit entry carries it.
    let id = uuid::Uuid::new_v4().to_string();
    let detail = camera_detail(&id, &b);
    match run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.camera.add",
        detail,
        true,
        move |t, _| t.add(&id, b),
    )
    .await
    {
        Ok(c) => (StatusCode::CREATED, axum::Json(c)).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn put_camera(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let b: PutTranseptCamera = parse_body(&body)?;
    let detail = camera_detail(&id, &b);
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.camera.update",
        detail,
        true,
        move |t, _| t.update(&id, b),
    )
    .await?;
    ok(r)
}

async fn delete_camera(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let detail = json!({"camera": id});
    match run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.camera.remove",
        detail,
        true,
        move |t, _| t.remove(&id),
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn move_camera(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let m: CameraMove = parse_body(&body)?;
    // Moves come many a second from a pan pad: not audited (a refusal is).
    let detail = json!({"camera": id, "move": m});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.camera.move",
        detail,
        false,
        move |t, _| t.move_camera(&id, m),
    )
    .await?;
    ok(r)
}

async fn recall_preset(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((id, n)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let n = preset_no(&n)?;
    let b: RecallPreset = if body.is_empty() {
        RecallPreset::default()
    } else {
        parse_body(&body)?
    };
    let detail = json!({"camera": id, "preset": n});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.preset.recall",
        detail,
        false,
        move |t, _| t.recall(&id, n, b.speed),
    )
    .await?;
    ok(r)
}

async fn store_preset(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((id, n)): Path<(String, String)>,
) -> ApiResult<TranseptCameraEntry> {
    let n = preset_no(&n)?;
    let detail = json!({"camera": id, "preset": n});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.preset.store",
        detail,
        true,
        move |t, _| t.store(&id, n),
    )
    .await?;
    ok(r)
}

async fn rename_preset(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((id, n)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let n = preset_no(&n)?;
    let b: RenamePreset = parse_body(&body)?;
    let detail = json!({"camera": id, "preset": n, "name": b.name});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.preset.rename",
        detail,
        true,
        move |t, _| t.rename_preset(&id, n, &b.name),
    )
    .await?;
    ok(r)
}

/// What the audit keeps of a camera change (its settings; no secrets in them).
fn camera_detail(id: &str, b: &PutTranseptCamera) -> Value {
    json!({"camera": id, "name": b.name, "model": b.model, "source": b.source, "control": b.control})
}

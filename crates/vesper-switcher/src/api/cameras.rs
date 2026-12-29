//! `/transept/…`: Vesper Transept, the livestream switcher's engine in this server, its PTZ
//! cameras and its buses ([`crate::transept`]). Reads: any paired client. Moving cameras,
//! recalling, storing and naming presets, switching (preview, program, cut, take, the T-bar,
//! fade to black) and the transition: operators. The setting, a restart, the program format,
//! adding, changing and removing cameras: admins. Refusals and every change but the moves,
//! recalls and switching themselves are audited (`transept.*`).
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
//! | `GET  /transept/scenes` | `TranseptScene[]` |
//! | `POST /transept/preview`, `…/program` | `PutBus {scene}` (operators) → `SwitcherStatus` |
//! | `POST /transept/cut`, `…/take` | (operators) → `SwitcherStatus` |
//! | `POST /transept/tbar` | `TbarMove {position, release}` (operators) → `SwitcherStatus` |
//! | `POST /transept/ftb` | optional `FadeToBlack {on?}` (operators) → `SwitcherStatus` |
//! | `PUT  /transept/transition` | `TranseptTransition` (operators) → `TranseptTransition` |
//! | `PUT  /transept/format` | `PutTranseptFormat {format?}` (admins): saved, the engine restarted in it → `TranseptStatus`; `409` while live or recording |
//!
//! Inputs, scenes made here, layers, global layers and titles: `api/transept_library.rs`.

use super::*;
use protocol::{
    CameraMove, PutBus, PutTransept, PutTranseptCamera, PutTranseptFormat, RecallPreset,
    RenamePreset, SwitcherStatus, TbarMove, TranseptCameraEntry, TranseptScene, TranseptStatus,
    TranseptTransition,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept", get(status).put(put_setting))
        .route("/transept/restart", post(restart))
        .route("/transept/cameras", get(cameras).post(add_camera))
        .route(
            "/transept/cameras/{id}",
            get(camera).put(put_camera).delete(delete_camera),
        )
        .route("/transept/cameras/{id}/move", post(move_camera))
        .route("/transept/cameras/{id}/presets/{n}", put(rename_preset))
        .route(
            "/transept/cameras/{id}/presets/{n}/recall",
            post(recall_preset),
        )
        .route(
            "/transept/cameras/{id}/presets/{n}/store",
            post(store_preset),
        )
        .route("/transept/scenes", get(scenes).post(library::add_scene))
        .route("/transept/preview", post(preview))
        .route("/transept/program", post(program))
        .route("/transept/cut", post(cut))
        .route("/transept/take", post(take))
        .route("/transept/tbar", post(tbar))
        .route("/transept/ftb", post(ftb))
        .route("/transept/transition", put(put_transition))
        .route("/transept/format", put(put_format))
}

async fn status(State(api): State<Api>) -> ApiResult<TranseptStatus> {
    api.run(|s| Ok(s.transept.status())).await
}

async fn put_setting(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStatus> {
    let b: PutTransept = parse_body(&body)?;
    api.run(move |s| s.transept.set_enabled(b.enabled, &s.transept.discovery()))
        .await
}

async fn restart(State(api): State<Api>) -> ApiResult<TranseptStatus> {
    api.run(|s| s.transept.restart(&s.transept.discovery()))
        .await
}

async fn cameras(State(api): State<Api>) -> ApiResult<Vec<TranseptCameraEntry>> {
    api.run(|s| Ok(s.transept.status().cameras)).await
}

async fn camera(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<TranseptCameraEntry> {
    api.run(move |s| s.transept.camera(&id)).await
}

async fn add_camera(State(api): State<Api>, who: Caller, body: Bytes) -> Made<TranseptCameraEntry> {
    let b: PutTranseptCamera = parse_body(&body)?;
    let id = new_id(who)?;
    api.made(move |s| s.transept.add(&id, b)).await
}

async fn put_camera(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let b: PutTranseptCamera = parse_body(&body)?;
    api.run(move |s| s.transept.update(&id, b)).await
}

async fn delete_camera(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.transept.remove(&id)).await
}

async fn move_camera(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let m: CameraMove = parse_body(&body)?;
    api.run(move |s| s.transept.move_camera(&id, m)).await
}

async fn recall_preset(
    State(api): State<Api>,
    Path((id, n)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let n = access::preset_no(&n).map_err(Error)?;
    let b: RecallPreset = if body.is_empty() {
        RecallPreset::default()
    } else {
        parse_body(&body)?
    };
    api.run(move |s| s.transept.recall(&id, n, b.speed)).await
}

async fn store_preset(
    State(api): State<Api>,
    Path((id, n)): Path<(String, String)>,
) -> ApiResult<TranseptCameraEntry> {
    let n = access::preset_no(&n).map_err(Error)?;
    api.run(move |s| s.transept.store(&id, n)).await
}

async fn rename_preset(
    State(api): State<Api>,
    Path((id, n)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptCameraEntry> {
    let n = access::preset_no(&n).map_err(Error)?;
    let b: RenamePreset = parse_body(&body)?;
    api.run(move |s| s.transept.rename_preset(&id, n, &b.name))
        .await
}

async fn scenes(State(api): State<Api>) -> ApiResult<Vec<TranseptScene>> {
    api.run(|s| Ok(s.transept.status().scenes)).await
}

async fn preview(State(api): State<Api>, body: Bytes) -> ApiResult<SwitcherStatus> {
    let b: PutBus = parse_body(&body)?;
    api.run(move |s| s.transept.set_preview(&b.scene)).await
}

async fn program(State(api): State<Api>, body: Bytes) -> ApiResult<SwitcherStatus> {
    let b: PutBus = parse_body(&body)?;
    api.run(move |s| s.transept.set_program(&b.scene)).await
}

async fn cut(State(api): State<Api>) -> ApiResult<SwitcherStatus> {
    api.run(|s| s.transept.cut()).await
}

async fn take(State(api): State<Api>) -> ApiResult<SwitcherStatus> {
    api.run(|s| s.transept.take()).await
}

async fn tbar(State(api): State<Api>, body: Bytes) -> ApiResult<SwitcherStatus> {
    let b: TbarMove = parse_body(&body)?;
    api.run(move |s| s.transept.tbar(b.position, b.release))
        .await
}

async fn ftb(State(api): State<Api>, body: Bytes) -> ApiResult<SwitcherStatus> {
    let b = access::fade(&body).map_err(Error)?;
    api.run(move |s| s.transept.ftb(b.on)).await
}

async fn put_transition(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptTransition> {
    let b: TranseptTransition = parse_body(&body)?;
    api.run(move |s| s.transept.set_transition(b)).await
}

async fn put_format(State(api): State<Api>, body: Bytes) -> ApiResult<TranseptStatus> {
    let b: PutTranseptFormat = parse_body(&body)?;
    api.run(move |s| {
        // Never under a stream or a recording (their encoders follow the format).
        if s.busy() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "Transept is live or recording: stop the streams and the recording before changing the format",
            ));
        }
        s.transept.set_format(b.format, &s.transept.discovery())
    })
    .await
}

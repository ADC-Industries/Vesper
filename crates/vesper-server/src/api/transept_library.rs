//! `/transept/…`: Transept's library ([`crate::transept`]'s `library`): inputs besides the
//! cameras, scenes made here, their layers, global layers and titles (capability
//! `transeptLibrary`). Reads: any paired client. Scenes and titles (the collection's
//! documents): operators. Other inputs and global layers: admins. Show-time changes (a layer
//! or global layer shown or hidden, a title's text): operators. Changes and refusals are audited (`transept.input.*`,
//! `transept.scene.*`, `transept.global.*`, `transept.title.text`); showing and hiding layers
//! isn't (a show does it often; a refusal is).
//!
//! | Route | |
//! |---|---|
//! | `GET/POST /transept/inputs` | `TranseptInputEntry[]`; `PutTranseptInput` (admins; a title: operators) → `201 TranseptInputEntry` |
//! | `GET/PUT/DELETE /transept/inputs/{id}` | one input; `PutTranseptInput`, whole (admins; a title kept a title: operators); delete (admins; a title: operators; `409` in use) → `204` |
//! | `PUT  /transept/inputs/{id}/text` | `PutTitleText {text, subtext?}` (operators): a title's text → `TranseptInputEntry` |
//! | `GET  /transept/fonts` | the font families titles can use (`409` Transept off) |
//! | `POST /transept/scenes` | `PutTranseptScene {name, layers}` (operators) → `201 TranseptScene` |
//! | `GET/PUT/DELETE /transept/scenes/{id}` | one scene; `PutTranseptScene`, whole (operators; `409` a camera's scene); delete (operators) → `204` |
//! | `POST /transept/scenes/{id}/duplicate` | (operators) a copy made here → `201 TranseptScene` |
//! | `PUT  /transept/scene-order` | `SceneOrder {scenes}` (operators) → `TranseptScene[]` |
//! | `POST /transept/scenes/{id}/layers/{layer}/visible` | `LayerVisible {on}` (operators) → `TranseptScene` |
//! | `GET/POST /transept/global-layers` | `SceneLayer[]`; `SceneLayer` (admins) → `201 SceneLayer` |
//! | `PUT/DELETE /transept/global-layers/{id}` | `SceneLayer`, whole (admins) → `SceneLayer`; delete (admins) → `204` |
//! | `POST /transept/global-layers/{id}/visible` | `LayerVisible {on}` (operators) → `SceneLayer` |

use super::transept::{Who, run};
use super::*;
use protocol::{
    LayerVisible, PutTitleText, PutTranseptInput, PutTranseptScene, SceneLayer, SceneOrder,
    TranseptInputEntry, TranseptInputSource, TranseptScene,
};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/inputs", get(inputs).post(add_input))
        .route(
            "/transept/inputs/{id}",
            get(input).put(put_input).delete(delete_input),
        )
        .route(
            "/transept/inputs/{id}/text",
            axum::routing::put(put_title_text),
        )
        .route("/transept/fonts", get(fonts))
        // `GET /transept/scenes` is `api/transept.rs`'s (merged by method).
        .route("/transept/scenes", post(add_scene))
        .route(
            "/transept/scenes/{id}",
            get(scene).put(put_scene).delete(delete_scene),
        )
        .route("/transept/scenes/{id}/duplicate", post(duplicate_scene))
        .route("/transept/scene-order", axum::routing::put(order_scenes))
        .route(
            "/transept/scenes/{id}/layers/{layer}/visible",
            post(layer_visible),
        )
        .route(
            "/transept/global-layers",
            get(global_layers).post(add_global_layer),
        )
        .route(
            "/transept/global-layers/{id}",
            axum::routing::put(put_global_layer).delete(delete_global_layer),
        )
        .route("/transept/global-layers/{id}/visible", post(global_visible))
}

fn layer_no(s: &str, what: &str) -> Result<u32, Error> {
    s.parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| err(ErrorCode::BadRequest, format!("{what} is a number from 1")))
}

/// Runs a change by `who`, audited, answering `201` with what it made.
async fn created<T: serde::Serialize + Send + 'static>(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    who: Who,
    action: &str,
    detail: Value,
    f: impl FnOnce(&Arc<crate::transept::Transept>) -> Result<T, ApiError> + Send + 'static,
) -> Response {
    match run(app, access, peer, who, action, detail, true, move |t, _| {
        f(t)
    })
    .await
    {
        Ok(v) => (StatusCode::CREATED, axum::Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Runs a removal by `who`, audited, answering `204`.
async fn removed(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    who: Who,
    action: &str,
    detail: Value,
    f: impl FnOnce(&Arc<crate::transept::Transept>) -> Result<(), ApiError> + Send + 'static,
) -> Response {
    match run(app, access, peer, who, action, detail, true, move |t, _| {
        f(t)
    })
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

/// Titles are the collection's documents, operators' to change; any other input (or a title
/// made into one, or one that isn't there) is an admin's.
fn title_or_admin<const N: usize>(sources: [Option<&TranseptInputSource>; N]) -> Who {
    if sources
        .iter()
        .all(|s| matches!(s, Some(TranseptInputSource::Title { .. })))
    {
        Who::Operator
    } else {
        Who::Admin
    }
}

async fn inputs(State(app): State<AppState>) -> ApiResult<Vec<TranseptInputEntry>> {
    ok(app.shared.transept.status().inputs)
}

async fn input(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<TranseptInputEntry> {
    app.shared
        .transept
        .input(&id)
        .map(axum::Json)
        .map_err(Error)
}

async fn add_input(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: PutTranseptInput = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    // Its ID is made here, so the audit entry carries it.
    let id = uuid::Uuid::new_v4().to_string();
    let detail = json!({"input": id, "name": b.name, "source": b.source});
    let who = title_or_admin([Some(&b.source)]);
    created(
        &app,
        &access,
        peer,
        who,
        "transept.input.add",
        detail,
        move |t| t.add_input(&id, b),
    )
    .await
}

async fn put_input(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptInputEntry> {
    let b: PutTranseptInput = parse_body(&body)?;
    let detail = json!({"input": id, "name": b.name, "source": b.source});
    let now = app.shared.transept.input(&id).ok();
    let who = title_or_admin([Some(&b.source), now.as_ref().map(|i| &i.input.source)]);
    // (Checked again under the library's lock: the input may change in between.)
    let titles_only = matches!(who, Who::Operator);
    let r = run(
        &app,
        &access,
        peer,
        who,
        "transept.input.update",
        detail,
        true,
        move |t, _| t.update_input(&id, b, titles_only),
    )
    .await?;
    ok(r)
}

async fn delete_input(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let detail = json!({"input": id});
    let now = app.shared.transept.input(&id).ok();
    let who = title_or_admin([now.as_ref().map(|i| &i.input.source)]);
    let titles_only = matches!(who, Who::Operator);
    removed(
        &app,
        &access,
        peer,
        who,
        "transept.input.remove",
        detail,
        move |t| t.remove_input(&id, titles_only),
    )
    .await
}

async fn put_title_text(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptInputEntry> {
    let b: PutTitleText = parse_body(&body)?;
    let detail = json!({"input": id, "text": b.text, "subtext": b.subtext});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.title.text",
        detail,
        true,
        move |t, _| t.set_title_text(&id, b),
    )
    .await?;
    ok(r)
}

async fn fonts(State(app): State<AppState>) -> ApiResult<Vec<String>> {
    let t = app.shared.transept.clone();
    let r = tokio::task::spawn_blocking(move || t.fonts())
        .await
        .unwrap_or_else(|e| Err(ApiError::new(ErrorCode::Internal, e.to_string())))
        .map_err(Error)?;
    ok(r)
}

async fn scene(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<TranseptScene> {
    app.shared
        .transept
        .status()
        .scenes
        .into_iter()
        .find(|s| s.id == id)
        .map(axum::Json)
        .ok_or_else(|| err(ErrorCode::NotFound, format!("no scene {id}")))
}

/// What the audit keeps of a scene: its name and layers.
fn scene_detail(id: &str, b: &PutTranseptScene) -> Value {
    json!({"scene": id, "name": b.name, "layers": b.layers})
}

async fn add_scene(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: PutTranseptScene = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let id = uuid::Uuid::new_v4().to_string();
    let detail = scene_detail(&id, &b);
    created(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.add",
        detail,
        move |t| t.add_scene(&id, b),
    )
    .await
}

async fn put_scene(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let b: PutTranseptScene = parse_body(&body)?;
    let detail = scene_detail(&id, &b);
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.update",
        detail,
        true,
        move |t, _| t.update_scene(&id, b),
    )
    .await?;
    ok(r)
}

async fn delete_scene(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let detail = json!({"scene": id});
    removed(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.remove",
        detail,
        move |t| t.remove_scene(&id),
    )
    .await
}

async fn duplicate_scene(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let new_id = uuid::Uuid::new_v4().to_string();
    let detail = json!({"scene": new_id, "from": id});
    created(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.add",
        detail,
        move |t| t.duplicate_scene(&id, &new_id),
    )
    .await
}

async fn order_scenes(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<Vec<TranseptScene>> {
    let b: SceneOrder = parse_body(&body)?;
    let detail = json!({"scenes": b.scenes});
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.order",
        detail,
        true,
        move |t, _| t.order_scenes(&b.scenes),
    )
    .await?;
    ok(r)
}

async fn layer_visible(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path((id, layer)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let layer = layer_no(&layer, "a layer")?;
    let b: LayerVisible = parse_body(&body)?;
    let detail = json!({"scene": id, "layer": layer, "on": b.on});
    // Shown and hidden often in a show: not audited (a refusal is).
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.scene.layer",
        detail,
        false,
        move |t, _| t.set_layer_visible(&id, layer, b.on),
    )
    .await?;
    ok(r)
}

async fn global_layers(State(app): State<AppState>) -> ApiResult<Vec<SceneLayer>> {
    ok(app.shared.transept.status().global_layers)
}

async fn add_global_layer(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: SceneLayer = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let detail = json!({"layer": b});
    created(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.global.add",
        detail,
        move |t| t.add_global_layer(b),
    )
    .await
}

async fn put_global_layer(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<SceneLayer> {
    let id = layer_no(&id, "a global layer")?;
    let b: SceneLayer = parse_body(&body)?;
    let detail = json!({"id": id, "layer": b});
    let r = run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.global.update",
        detail,
        true,
        move |t, _| t.update_global_layer(id, b),
    )
    .await?;
    ok(r)
}

async fn delete_global_layer(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let id = match layer_no(&id, "a global layer") {
        Ok(id) => id,
        Err(e) => return e.into_response(),
    };
    removed(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.global.remove",
        json!({"id": id}),
        move |t| t.remove_global_layer(id),
    )
    .await
}

async fn global_visible(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<SceneLayer> {
    let id = layer_no(&id, "a global layer")?;
    let b: LayerVisible = parse_body(&body)?;
    let r = run(
        &app,
        &access,
        peer,
        Who::Operator,
        "transept.global.visible",
        json!({"id": id, "on": b.on}),
        false,
        move |t, _| t.set_global_visible(id, b.on),
    )
    .await?;
    ok(r)
}

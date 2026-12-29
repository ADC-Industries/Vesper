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

use super::*;
use protocol::{
    LayerVisible, PutTitleText, PutTranseptInput, PutTranseptScene, SceneLayer, SceneOrder,
    TranseptInputEntry, TranseptScene,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/inputs", get(inputs).post(add_input))
        .route(
            "/transept/inputs/{id}",
            get(input).put(put_input).delete(delete_input),
        )
        .route("/transept/inputs/{id}/text", put(put_title_text))
        .route("/transept/fonts", get(fonts))
        .route(
            "/transept/scenes/{id}",
            get(scene).put(put_scene).delete(delete_scene),
        )
        .route("/transept/scenes/{id}/duplicate", post(duplicate_scene))
        .route("/transept/scene-order", put(order_scenes))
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
            put(put_global_layer).delete(delete_global_layer),
        )
        .route("/transept/global-layers/{id}/visible", post(global_visible))
}

async fn inputs(State(api): State<Api>) -> ApiResult<Vec<TranseptInputEntry>> {
    api.run(|s| Ok(s.transept.status().inputs)).await
}

async fn input(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<TranseptInputEntry> {
    api.run(move |s| s.transept.input(&id)).await
}

async fn add_input(State(api): State<Api>, who: Caller, body: Bytes) -> Made<TranseptInputEntry> {
    let b: PutTranseptInput = parse_body(&body)?;
    let id = new_id(who)?;
    api.made(move |s| s.transept.add_input(&id, b)).await
}

async fn put_input(
    State(api): State<Api>,
    who: Caller,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptInputEntry> {
    let b: PutTranseptInput = parse_body(&body)?;
    api.run(move |s| s.transept.update_input(&id, b, who.titles_only))
        .await
}

async fn delete_input(State(api): State<Api>, who: Caller, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.transept.remove_input(&id, who.titles_only))
        .await
}

async fn put_title_text(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptInputEntry> {
    let b: PutTitleText = parse_body(&body)?;
    api.run(move |s| s.transept.set_title_text(&id, b)).await
}

async fn fonts(State(api): State<Api>) -> ApiResult<Vec<String>> {
    api.run(|s| s.transept.fonts()).await
}

async fn scene(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<TranseptScene> {
    api.run(move |s| {
        s.transept
            .status()
            .scenes
            .into_iter()
            .find(|x| x.id == id)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no scene {id}")))
    })
    .await
}

pub(super) async fn add_scene(
    State(api): State<Api>,
    who: Caller,
    body: Bytes,
) -> Made<TranseptScene> {
    let b: PutTranseptScene = parse_body(&body)?;
    let id = new_id(who)?;
    api.made(move |s| s.transept.add_scene(&id, b)).await
}

async fn put_scene(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let b: PutTranseptScene = parse_body(&body)?;
    api.run(move |s| s.transept.update_scene(&id, b)).await
}

async fn delete_scene(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.transept.remove_scene(&id)).await
}

async fn duplicate_scene(
    State(api): State<Api>,
    who: Caller,
    Path(id): Path<String>,
) -> Made<TranseptScene> {
    let to = new_id(who)?;
    api.made(move |s| s.transept.duplicate_scene(&id, &to))
        .await
}

async fn order_scenes(State(api): State<Api>, body: Bytes) -> ApiResult<Vec<TranseptScene>> {
    let b: SceneOrder = parse_body(&body)?;
    api.run(move |s| s.transept.order_scenes(&b.scenes)).await
}

async fn layer_visible(
    State(api): State<Api>,
    Path((id, layer)): Path<(String, String)>,
    body: Bytes,
) -> ApiResult<TranseptScene> {
    let layer = access::layer_no(&layer, "a layer").map_err(Error)?;
    let b: LayerVisible = parse_body(&body)?;
    api.run(move |s| s.transept.set_layer_visible(&id, layer, b.on))
        .await
}

async fn global_layers(State(api): State<Api>) -> ApiResult<Vec<SceneLayer>> {
    api.run(|s| Ok(s.transept.status().global_layers)).await
}

async fn add_global_layer(State(api): State<Api>, body: Bytes) -> Made<SceneLayer> {
    let b: SceneLayer = parse_body(&body)?;
    api.made(move |s| s.transept.add_global_layer(b)).await
}

async fn put_global_layer(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<SceneLayer> {
    let id = access::layer_no(&id, "a global layer").map_err(Error)?;
    let b: SceneLayer = parse_body(&body)?;
    api.run(move |s| s.transept.update_global_layer(id, b))
        .await
}

async fn delete_global_layer(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    let id = access::layer_no(&id, "a global layer").map_err(Error)?;
    api.gone(move |s| s.transept.remove_global_layer(id)).await
}

async fn global_visible(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<SceneLayer> {
    let id = access::layer_no(&id, "a global layer").map_err(Error)?;
    let b: LayerVisible = parse_body(&body)?;
    api.run(move |s| s.transept.set_global_visible(id, b.on))
        .await
}

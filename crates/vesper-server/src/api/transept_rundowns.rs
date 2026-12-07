//! `/transept/rundowns…` and `/transept/rundown…`: Transept's rundowns ([`crate::transept`]'s
//! `rundowns`; capability `transeptRundowns`). Reads: any paired client. Writing rundowns:
//! admins, audited (`transept.rundown.*`). Show time (the active rundown, going to an item,
//! next and previous): operators, not audited (a show does it often; a refusal is).
//!
//! | Route | |
//! |---|---|
//! | `GET/POST /transept/rundowns` | `TranseptRundown[]`; `PutTranseptRundown` (admins) → `201 TranseptRundown` |
//! | `GET/PUT/DELETE /transept/rundowns/{id}` | one rundown; `PutTranseptRundown`, whole (admins); delete (admins) → `204` |
//! | `POST /transept/rundowns/{id}/duplicate` | (admins) a copy → `201 TranseptRundown` |
//! | `PUT  /transept/rundowns/{id}/item-order` | `RundownItemOrder {items}` (admins) → `TranseptRundown` |
//! | `GET/PUT /transept/rundown` | `RundownState`; `PutActiveRundown {rundown?}` (operators) → `RundownState` |
//! | `POST /transept/rundown/go` | `GoToItem {item}` (operators): its scene on preview → `RundownState` |
//! | `POST /transept/rundown/next`, `…/previous` | (operators) the next or previous item → `RundownState` |

use super::transept::{Who, run};
use super::*;
use protocol::{
    GoToItem, PutActiveRundown, PutTranseptRundown, RundownItemOrder, RundownState, TranseptRundown,
};
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/transept/rundowns", get(rundowns).post(add_rundown))
        .route(
            "/transept/rundowns/{id}",
            get(rundown).put(put_rundown).delete(delete_rundown),
        )
        .route("/transept/rundowns/{id}/duplicate", post(duplicate_rundown))
        .route(
            "/transept/rundowns/{id}/item-order",
            axum::routing::put(order_items),
        )
        .route("/transept/rundown", get(state).put(put_active))
        .route("/transept/rundown/go", post(go))
        .route("/transept/rundown/next", post(next))
        .route("/transept/rundown/previous", post(previous))
}

/// What the audit keeps of a rundown: its name, date and how many items.
fn detail(id: &str, b: &PutTranseptRundown) -> Value {
    json!({"rundown": id, "name": b.name, "date": b.date, "items": b.items.len()})
}

/// Runs an admin's change, audited, answering `status` with what it gave.
async fn admin<T: serde::Serialize + Send + 'static>(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    action: &str,
    detail: Value,
    status: StatusCode,
    f: impl FnOnce(&Arc<crate::transept::Transept>) -> Result<T, ApiError> + Send + 'static,
) -> Response {
    match run(
        app,
        access,
        peer,
        Who::Admin,
        action,
        detail,
        true,
        move |t, _| f(t),
    )
    .await
    {
        Ok(v) => (status, axum::Json(v)).into_response(),
        Err(e) => e.into_response(),
    }
}

/// Runs an operator's show-time step, not audited.
async fn operator(
    app: &AppState,
    access: &Access,
    peer: SocketAddr,
    action: &str,
    detail: Value,
    f: impl FnOnce(&Arc<crate::transept::Transept>) -> Result<RundownState, ApiError> + Send + 'static,
) -> ApiResult<RundownState> {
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

async fn rundowns(State(app): State<AppState>) -> ApiResult<Vec<TranseptRundown>> {
    ok(app.shared.transept.status().rundowns)
}

async fn rundown(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<TranseptRundown> {
    app.shared
        .transept
        .rundown(&id)
        .map(axum::Json)
        .map_err(Error)
}

async fn add_rundown(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> Response {
    let b: PutTranseptRundown = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let id = uuid::Uuid::new_v4().to_string();
    let d = detail(&id, &b);
    admin(
        &app,
        &access,
        peer,
        "transept.rundown.add",
        d,
        StatusCode::CREATED,
        move |t| t.add_rundown(&id, b),
    )
    .await
}

async fn put_rundown(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let b: PutTranseptRundown = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let d = detail(&id, &b);
    admin(
        &app,
        &access,
        peer,
        "transept.rundown.update",
        d,
        StatusCode::OK,
        move |t| t.update_rundown(&id, b),
    )
    .await
}

async fn delete_rundown(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let d = json!({"rundown": id});
    match run(
        &app,
        &access,
        peer,
        Who::Admin,
        "transept.rundown.remove",
        d,
        true,
        move |t, _| t.remove_rundown(&id),
    )
    .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    }
}

async fn duplicate_rundown(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    let new_id = uuid::Uuid::new_v4().to_string();
    let d = json!({"rundown": new_id, "from": id});
    admin(
        &app,
        &access,
        peer,
        "transept.rundown.add",
        d,
        StatusCode::CREATED,
        move |t| t.duplicate_rundown(&id, &new_id),
    )
    .await
}

async fn order_items(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let b: RundownItemOrder = match parse_body(&body) {
        Ok(b) => b,
        Err(e) => return e.into_response(),
    };
    let d = json!({"rundown": id, "items": b.items});
    admin(
        &app,
        &access,
        peer,
        "transept.rundown.order",
        d,
        StatusCode::OK,
        move |t| t.order_rundown_items(&id, &b.items),
    )
    .await
}

async fn state(State(app): State<AppState>) -> ApiResult<RundownState> {
    ok(app.shared.transept.rundown_state())
}

async fn put_active(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<RundownState> {
    let b: PutActiveRundown = parse_body(&body)?;
    let d = json!({"rundown": b.rundown});
    operator(
        &app,
        &access,
        peer,
        "transept.rundown.active",
        d,
        move |t| t.set_active_rundown(b.rundown.as_deref()),
    )
    .await
}

async fn go(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
    body: Bytes,
) -> ApiResult<RundownState> {
    let b: GoToItem = parse_body(&body)?;
    let d = json!({"item": b.item});
    operator(&app, &access, peer, "transept.rundown.go", d, move |t| {
        t.go_to_item(&b.item)
    })
    .await
}

async fn next(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<RundownState> {
    operator(
        &app,
        &access,
        peer,
        "transept.rundown.next",
        json!({}),
        |t| t.step_rundown(true),
    )
    .await
}

async fn previous(
    State(app): State<AppState>,
    axum::Extension(access): axum::Extension<Access>,
    axum::Extension(peer): axum::Extension<SocketAddr>,
) -> ApiResult<RundownState> {
    operator(
        &app,
        &access,
        peer,
        "transept.rundown.previous",
        json!({}),
        |t| t.step_rundown(false),
    )
    .await
}

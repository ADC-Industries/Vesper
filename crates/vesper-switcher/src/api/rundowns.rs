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

use super::*;
use protocol::{
    GoToItem, PutActiveRundown, PutTranseptRundown, RundownItemOrder, RundownState, TranseptRundown,
};

pub(super) fn routes() -> Router<Api> {
    Router::new()
        .route("/transept/rundowns", get(rundowns).post(add_rundown))
        .route(
            "/transept/rundowns/{id}",
            get(rundown).put(put_rundown).delete(delete_rundown),
        )
        .route("/transept/rundowns/{id}/duplicate", post(duplicate_rundown))
        .route("/transept/rundowns/{id}/item-order", put(order_items))
        .route("/transept/rundown", get(state).put(put_active))
        .route("/transept/rundown/go", post(go))
        .route("/transept/rundown/next", post(next))
        .route("/transept/rundown/previous", post(previous))
}

async fn rundowns(State(api): State<Api>) -> ApiResult<Vec<TranseptRundown>> {
    api.run(|s| Ok(s.transept.status().rundowns)).await
}

async fn rundown(State(api): State<Api>, Path(id): Path<String>) -> ApiResult<TranseptRundown> {
    api.run(move |s| s.transept.rundown(&id)).await
}

async fn add_rundown(State(api): State<Api>, who: Caller, body: Bytes) -> Made<TranseptRundown> {
    let b: PutTranseptRundown = parse_body(&body)?;
    let id = new_id(who)?;
    api.made(move |s| s.transept.add_rundown(&id, b)).await
}

async fn put_rundown(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptRundown> {
    let b: PutTranseptRundown = parse_body(&body)?;
    api.run(move |s| s.transept.update_rundown(&id, b)).await
}

async fn delete_rundown(State(api): State<Api>, Path(id): Path<String>) -> Gone {
    api.gone(move |s| s.transept.remove_rundown(&id)).await
}

async fn duplicate_rundown(
    State(api): State<Api>,
    who: Caller,
    Path(id): Path<String>,
) -> Made<TranseptRundown> {
    let to = new_id(who)?;
    api.made(move |s| s.transept.duplicate_rundown(&id, &to))
        .await
}

async fn order_items(
    State(api): State<Api>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<TranseptRundown> {
    let b: RundownItemOrder = parse_body(&body)?;
    api.run(move |s| s.transept.order_rundown_items(&id, &b.items))
        .await
}

async fn state(State(api): State<Api>) -> ApiResult<RundownState> {
    api.run(|s| Ok(s.transept.rundown_state())).await
}

async fn put_active(State(api): State<Api>, body: Bytes) -> ApiResult<RundownState> {
    let b: PutActiveRundown = parse_body(&body)?;
    api.run(move |s| s.transept.set_active_rundown(b.rundown.as_deref()))
        .await
}

async fn go(State(api): State<Api>, body: Bytes) -> ApiResult<RundownState> {
    let b: GoToItem = parse_body(&body)?;
    api.run(move |s| s.transept.go_to_item(&b.item)).await
}

async fn next(State(api): State<Api>) -> ApiResult<RundownState> {
    api.run(|s| s.transept.step_rundown(true)).await
}

async fn previous(State(api): State<Api>) -> ApiResult<RundownState> {
    api.run(|s| s.transept.step_rundown(false)).await
}

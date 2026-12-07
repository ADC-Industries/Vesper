//! Transept's **rundowns**: the service's items in order, each with the scene it uses, kept with
//! Transept's settings (`/api/v1/transept/rundowns`, capability `transeptRundowns`). Admins
//! write them; operators pick the active rundown and step through it: going to an item puts
//! its scene on **preview** (never straight to program), and Take stays the operator's. See the
//! README, "Rundowns".

use crate::TranseptTransition;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Rundowns on one box, at most.
pub const TRANSEPT_MAX_RUNDOWNS: usize = 64;

/// Items in one rundown, at most.
pub const TRANSEPT_MAX_RUNDOWN_ITEMS: usize = 200;

/// An item's longest planned length, seconds (12 hours).
pub const TRANSEPT_MAX_ITEM_SECONDS: u32 = 43_200;

/// A rundown: a service's items in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptRundown {
    /// UUID, kept.
    pub id: String,
    /// 1–64 characters.
    pub name: String,
    /// The day it is for, `YYYY-MM-DD` (absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub date: Option<String>,
    /// Its items, in order.
    #[serde(default)]
    pub items: Vec<RundownItem>,
}

/// One item of a rundown. The server always sends `id` and `notes`; in a request `id` may be
/// left out or `""` (a new item, numbered by the server) and `notes` too (none).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RundownItem {
    /// UUID, kept while the item stays in its rundown (`""` in a request: a new item).
    #[serde(default)]
    #[ts(optional, as = "Option<String>")]
    pub id: String,
    /// 1–100 characters.
    pub title: String,
    /// The scene it puts on preview: a scene's ID.
    pub scene: String,
    /// Notes for the operator (at most 2000 characters).
    #[serde(default)]
    #[ts(optional, as = "Option<String>")]
    pub notes: String,
    /// Its planned length, seconds (1–[`TRANSEPT_MAX_ITEM_SECONDS`]; absent: open-ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub length: Option<u32>,
    /// The transition to use for it (absent: the switcher's own). Going to the item makes it
    /// the next transition; going to an item without one puts back the one from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub transition: Option<TranseptTransition>,
}

/// `POST /api/v1/transept/rundowns` and `PUT /api/v1/transept/rundowns/{id}` (admins): a
/// rundown whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptRundown {
    /// 1–64 characters.
    pub name: String,
    /// `YYYY-MM-DD` (absent or `""`: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub date: Option<String>,
    /// Its items, in order (an item's `id` kept when it has one of the rundown's).
    #[serde(default)]
    pub items: Vec<RundownItem>,
}

/// `PUT /api/v1/transept/rundowns/{id}/item-order` (admins): every item's ID in the new order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RundownItemOrder {
    /// Every item's ID, each once.
    pub items: Vec<String>,
}

/// `PUT /api/v1/transept/rundown` (operators): the active rundown (absent: none).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutActiveRundown {
    /// A rundown's ID (absent: no rundown active).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rundown: Option<String>,
}

/// `POST /api/v1/transept/rundown/go` (operators): the item to go to (its scene on preview).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GoToItem {
    /// An item of the active rundown.
    pub item: String,
}

/// Where the show is in the active rundown (`TranseptStatus.rundown`). Not kept: a server
/// restart starts with no rundown active.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RundownState {
    /// The active rundown's ID (absent: none active; the rest is then absent too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rundown: Option<String>,
    /// The item last gone to (its scene put on preview): next and previous step from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cued: Option<String>,
    /// The item on air: the last one whose scene went to program after it was gone to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on_air: Option<String>,
    /// When `onAir`'s scene went to program, ms since the Unix epoch (the server's clock):
    /// its elapsed time, and with its `length` the time left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub on_air_since: Option<u64>,
    /// Program has left `onAir`'s scene (a scene picked by hand went to program): the rundown
    /// is held there until an item goes to program again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub held: bool,
    /// The item the next step goes to (absent: the end of the rundown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next: Option<String>,
}

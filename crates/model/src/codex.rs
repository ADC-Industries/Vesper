//! Vesper Codex: the site's content store (see `docs/CODEX-PLAN.md`).
//!
//! One Codex per site, on the site's server. Its content is split into **collections** (per
//! campus, ministry or room), each holding the collection kinds (presentations, libraries,
//! playlists, themes, media, bins, global groups, and the documents slide actions refer to).
//! The sidebar shelves of presentations stay [`Library`](crate::Library) documents inside a
//! collection.
//!
//! ```text
//! <data>/codex/codex.json                          CodexInfo
//! <data>/codex/collections/<id>/collection.json    Collection
//! <data>/codex/collections/<id>/portable/<kind>/   the collection's documents
//! <data>/codex/media/<sha256>.<ext>                managed media, shared by all collections
//! <data>/codex/collections/<id>/changes.jsonl     the collection's change log (ChangeEntry)
//! <data>/codex/trash/<entry>.json                  a deleted document (TrashEntry)
//! <data>/codex/trash.jsonl                         the trash's index (TrashEntry without documents)
//! <data>/codex/collection-trash/<id>/              a deleted collection, intact, with its
//!                                                  deleted.json (CollectionDeletion)
//! <data>/machine/codex.json                        CodexConfig (this box: role, active collection)
//! ```

use crate::common::{Color, SortKey, is_default};
use crate::ids::{CodexId, CollectionId, MediaBinId, MediaBinItemId, PlaylistId};
use crate::{Document, DocumentKind};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The Codex itself (`codex/codex.json`, singleton on the box that holds the site's Codex).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexInfo {
    /// Schema version.
    #[serde(default = "crate::migrate::schema_v1")]
    pub schema_version: u32,
    /// The Codex's ID.
    pub id: CodexId,
    /// When it was created (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_at: String,
}

/// What a collection is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CollectionPurpose {
    /// Presentation content for Vesper and Oriel.
    #[default]
    Content,
    /// Signage content for Vesper Narthex.
    Signage,
    /// Value from a newer schema.
    #[serde(other)]
    Unknown,
}

/// One collection of the Codex (`codex/collections/<id>/collection.json`): a campus, ministry or
/// room's content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    /// Schema version.
    #[serde(default = "crate::migrate::schema_v1")]
    pub schema_version: u32,
    /// Collection ID.
    pub id: CollectionId,
    /// Name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub description: Option<String>,
    /// Colour in lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub color: Option<Color>,
    /// Order in the collection list.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sort_key: SortKey,
    /// What the collection is for.
    #[serde(default, skip_serializing_if = "is_default")]
    pub purpose: CollectionPurpose,
    /// When it was created (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created_at: String,
}

/// This box's part in the site's Codex.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CodexRole {
    /// This box holds the site's Codex (`codex/`).
    #[default]
    Host,
    /// This box mirrors one collection of another box's Codex (`codex-cache/`); its own Codex
    /// is kept intact, dormant, until it leaves that site.
    Client,
    /// This box joined a site whose server hosts a Codex: its own Codex is dormant (kept
    /// intact, read only) while the first copy of the site's collection arrives; then the box
    /// is a `client`. Leaving the site wakes it.
    Dormant,
    /// Value from a newer schema.
    #[serde(other)]
    Unknown,
}

/// Which Codex a Vesper box in a site shows (set per box in Vesper Site Manager ▸ Devices on the site's
/// server; a newly joined box uses the site server's until set otherwise). Every Vesper keeps
/// its own Codex either way: `site` copies one collection of the site server's Codex and shows
/// it (role `client`, its own Codex dormant meanwhile); `own` shows its own Codex (role `host`)
/// and offers it to the site as one of its Codexes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CodexFollow {
    /// The site server's Codex (the default).
    #[default]
    Site,
    /// This box's own Codex.
    Own,
    /// The own Codex of another box of the site (`CodexConfig::follow_codex` says which).
    Other,
    /// Value from a newer schema (read as `site`).
    #[serde(other)]
    Unknown,
}

impl CodexFollow {
    /// `own` (anything else follows the site's server).
    pub fn is_own(self) -> bool {
        self == CodexFollow::Own
    }
}

/// The Codex a client box follows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexLink {
    /// Server ID of the box holding the Codex.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub server_id: String,
    /// Its IDN device fingerprint.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fingerprint: String,
}

/// This box's Codex settings (`machine/codex.json`, machine-local singleton).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CodexConfig {
    /// Schema version.
    #[serde(default = "crate::migrate::schema_v1")]
    pub schema_version: u32,
    /// This box's role (always written).
    #[serde(default)]
    pub role: CodexRole,
    /// The collection this box shows (its active collection).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub collection: Option<CollectionId>,
    /// The Codex a client box follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex: Option<CodexLink>,
    /// While this box follows another site's Codex (role `client`): its own Codex's active
    /// collection, shown again when the box leaves that site (its own Codex is kept intact,
    /// dormant, meanwhile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub own_collection: Option<CollectionId>,
    /// In a site: which Codex this box shows, as the site's server last said
    /// ([`CodexFollow`]; kept here so a box away from the site keeps it).
    #[serde(default, skip_serializing_if = "is_site")]
    #[cfg_attr(feature = "ts", ts(as = "Option<CodexFollow>", optional))]
    pub follow: CodexFollow,
    /// With `follow` `other`: the box whose own Codex this box shows (its server ID and its
    /// fingerprint in the site).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub follow_codex: Option<CodexLink>,
    /// On a show box: which playlists' media it keeps on its disk.
    #[serde(default, skip_serializing_if = "crate::common::is_default")]
    #[cfg_attr(feature = "ts", ts(as = "Option<CodexKeep>", optional))]
    pub keep: CodexKeep,
}

/// Which playlists' media a show box keeps on its disk ([`CodexConfig::keep`]). Its media bins'
/// are always kept; everything else is copied when it is triggered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CodexKeep {
    /// Every playlist's (the default).
    #[default]
    All,
    /// Only those of playlists marked for this server, dated from yesterday to 14 days ahead, or
    /// used on it in the last 14 days, for a small disk.
    Upcoming,
    /// Value from a newer schema (read as `all`).
    #[serde(other)]
    Unknown,
}

fn is_site(f: &CodexFollow) -> bool {
    *f == CodexFollow::Site
}

/// How a document changed (change log).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DocChange {
    /// A new document (also a restored one).
    Added,
    /// Its content changed.
    Changed,
    /// Deleted.
    Removed,
    /// Value from a newer schema.
    #[serde(other)]
    Unknown,
}

/// Who made a change: the client (a paired client's key name and id, or the server machine)
/// and the machine the write came in through.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChangeBy {
    /// The client's name (`server machine` for the server machine itself, `reload` for a reload
    /// from disk).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// The paired client's id (its site key's id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub client_id: Option<String>,
    /// The server ID of the box the write came in through.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub machine: String,
}

/// One entry of a collection's change log (`changes.jsonl`): a document was added, changed or
/// removed. `seq` grows by one per entry and never repeats within a collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChangeEntry {
    /// Position in the log (1, 2, …).
    pub seq: u64,
    /// When (RFC 3339 UTC).
    pub at: String,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: Uuid,
    /// What happened.
    pub change: DocChange,
    /// The document's revision after the change (not for removals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub revision: Option<String>,
    /// Who.
    #[serde(default)]
    pub by: ChangeBy,
}

/// A deleted document in the Codex trash (`codex/trash/<id>.json`), kept 30 days. Restoring it
/// recreates the document with its ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntry {
    /// Schema version.
    #[serde(default = "crate::migrate::schema_v1")]
    pub schema_version: u32,
    /// The trash entry's ID.
    pub id: Uuid,
    /// The collection the document was deleted from.
    pub collection: CollectionId,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub doc_id: Uuid,
    /// Its name, for lists.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// When it was deleted (RFC 3339 UTC).
    pub deleted_at: String,
    /// When it leaves the trash for good (RFC 3339 UTC).
    pub expires_at: String,
    /// Who deleted it.
    #[serde(default)]
    pub by: ChangeBy,
    /// The document as it was (absent in the trash's index, `trash.jsonl`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<serde_json::Value>,
    /// Documents deleted with it, restored with it: a playlist folder's sub-folders and
    /// playlists, parents first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtree: Vec<serde_json::Value>,
    /// What the delete moved out of it (a playlist folder's or bin's contents moved `up` or
    /// `move`d): the restore's `putBack` returns those still where the delete put them.
    /// (Kept in the entry's file; the index keeps how many in `movedCount`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<MovedContents>,
    /// How many playlists and bin items `moved` names (kept in the index too).
    #[serde(default, skip_serializing_if = "is_default")]
    pub moved_count: usize,
    /// How many documents `subtree` holds (kept in the index, which leaves `subtree` out).
    #[serde(default, skip_serializing_if = "is_default")]
    pub subtree_count: usize,
}

/// What a delete of a playlist folder, a media bin or a bin folder moved out of it (its
/// contents moved `up` a level or `move`d elsewhere), from where to where: in the delete's
/// answer and kept with its trash entry, so a restore can put them back
/// (`POST /codex/trash/{id}/restore {"putBack": true}`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedContents {
    /// Playlists and folders moved out of a deleted playlist folder.
    #[serde(default)]
    pub playlists: Vec<MovedPlaylist>,
    /// Bins moved up out of a deleted bin folder (nothing goes to the trash: a bin folder is no
    /// document; they go back with `PUT /media-bins/{id} {"folder": from}`).
    #[serde(default)]
    pub bins: Vec<MovedBin>,
    /// Items of deleted bins moved into another bin.
    #[serde(default)]
    pub items: Vec<MovedItems>,
}

impl MovedContents {
    /// Nothing moved.
    pub fn is_empty(&self) -> bool {
        self.playlists.is_empty() && self.bins.is_empty() && self.items.is_empty()
    }

    /// The playlists and bin items it names (what a trash restore can put back).
    pub fn count(&self) -> usize {
        self.playlists.len() + self.items.iter().map(|i| i.items.len()).sum::<usize>()
    }
}

/// A playlist or folder a folder's delete moved out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedPlaylist {
    /// The playlist or folder.
    pub id: PlaylistId,
    /// The deleted folder it was in.
    pub from: PlaylistId,
    /// Its place there.
    pub sort_key: SortKey,
    /// The folder it went to (`null`: the top level).
    pub to: Option<PlaylistId>,
}

/// A bin a bin folder's delete moved up a level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedBin {
    /// The bin.
    pub id: MediaBinId,
    /// Its folder before, outermost first.
    pub from: Vec<String>,
    /// Its folder after.
    pub to: Vec<String>,
}

/// The items of a deleted bin moved into another bin (with their IDs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedItems {
    /// The deleted bin.
    pub from: MediaBinId,
    /// The bin they went into.
    pub to: MediaBinId,
    /// The items, in their order.
    pub items: Vec<MediaBinItemId>,
}

/// Why a collection is in the collection trash (`codex/collection-trash/<id>/deleted.json`,
/// next to its `collection.json`). A deleted collection keeps every file it had; it stays until
/// it is restored or deleted for good (no expiry).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionDeletion {
    /// Schema version.
    #[serde(default = "crate::migrate::schema_v1")]
    pub schema_version: u32,
    /// When it was deleted (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub deleted_at: String,
    /// Who deleted it.
    #[serde(default)]
    pub by: ChangeBy,
}

impl Default for CodexInfo {
    fn default() -> Self {
        CodexInfo {
            schema_version: crate::SCHEMA_VERSION,
            id: CodexId::new(),
            created_at: String::new(),
        }
    }
}

impl Default for Collection {
    fn default() -> Self {
        Collection {
            schema_version: crate::SCHEMA_VERSION,
            id: CollectionId::new(),
            name: String::new(),
            description: None,
            color: None,
            sort_key: SortKey::new(),
            purpose: CollectionPurpose::Content,
            created_at: String::new(),
        }
    }
}

impl Default for CodexConfig {
    fn default() -> Self {
        CodexConfig {
            schema_version: crate::SCHEMA_VERSION,
            role: CodexRole::Host,
            collection: None,
            codex: None,
            own_collection: None,
            follow: CodexFollow::Site,
            follow_codex: None,
            keep: CodexKeep::All,
        }
    }
}

impl Document for CodexInfo {
    const KIND: DocumentKind = DocumentKind::CodexInfo;
    fn id(&self) -> Uuid {
        Uuid::nil()
    }
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

impl Document for Collection {
    const KIND: DocumentKind = DocumentKind::Collection;
    fn id(&self) -> Uuid {
        self.id.0
    }
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

impl Document for CodexConfig {
    const KIND: DocumentKind = DocumentKind::CodexConfig;
    fn id(&self) -> Uuid {
        Uuid::nil()
    }
    fn schema_version(&self) -> u32 {
        self.schema_version
    }
    fn portable() -> bool {
        false
    }
}

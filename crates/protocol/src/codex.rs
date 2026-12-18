//! Vesper Codex (`/api/v1/codex/...`): the site's content store, its collections, this box's
//! active collection, each collection's change log and the trash, media, search, and on show
//! boxes the copy they follow. Settings backups are in [`crate::backup`]. See the protocol
//! README's Codex section. Servers with it announce the `codex` capability.
//!
//! - **Status** ([`CodexStatus`]): the Codex's ID, this box's role and active collection, basic
//!   counts and its media library; on a show box how its copy syncs ([`CodexSync`]).
//! - **Collections** ([`CollectionSummary`]): CRUD with revisions (`If-Match`, `409` with
//!   `current`); a deleted collection goes to the collection trash ([`DeletedCollection`]),
//!   intact, until it is restored or deleted for good. The collection a box shows can't be
//!   deleted.
//! - **Assignment** ([`SetAssignment`]): the collection this box shows.
//! - **Change log** ([`CollectionChanges`]): what changed since a `seq`; `resync` when the log
//!   no longer reaches back that far.
//! - **Trash** ([`TrashItem`]): deleted documents, restorable for 30 days with their IDs.
//! - **Uploads** ([`CreateUpload`], [`UploadInfo`], [`UploadFinished`]): resumable media uploads
//!   (`Content-Range` chunks, SHA-256 checked, content-addressed and deduplicated).
//! - **Media** ([`CollectionMedia`], [`RelinkTarget`], [`CodexStorage`]): availability now,
//!   relinks, storage usage.
//! - **Search** ([`SearchResults`]): documents matching a query, in one collection or all.
//! - **Show boxes**: a show box's `409 codexElsewhere` names the Codex box ([`CodexBox`]).
//! - **Events:** `codexChanged {parts, collection?}` ([`CodexPart`]): refetch those parts.

use model::{
    AssetLocation, ChangeBy, ChangeEntry, CodexFollow, CodexId, CodexRole, Collection,
    CollectionId, DocumentKind, MediaAsset, MediaAssetId, MediaBinId, MediaBinItemId, MediaRootId,
    RelinkMethod,
};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

/// `GET /api/v1/codex`: this box's view of the site's Codex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexStatus {
    /// The Codex's ID.
    pub id: CodexId,
    /// This box's part in it (`host`: it holds the Codex).
    pub role: CodexRole,
    /// The collection this box shows (its active collection); the content routes act on it.
    pub collection: CollectionId,
    /// Its name.
    pub collection_name: String,
    /// Collections in the Codex.
    pub collections: u32,
    /// Documents in every collection.
    pub documents: u64,
    /// Entries in the trash.
    pub trash: u32,
    /// Collections in the collection trash.
    #[serde(default)]
    pub deleted_collections: u32,
    /// The Codex's media library (on the box that hosts the Codex).
    #[serde(default)]
    pub media_library: MediaLibraryStatus,
    /// On a show box (role `client`, or `dormant` while the first copy arrives): how its
    /// mirror of the site's Codex stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sync: Option<CodexSync>,
    /// This box's own Codex is dormant (role `client`): its active collection, shown again
    /// when the box leaves the site. The own Codex is kept intact meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub dormant_collection: Option<CollectionId>,
    /// On the box that hosts the Codex: the show boxes that followed a collection in the last
    /// 24 hours, from their requests over the box-to-Codex link (G14).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<CodexBoxSync>>", optional)]
    pub boxes: Vec<CodexBoxSync>,
    /// In a site: which Codex this box shows, as the site's server set it (`site` outside a
    /// site, and on the site's server itself, which always shows its own).
    #[serde(default)]
    pub follow: CodexFollow,
}

/// One Codex of the site (`GET /api/v1/codex/site`). Every Vesper server keeps its own Codex;
/// the site's are the site server's and those of the boxes set to show their own
/// ([`CodexFollow::Own`]). Oriel reaches each over REST with its site key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteCodex {
    /// The server holding it (`GET /api/v1/server`'s `id`).
    pub server_id: String,
    /// That server's name.
    pub name: String,
    /// The Codex's ID, once heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub codex_id: Option<CodexId>,
    /// Base URLs of its REST API (`http://host:port`, without `/api/v1`), as far as known.
    pub addresses: Vec<String>,
    /// It is the site server's Codex.
    #[serde(default)]
    pub site_server: bool,
    /// It is the Codex of the server asked (its own, shown there).
    #[serde(default)]
    pub this_server: bool,
    /// Heard from in the last 10 minutes (the site server's own: always).
    pub online: bool,
    /// When the site's server last heard from it (RFC 3339 UTC; absent for its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_seen: Option<String>,
}

/// `GET /api/v1/codex/site`: the site's Codexes as this server knows them (a box asks the
/// site's server over its link; outside a site, only its own).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteCodexes {
    /// The Codexes, the site server's first, then by name.
    pub codexes: Vec<SiteCodex>,
    /// The server ID of the Codex this server shows (its own, or the site server's it
    /// copies), once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shown: Option<String>,
    /// Why the list may be short (the site's server can't be reached from this box now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// A Vesper box of the site and the Codex it shows (`GET /api/v1/codex/box-codex`, on the
/// site's server: Site ▸ Devices' Codex picker). A box is listed once it asked the site's
/// Codex over its link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxCodex {
    /// Its IDN device fingerprint in the site (`SiteDevice.fingerprint`).
    pub fingerprint: String,
    /// Its name in the site.
    pub name: String,
    /// Its server ID (its own Codex's `SiteCodex.serverId`).
    pub server_id: String,
    /// The Codex set for it: the server ID of the site's server (the default), its own, or
    /// another box showing its own.
    pub codex: String,
    /// The Codex it said it shows at its last request (a server ID; it takes a new setting
    /// within its poll, 30 s; at once when online).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub shows: Option<String>,
    /// It asked in the last 10 minutes.
    pub online: bool,
    /// When it last asked (RFC 3339 UTC).
    pub last_seen: String,
}

/// `PUT /api/v1/codex/box-codex/{fingerprint}` (the site's admin, on the site's server).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetBoxCodex {
    /// The Codex the box shows from now on: a `SiteCodex.serverId` of `GET /codex/site` (the
    /// site's server, the box itself, or another box showing its own).
    pub codex: String,
}

/// `GET /api/v1/codex/collections/{id}/items`: what Open from can pick in a collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionItems {
    /// The collection.
    pub collection: CollectionId,
    /// Its presentations by name, each with its library's name.
    pub presentations: Vec<CollectionItem>,
    /// Its playlists (not folders) by folder path and name.
    pub playlists: Vec<CollectionItem>,
    /// Its Transept scenes, in their order (kind `transeptScene`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<CollectionItem>>")]
    pub transept_scenes: Vec<CollectionItem>,
    /// Its Transept titles, in their order (kind `transeptTitle`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<CollectionItem>>")]
    pub transept_titles: Vec<CollectionItem>,
}

/// One item of [`CollectionItems`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionItem {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Where it is: a presentation's library, a playlist's folder path (`A / B`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
}

/// A show box following a collection of this Codex (`CodexStatus.boxes`, on the Codex box).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexBoxSync {
    /// Its IDN device fingerprint in the site.
    pub fingerprint: String,
    /// Its name in the site.
    pub name: String,
    /// The collection it shows.
    pub collection: CollectionId,
    /// The change-log position it has been sent (`null` until it asked for changes).
    pub seq: Option<u64>,
    /// How many change-log entries it is behind the collection's newest (`null` while its
    /// position isn't known).
    pub behind: Option<u64>,
    /// When it last asked (RFC 3339 UTC).
    pub last_seen: String,
    /// It asked in the last 10 minutes (a box asks every 30 s, and at once after a change).
    pub online: bool,
}

/// The Vespers showing a collection (`CollectionSummary.boxes`, on the Codex box): online show
/// boxes following it, plus the Codex box itself when it is its active collection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionBoxes {
    /// Vespers showing it.
    pub showing: u32,
    /// Of those, the ones with every change ("Synced to 2 of 3 Vespers").
    pub synced: u32,
}

/// A show box's mirror of the site's Codex (`GET /api/v1/codex`, `sync`): the box shows its
/// local copy of one collection and plays media from its own disk only; this says how far
/// behind the Codex it is. `codexChanged` (`status`) when it changes meaningfully.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexSync {
    /// The site's Codex answered the last exchange.
    pub reachable: bool,
    /// The server ID of the box holding the site's Codex, once found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_id: Option<String>,
    /// Its name (the Codex box's server name), once heard from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its IDN device fingerprint in the site, once found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// When this box last heard from the Codex (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_sync: Option<String>,
    /// The change-log position this box's copy is at.
    pub seq: u64,
    /// The Codex's newest position, as last heard.
    pub codex_seq: u64,
    /// Changes this box hasn't applied yet (as far as it knows).
    pub behind: u64,
    /// What keeps the mirror from following (the Codex can't be reached, a document from a
    /// newer schema).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The media this box keeps (IDN's library cache).
    pub media: CodexCacheStatus,
    /// Which way the media come: on the site's network, or over the site's link (the
    /// library wasn't found on this network). Absent until the Codex's library is reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub media_via: Option<CodexVia>,
    /// The media's way in words, for the box's status (`mediaVia`, or why media come only on
    /// the site's network).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub media_note: Option<String>,
    /// Which way the box's documents and requests (writes, backups, presence) reach the site's
    /// Codex: on the site's network, or over the site's link (the Codex didn't answer on this
    /// network). Absent until the Codex has answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub docs_via: Option<CodexVia>,
}

/// Which way a show box reaches its Codex: its documents and requests
/// ([`CodexSync::docs_via`]) or its media library ([`CodexSync::media_via`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CodexVia {
    /// On the site's network (the library's machine reached directly).
    Lan,
    /// Over the site's link, through the site's server (off site).
    Link,
}

/// `GET /api/v1/codex/link-library` (on the site's server): whose media library the site
/// offers over its link to the machines that reach the site by the link alone. One library
/// per site (IDN): a box showing another Codex gets its media on the site's network only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkLibrary {
    /// The setting: the server ID of the Codex whose library it is; absent: the default (this
    /// server's own when it holds an open library, else the one box showing its own Codex
    /// when there is exactly one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_id: Option<String>,
    /// The server ID of the Codex whose library is offered now (absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub served: Option<String>,
    /// The Codexes it can be: this server's, then the boxes showing their own.
    pub choices: Vec<LinkLibraryChoice>,
    /// Why the library isn't offered as set (its box away, the site's link not running).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// One Codex [`LinkLibrary`] can be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkLibraryChoice {
    /// The server holding it.
    pub server_id: String,
    /// That server's name.
    pub name: String,
    /// It is this server's own.
    pub this_server: bool,
    /// Heard from lately (this server's own: always).
    pub online: bool,
}

/// `PUT /api/v1/codex/link-library` (admin, on the site's server).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LinkLibrarySet {
    /// The Codex's server ID; absent or `null`: the default.
    #[serde(default)]
    #[ts(optional)]
    pub server_id: Option<String>,
}

/// The box that holds the site's Codex, as a show box knows it (`ErrorResponse.codex` of a
/// show box's `409 codexElsewhere`): send uploads and Codex management there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexBox {
    /// Its server ID (`GET /api/v1/server`'s `id`; mDNS announces it too).
    pub server_id: String,
    /// Its name, once heard from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its IDN device fingerprint in the site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// Base URLs of its REST API this box knows (`http://host:port`, without `/api/v1`): the
    /// site server's address with the Codex's API port, and the addresses the Codex box
    /// listens on. Empty while this box hasn't heard from it since it started.
    pub addresses: Vec<String>,
}

/// A show box's media cache: the library items its playlists and bins use are kept (pinned);
/// others are copied when triggered, and removed again when the cache needs room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexCacheStatus {
    /// Items kept for the box's playlists and media bins.
    pub pinned: u32,
    /// Items on this box's disk, ready to play.
    pub cached: u32,
    /// Items being copied or waiting to be.
    pub copying: u32,
    /// Items the Codex's library doesn't have.
    pub missing: u32,
    /// Items whose last copy failed (tried again).
    pub failed: u32,
    /// Bytes on this box's disk.
    pub bytes: u64,
    /// The cache's size cap, bytes.
    pub cap_bytes: u64,
}

/// The Codex's media library (IDN's site media library on the Codex box), as `GET /codex` says
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaLibraryStatus {
    /// It is open: library media are available (`false` on a box that doesn't host the Codex,
    /// or while `problem` says why not).
    pub available: bool,
    /// Why it isn't available (its index can't be read: nothing was changed or recreated;
    /// the library's media are missing until it opens again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// It is served to the site's machines (once the Codex is a member of its site).
    #[serde(default)]
    pub served: bool,
    /// Its preview copies (while it is open on this box; [`crate::PreviewCopies`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previews: Option<crate::PreviewCopies>,
}

/// Documents in a collection, per kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionCounts {
    /// Presentations.
    pub presentations: u32,
    /// Libraries (the sidebar shelves).
    pub libraries: u32,
    /// Playlists and playlist folders.
    pub playlists: u32,
    /// Themes.
    pub themes: u32,
    /// Media assets.
    pub media_assets: u32,
    /// Media and audio bins.
    pub media_bins: u32,
    /// Global groups.
    pub global_groups: u32,
    /// Timers.
    pub timers: u32,
    /// Messages.
    pub messages: u32,
    /// Props.
    pub props: u32,
    /// Macros.
    pub macros: u32,
    /// Clear groups.
    pub clear_groups: u32,
    /// Stage layouts.
    pub stage_layouts: u32,
    /// Vesper Transept's scenes.
    #[serde(default)]
    pub transept_scenes: u32,
    /// Vesper Transept's titles.
    #[serde(default)]
    pub transept_titles: u32,
}

impl CollectionCounts {
    /// Every document.
    pub fn total(&self) -> u64 {
        [
            self.presentations,
            self.libraries,
            self.playlists,
            self.themes,
            self.media_assets,
            self.media_bins,
            self.global_groups,
            self.timers,
            self.messages,
            self.props,
            self.macros,
            self.clear_groups,
            self.stage_layouts,
            self.transept_scenes,
            self.transept_titles,
        ]
        .iter()
        .map(|&n| u64::from(n))
        .sum()
    }
}

/// `GET /api/v1/codex/collections` (sorted by sort key, then name) and
/// `GET /api/v1/codex/collections/{id}` (`ETag` = `revision`): a collection with its counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSummary {
    /// The collection document.
    pub collection: Collection,
    /// Its revision (a content hash of `collection`): send it as `If-Match`.
    pub revision: String,
    /// This box shows it (its active collection).
    pub active: bool,
    /// Written by a newer server version: read only.
    #[serde(default)]
    pub read_only: bool,
    /// Its documents, per kind.
    pub counts: CollectionCounts,
    /// Bytes of its documents on disk.
    pub document_bytes: u64,
    /// Bytes of the managed media files its media assets use (each file counted once; a file
    /// can be shared with other collections).
    pub media_bytes: u64,
    /// The Vespers showing it and how many are up to date (G14).
    #[serde(default)]
    pub boxes: CollectionBoxes,
}

/// `POST /api/v1/codex/collections` (admins): a new, empty collection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateCollection {
    /// Name (1–200 characters).
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// Colour in lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<model::Color>,
    /// What it is for (default `content`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub purpose: Option<model::CollectionPurpose>,
    /// Order key (default: last).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sort_key: Option<String>,
}

fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `PUT /api/v1/codex/collections/{id}` (admins, `If-Match`): change a collection. Omitted
/// fields stay; `null` clears `description` and `color`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCollection {
    /// Name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Description (`null` clears).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional)]
    pub description: Option<Option<String>>,
    /// Colour (`null` clears).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional)]
    pub color: Option<Option<model::Color>>,
    /// What it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub purpose: Option<model::CollectionPurpose>,
    /// Order key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sort_key: Option<String>,
}

/// `PUT /api/v1/codex/assignment` (admins): the collection this box shows. The box switches
/// to it at once (the show keeps running; its content routes then act on that collection).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetAssignment {
    /// The collection.
    pub collection: CollectionId,
    /// Switch even though something is live on this box (a slide, media, a prop or a
    /// message): without it such a switch answers `409 liveShow`, naming what is live.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub confirm: bool,
}

/// `GET /api/v1/codex/collections/{id}/changes?since=<seq>`: the collection's changes after
/// `since`, oldest first. With `resync: true` the log no longer reaches back to `since` (it was
/// compacted, or `since` is from a log this one doesn't continue): `changes` is empty, refetch
/// everything and continue from `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionChanges {
    /// The `since` the changes follow (the log's floor when `resync`).
    pub from: u64,
    /// The newest `seq`: ask with `since=<to>` next time.
    pub to: u64,
    /// The changes (`seq` from `from + 1` to `to`), at most `limit` (default 1000): with more,
    /// `to` is the last one sent, and asking again continues.
    pub changes: Vec<ChangeEntry>,
    /// The log doesn't reach back to `since`: refetch everything.
    pub resync: bool,
}

/// `GET /api/v1/codex/trash`: a deleted document, newest first. Restore it with
/// `POST /api/v1/codex/trash/{id}/restore`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    /// The trash entry's ID.
    pub id: String,
    /// The collection it was deleted from.
    pub collection: CollectionId,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID (kept when restored).
    pub doc_id: String,
    /// Its name.
    pub name: String,
    /// When it was deleted (RFC 3339 UTC).
    pub deleted_at: String,
    /// When it leaves the trash for good (RFC 3339 UTC).
    pub expires_at: String,
    /// Who deleted it.
    pub by: ChangeBy,
    /// Documents deleted and restored with it (a folder's sub-folders and playlists).
    #[serde(default)]
    pub subtree: u32,
    /// Playlists and bin items its delete moved out of it (`up` or `move`): a restore with
    /// `putBack` returns those still where the delete put them (absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub moved: Option<u32>,
}

/// `GET /api/v1/codex/collection-trash` (newest first): a deleted collection, kept intact on
/// disk until it is restored (`POST /api/v1/codex/collection-trash/{id}/restore`) or deleted for
/// good (`DELETE /api/v1/codex/collection-trash/{id}`). No expiry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeletedCollection {
    /// The collection document.
    pub collection: Collection,
    /// Its revision: `If-Match` of the final delete.
    pub revision: String,
    /// Its documents, per kind.
    pub counts: CollectionCounts,
    /// Bytes of its documents on disk.
    pub document_bytes: u64,
    /// Bytes of the managed media files its media assets use (each once).
    pub media_bytes: u64,
    /// Entries of the item trash deleted from it (they come back to the trash list with it).
    pub trash_items: u32,
    /// When it was deleted (RFC 3339 UTC).
    pub deleted_at: String,
    /// Who deleted it.
    pub by: ChangeBy,
}

/// `POST /api/v1/codex/trash/{id}/restore`: what was restored, into which collection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrashRestored {
    /// The collection.
    pub collection: CollectionId,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The restored documents' IDs (the entry's document first).
    pub documents: Vec<String>,
    /// With `putBack`: how many playlists and bin items went back where they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub put_back: Option<u32>,
}

/// `POST /api/v1/codex/trash/{id}/restore` (body optional): how to restore the entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestoreTrash {
    /// Also put back what the delete moved out of the folder or bin (its `moved`): the
    /// playlists and folders still where the delete put them go back into the folder at
    /// their places; the items still in the bin they were moved into leave it (the restored
    /// bin has them again).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub put_back: bool,
}

/// `DELETE /api/v1/codex/trash` (admins): how many entries were purged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrashPurged {
    /// Entries removed for good.
    pub purged: u32,
}

/// `POST /api/v1/codex/uploads`: starts a resumable media upload into a collection (a content
/// edit: any paired client).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateUpload {
    /// The collection the new media asset goes into.
    pub collection: CollectionId,
    /// The file's name with its extension (`Sunrise.jpg`): the asset's name (without the
    /// extension) and kind (image, video or audio, from the extension).
    pub name: String,
    /// The file's size in bytes.
    pub size: u64,
    /// The file's SHA-256 (64 lowercase hex digits), now or with `finish`: the server checks
    /// it before keeping the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sha256: Option<String>,
    /// A manual bin of the collection that gets the new asset as its last item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bin: Option<MediaBinId>,
    /// Where the file was on the client (`Backgrounds/Sunrise.jpg`), kept as the asset's
    /// origin (relink searches use it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub relative_path: Option<String>,
    /// Relink this media asset of the collection to the uploaded file instead of making a new
    /// asset (a manual relink: `bin` is ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub replaces: Option<MediaAssetId>,
}

/// An upload in progress (`POST /api/v1/codex/uploads` → `201`, `GET`/`PUT
/// /api/v1/codex/uploads/{id}`). Send the bytes from `offset` on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UploadInfo {
    /// The upload's ID.
    pub id: String,
    /// The collection.
    pub collection: CollectionId,
    /// The file's name.
    pub name: String,
    /// The file's size in bytes.
    pub size: u64,
    /// Bytes received so far: the next chunk starts here.
    pub offset: u64,
    /// The expected SHA-256, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sha256: Option<String>,
    /// The bin the asset goes into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bin: Option<MediaBinId>,
    /// When it was started (RFC 3339 UTC).
    pub created_at: String,
    /// When its last chunk came (RFC 3339 UTC).
    pub updated_at: String,
    /// When it is dropped unless more bytes come (RFC 3339 UTC).
    pub expires_at: String,
}

/// `409` to a chunk that doesn't start at the upload's offset (or a `finish` before every byte
/// came): continue from `offset`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UploadConflict {
    /// The error (`conflict`).
    pub error: crate::ApiError,
    /// Bytes the server has: the next chunk starts here.
    pub offset: u64,
}

/// `POST /api/v1/codex/uploads/{id}/finish` (optional body): the SHA-256, when `CreateUpload`
/// didn't carry it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FinishUpload {
    /// The file's SHA-256 (64 lowercase hex digits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sha256: Option<String>,
}

/// `POST /api/v1/codex/uploads/{id}/finish` → `201`: the file is checked and kept, and the
/// collection has a new media asset for it (or the one it had for those bytes already,
/// `existing`). Probing and the thumbnail follow in the background
/// (the asset's `documentChanged` says when its `probe` is filled).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UploadFinished {
    /// The collection.
    pub collection: CollectionId,
    /// The new media asset (`location`: `library`, the media library's item and its
    /// SHA-256). None for a font (`font`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub asset: Option<MediaAsset>,
    /// The asset's revision ("" for a font).
    pub revision: String,
    /// The upload was a font file (`.ttf`, `.otf`, …): it went into the media library's
    /// `Fonts` folder, no media asset was made, and every render box takes it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font: Option<LibraryFont>,
    /// The media library had the file already (the same SHA-256): the uploaded bytes were
    /// dropped and the asset refers to the item that was there.
    pub deduplicated: bool,
    /// The bin item made for it, when the upload named a bin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bin_item: Option<MediaBinItemId>,
    /// The upload relinked an existing asset (`CreateUpload.replaces`): `asset` is that one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub relinked: bool,
    /// The collection had a media asset for these bytes already (the same SHA-256): `asset` is
    /// that one, no second asset was made (and `binItem` is its item in the named bin, added
    /// when it wasn't there). Not with `replaces`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub existing: bool,
}

/// Files and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileUsage {
    /// Files.
    pub files: u64,
    /// Their bytes.
    pub bytes: u64,
}

/// The disk the Codex is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsage {
    /// Bytes on the disk.
    pub total: u64,
    /// Bytes still free for the server.
    pub available: u64,
    /// Bytes uploads leave free (5 % of the disk plus 2 GiB, at least what the media library
    /// keeps free).
    pub keep_free: u64,
}

/// One collection's share of the Codex's storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionStorage {
    /// The collection.
    pub collection: CollectionId,
    /// Its name.
    pub name: String,
    /// Its documents.
    pub documents: u64,
    /// Bytes of its documents on disk.
    pub document_bytes: u64,
    /// Bytes of the media library's items (and old managed files) its assets use (each
    /// once).
    pub media_bytes: u64,
    /// Bytes of the media only this collection uses (what deleting its media from the library
    /// would free once it is deleted for good).
    pub unique_media_bytes: u64,
    /// Its media assets.
    pub assets: u32,
    /// Its media assets whose file can't be found on this box.
    pub missing: u32,
}

/// The trashes' share of the Codex's storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrashUsage {
    /// Entries in the item trash (those of deleted collections included).
    pub items: u64,
    /// Bytes of the item trash.
    pub item_bytes: u64,
    /// Collections in the collection trash.
    pub collections: u64,
    /// Bytes of their documents and change logs.
    pub collection_bytes: u64,
    /// Bytes of the library items only deleted collections and trashed documents use.
    pub media_bytes: u64,
}

/// The media library's own figures (IDN's `space`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryUsage {
    /// Bytes of its items and of its trash.
    pub bytes: u64,
    /// Its items.
    pub items: u64,
    /// Items in its trash (deleted there; restorable until they expire).
    pub trash_items: u64,
    /// Days a deleted item stays in its trash.
    pub trash_days: u64,
}

/// `GET /api/v1/codex/storage`: where the Codex's disk space goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CodexStorage {
    /// The disk.
    pub disk: DiskUsage,
    /// Per collection, in the Codex's order.
    pub collections: Vec<CollectionStorage>,
    /// The media library (all zero while it isn't open).
    #[serde(default)]
    pub library: LibraryUsage,
    /// Every media item of the media library (content files aside).
    pub media: FileUsage,
    /// The collections' presentations, themes and playlists as content files in the media
    /// library (the items of their part sets' entries, this campus's and other campuses'):
    /// in `library`'s figures, never in `media`, `shared` or `unreferenced`.
    #[serde(default)]
    pub content: FileUsage,
    /// Library items used by more than one collection.
    pub shared: FileUsage,
    /// Library items no document uses (live or in a trash): not marked in use, so the
    /// library's owner may delete them; the Codex never deletes them itself.
    pub unreferenced: FileUsage,
    /// Media files left in the old managed store (`codex/media/`: endings the library
    /// doesn't take).
    #[serde(default)]
    pub managed: FileUsage,
    /// The trashes.
    pub trash: TrashUsage,
    /// Stored media thumbnails.
    pub thumbs: FileUsage,
    /// Uploads in progress.
    pub uploads: FileUsage,
}

/// `GET /api/v1/codex/collections/{id}/media?status=`: a media asset of a collection with
/// its availability on this box, worked out now (the stored `status` is the last known one).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionMedia {
    /// The asset.
    pub asset: MediaAsset,
    /// Its revision.
    pub revision: String,
    /// Its file can be found on this box now.
    pub availability: crate::MediaAvailability,
    /// Why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// For a library asset: its item as this box sees it (`notLocal`: "not on this box";
    /// `needsChoice`: "needs a choice"), with the revision a relink sends back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub library: Option<LibraryItemStatus>,
    /// When the asset was made (RFC 3339 UTC): its own `createdAt`, else its file's; for the
    /// media lists' "Date added" sort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub created_at: Option<String>,
    /// When it last changed: its own `modifiedAt`, else its file's last write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub modified_at: Option<String>,
    /// When this server last showed it live (media, slide-media or audio layer); never synced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_used_at: Option<String>,
}

/// `POST /api/v1/codex/collections/{id}/media/{asset}/relink`: a manual relink to a file the
/// operator chose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RelinkTarget {
    /// An item of the Codex's media library, by its ID (an upload's `UploadFinished` names
    /// one in its asset's location).
    Library {
        /// The item's ID.
        id: String,
        /// The item's revision as the client saw it (`LibraryItem.rev`): Vesper's data on the
        /// item (the relink hint, the file's settings) is written against it, and a change
        /// made elsewhere since is a `409` with [`LibraryConflict`] (nothing relinked).
        /// `None`: the latest wins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        rev: Option<u64>,
        /// Write over a change made elsewhere (what it replaces is kept as a version).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        overwrite: bool,
    },
    /// A media file the Codex has, by its SHA-256: the library's item with those bytes (or,
    /// for media the library doesn't take, a managed file of the old store).
    Blob {
        /// Its SHA-256.
        sha256: String,
        /// Its extension.
        extension: String,
    },
    /// A file under a media root (`path`: relative, `/`-separated).
    Linked {
        /// The root.
        root: MediaRootId,
        /// The path below it.
        path: String,
    },
}

/// A relinked asset (`POST …/relink` answers with it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelinkedAsset {
    /// The asset after the relink (its `relinks` end with this one).
    pub asset: MediaAsset,
    /// Its revision.
    pub revision: String,
}

/// `POST /api/v1/codex/collections/{id}/media/search`: looks for missing media under the media
/// roots bound on this box: the same relative path under a bound root (`rootBinding`), then a
/// file with the same name found once (`fileName`), then, for managed media, a file with the
/// same SHA-256 (`contentHash`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelinkSearch {
    /// The assets to look for (default: every asset of the collection missing on this box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub assets: Option<Vec<MediaAssetId>>,
    /// Only report what would be relinked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub dry_run: bool,
}

/// One asset a relink found a file for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelinkFound {
    /// The asset.
    pub asset: MediaAssetId,
    /// Its name.
    pub name: String,
    /// How the file was found.
    pub method: RelinkMethod,
    /// Where it is.
    pub location: AssetLocation,
}

/// One asset with several files that could be it (nothing relinked).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelinkAmbiguous {
    /// The asset.
    pub asset: MediaAssetId,
    /// Its name.
    pub name: String,
    /// The files (at most 10).
    pub candidates: Vec<AssetLocation>,
}

/// What a relink search or re-root did (or, with `dryRun`, would do).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RelinkReport {
    /// Assets looked at.
    pub checked: u32,
    /// Relinked (each with a new `relinks` record and a `documentChanged`).
    pub relinked: Vec<RelinkFound>,
    /// Several candidates: choose one with a manual relink.
    pub ambiguous: Vec<RelinkAmbiguous>,
    /// Nothing found.
    pub not_found: Vec<MediaAssetId>,
    /// Assets whose stored `status` changed (online ↔ missing) without a relink.
    pub status_changed: u32,
}

/// A file in a folder the client picked (`POST …/media/match`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClientFile {
    /// Its name.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its path within the picked folder (`Backgrounds/Sunrise.jpg`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub relative_path: Option<String>,
}

/// `POST /api/v1/codex/collections/{id}/media/match`: which of the client's files are the
/// collection's missing media. Nothing changes: the client uploads each match with
/// `CreateUpload.replaces`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaMatchRequest {
    /// The files of the picked folder.
    pub files: Vec<ClientFile>,
    /// The assets to match (default: every asset of the collection missing on this box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub assets: Option<Vec<MediaAssetId>>,
}

/// How a client file was matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MatchBy {
    /// The end of its relative path is the asset's.
    RelativePath,
    /// Its name is the asset's file name, and no other file has it.
    FileName,
    /// A value from a newer server.
    #[serde(other)]
    Unknown,
}

/// A client file that is a missing asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaMatch {
    /// The asset.
    pub asset: MediaAssetId,
    /// Its name.
    pub name: String,
    /// The file.
    pub file: ClientFile,
    /// How it matched.
    pub by: MatchBy,
}

/// `POST …/media/match` → the matches, and the assets no file matched.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaMatchReport {
    /// Matched assets.
    pub matches: Vec<MediaMatch>,
    /// Assets several files could be.
    pub ambiguous: Vec<MediaAssetId>,
    /// Assets no file matched.
    pub unmatched: Vec<MediaAssetId>,
}

fn yes() -> bool {
    true
}

/// `POST /api/v1/codex/collections/{id}/media/reroot`: moves many linked assets at once, e.g.
/// after a media folder moved: every asset under `from` gets the same path under `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RerootRequest {
    /// Which assets: those linked under `root` whose path starts with `prefix`; without `root`,
    /// those whose original path (`origin.absoluteHint`) starts with `prefix` (ignoring case,
    /// and backslashes taken as slashes).
    pub from: RerootFrom,
    /// Where to: the root and the folder that replaces `from.prefix`.
    pub to: RerootTo,
    /// Only assets whose new file exists on this box (default `true`).
    #[serde(default = "yes")]
    pub only_existing: bool,
    /// Only report what would be relinked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub dry_run: bool,
}

/// The assets a re-root moves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RerootFrom {
    /// Assets linked under this root (else: by their original path).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub root: Option<MediaRootId>,
    /// The folder they are in (`""`: anywhere).
    #[serde(default)]
    pub prefix: String,
}

/// Where a re-root moves them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RerootTo {
    /// The root.
    pub root: MediaRootId,
    /// The folder below it that replaces `from.prefix` (`""`: the root itself).
    #[serde(default)]
    pub prefix: String,
}

/// `GET /api/v1/codex/library?q=&kind=&limit=`: the media library's items (for a relink to
/// any of them), by path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItems {
    /// The items matching, at most `limit`.
    pub items: Vec<LibraryItem>,
    /// How many matched in all.
    pub total: u32,
}

/// One item of the Codex's media library (IDN's).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    /// Its lasting ID (relink with `{"type": "library", id}`).
    pub id: String,
    /// Its path in the library (`Sunday/Welcome.mp4`).
    pub path: String,
    /// What it is called.
    pub title: String,
    /// `video`, `picture` or `sound`.
    pub kind: String,
    /// Bytes.
    pub size: u64,
    /// Its SHA-256, once the library worked it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sha256: Option<String>,
    /// Seconds (video and sound), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub duration: Option<f64>,
    /// Whether its file is on the library's box (`notLocal`: listed, its bytes elsewhere;
    /// unavailable to play, never fetched while it plays).
    pub state: LibraryItemState,
    /// Not here and bigger than the campuses' sync size limit
    /// (`LibrarySharingSettings.syncMaxMb`): fetched only on request ("Fetch now") or when
    /// pinned, never by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub too_big: bool,
    /// Its revision in the library (goes up with every change to it): what a change of it
    /// sends back as the one it saw (`RelinkTarget::Library.rev`).
    pub rev: u64,
}

/// One font of the media library (`GET /api/v1/codex/fonts`): every render box takes it in
/// (show boxes keep every font of the library on their disk).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFont {
    /// The item's lasting ID.
    pub id: String,
    /// The font's family, as its file gives it ("Open Sans").
    pub family: String,
    /// Its style ("Bold Italic").
    pub style: String,
    /// Its weight, 100–900 (400 regular, 700 bold).
    pub weight: u16,
    /// Its path in the library (`Fonts/OpenSans-Bold.ttf`).
    pub path: String,
    /// Where its file stands on this box.
    pub state: LibraryItemState,
    /// Where it stands on the site's show boxes, as each told at its last poll (on the box
    /// hosting the Codex; boxes not heard from yet aren't listed).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<LibraryFontBox>>", optional)]
    pub boxes: Vec<LibraryFontBox>,
}

/// A library font on one show box ([`LibraryFont::boxes`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFontBox {
    /// The box's name in the site.
    pub name: String,
    /// Where the font's file stands there.
    pub state: LibraryItemState,
}

/// `GET /api/v1/codex/fonts`: the media library's fonts, by family then weight.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFonts {
    /// The fonts.
    pub fonts: Vec<LibraryFont>,
}

/// Where a library item's file stands, as the media library (or a show box's copy of it)
/// says it. Only `local` plays; every other state is unavailable (never fetched while it
/// plays).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LibraryItemState {
    /// Its file is here.
    #[default]
    Local,
    /// Listed, its file not on this box ("not on this box").
    NotLocal,
    /// Being copied to this box.
    Fetching,
    /// Wanted on this box, waiting its turn.
    Waiting,
    /// Not in the library (deleted, or not there yet).
    Missing,
    /// Copying it failed (tried again).
    Failed,
    /// Changed at two places of a synced library: a person chooses which to keep ("needs a
    /// choice").
    NeedsChoice,
}

/// A media asset's library item as this box sees it (`CollectionMedia.library`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItemStatus {
    /// The item's lasting ID.
    pub id: String,
    /// Where its file stands.
    pub state: LibraryItemState,
    /// Its revision in the library, where this box knows it (the library's box; a show box
    /// doesn't).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<u64>,
    /// Not here and bigger than the campuses' sync size limit: "fetch on request" (the
    /// library's box only; `POST /codex/library/fetch` or `POST /codex/library/pin`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub too_big: bool,
    /// Its file's bytes, where this box knows them (the library's box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub size: Option<u64>,
    /// Pinned by hand on the library's box (`POST /codex/library/pin`): fetched and kept
    /// there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub pinned: bool,
}

/// `409` of a change of a library item made against a revision it no longer has
/// (`ErrorResponse.current`): someone changed it elsewhere meanwhile. The client loads
/// theirs (`GET /api/v1/codex/library/{id}`) or sends its change again with
/// `overwrite: true` (what that replaces is kept: `GET /api/v1/codex/library/{id}/versions`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryConflict {
    /// The item.
    pub item: String,
    /// The revision the change was made against.
    pub sent_rev: u64,
    /// The item as it is now (its revision in it).
    pub theirs: LibraryItem,
    /// Vesper's data on the item as it is now (`null`: none).
    #[ts(type = "unknown")]
    pub theirs_data: serde_json::Value,
    /// What the change would have written as Vesper's data on it.
    #[ts(type = "unknown")]
    pub mine: serde_json::Value,
}

/// `GET /api/v1/codex/library/{id}/versions`: what overwrites of the item replaced, newest
/// first (kept for the library trash's days).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryVersions {
    /// The versions.
    pub versions: Vec<LibraryVersion>,
}

/// One version an overwrite replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryVersion {
    /// The version's own ID (`POST /api/v1/codex/library/versions/{id}/restore`).
    pub id: String,
    /// The item it is a version of.
    pub of: String,
    /// When it was replaced (Unix seconds).
    pub at: u64,
    /// Who replaced it, as the library says it (`""`: this box's own programs).
    pub by: String,
    /// The item as it was (the library's form of it).
    #[ts(type = "unknown")]
    pub was: serde_json::Value,
}

/// `POST /api/v1/codex/library/versions/{id}/restore`: gives the item back what the version
/// had (its title, tags, kind and programs' data, not its file).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestoreLibraryVersion {
    /// The item's revision the client last saw (a change since is a `409` with
    /// [`LibraryConflict`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<u64>,
}

/// `POST /api/v1/codex/library/{id}/choose`: settles an item changed at two places of a
/// synced library ([`LibraryItemState::NeedsChoice`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChooseLibraryCopy {
    /// `true`: take the other place's version ("load their copy"); `false`: this box's
    /// stays and is sent on ("overwrite").
    pub theirs: bool,
}

/// `GET /api/v1/codex/library/duplicates`: the media library's copies of the same file
/// (media kinds only), for a person to merge. Nothing is merged by itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibraryDuplicates {
    /// Each file with two or more copies.
    pub groups: Vec<DuplicateGroup>,
    /// How many of the library's files have no SHA-256 yet ("still looking at N files"):
    /// copies among them aren't found yet.
    pub unhashed: u32,
}

/// One file with two or more copies in the media library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    /// The file's SHA-256.
    pub sha256: String,
    /// The copy the library suggests keeping (a hint: the person may keep another). Vesper
    /// asks it to prefer the copy Vesper's media use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub suggest: Option<String>,
    /// Why that copy, in plain words.
    pub suggest_why: String,
    /// The copies, as the library lists them.
    pub copies: Vec<DuplicateCopy>,
}

/// One copy of a file the media library has more than once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCopy {
    /// The item's lasting ID.
    pub id: String,
    /// Its path in the library (`@SHARE/…`: in an indexed folder).
    pub path: String,
    /// `video`, `picture` or `sound`.
    pub kind: String,
    /// Bytes.
    pub size: u64,
    /// When it came into the library (Unix seconds; 0 not known).
    pub added: u64,
    /// When it was last fetched or played (Unix seconds, to the hour; 0 not known).
    pub used: u64,
    /// Who holds it in use, as the library names them (`vesper-codex`: Vesper's media).
    pub holders: Vec<String>,
    /// The library may change it (a copy on a share the library may only read: `false`,
    /// it can't be merged away).
    pub writable: bool,
    /// Where Vesper uses it: per collection, its bins.
    pub uses: Vec<DuplicateUse>,
}

/// A collection of this Codex that uses a copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateUse {
    /// The collection.
    pub collection: String,
    /// Its name.
    pub name: String,
    /// The names of its media bins holding it.
    pub bins: Vec<String>,
}

/// `POST /api/v1/codex/library/merge`: keeps item `keep`, merges each of `drop` into it.
/// Every dropped id answers as the kept item from then on (Vesper's media on it keep
/// playing); a dropped copy's file goes into the library's trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MergeDuplicates {
    /// The copy to keep.
    pub keep: String,
    /// The copies to merge into it.
    pub drop: Vec<String>,
}

/// The answer of a merge: each dropped id merged, or refused with why (one id is merged
/// whole or not at all).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MergeReport {
    /// Merged into the kept copy.
    pub merged: Vec<String>,
    /// Not merged.
    pub refused: Vec<MergeRefused>,
}

/// A copy a merge left alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MergeRefused {
    /// The copy.
    pub id: String,
    /// Why, in the library's words.
    pub why: String,
}

/// Where the campuses' shared media are kept between them (`LibrarySharingSettings.place`):
/// none (nothing is shared), or a folder both campuses' Codex boxes reach (a network share
/// both mount, or a folder a sync tool keeps the same at both). A cloud place may come later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SharedPlace {
    /// Nothing is shared with other campuses.
    #[default]
    None,
    /// A folder on the Codex box (a full path; it must exist).
    Folder {
        /// Its full path on the Codex box.
        path: String,
    },
}

/// How a collection's media are shared with other campuses (its bins and their media
/// files; documents stay each campus's own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SharingMode {
    /// Kept at this campus only.
    #[default]
    NotShared,
    /// Sent to the other campuses; their changes aren't taken.
    Publish,
    /// Taken from another campus; changes here aren't sent.
    Take,
    /// Sent and taken.
    Both,
}

/// One collection's sharing (`LibrarySharingSettings.collections`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSharing {
    /// The collection.
    pub collection: CollectionId,
    /// How its media are shared.
    #[serde(default)]
    pub mode: SharingMode,
    /// Keep its playlists' and bins' media ready on this campus's boxes (pinned: copied ahead,
    /// never removed to make room). On by default.
    #[serde(default = "yes")]
    pub keep_ready: bool,
    /// How its playlists are shared: their own set (`<collection> · Playlists`), with its
    /// own switch (owner, 2026-12-17). Not shared by default; left out: not shared.
    #[serde(default)]
    #[ts(as = "Option<SharingMode>", optional)]
    pub playlists: SharingMode,
}

/// Which media files the Codex box keeps on its own disk (`LibrarySharingSettings.keepFiles`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum KeepFiles {
    /// Every file, other campuses' too (the default).
    #[default]
    All,
    /// Only what is kept ready (pinned) or used lately; other campuses' files stay listed and
    /// are fetched when kept ready or fetched by hand ("Fetch now"). When the disk needs room,
    /// files nobody keeps ready are let go of, least recently used first, and stay listed.
    PinnedOrUsed,
}

/// `PUT /api/v1/codex/library/sharing` (admins): the campuses settings of this Codex's media
/// library. Collections not listed are not shared and kept ready.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySharingSettings {
    /// Campus sync: whether this Codex syncs media with other campuses at all. Off by default
    /// (between Codexes, things are sent by hand: Send to, Open from). While off, the place
    /// and the collections' modes below are kept as saved and nothing is synced.
    #[serde(default)]
    pub enabled: bool,
    /// Where shared media are kept between the campuses.
    #[serde(default)]
    pub place: SharedPlace,
    /// This campus's name as the other campuses see it ("" this server's name).
    #[serde(default)]
    pub campus_name: String,
    /// Which files the Codex box keeps on its own disk.
    #[serde(default)]
    pub keep_files: KeepFiles,
    /// The biggest file (MB, 1 MB = 1 MiB) copied between campuses by itself; a bigger one
    /// travels as an entry only and is fetched on request or when pinned. `0`: no limit;
    /// at most 1 048 576; default 1024 (1 GB).
    #[serde(default = "sync_max_mb")]
    pub sync_max_mb: u64,
    /// Per collection.
    #[serde(default)]
    pub collections: Vec<CollectionSharing>,
    /// "Accept deletes made everywhere at other campuses": on (the default), a delete another
    /// campus makes for every campus puts the document into this campus's trash (not while it
    /// is in use here); off, such deletes are refused and it stays here.
    #[serde(default = "accept")]
    pub accept_deletes_everywhere: bool,
}

fn accept() -> bool {
    true
}

/// The campuses' sync size limit by default (MB).
pub const SYNC_MAX_MB_DEFAULT: u64 = 1024;
/// The largest sync size limit the library takes (MB).
pub const SYNC_MAX_MB_MOST: u64 = 1_048_576;

fn sync_max_mb() -> u64 {
    SYNC_MAX_MB_DEFAULT
}

impl Default for LibrarySharingSettings {
    fn default() -> Self {
        LibrarySharingSettings {
            enabled: false,
            place: SharedPlace::default(),
            campus_name: String::new(),
            keep_files: KeepFiles::default(),
            sync_max_mb: SYNC_MAX_MB_DEFAULT,
            collections: Vec::new(),
            accept_deletes_everywhere: true,
        }
    }
}

/// `GET /api/v1/codex/library/sharing` (admins): the settings and how sharing stands, as the
/// media library reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySharing {
    /// The settings as saved.
    pub settings: LibrarySharingSettings,
    /// The library has a shared place to sync through now.
    pub connected: bool,
    /// Why sharing doesn't work now, when it doesn't (the library isn't open here, the folder
    /// can't be reached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Each shared collection's state.
    pub shared: Vec<SharedCollectionStatus>,
    /// Collections other campuses share that this campus doesn't take yet: an admin attaches
    /// one to a new or an existing collection ([`AttachSharedSet`]).
    pub available: Vec<AvailableShared>,
}

/// One shared collection as the media library reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SharedCollectionStatus {
    /// The collection (`null`: the library syncs a set no collection of this Codex has).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// The library's id of the collection's set (the same at every campus).
    pub set: String,
    /// This is the collection's playlists' own set (`<collection> · Playlists`), not its
    /// top-level set. Left out: not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub playlists: bool,
    /// How it is shared, as the library has it.
    pub mode: SharingMode,
    /// The other campuses sharing it, by name.
    pub campuses: Vec<String>,
    /// Files on their way to or from this campus.
    pub waiting: u32,
    /// Items changed at two campuses that wait for a person's choice.
    pub needs_choice: u32,
    /// Items whose transfer failed (tried again).
    pub failed: u32,
    /// Problems in the library's words.
    pub errors: Vec<String>,
}

/// A collection another campus shares, not taken here yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AvailableShared {
    /// The library's id of its set.
    pub set: String,
    /// Its name at the campus that shares it.
    pub name: String,
    /// How many campuses share it through the place (the place doesn't name them; once it is
    /// taken, [`SharedCollectionStatus::campuses`] does).
    pub campuses: u32,
}

/// `POST /api/v1/codex/library/sharing/attach` (admins): takes a collection another campus
/// shares into a collection of this Codex: a new one named like it (`collection` left out) or
/// an existing one not shared yet. Its bins and media arrive as that collection's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachSharedSet {
    /// The library's id of the shared set ([`AvailableShared::set`]).
    pub set: String,
    /// An existing collection (left out: a new one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// `take` (the default) or `both`.
    #[serde(default = "take")]
    pub mode: SharingMode,
}

fn take() -> SharingMode {
    SharingMode::Take
}

/// Whether a collection's content is synced with other campuses: a delete in it then takes a
/// scope ("only here", the default, or `everywhere`). `GET /api/v1/codex/content/synced`
/// lists every collection; [`CollectionChoices`] carries it too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSync {
    /// The collection.
    pub collection: CollectionId,
    /// Its name.
    pub name: String,
    /// Synced with at least one other campus: a delete may be made `everywhere`.
    pub synced: bool,
    /// The other campuses it is synced with, by name (for "This is synced to …").
    pub campuses: Vec<String>,
    /// Its playlists (their own set, their own switch): synced with at least one other
    /// campus, so a playlist's or playlist folder's delete may be made `everywhere`.
    /// Left out: not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub playlists_synced: bool,
    /// The other campuses its playlists are synced with, by name (left out: none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub playlists_campuses: Vec<String>,
}

/// Why a document waits for a person's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ContentChoiceWhy {
    /// It was changed at another campus while it had an edit here not yet sent.
    ChangedElsewhere,
    /// It was changed at two campuses at once: the media library kept both.
    Conflict,
    /// It was at both campuses, with other content, when their collections were joined.
    BothCampuses,
}

/// A campus as the media library names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceCampus {
    /// The library's id of the campus.
    pub campus: String,
    /// Its name, when the library says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

/// One side of a choice, for the dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceSide {
    /// The document's name.
    pub name: String,
    /// When the document was last changed (its own `modifiedAt`: presentations), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub modified_at: Option<String>,
    /// Slides (a presentation or theme) or items (a playlist), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub count: Option<u64>,
    /// The other side only: when the other campus made its change (Unix ms; for a pair
    /// kept twice, the time its `conflict_by` gives, else the entry's last change), when
    /// the library says. The time a dialog shows for that side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub changed_at: Option<u64>,
    /// The other side only: when its content file last changed on this box (Unix ms: when
    /// the change arrived here, not when it was made), when the file is here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub file_changed_at: Option<u64>,
}

/// A document waiting for a person's choice: this campus's version ("mine") or the other
/// campus's ("theirs").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ContentChoice {
    /// `presentation`, `playlistNode`, `theme` or `library`.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// Why.
    pub why: ContentChoiceWhy,
    /// The campus whose change the other version holds, when the library says it (a
    /// `conflict`'s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub by: Option<ChoiceCampus>,
    /// This campus's version (absent: the document isn't here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mine: Option<ChoiceSide>,
    /// The other version (absent: it can't be read now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub theirs: Option<ChoiceSide>,
}

/// A document from another campus that this server can't read (a newer Vesper's format):
/// kept unread until this server is updated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HeldContent {
    /// Its kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// Its name here, else the other campus's.
    pub name: String,
    /// Why, in the reader's words (for the log; the dialog says "update this server").
    pub reason: String,
}

/// One collection's documents waiting for a choice, and those held.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CollectionChoices {
    /// The collection, its name, whether it is synced and with whom.
    #[serde(flatten)]
    pub sync: CollectionSync,
    /// Documents waiting for a choice.
    pub choices: Vec<ContentChoice>,
    /// Documents held unread (a newer format: "update this server").
    pub held: Vec<HeldContent>,
}

/// `GET /api/v1/codex/content/choices`: per collection with any, the documents waiting for a
/// person's choice and those held. `codexChanged {parts: ["choices"]}` says when it changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ContentChoices {
    /// Collections with a choice or a held document (none: nothing waits).
    pub collections: Vec<CollectionChoices>,
    /// Only in the answer of a choice of `theirs`: this campus's version it replaced, kept in
    /// the document's history (its Undo: `POST /codex/history/{kind}/{id}/{version}/restore`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub replaced: Option<ChoiceReplaced>,
}

/// This campus's version of a document that a choice of `theirs` replaced: the history
/// version it was kept as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceReplaced {
    /// `presentation`, `playlistNode`, `theme` or `library`.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// The history version (`GET /codex/history/{kind}/{id}/{version}`).
    pub version: String,
}

/// Which version a choice takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceTake {
    /// The other campus's version replaces this one (this one is kept in the document's
    /// history, or the trash for kinds without history).
    Theirs,
    /// This campus's version is sent on over the other (the other is kept as a version of
    /// the library's content item).
    Mine,
}

/// `POST /api/v1/codex/documents/{kind}/{id}/choose` (anyone who may edit the collection):
/// settles a document waiting for a choice. Answers the [`ContentChoices`] left.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChooseContent {
    /// Which version.
    pub take: ChoiceTake,
    /// The collection (left out: this box's active collection).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
}

/// What happens to what a deleted media bin, bin folder or playlist folder holds (required
/// when it holds anything).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DeleteContents {
    /// Moved up one level (a folder's bins or playlists into its parent). Not for a bin
    /// (its items have no level above).
    Up,
    /// Deleted with it, into the trash.
    Trash,
    /// Moved into another bin (`to`: a media bin of the same browser) or playlist folder
    /// (`to`: a playlist folder, or absent for the top level).
    Move,
}

/// `POST /api/v1/media-bins/folders/delete`: deletes a bin folder (a folder exists while a
/// bin is in it). Answers `DeletedDocuments` (the bins deleted).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeleteMediaBinFolder {
    /// The browser it is in.
    #[serde(default)]
    pub browser: model::BinBrowser,
    /// The folder's path, outermost first.
    pub folder: Vec<String>,
    /// What happens to its bins and sub-folders.
    pub contents: DeleteContents,
    /// With `move`: the bin their items go into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to: Option<MediaBinId>,
    /// At every campus the collection is synced with (refused when it isn't synced).
    #[serde(default)]
    pub everywhere: bool,
}

/// `GET /api/v1/codex/library/ready?playlist=` or `?collection=`: whether the media a playlist
/// (or a collection's playlists and bins) use are on each box, the Codex box first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaReadiness {
    /// The library items asked about.
    pub items: u32,
    /// Per box: the Codex box, then the show boxes that told the Codex lately.
    pub boxes: Vec<BoxReadiness>,
}

/// How one box stands for the items asked about.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxReadiness {
    /// Its name.
    pub name: String,
    /// Its IDN fingerprint ("" the Codex box).
    pub fingerprint: String,
    /// The Codex box (its library) rather than a show box (its cache).
    pub codex: bool,
    /// When it last told (RFC 3339 UTC; the Codex box: now).
    pub as_of: String,
    /// Items on its disk, ready to play.
    pub local: u32,
    /// Items being copied.
    pub fetching: u32,
    /// Bytes of the items being copied done so far.
    pub fetching_done: u64,
    /// Bytes of the items being copied in all.
    pub fetching_total: u64,
    /// Items not on it (and not on their way).
    pub not_local: u32,
    /// Of `notLocal`, items over the campuses' sync size limit: fetched only on request or
    /// when pinned (the Codex box only).
    #[serde(default)]
    pub too_big: u32,
    /// Items whose copy failed (tried again), with why.
    pub failed: Vec<ItemProblem>,
    /// Items changed at two campuses waiting for a choice (the Codex box only).
    pub needs_choice: u32,
    /// The items not ready on it (any state but local), at most 500.
    pub not_ready: Vec<String>,
    /// Items it keeps ready (pinned).
    pub pinned: u32,
    /// Bytes its library or cache uses.
    pub bytes_used: u64,
    /// Its cache's cap in bytes (0: none).
    pub cap_bytes: u64,
    /// The disk's free bytes (the Codex box; 0 not known).
    pub free_bytes: u64,
}

/// An item and what went wrong with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ItemProblem {
    /// The library item.
    pub id: String,
    /// Why, in the library's words.
    pub why: String,
}

/// `POST /api/v1/codex/library/fetch`: copies the media of a playlist, a collection or the
/// items given to the Codex box (where it keeps only what is pinned) and to each show box
/// now, in the background, at low priority. Never asked by playback.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FetchMedia {
    /// A playlist's media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub playlist: Option<String>,
    /// A collection's playlists' and bins' media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// These library items.
    #[serde(default)]
    pub items: Vec<String>,
}

/// `POST /api/v1/codex/library/pin`: library items pinned (or no longer) by hand on the Codex
/// box: fetched there now and kept (a file over the sync size limit too), whatever the
/// collections' "keep ready". Recordings and exports stay at their campus and are refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PinMedia {
    /// The library items.
    pub items: Vec<String>,
    /// Pin them (`false`: no longer pinned by hand).
    pub pin: bool,
}

/// The answer of a pin: how many items are pinned by hand now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PinnedMedia {
    /// Items pinned by hand on the Codex box.
    pub pinned: u32,
}

/// The answer of a fetch: how many items the Codex box fetches, and the show boxes asked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FetchStarted {
    /// Items the Codex box fetches now.
    pub fetching: u32,
    /// Show boxes asked to copy them.
    pub boxes: u32,
}

/// A part of the Codex that changed (`codexChanged`): refetch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CodexPart {
    /// `GET /api/v1/codex` (this box's active collection, counts).
    Status,
    /// `GET /api/v1/codex/collections` (a collection added, changed or deleted, or its counts
    /// changed; `collection` names it).
    Collections,
    /// `GET /api/v1/codex/trash`.
    Trash,
    /// `GET /api/v1/codex/collection-trash`.
    CollectionTrash,
    /// `GET /api/v1/codex/collections/{id}/media`: library items the collection uses changed
    /// or vanished (availability may differ).
    Media,
    /// `GET /api/v1/codex/backups` (a settings snapshot taken or removed).
    Backups,
    /// `GET /api/v1/codex/backups/restores` (a restore queued for a show box moved on).
    Restores,
    /// `GET /api/v1/codex/export/settings` and `GET …/export/scheduled` (a scheduled export
    /// ran or failed, the settings or the stored passphrase changed: last run, next run,
    /// problem).
    Exports,
    /// `GET /api/v1/codex/content/choices` (a document came to wait for a person's choice, or
    /// was held, or a choice was made).
    Choices,
}

/// `GET /api/v1/codex/search?q=&collection=&kinds=&limit=`: the documents matching a query,
/// best first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    /// The matches, best first: at most `limit`.
    pub hits: Vec<SearchHit>,
    /// How many documents matched in all (more than `hits` when `limit` cut the list).
    pub total: u32,
}

/// One document matching a search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// The collection holding it.
    pub collection: CollectionId,
    /// That collection's name.
    pub collection_name: String,
    /// The document's name.
    pub title: String,
    /// Where the snippet comes from.
    pub field: SearchField,
    /// A short piece of that field with the matching words marked (`mark: true`); line breaks
    /// are shown as ` / `, and `…` stands for text left out.
    pub snippet: Vec<SnippetPart>,
    /// Where in the document: for a presentation the slide (0-based over all slides in
    /// document order, as `SlidePosition.slideIndex`; for a group its first slide), for a theme
    /// the template slide (0-based). Absent for the document's own fields (its name, notes,
    /// details).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slide_index: Option<u32>,
    /// The presentation's slide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slide: Option<model::SlideId>,
    /// The presentation's section (group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub section: Option<model::SectionId>,
}

/// The part of a document a search hit's snippet comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SearchField {
    /// The document's name.
    Name,
    /// A presentation's details: song details (title, artist, authors, publisher, CCLI
    /// number), category, scripture reference.
    Details,
    /// A group (section) name of a presentation.
    Group,
    /// A slide's label.
    Label,
    /// Slide text (a presentation's or a prop's), or a message's text.
    Text,
    /// Notes (a slide's or the presentation's).
    Notes,
    /// A theme's template slide name.
    Template,
    /// A media asset's original file reference (where it was imported or uploaded from).
    Origin,
}

/// A piece of a search snippet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SnippetPart {
    /// The text.
    pub text: String,
    /// It matches the query.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub mark: bool,
}

// ---- uploading a show box's dormant collection (G15) ------------------------------------------

/// `POST /api/v1/codex/dormant/upload` (on a show box, admins): upload this box's own, dormant
/// collection to the site's Codex as a new collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StartDormantUpload {
    /// The new collection's name (default: the dormant collection's; a name in use gets
    /// " (from <box>)").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
}

/// How an upload of the dormant collection stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DormantUploadState {
    /// Not started (the offer).
    #[default]
    Idle,
    /// Documents, then media, are being copied.
    Copying,
    /// Everything is in the site's Codex.
    Done,
    /// Stopped with `error` (start it again to resume).
    Failed,
    /// Cancelled (start it again to resume).
    Cancelled,
}

/// Done of total (documents, media files, bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TransferCount {
    /// Done.
    pub done: u64,
    /// In all.
    pub total: u64,
}

/// `GET /api/v1/codex/dormant/upload` (on a show box with a dormant collection): the offer and
/// the progress of uploading it to the site's Codex. `codexChanged {status}` when it starts and
/// ends; poll while `copying`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DormantUpload {
    /// Where it stands.
    pub state: DormantUploadState,
    /// The dormant collection (this box's own).
    pub source: CollectionId,
    /// Its name.
    pub name: String,
    /// Its songs (presentations), for the offer.
    pub songs: u32,
    /// The collection made from it in the site's Codex, once known (uploading again resumes
    /// into it: never a second one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// That collection's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection_name: Option<String>,
    /// Documents sent.
    pub documents: TransferCount,
    /// Media files sent (or found in the site's media library already).
    pub media: TransferCount,
    /// Media bytes sent.
    pub bytes: TransferCount,
    /// Why it stopped (`failed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// When it started (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub started_at: Option<String>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub finished_at: Option<String>,
}

/// Per-document version history (`/api/v1/codex/history/...`): how much of it the Codex keeps
/// (`GET`, `PUT /codex/history/settings`; changing it is the site's admin's). A document's
/// earlier version is kept when it is changed, at most one per `minIntervalMinutes` (the edits
/// of one sitting make one version), the newest `keep` of them and none older than
/// `maxAgeDays`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HistorySettings {
    /// Versions kept per document (1–200; default 20).
    pub keep: u32,
    /// Versions older than this many days go (1–3650; default 90).
    pub max_age_days: u32,
    /// A new version is kept only when the newest one is at least this old (0–1440 minutes;
    /// default 10; 0: every change).
    pub min_interval_minutes: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        HistorySettings {
            keep: 20,
            max_age_days: 90,
            min_interval_minutes: 10,
        }
    }
}

/// `PUT /api/v1/codex/history/settings` (admins): omitted fields are kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateHistorySettings {
    /// Versions kept per document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub keep: Option<u32>,
    /// Oldest version kept, days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_age_days: Option<u32>,
    /// Least time between two kept versions, minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub min_interval_minutes: Option<u32>,
}

/// One earlier version of a document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentVersion {
    /// The version's ID (in the document's history).
    pub id: String,
    /// When it was replaced, i.e. kept (RFC 3339 UTC).
    pub saved_at: String,
    /// The document's revision in that version.
    pub revision: String,
    /// The document's name in that version.
    pub name: String,
    /// Its size, bytes.
    pub size: u64,
    /// Who made the change that replaced it.
    pub replaced_by: ChangeBy,
}

/// `GET /api/v1/codex/history/{kind}/{id}`: a document's earlier versions, newest first.
/// Kinds with a history: `presentation`, `playlistNode`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentVersions {
    /// The collection.
    pub collection: CollectionId,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// Its current revision (absent: the document is deleted; restore it from the trash
    /// first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current: Option<String>,
    /// Earlier versions, newest first.
    pub versions: Vec<DocumentVersion>,
    /// What the Codex keeps.
    pub settings: HistorySettings,
}

/// `GET /api/v1/codex/history/{kind}/{id}/{version}`: one version with its document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentVersionContent {
    /// The version.
    pub version: DocumentVersion,
    /// The document as it was.
    #[ts(type = "unknown")]
    pub document: serde_json::Value,
}

/// `POST /api/v1/codex/history/{kind}/{id}/{version}/restore`: the version is the document
/// again, as a new change (the version it replaced is kept first, so the restore can be undone
/// the same way). A presentation keeps its current library and a playlist its current place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VersionRestored {
    /// The collection.
    pub collection: CollectionId,
    /// The document's kind.
    pub kind: DocumentKind,
    /// The document's ID.
    pub id: String,
    /// Its new revision.
    pub revision: String,
    /// The version that kept what it replaced (absent when nothing changed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kept: Option<String>,
}

/// A collection of this Codex synced both ways with one of the site server's Codex (on a box
/// showing its own: `GET /api/v1/codex/sync-links`). Newer edits win; the loser is kept in
/// the history or as a "(conflict)" copy, flagged in [`SyncLinkInfo::conflicts`] until
/// dismissed; deletes go to the trash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SyncLinkInfo {
    /// The link's ID.
    pub id: String,
    /// This Codex's collection.
    pub collection: CollectionId,
    /// Its name.
    pub collection_name: String,
    /// The site server's ID.
    pub server_id: String,
    /// The site server's name.
    pub server_name: String,
    /// The site server's collection.
    pub remote_collection: CollectionId,
    /// Its name, as last heard.
    pub remote_name: String,
    /// When the last run finished (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_run: Option<String>,
    /// What kept the last run from finishing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Conflicts not dismissed yet.
    pub conflicts: Vec<SyncConflictInfo>,
}

/// A document edited on both sides between two runs ([`SyncLinkInfo::conflicts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictInfo {
    /// `presentation/<id>`.
    pub doc: String,
    /// Its name.
    pub name: String,
    /// This Codex's edit won (else the site server's).
    pub won_here: bool,
    /// The loser's "(conflict)" copy (`theme/<id>`), when kept as one; none: in the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub copy: Option<String>,
    /// When (RFC 3339).
    pub at: String,
}

/// `POST /api/v1/codex/sync-links`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateSyncLink {
    /// This Codex's collection.
    pub collection: CollectionId,
    /// The site server's collection.
    pub remote_collection: CollectionId,
}

/// `POST /api/v1/codex/sync-links/{id}/run`: what the run did, and the link after.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SyncRun {
    /// The link after the run.
    pub link: SyncLinkInfo,
    /// Documents copied here.
    pub to_here: u32,
    /// Documents copied to the site server's Codex.
    pub to_there: u32,
    /// Documents moved to the trash here.
    pub trashed_here: u32,
    /// Documents moved to the trash on the site server's Codex.
    pub trashed_there: u32,
    /// Steps that failed (tried again at the next run).
    pub failed: Vec<String>,
}

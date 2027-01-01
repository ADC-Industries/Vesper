//! The box-to-Codex link over IDN's `channel/1` (M8): the requests a show box sends the site's
//! Codex, and the Codex's side of them.
//!
//! **One channel on the Codex box.** The Codex serves its site with its own membership
//! ([`super::member`]) on one channel whose handler ([`CodexHandler`]) answers Vesper's request
//! kinds (`vesper.codex.*`, below) and hands every other request, file and upload to the media
//! library (IDN's `LibraryServer`, when open). One fingerprint for documents and media. Only
//! machines of the site reach the channel (IDN checks the device certificate); Vesper's kinds
//! are refused to a device that isn't listed (or is revoked) in the site's Site Manager.
//!
//! **Requests** (JSON, versioned by `v`, [`VERSION`]; documents travel as their files' bytes,
//! so a show box keeps exactly what the Codex has):
//!
//! | Kind | Request | Answer |
//! |---|---|---|
//! | [`HELLO`] | [`HelloRequest`] `{v, collection?, shows?, own?, fonts?}` (a show box's report: its fonts) | [`Hello`]: the Codex's ID, its server's ID and name, the schema versions it reads and writes, every collection with its change-log position |
//! | [`CHANGES`] | [`ChangesRequest`] `{v, collection, since, limit?}` | `CollectionChanges` (the change log after `since`; `resync` below its floor) |
//! | [`INDEX`] | [`IndexRequest`] `{v, collection}` | [`Index`]: the change-log position, then every document's kind, ID and SHA-256 (the bulk snapshot's list) |
//! | [`DOCS`] | [`DocsRequest`] `{v, collection, kind, ids}` | [`Docs`]: the documents' files with their SHA-256; `missing` ones aren't there; ids in neither list didn't fit in this answer (ask again) |
//! | [`CHANGED`] | [`Changed`] `{v, collection, seq}` | the Codex tells each show box following `collection` that it changed (sent by the Codex; a box polls too) |
//! | `backup_offer`, `pending_restore`, `restore_begin`, `restore_result` | the show box's settings backups and restores ([`super::backups::remote`]) | |
//! | [`SITE_CODEXES`] | `{v}` | `protocol::SiteCodexes`: the site server's Codex and those of the boxes showing their own ([`super::site_codexes`]) |
//! | [`FOLLOW_CHANGED`] | `{v}` | the Codex tells a box an admin set which Codex it shows (the box asks [`HELLO`] at once) |
//! | [`RESTORE_QUEUED`] | `{v}` | the Codex tells a show box a restore waits for it (the box asks for it at once; its poll is the fallback) |
//! | `adopt`, `adopt_docs`, `adopt_finish`, `upload_begin`, `upload_chunk`, `upload_finish` | a show box uploads its own, dormant collection ([`super::adopt`]) | |
//! | `presence`, `lock`, `presence_changed` | site-wide presence and edit locks (the server's `codex::site_presence`) | |
//! | `write`, `search` | a show box's forwarded REST write, or a search beyond its collection ([`super::write_through`]) | the Codex's REST answer; `SearchResults` |
//!
//! Requests that run async Codex code (backups, restores) are answered from the server's
//! runtime ([`Link::run`]); errors come back as the `ApiError`'s JSON.
//!
//! The bulk snapshot of a collection is [`INDEX`] then [`DOCS`] in pages (a few thousand JSON
//! files: no channel file needed). The index's position is read before the files are listed,
//! so following the change log from there misses nothing.
//!
//! **Pushes.** After a write is in a collection's change log the Codex sends [`CHANGED`] to the
//! show boxes that asked about that collection in the last [`MIRROR_TTL`] (one request each, on
//! a thread of their own, short timeouts: a box that doesn't answer polls anyway).

use crate::Shared;
use crate::backups::remote;
use crate::{log, write_through};
use idn_open_protocol::channel::{
    Channel, ChannelConfig, FileInfo, FileSink, Handler, Peer, Reply,
};
use idn_open_protocol::trust::Enrollment;
use model::{CodexId, Collection, CollectionId, DocumentKind};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

/// `vesper.codex.hello`.
pub const HELLO: &str = "vesper.codex.hello";
/// `vesper.codex.changes`.
pub const CHANGES: &str = "vesper.codex.changes";
/// `vesper.codex.index`.
pub const INDEX: &str = "vesper.codex.index";
/// `vesper.codex.docs`.
pub const DOCS: &str = "vesper.codex.docs";
/// `vesper.codex.changed` (Codex → show box).
pub const CHANGED: &str = "vesper.codex.changed";
/// `vesper.codex.presence`: a show box's presence report (the server's presence, see
/// `site_presence` in the server).
pub const PRESENCE: &str = "vesper.codex.presence";
/// `vesper.codex.lock`: a show box's edit lock request.
pub const LOCK: &str = "vesper.codex.lock";
/// `vesper.codex.presence_changed` (Codex → show box): the site's presence list changed.
pub const PRESENCE_CHANGED: &str = "vesper.codex.presence_changed";
/// `vesper.codex.restore_queued` (Codex → show box): a settings restore waits for the box,
/// which asks for it at once (its poll is the fallback).
pub const RESTORE_QUEUED: &str = "vesper.codex.restore_queued";
/// `vesper.codex.site_codexes`: a box asks the site's server for the site's Codexes
/// ([`super::site_codexes`]); the answer is `protocol::SiteCodexes`.
pub const SITE_CODEXES: &str = "vesper.codex.site_codexes";
/// `vesper.codex.follow_changed` (Codex → box): an admin set which Codex the box shows; it
/// asks [`HELLO`] at once (its poll is the fallback).
pub const FOLLOW_CHANGED: &str = "vesper.codex.follow_changed";
/// `vesper.codex.services` (the site's server → a box): how the box's services are, or a switch
/// ([`ServicesAsked`]); the answer is `protocol::ServerServices`.
pub const SERVICES: &str = "vesper.codex.services";
/// `vesper.codex.faults` (the site's server → a box): what is wrong on the box's machine
/// (the request says only `v`); the answer is `protocol::MachineFaults`.
pub const FAULTS: &str = "vesper.codex.faults";
/// `vesper.codex.set_follow` (box → the site's server): the box shows its own Codex from now
/// on, or the site's ([`SetFollow`]).
pub const SET_FOLLOW: &str = "vesper.codex.set_follow";
/// `vesper.codex.admin_password` (box → the site's server): whether this is the site's admin
/// password, for a change made at the box itself ([`AdminPassword`]).
pub const ADMIN_PASSWORD: &str = "vesper.codex.admin_password";
/// The link's version (`v` in every request and answer).
pub const VERSION: u32 = 1;
/// A [`DOCS`] answer stops adding documents past this many bytes (the channel's payload limit
/// is 16 MiB).
pub const DOCS_BUDGET: usize = 8 << 20;
/// A show box that hasn't asked anything for this long gets no more pushes.
pub const MIRROR_TTL: Duration = Duration::from_secs(600);
/// How long a push waits for the box's answer.
const PUSH_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a box asked by [`Link::ask_box`] may take.
const ASK_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a request answered from the runtime may take on the Codex.
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

fn v1() -> u32 {
    VERSION
}

/// [`SERVICES`]' request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesAsked {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// What is asked.
    #[serde(rename = "do")]
    pub what: ServicesDo,
    /// Who asks, for the box's log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

impl ServicesAsked {
    /// `what`, asked by `by`.
    pub fn new(what: ServicesDo, by: Option<String>) -> ServicesAsked {
        ServicesAsked {
            v: VERSION,
            what,
            by,
        }
    }
}

/// What is asked of a box's services.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServicesDo {
    /// How they are.
    Tell,
    /// Turn one on or off.
    Set {
        /// Which.
        id: protocol::ServiceId,
        /// On.
        enabled: bool,
        /// Although it is in use.
        confirm: bool,
    },
    /// Restart one.
    Restart {
        /// Which.
        id: protocol::ServiceId,
        /// Although it is in use.
        confirm: bool,
    },
}

/// [`SET_FOLLOW`]'s request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetFollow {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The box's own Codex; else the site server's.
    pub own: bool,
}

/// [`ADMIN_PASSWORD`]'s request. (Never logged: its `Debug` doesn't show it.)
#[derive(Clone, Serialize, Deserialize)]
pub struct AdminPassword {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// As it was typed.
    pub password: String,
}

impl std::fmt::Debug for AdminPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminPassword").finish_non_exhaustive()
    }
}

/// [`HELLO`]'s request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloRequest {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The collection the box follows (for the Codex's pushes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionId>,
    /// The Codex the box shows now: its server ID (the site server's, the box's own, or
    /// another box's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<String>,
    /// The box's own Codex (the site lists it as one of its Codexes while the box shows it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<OwnCodex>,
    /// A show box's fonts ([`super::library::box_fonts`]): the Codex box lists where the
    /// library's fonts stand on it and the fonts it lacks (`GET /codex/fonts`, the
    /// missing-fonts report).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fonts: Option<BoxFonts>,
}

/// A show box's fonts as it tells the site's Codex at each poll ([`HelloRequest::fonts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxFonts {
    /// Where each font of the library stands on the box, by item id.
    #[serde(default)]
    pub items: BTreeMap<String, protocol::LibraryItemState>,
    /// The fonts the box's collection uses that it has neither from the library nor in its
    /// system.
    #[serde(default)]
    pub missing: Vec<protocol::FontUse>,
}

/// A box's fonts as the Codex last heard them ([`Link::box_fonts`]).
#[derive(Clone, Debug)]
pub struct BoxFontsSeen {
    /// The box's fingerprint in the site.
    pub fingerprint: String,
    /// Its name in the site.
    pub name: String,
    /// The collection it follows, as last heard.
    pub collection: Option<CollectionId>,
    /// Its fonts.
    pub fonts: BoxFonts,
    /// It told them in the last [`MIRROR_TTL`].
    pub online: bool,
}

/// A box's own Codex as it tells the site of it ([`HelloRequest::own`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnCodex {
    /// The box's server ID.
    pub server_id: String,
    /// Its server name.
    pub name: String,
    /// The Codex's ID.
    pub codex_id: CodexId,
    /// Base URLs of its REST API it knows of itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
}

/// [`HELLO`]'s answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// The link's version.
    pub v: u32,
    /// The Codex's ID.
    pub codex_id: CodexId,
    /// The server ID of the box holding it.
    pub server_id: String,
    /// That server's name.
    #[serde(default)]
    pub server_name: String,
    /// The port of its REST API (where uploads and Codex management go).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_port: Option<u16>,
    /// Base URLs of its REST API it knows of itself (its listening address when it isn't a
    /// wildcard).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
    /// The newest document schema it reads.
    pub reads: u32,
    /// The newest document schema it writes.
    pub writes: u32,
    /// Its collections, in its order.
    pub collections: Vec<HelloCollection>,
    /// Which Codex the asking box is to show (set in Vesper Site Manager ▸ Devices; `site` by default).
    #[serde(default)]
    pub follow: model::CodexFollow,
    /// With `follow` `other`: the box whose own Codex it shows (server ID, fingerprint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_codex: Option<model::CodexLink>,
    /// The server ID of the Codex whose media library the site offers over its link (the site's
    /// server answers it; [`super::link_library`]): a box off site takes media over the link
    /// only for that Codex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_library: Option<String>,
}

/// One collection in [`Hello`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloCollection {
    /// The collection document.
    pub collection: Collection,
    /// Its change log's newest position.
    pub seq: u64,
}

/// [`CHANGES`]'s request (the answer is `protocol::CollectionChanges`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesRequest {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The collection.
    pub collection: CollectionId,
    /// Changes after this position.
    pub since: u64,
    /// At most this many (default and most: the change log's page, 1000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// [`INDEX`]'s request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexRequest {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The collection.
    pub collection: CollectionId,
}

/// [`INDEX`]'s answer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    /// The link's version.
    pub v: u32,
    /// The change log's newest position, read before the documents were listed.
    pub seq: u64,
    /// Every document of the collection.
    pub docs: Vec<IndexEntry>,
}

/// One document in [`Index`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    /// Its kind's folder name (`presentation`, `mediaAsset`, …).
    pub kind: String,
    /// Its ID.
    pub id: uuid::Uuid,
    /// The SHA-256 of its file.
    pub sha256: String,
}

/// [`DOCS`]'s request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocsRequest {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The collection.
    pub collection: CollectionId,
    /// The documents' kind (its folder name).
    pub kind: String,
    /// Their IDs.
    pub ids: Vec<uuid::Uuid>,
}

/// [`DOCS`]'s answer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Docs {
    /// The link's version.
    pub v: u32,
    /// The documents found, in the order asked.
    pub docs: Vec<DocBody>,
    /// The documents that aren't there (deleted since).
    #[serde(default)]
    pub missing: Vec<uuid::Uuid>,
}

/// One document in [`Docs`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocBody {
    /// Its ID.
    pub id: uuid::Uuid,
    /// The SHA-256 of `body`.
    pub sha256: String,
    /// The document's file, as the Codex has it.
    pub body: String,
}

/// [`CHANGED`]: the collection's change log moved on.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    /// The link's version.
    #[serde(default = "v1")]
    pub v: u32,
    /// The collection.
    pub collection: CollectionId,
    /// Its change log's newest position.
    pub seq: u64,
}

/// The SHA-256 of `bytes`, hex.
pub fn sha_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The collection kind whose folder is `name` (only the collection kinds).
pub fn collection_kind(name: &str) -> Option<DocumentKind> {
    crate::data::COLLECTION_KINDS
        .iter()
        .copied()
        .find(|k| crate::data::kind_dir(*k) == name)
}

/// An answer as JSON.
fn ok<T: Serialize>(v: &T) -> Reply {
    match serde_json::to_vec(v) {
        Ok(b) => Reply::Ok(b),
        Err(e) => Reply::Error(e.to_string()),
    }
}

fn parse<'a, T: Deserialize<'a>>(payload: &'a [u8]) -> Result<T, Reply> {
    serde_json::from_slice(payload).map_err(|e| Reply::Error(format!("bad request: {e}")))
}

/// A served file's SHA-256 as last worked out: (size, modification time, SHA-256).
type Hashed = (u64, Option<SystemTime>, String);

/// A show box following a collection, as the Codex knows it from the box's requests (G14).
#[derive(Clone, Debug)]
pub struct MirrorBox {
    /// The collection it follows.
    pub collection: CollectionId,
    /// The change-log position it has been sent (its `changes` answer's `to`, or the index's
    /// position); `None` until it asked for changes or the index.
    pub seq: Option<u64>,
    /// Its name in the site (the channel peer's).
    pub name: String,
    /// When it last asked (for pushes).
    pub at: Instant,
    /// The same, as a time (for the status).
    pub seen: SystemTime,
}

/// How long a show box that stopped asking stays listed in the status (as not online).
pub const LISTED_FOR: Duration = Duration::from_secs(24 * 3600);

/// A box of the site as the Codex knows it from its [`HELLO`]s (any box, whichever Codex it
/// shows): Vesper Site Manager ▸ Devices' Codex picker and the site's Codexes.
#[derive(Clone, Debug)]
pub struct SeenBox {
    /// Its name in the site (the channel peer's).
    pub name: String,
    /// The Codex it said it shows (a server ID).
    pub shows: Option<String>,
    /// Its own Codex.
    pub own: Option<OwnCodex>,
    /// When it last said hello.
    pub at: Instant,
    /// The same, as a time.
    pub seen: SystemTime,
}

/// The Codex's side of the link (one per server, in [`crate::Server::codex_link`]; see the module
/// docs). Runs while the Codex is a member of its site.
pub struct Link {
    me: Weak<Link>,
    /// The channel, and the membership's fingerprint it runs with.
    serving: Mutex<Option<(String, Arc<Channel>)>>,
    serve_failed: AtomicBool,
    /// A show box started following, switched collection or came back ([`Link::take_boxes_changed`]).
    boxes_changed: AtomicBool,
    /// Show boxes by fingerprint: the collection each follows, how far it has the change log,
    /// and when it last asked.
    mirrors: Mutex<HashMap<String, MirrorBox>>,
    /// Every box that said hello in the last [`LISTED_FOR`], by fingerprint.
    seen: Mutex<HashMap<String, SeenBox>>,
    /// Show boxes' fonts as each last told them, by fingerprint: its name, when, the fonts.
    fonts: Mutex<HashMap<String, (String, Instant, BoxFonts)>>,
    /// Collections changed since the last pushes, with their newest position.
    pending: Mutex<BTreeMap<CollectionId, u64>>,
    wake: Condvar,
    stop: AtomicBool,
    pusher: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// SHA-256s of documents' files, by path (worked out once per change of a file).
    hashes: Mutex<HashMap<PathBuf, Hashed>>,
    /// Push changes to the show boxes ([`super::CodexOptions::push_changes`]).
    push: bool,
    /// The channel's UDP port ([`super::CodexOptions::channel_port`]).
    port: u16,
    /// The server's runtime (the requests that run async Codex code).
    rt: Mutex<Option<tokio::runtime::Handle>>,
    /// The server's REST routes (show boxes' forwarded writes run through them) and the
    /// address they listen on.
    router: Mutex<Option<(axum::Router, std::net::SocketAddr)>>,
    /// On a box showing its own Codex: the box's own channel in its site (the mirror's), on
    /// which it serves that Codex to the boxes that show it ([`Link::serve_on_box`]).
    box_channel: Mutex<Option<Arc<Channel>>>,
    /// The boxes whose last request came over the site's link (not their channel): pushes
    /// to them go that way ([`super::link_stream::push_to_box`]).
    over_link: Mutex<HashMap<String, Instant>>,
    /// The site this server is in (for pushes over its link).
    site: Mutex<Option<Weak<crate::site::Site>>>,
    /// The show boxes' forwarded writes run lately, by id: each applied once
    /// ([`write_through::Applied`]).
    applied: write_through::Applied,
}

impl Link {
    /// The link, not serving yet.
    pub fn new(options: &super::CodexOptions) -> Arc<Link> {
        Arc::new_cyclic(|me| Link {
            me: me.clone(),
            serving: Mutex::new(None),
            serve_failed: AtomicBool::new(false),
            boxes_changed: AtomicBool::new(false),
            mirrors: Mutex::new(HashMap::new()),
            seen: Mutex::new(HashMap::new()),
            fonts: Mutex::new(HashMap::new()),
            pending: Mutex::new(BTreeMap::new()),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
            pusher: Mutex::new(None),
            hashes: Mutex::new(HashMap::new()),
            push: options.push_changes,
            port: options.channel_port,
            rt: Mutex::new(None),
            router: Mutex::new(None),
            box_channel: Mutex::new(None),
            over_link: Mutex::new(HashMap::new()),
            site: Mutex::new(None),
            applied: write_through::Applied::default(),
        })
    }

    /// On a box of a site showing its own Codex: the box's own channel (`Some`), on which the
    /// mirror hands this Codex's requests to [`CodexHandler`] and the pushes to the boxes
    /// showing it go out; `None` when it shows another Codex again.
    pub fn serve_on_box(&self, channel: Option<Arc<Channel>>) {
        let on = channel.is_some();
        *crate::lock(&self.box_channel) = channel;
        if on {
            self.start_pusher();
        }
    }

    /// The channel pushes go out on: the Codex's own (on the site's server), else the box's.
    fn push_channel(&self) -> Option<Arc<Channel>> {
        crate::lock(&self.serving)
            .as_ref()
            .map(|(_, c)| c.clone())
            .or_else(|| crate::lock(&self.box_channel).clone())
    }

    /// Serves the site with the Codex's membership `member` (one channel: Vesper's requests
    /// and the media library's), or stops serving without one (every site tick).
    pub fn follow(&self, sh: &Arc<Shared>, member: Option<Arc<Enrollment>>) {
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            crate::lock(&self.rt).get_or_insert(rt);
        }
        crate::lock(&self.site).get_or_insert_with(|| Arc::downgrade(sh.site()));
        let mut s = crate::lock(&self.serving);
        let Some(member) = member.filter(|_| !self.stop.load(Ordering::Relaxed)) else {
            if s.take().is_some() {
                tracing::info!("Codex: no longer served to the site");
            }
            return;
        };
        let fp = member.fingerprint();
        if s.as_ref().is_some_and(|(f, _)| *f == fp) {
            return;
        }
        drop(s.take());
        let handler = Arc::new(CodexHandler {
            sh: Arc::downgrade(sh),
            link: self.me.clone(),
        });
        let cfg = ChannelConfig {
            port: self.port,
            ..ChannelConfig::new(member)
        };
        match Channel::start(cfg, handler) {
            Ok(ch) => {
                tracing::info!(fingerprint = %fp, port = ch.port(), "Codex: served to the site (documents and media library)");
                self.serve_failed.store(false, Ordering::Relaxed);
                *s = Some((fp, ch));
                drop(s);
                self.start_pusher();
            }
            Err(e) => {
                if !self.serve_failed.swap(true, Ordering::Relaxed) {
                    tracing::warn!("Codex: serving the site: {e}");
                }
            }
        }
    }

    /// The Codex is served to the site now (its channel runs).
    pub fn serving(&self) -> bool {
        crate::lock(&self.serving).is_some()
    }

    /// The channel's UDP port, while serving.
    pub fn port(&self) -> Option<u16> {
        crate::lock(&self.serving).as_ref().map(|(_, c)| c.port())
    }

    /// The show boxes following `collection` now (fingerprints).
    pub fn mirrors_of(&self, collection: CollectionId) -> Vec<String> {
        crate::lock(&self.mirrors)
            .iter()
            .filter(|(_, b)| b.collection == collection && b.at.elapsed() < MIRROR_TTL)
            .map(|(fp, _)| fp.clone())
            .collect()
    }

    /// A collection's change log moved on to `seq`: the show boxes following it are told.
    pub fn changed(&self, collection: CollectionId, seq: u64) {
        if !self.push {
            return;
        }
        let mut p = crate::lock(&self.pending);
        let e = p.entry(collection).or_default();
        *e = (*e).max(seq);
        self.wake.notify_all();
    }

    /// Runs `fut` on the server's runtime and waits for it (on the channel's thread): its
    /// answer as JSON, or its error as the `ApiError`'s JSON.
    pub fn run<T, F>(&self, fut: F) -> Reply
    where
        T: Serialize + Send + 'static,
        F: std::future::Future<Output = Result<T, protocol::ApiError>> + Send + 'static,
    {
        let Some(rt) = crate::lock(&self.rt).clone() else {
            return Reply::Error("the Codex isn't running".into());
        };
        if self.stop.load(Ordering::Relaxed) {
            return Reply::Error("the Codex's server is stopping".into());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(fut.await);
        });
        match rx.recv_timeout(RUN_TIMEOUT) {
            Ok(Ok(v)) => ok(&v),
            Ok(Err(e)) => super::backups::remote::error_reply(&e),
            Err(_) => Reply::Error("the Codex took too long to answer".into()),
        }
    }

    /// The server is stopping.
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The channel, while serving.
    pub fn channel(&self) -> Option<Arc<Channel>> {
        crate::lock(&self.serving).as_ref().map(|(_, c)| c.clone())
    }

    /// The REST routes (once the server listens).
    pub fn router(&self) -> Option<axum::Router> {
        crate::lock(&self.router).as_ref().map(|(r, _)| r.clone())
    }

    /// The address the REST routes listen on (once the server listens).
    pub fn listening(&self) -> Option<std::net::SocketAddr> {
        crate::lock(&self.router).as_ref().map(|(_, a)| *a)
    }

    /// The REST routes and their address (set once the server listens).
    pub fn set_router(&self, router: axum::Router, addr: std::net::SocketAddr) {
        *crate::lock(&self.router) = Some((router, addr));
    }

    /// Tells the show box `fingerprint` that a settings restore waits for it (on a thread of
    /// its own; a box that doesn't answer takes it at its next poll).
    pub fn restore_queued(&self, fingerprint: &str) {
        self.tell(fingerprint, RESTORE_QUEUED);
    }

    /// Tells the box `fingerprint` that an admin set which Codex it shows (it asks at once; a
    /// box that doesn't answer takes it at its next poll).
    pub fn follow_changed(&self, fingerprint: &str) {
        self.tell(fingerprint, FOLLOW_CHANGED);
    }

    fn tell(&self, fingerprint: &str, kind: &'static str) {
        let body = serde_json::to_vec(&serde_json::json!({ "v": VERSION })).unwrap_or_default();
        self.send_to_box(fingerprint.to_string(), kind, body);
    }

    /// A request from `from` came in: over the site's link (a box off site, whose pushes go
    /// that way from now on) or on the channel.
    fn heard(&self, from: &Peer) {
        let mut m = crate::lock(&self.over_link);
        if from.kind == super::link_stream::LINK_PEER_KIND {
            m.insert(from.fingerprint.clone(), Instant::now());
        } else {
            m.remove(&from.fingerprint);
        }
        m.retain(|_, at| at.elapsed() < LISTED_FOR);
    }

    /// The box `fp` asked over the site's link last.
    pub fn box_over_link(&self, fp: &str) -> bool {
        crate::lock(&self.over_link).contains_key(fp)
    }

    /// Asks the box `fp` something as the site's server, and gives its answer (blocking): over
    /// the site's link when it asked over it last, else on the channel.
    pub fn ask_box<T: serde::de::DeserializeOwned>(
        &self,
        fp: &str,
        kind: &'static str,
        body: &impl Serialize,
    ) -> Result<T, protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        let away = |why: String| {
            ApiError::new(
                ErrorCode::Unavailable,
                format!("that server can't be reached now ({why})"),
            )
        };
        let body = serde_json::to_vec(body)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        let site = crate::lock(&self.site).as_ref().and_then(Weak::upgrade);
        let r = match (self.box_over_link(fp), site, self.push_channel()) {
            (true, Some(site), _) => {
                super::link_stream::push_to_box(&site, fp, kind, &body, ASK_TIMEOUT)
            }
            (false, _, Some(ch)) => ch.request(fp, kind, &body, ASK_TIMEOUT),
            _ => return Err(away("the site isn't running here".into())),
        };
        match r {
            Ok(Reply::Ok(b)) => serde_json::from_slice(&b)
                .map_err(|e| away(format!("its answer can't be read: {e}"))),
            Ok(Reply::Error(e)) => Err(super::backups::remote::error_of(kind, &e)),
            Ok(Reply::Unknown) => Err(ApiError::new(
                ErrorCode::NotImplemented,
                "that server's Vesper is too old for this: update it",
            )),
            Ok(Reply::Refused) => Err(away("it doesn't know this server as its site's".into())),
            Err(e) => Err(away(e.to_string())),
        }
    }

    /// Sends `kind` to the box `fp` on a thread of its own: over the site's link when it asked
    /// over it last, else on the channel. (A box that doesn't answer polls anyway.)
    fn send_to_box(&self, fp: String, kind: &'static str, body: Vec<u8>) {
        let over = self.box_over_link(&fp);
        let site = crate::lock(&self.site).as_ref().and_then(Weak::upgrade);
        let channel = self.push_channel();
        let _ = std::thread::Builder::new()
            .name("codex-push-one".into())
            .spawn(move || {
                let r = match (over, site, channel) {
                    (true, Some(site), _) => {
                        super::link_stream::push_to_box(&site, &fp, kind, &body, PUSH_TIMEOUT)
                    }
                    (false, _, Some(ch)) => ch.request(&fp, kind, &body, PUSH_TIMEOUT),
                    _ => return,
                };
                match r {
                    Ok(Reply::Ok(_)) => {}
                    Ok(r) => tracing::debug!(box_fp = %fp, over_link = over, "Codex: a show box answered {kind}: {r:?}"),
                    Err(e) => tracing::debug!(box_fp = %fp, over_link = over, "Codex: sending {kind} to a box: {e}"),
                }
            });
    }

    /// The boxes that said hello in the last [`LISTED_FOR`], by fingerprint.
    pub fn seen_boxes(&self) -> Vec<(String, SeenBox)> {
        let mut v: Vec<(String, SeenBox)> = crate::lock(&self.seen)
            .iter()
            .filter(|(_, b)| b.at.elapsed() < LISTED_FOR)
            .map(|(f, b)| (f.clone(), b.clone()))
            .collect();
        v.sort_by(|a, b| {
            a.1.name
                .to_lowercase()
                .cmp(&b.1.name.to_lowercase())
                .then_with(|| a.0.cmp(&b.0))
        });
        v
    }

    /// A show box told its fonts.
    fn note_fonts(&self, from: &Peer, fonts: BoxFonts) {
        let mut m = crate::lock(&self.fonts);
        m.retain(|_, (_, at, _)| at.elapsed() < LISTED_FOR);
        m.insert(
            from.fingerprint.clone(),
            (from.name.clone(), Instant::now(), fonts),
        );
    }

    /// The show boxes' fonts as each told them in the last [`LISTED_FOR`], by name.
    pub fn box_fonts(&self) -> Vec<BoxFontsSeen> {
        let mirrors = crate::lock(&self.mirrors).clone();
        let mut v: Vec<BoxFontsSeen> = crate::lock(&self.fonts)
            .iter()
            .filter(|(_, (_, at, _))| at.elapsed() < LISTED_FOR)
            .map(|(fp, (name, at, fonts))| BoxFontsSeen {
                fingerprint: fp.clone(),
                name: name.clone(),
                collection: mirrors.get(fp).map(|b| b.collection),
                fonts: fonts.clone(),
                online: at.elapsed() < MIRROR_TTL,
            })
            .collect();
        v.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.fingerprint.cmp(&b.fingerprint))
        });
        v
    }

    /// A box said hello: noted (Oriels are told when it is new or what it shows changed).
    /// Whether it is news.
    fn note_seen(&self, from: &Peer, req: &HelloRequest) -> bool {
        let mut m = crate::lock(&self.seen);
        m.retain(|_, b| b.at.elapsed() < LISTED_FOR);
        let news = m.get(&from.fingerprint).is_none_or(|o| {
            o.shows != req.shows || o.own != req.own || o.at.elapsed() >= MIRROR_TTL
        });
        m.insert(
            from.fingerprint.clone(),
            SeenBox {
                name: from.name.clone(),
                shows: req.shows.clone(),
                own: req.own.clone(),
                at: Instant::now(),
                seen: SystemTime::now(),
            },
        );
        drop(m);
        if news {
            self.boxes_changed.store(true, Ordering::Relaxed);
        }
        news
    }

    /// The server stops: no more serving or pushing.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        drop(crate::lock(&self.rt).take());
        drop(crate::lock(&self.router).take());
        drop(crate::lock(&self.serving).take());
        drop(crate::lock(&self.box_channel).take());
        self.wake.notify_all();
        let h = crate::lock(&self.pusher).take();
        if let Some(h) = h
            && h.thread().id() != std::thread::current().id()
        {
            let _ = h.join();
        }
    }

    /// The show boxes that asked in the last [`LISTED_FOR`], by fingerprint (G14).
    pub fn mirror_boxes(&self) -> Vec<(String, MirrorBox)> {
        let mut v: Vec<(String, MirrorBox)> = crate::lock(&self.mirrors)
            .iter()
            .filter(|(_, b)| b.at.elapsed() < LISTED_FOR)
            .map(|(f, b)| (f.clone(), b.clone()))
            .collect();
        v.sort_by(|a, b| {
            a.1.name
                .to_lowercase()
                .cmp(&b.1.name.to_lowercase())
                .then_with(|| a.0.cmp(&b.0))
        });
        v
    }

    /// A show box asked about `collection` (`seq`: the change-log position it has been sent
    /// now, if this request says). Oriels are told (`codexChanged {status, collections}`, see
    /// [`Link::take_boxes_changed`]) when the box starts following, switches collection, comes
    /// back or moves on in the change log.
    fn note_mirror(&self, from: &Peer, collection: CollectionId, seq: Option<u64>) {
        let mut m = crate::lock(&self.mirrors);
        m.retain(|_, b| b.at.elapsed() < LISTED_FOR);
        let old = m.get(&from.fingerprint).cloned();
        let news = old.as_ref().is_none_or(|o| {
            o.collection != collection
                || o.at.elapsed() >= MIRROR_TTL
                || (seq.is_some() && o.seq != seq)
        });
        let seq = match (&old, seq) {
            (_, Some(s)) => Some(s),
            (Some(o), None) if o.collection == collection => o.seq,
            _ => None,
        };
        m.insert(
            from.fingerprint.clone(),
            MirrorBox {
                collection,
                seq,
                name: from.name.clone(),
                at: Instant::now(),
                seen: SystemTime::now(),
            },
        );
        drop(m);
        if news {
            self.boxes_changed.store(true, Ordering::Relaxed);
        }
    }

    /// Whether a box started following, switched or came back since the last call.
    pub fn take_boxes_changed(&self) -> bool {
        self.boxes_changed.swap(false, Ordering::Relaxed)
    }

    fn start_pusher(&self) {
        let mut p = crate::lock(&self.pusher);
        if p.is_some() || !self.push {
            return;
        }
        let me = self.me.clone();
        match std::thread::Builder::new()
            .name("codex-push".into())
            .spawn(move || push_loop(me))
        {
            Ok(h) => *p = Some(h),
            Err(e) => tracing::warn!("Codex: the push thread didn't start: {e}"),
        }
    }

    /// The SHA-256 of a document's file (worked out again only when it changed).
    fn file_sha(&self, path: &Path) -> std::io::Result<String> {
        let meta = std::fs::metadata(path)?;
        let key = (meta.len(), meta.modified().ok());
        if let Some((len, at, sha)) = crate::lock(&self.hashes).get(path)
            && (*len, *at) == key
        {
            return Ok(sha.clone());
        }
        let sha = sha_hex(&std::fs::read(path)?);
        let mut h = crate::lock(&self.hashes);
        if h.len() > 100_000 {
            h.clear();
        }
        h.insert(path.to_path_buf(), (key.0, key.1, sha.clone()));
        Ok(sha)
    }
}

/// Sends [`CHANGED`] to the show boxes following each changed collection.
fn push_loop(link: Weak<Link>) {
    loop {
        let Some(l) = link.upgrade() else { return };
        let pending = {
            let mut p = crate::lock(&l.pending);
            while p.is_empty() && !l.stop.load(Ordering::Relaxed) {
                p = l
                    .wake
                    .wait_timeout(p, Duration::from_secs(1))
                    .map(|(g, _)| g)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
            std::mem::take(&mut *p)
        };
        if l.stop.load(Ordering::Relaxed) {
            return;
        }
        for (collection, seq) in pending {
            for fp in l.mirrors_of(collection) {
                let body = serde_json::to_vec(&Changed {
                    v: VERSION,
                    collection,
                    seq,
                })
                .unwrap_or_default();
                // (Each push on its own thread, on the box's way: its channel, or the link.)
                l.send_to_box(fp, CHANGED, body);
            }
        }
        drop(l);
    }
}

/// The answer to what was done, or why it wasn't.
fn answered(r: Result<(), protocol::ApiError>) -> Reply {
    match r {
        Ok(()) => Reply::Ok(b"{}".to_vec()),
        Err(e) => super::backups::remote::error_reply(&e),
    }
}

/// The requests a box showing its own Codex answers for the boxes that show it.
const BOX_SERVED: &[&str] = &[
    HELLO,
    CHANGES,
    INDEX,
    DOCS,
    write_through::WRITE,
    write_through::SEARCH,
];

/// The Codex's channel handler: Vesper's requests, and the media library's (see the module
/// docs).
pub struct CodexHandler {
    sh: Weak<Shared>,
    link: Weak<Link>,
}

impl CodexHandler {
    /// The handler of this server's Codex (also on a box serving its own: [`Link::serve_on_box`]).
    pub fn new(sh: &Arc<Shared>, link: &Arc<Link>) -> CodexHandler {
        CodexHandler {
            sh: Arc::downgrade(sh),
            link: Arc::downgrade(link),
        }
    }

    /// `from` is a machine of this site, as the Site Manager lists it now (one over the link
    /// is: the link let only the site's machines tagged for the Codex open it,
    /// [`super::link_stream`]).
    fn member(&self, sh: &Shared, from: &Peer) -> bool {
        if from.kind == super::link_stream::LINK_PEER_KIND {
            return true;
        }
        sh.site().handle().is_some_and(|h| {
            h.authority()
                .devices()
                .iter()
                .any(|d| d.fingerprint == from.fingerprint && !d.revoked)
        })
    }

    fn vesper(&self, sh: &Shared, link: &Link, from: &Peer, kind: &str, payload: &[u8]) -> Reply {
        link.heard(from);
        if super::site_codexes::is_site_server(sh) {
            if !self.member(sh, from) {
                tracing::warn!(fingerprint = %from.fingerprint, name = %from.name, "Codex: {kind} from a device the site doesn't list: refused");
                return Reply::Refused;
            }
        } else {
            // A box serving its own Codex to the boxes of its site that show it, on its own
            // channel (IDN lets in only machines of the site, by their device certificates):
            // the documents, writes and searches only; the rest is the site server's.
            if !BOX_SERVED.contains(&kind) {
                return Reply::Unknown;
            }
            if !super::site_codexes::serves_own(sh) {
                return Reply::Error("this box doesn't show its own Codex now".into());
            }
        }
        if !sh.codex_is_host() {
            return Reply::Error("this box doesn't host the site's Codex now".into());
        }
        let r = match kind {
            HELLO => self.hello(sh, link, from, payload),
            CHANGES => self.changes(sh, link, from, payload),
            INDEX => self.index(sh, link, from, payload),
            DOCS => self.docs(sh, link, payload),
            remote::BACKUP_OFFER
            | remote::PENDING_RESTORE
            | remote::RESTORE_BEGIN
            | remote::RESTORE_RESULT => self.backups(link, from, kind, payload),
            write_through::WRITE => self.write(link, payload),
            PRESENCE | LOCK => Ok(sh.presence_serve(&from.fingerprint, kind, payload)),
            k if super::adopt::KINDS.contains(&k) => match self.sh.upgrade() {
                Some(sh) => Ok(super::adopt::serve(sh, link, k, payload)),
                None => Err(Reply::Unknown),
            },
            write_through::SEARCH => self.search(link, payload),
            SITE_CODEXES => Ok(ok(&super::site_codexes::of_site(sh))),
            SET_FOLLOW => serde_json::from_slice::<SetFollow>(payload)
                .map_err(|_| Reply::Error("bad request".into()))
                .map(|r| {
                    // (A box says it of itself only.)
                    answered(super::site_codexes::set_own(sh, &from.fingerprint, r.own))
                }),
            ADMIN_PASSWORD => serde_json::from_slice::<AdminPassword>(payload)
                .map_err(|_| Reply::Error("bad request".into()))
                .map(|r| answered(sh.site().admin_password_is(&from.fingerprint, &r.password))),
            _ => return Reply::Unknown,
        };
        if link.take_boxes_changed() {
            super::writer::codex_changed(
                sh,
                &[
                    protocol::CodexPart::Status,
                    protocol::CodexPart::Collections,
                ],
                None,
            );
        }
        r.unwrap_or_else(|e| e)
    }

    /// A show box's forwarded REST write ([`write_through::execute`]).
    fn write(&self, link: &Link, payload: &[u8]) -> Result<Reply, Reply> {
        // (Its validity counts from now: it has arrived.)
        let arrived = tokio::time::Instant::now();
        let sh = self.sh.upgrade().ok_or(Reply::Unknown)?;
        let req: write_through::WriteRequest = parse(payload)?;
        let Some((router, _)) = crate::lock(&link.router).clone() else {
            return Err(Reply::Error("the Codex's routes aren't up yet".into()));
        };
        let me = link.me.upgrade().ok_or(Reply::Unknown)?;
        Ok(link.run(async move {
            write_through::execute_once(sh, router, &me.applied, req, arrived).await
        }))
    }

    /// A show box's search beyond its own collection.
    fn search(&self, link: &Link, payload: &[u8]) -> Result<Reply, Reply> {
        let sh = self.sh.upgrade().ok_or(Reply::Unknown)?;
        let req: write_through::SearchRequest = parse(payload)?;
        let params = super::search::Params {
            q: req.q,
            collection: req.collection,
            kinds: req.kinds,
            limit: req.limit,
        };
        Ok(link.run(async move {
            tokio::task::spawn_blocking(move || super::search::run(&sh, &params))
                .await
                .map_err(|e| {
                    protocol::ApiError::new(protocol::ErrorCode::Internal, e.to_string())
                })?
        }))
    }

    /// A show box's settings backups and restores ([`remote`]).
    fn backups(
        &self,
        link: &Link,
        from: &Peer,
        kind: &str,
        payload: &[u8],
    ) -> Result<Reply, Reply> {
        let sh = self.sh.upgrade().ok_or(Reply::Unknown)?;
        let fp = from.fingerprint.clone();
        Ok(match kind {
            remote::BACKUP_OFFER => {
                let offer = parse::<remote::OfferWire>(payload)?.into_offer();
                link.run(async move { sh.backups().accept_from_box(&sh, &fp, offer, None).await })
            }
            remote::PENDING_RESTORE => link.run(async move {
                let restore = sh.backups().pending_for(&sh, &fp).await?;
                Ok(remote::PendingAnswer {
                    v: VERSION,
                    restore,
                })
            }),
            remote::RESTORE_BEGIN => {
                let req: remote::BeginRequest = parse(payload)?;
                link.run(async move {
                    let (package, before) = sh
                        .backups()
                        .begin_restore(&sh, &fp, &req.id, req.offer.into_offer())
                        .await?;
                    remote::BeginAnswer::new(&package, before)
                })
            }
            _ => {
                let req: remote::ResultRequest = parse(payload)?;
                link.run(async move {
                    sh.backups().finish_restore(&sh, &fp, req).await?;
                    Ok(serde_json::json!({}))
                })
            }
        })
    }

    fn hello(&self, sh: &Shared, link: &Link, from: &Peer, payload: &[u8]) -> Result<Reply, Reply> {
        let req: HelloRequest = if payload.is_empty() {
            HelloRequest::default()
        } else {
            parse(payload)?
        };
        let codex = sh.codex();
        if let Some(c) = req.collection.filter(|c| codex.collection(*c).is_some()) {
            link.note_mirror(from, c, None);
        }
        if let Some(fonts) = req.fonts.clone() {
            link.note_fonts(from, fonts);
        }
        // (Only the site's server keeps the boxes' choices; another box serving its own Codex
        // to a box that shows it answers `site`, which that box doesn't read.)
        let follow = if super::site_codexes::is_site_server(sh) {
            if link.note_seen(from, &req)
                && let Some(own) = &req.own
            {
                super::site_codexes::remember(sh, &from.fingerprint, own);
            }
            super::site_codexes::follow_of(sh, &from.fingerprint)
        } else {
            (model::CodexFollow::Site, None)
        };
        let identity = sh.auth().identity();
        let listening = crate::lock(&link.router).as_ref().map(|(_, a)| *a);
        let collections = codex
            .collections
            .iter()
            .filter(|c| !c.too_new)
            .map(|c| HelloCollection {
                collection: c.collection.clone(),
                seq: sh.codex_writer().head(sh, c.collection.id),
            })
            .collect();
        Ok(ok(&Hello {
            v: VERSION,
            codex_id: codex.info.id,
            server_id: identity.id.to_string(),
            server_name: identity.name,
            api_port: listening.map(|a| a.port()),
            // (Its interfaces' addresses when it listens on a wildcard: a box showing another
            // box's Codex sends uploads and Codex management there.)
            addresses: super::site_codexes::own_addresses(sh),
            // The newest it writes: documents holding what needs a newer schema are written
            // with it (`model::version_for`).
            reads: model::NEWEST_SCHEMA_VERSION,
            writes: model::NEWEST_SCHEMA_VERSION,
            collections,
            follow: follow.0,
            follow_codex: follow.1,
            link_library: super::link_library::served_server_id(sh),
        }))
    }

    /// The collection's folder, if it is a live collection of the Codex.
    fn collection_dir(sh: &Shared, id: CollectionId) -> Result<PathBuf, Reply> {
        let codex = sh.codex();
        if codex.collection(id).is_none() {
            return Err(Reply::Error(format!("collection {id} is not in the Codex")));
        }
        Ok(codex.layout.collection(id))
    }

    fn changes(
        &self,
        sh: &Shared,
        link: &Link,
        from: &Peer,
        payload: &[u8],
    ) -> Result<Reply, Reply> {
        let req: ChangesRequest = parse(payload)?;
        let dir = Self::collection_dir(sh, req.collection)?;
        let limit = req.limit.unwrap_or(log::MAX_LIMIT);
        let answer = log::since(&log::path(&dir), req.since, limit)
            .map_err(|e| Reply::Error(format!("reading the change log: {e}")))?;
        // A resync answer sends nothing: the box goes on with the index.
        let sent = (!answer.resync).then_some(answer.to.max(req.since));
        link.note_mirror(from, req.collection, sent);
        Ok(ok(&answer))
    }

    fn index(&self, sh: &Shared, link: &Link, from: &Peer, payload: &[u8]) -> Result<Reply, Reply> {
        let req: IndexRequest = parse(payload)?;
        let dir = Self::collection_dir(sh, req.collection)?;
        // The position first: every write is on disk before it is logged, so the files listed
        // next are at least this new.
        let seq = sh.codex_writer().head(sh, req.collection);
        link.note_mirror(from, req.collection, Some(seq));
        let mut docs = Vec::new();
        for kind in crate::data::COLLECTION_KINDS {
            let name = crate::data::kind_dir(*kind);
            let Ok(rd) = std::fs::read_dir(dir.join("portable").join(&name)) else {
                continue;
            };
            let mut files: Vec<(uuid::Uuid, PathBuf)> = rd
                .filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    let id = p
                        .file_name()?
                        .to_str()?
                        .strip_suffix(".json")?
                        .parse()
                        .ok()?;
                    Some((id, p))
                })
                .collect();
            files.sort();
            for (id, p) in files {
                // (A file gone meanwhile: the change log says so.)
                if let Ok(sha256) = link.file_sha(&p) {
                    docs.push(IndexEntry {
                        kind: name.clone(),
                        id,
                        sha256,
                    });
                }
            }
        }
        Ok(ok(&Index {
            v: VERSION,
            seq,
            docs,
        }))
    }

    fn docs(&self, sh: &Shared, _link: &Link, payload: &[u8]) -> Result<Reply, Reply> {
        let req: DocsRequest = parse(payload)?;
        let dir = Self::collection_dir(sh, req.collection)?;
        if collection_kind(&req.kind).is_none() {
            return Err(Reply::Error(format!("{}: not a collection kind", req.kind)));
        }
        let kind_dir = dir.join("portable").join(&req.kind);
        let mut out = Docs {
            v: VERSION,
            ..Docs::default()
        };
        let mut bytes = 0;
        for id in req.ids {
            match std::fs::read(kind_dir.join(format!("{id}.json"))) {
                Ok(b) => {
                    if bytes > 0 && bytes + b.len() > DOCS_BUDGET {
                        // The rest in the next answer.
                        break;
                    }
                    let Ok(body) = String::from_utf8(b) else {
                        out.missing.push(id);
                        continue;
                    };
                    bytes += body.len();
                    out.docs.push(DocBody {
                        id,
                        sha256: sha_hex(body.as_bytes()),
                        body,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => out.missing.push(id),
                Err(e) => return Err(Reply::Error(format!("reading {id}: {e}"))),
            }
        }
        Ok(ok(&out))
    }
}

impl Handler for CodexHandler {
    fn on_request(&self, from: &Peer, kind: &str, payload: Vec<u8>) -> Reply {
        let (Some(sh), Some(link)) = (self.sh.upgrade(), self.link.upgrade()) else {
            return Reply::Unknown;
        };
        if kind.starts_with("vesper.codex.") {
            return self.vesper(&sh, &link, from, kind, &payload);
        }
        match sh.library().server() {
            Some(lib) => lib.request(from, kind, &payload).unwrap_or(Reply::Unknown),
            None => Reply::Unknown,
        }
    }

    /// IDN's `file_for`: an archived item is brought back by itself and the fetch is told
    /// why it waits (restoring, bucket unreachable) instead of "no such file".
    fn file(&self, from: &Peer, id: &str, token: Option<&str>) -> Result<Option<PathBuf>, String> {
        let Some(lib) = self.sh.upgrade().and_then(|sh| sh.library().server()) else {
            return Ok(None);
        };
        lib.file_for(from, id, token)
    }

    fn on_push(&self, from: &Peer, offer: &FileInfo) -> Option<Box<dyn FileSink>> {
        self.sh.upgrade()?.library().server()?.on_push(from, offer)
    }

    fn on_received(&self, _from: &Peer, offer: &FileInfo, result: std::io::Result<()>) {
        if let Some(lib) = self.sh.upgrade().and_then(|sh| sh.library().server()) {
            lib.on_received(offer, result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_collection_kinds_are_served() {
        assert_eq!(
            collection_kind("presentation"),
            Some(DocumentKind::Presentation)
        );
        assert_eq!(
            collection_kind("mediaAsset"),
            Some(DocumentKind::MediaAsset)
        );
        for bad in [
            "screen",
            "look",
            "outputBinding",
            "../presentation",
            "",
            "codexConfig",
        ] {
            assert_eq!(collection_kind(bad), None, "{bad}");
        }
    }

    #[test]
    fn requests_read_without_a_version_and_answers_are_camel_case() {
        let r: ChangesRequest = serde_json::from_str(
            r#"{"collection":"6a1d1c8e-0000-4000-8000-0000000000b0","since":3}"#,
        )
        .unwrap();
        assert_eq!((r.v, r.since, r.limit), (VERSION, 3, None));
        let i = serde_json::to_value(Index {
            v: VERSION,
            seq: 7,
            docs: vec![IndexEntry {
                kind: "presentation".into(),
                id: uuid::Uuid::nil(),
                sha256: sha_hex(b"{}"),
            }],
        })
        .unwrap();
        assert_eq!(i["docs"][0]["sha256"].as_str().unwrap().len(), 64);
        assert_eq!(i["seq"], 7);
        let h: HelloRequest = serde_json::from_str("{}").unwrap();
        assert_eq!((h.v, h.collection), (VERSION, None));
    }
}

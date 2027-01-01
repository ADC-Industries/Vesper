//! A show box's mirror of the site's Codex (M8–M9): the box is a machine of another server's
//! site whose server hosts the Codex, shows a local copy of one of its collections, follows its
//! changes, and keeps the media its playlists and bins use on its own disk. Live output always
//! plays from local disk and never waits on the network.
//!
//! ```text
//! <data>/codex-cache/collections/<id>/collection.json      the collection (from the Codex)
//! <data>/codex-cache/collections/<id>/portable/<kind>/…    its documents, byte for byte
//! <data>/codex-cache/collections/<id>/state.json           MirrorState {codexId, seq, held?}
//! <data>/codex-cache/media/                                IDN's library cache (size-capped)
//! ```
//!
//! **Roles** (`machine/codex.json`): a box that joins a site whose server answers as a Codex
//! (the library named `Codex`, then [`super::link::HELLO`]) puts its own Codex to sleep:
//! `dormant` (kept intact, read only) while the first copy of the site's collection arrives,
//! then `client` (the own Codex's active collection is kept in `ownCollection`, the box shows
//! the mirror). Leaving the site wakes the own Codex (`host`, its collection shown again).
//! Uploading the dormant collection to the site's Codex comes later.
//!
//! **The link** ([`super::link`]): the box's own channel with its site membership (a fixed UDP
//! port with [`super::CodexOptions::channel_port`], for firewalls), the Codex found by its
//! library's name and its machine's (`Library::list_via`, the one the site server's `Codex` member serves), or `find_on_via` the
//! fingerprint saved in `machine/codex.json`): one endpoint toward the Codex box for Vesper's
//! requests, the Codex's pushes and the media cache.
//! The Codex pushes `changed`; the box also asks every [`super::CodexOptions::mirror_poll`].
//!
//! **Syncing** a collection: the first time (or when the Codex says `resync`, a position is
//! missing, or the Codex is another one) the Codex's index is compared with the local files
//! (SHA-256) and only what differs is fetched or removed; otherwise the change log is followed
//! from the saved position, in order. The position is saved after each applied batch, so a
//! restart resumes there. The documents are written atomically; the shown content is then
//! rebuilt and swapped in like an edit (the show follows; `documentChanged` with the
//! collection). The Codex down: the box keeps showing what it has and says so in its status.
//!
//! **Media** through IDN's library cache (`library::cache::Cache`): every library item the
//! box's playlists and media bins use is pinned (looked at every second; with the box's setting
//! [`model::CodexKeep::Upcoming`] only the upcoming, marked and recently used playlists', the
//! bins' and what is live or open), the former copied first ([`super::keep`]); anything
//! else is wanted when a cue that uses it is triggered. An item not here yet is `copying`: the cue
//! behaves like missing media (the render never blocks). IDN evicts unpinned copies over the
//! cap ([`super::CodexOptions::cache_bytes`]).
//!
//! **Media over the site's link** ([`super::link_library`]): the library is looked for on the
//! site's network first; not found there, and the site's link carrying the shown Codex's
//! library (the site's [`link::Hello::link_library`], kept in [`LINK_OWNER_FILE`]), the box
//! takes it over its Node's link (`Server::library_over_link`) with the same cache
//! (`sync.mediaVia` `link`, and [`MEDIA_OVER_LINK`] in the status). Media follow the
//! documents' way: onto the link at a poll whose documents went over it (the network path
//! lost after the start), back on the network at a poll once found there; at most one move a
//! poll, never while a file is copied, one cache folder either way. A box showing another Codex than the
//! link's stays on the network and says so ([`MEDIA_LAN_ONLY`]).
//!
//! **Requests over the site's link** ([`Way`]): the documents, writes, searches, settings
//! backups and restores, presence and dormant uploads go to the site's Codex on the box's
//! channel; when its hello doesn't answer there, over a `vesper.codex` stream through the
//! box's Node ([`crate::Server::open_codex_stream`]; bulk for documents and packages, normal
//! for the rest), one request per stream. Each poll asks on the network first again (a short
//! try) and goes back there once it answers; a request already sent finishes on its way.
//! `sync.docsVia` says which. The site's server pushes changes to a box that asked over the
//! link over the link too (its Node's `vesper.codex`); the poll is the fallback. Another box's
//! own Codex is reached on the network only.
//!
//! **Writes** on a show box go through to the Codex ([`super::write_through`]): the box
//! forwards them ([`Mirror::forward`]) and brings its copy up to date at once after one
//! ([`Mirror::refresh`]).
//!
//! **Settings backups and restores** ([`super::backups::remote`]): the box offers its
//! settings to the Codex on the backup schedule ([`Mirror::offer_backup`]), and at each poll
//! asks whether a restore is queued for it (at once when the Codex says one is,
//! [`link::RESTORE_QUEUED`]); if so it offers its `beforeRestore` snapshot, applies the
//! package it gets and reports the result.

use crate::Shared;
use crate::link::{self, Docs, DocsRequest, Hello, HelloRequest, Index, IndexRequest};
use crate::link_stream::LinkStreams;
use crate::{CollectionUpdate, Show};
use crate::{read_doc, write_doc};
use idn_library::Library;
use idn_library::cache::{Cache, ItemState};
use idn_open_protocol::channel::{Channel, ChannelConfig, Handler, Peer, Reply};
use idn_open_protocol::trust::Enrollment;
use model::{
    AssetLocation, CodexConfig, CodexId, CodexLink, CodexRole, Collection, CollectionId,
    PlaylistItemKind, PlaylistNodeKind,
};
use protocol::{
    CodexCacheStatus, CodexPart, CodexSync, CodexVia, CollectionChanges, DocumentChange,
    ServerMessage,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// `<data>/codex-cache/collections/<id>/state.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorState {
    /// The Codex this copy comes from.
    pub codex_id: CodexId,
    /// The change-log position it is at.
    pub seq: u64,
    /// Documents of this schema, newer than this build reads, were not copied (the older
    /// copy stays shown): once a build reads it, the index is compared again to fetch them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<u32>,
}

/// How long one request to the Codex may take.
const ASK: Duration = Duration::from_secs(15);
/// How long finding the site's Codex may take (each try).
const FIND: Duration = Duration::from_secs(10);
/// IDs asked for in one `docs` request.
const DOCS_PAGE: usize = 200;
/// Failed HELLOs in a row after which the site's Codex is searched for by its name again.
const REFIND_AFTER: u32 = 3;
/// The loop looks at the site this often (joins and leaves), and at the media cache.
const TICK: Duration = Duration::from_secs(1);
/// How long a look for the library on the site's network may take while the box takes it
/// over the site's link (at each poll: back to the network once it is found there).
const LAN_AGAIN: Duration = Duration::from_secs(3);
/// `<data>/codex-cache/<LINK_OWNER_FILE>`: the server ID of the Codex whose media library the
/// site's link carries, as the site's server last said ([`link::Hello::link_library`]): kept
/// for a box that starts off site.
pub const LINK_OWNER_FILE: &str = "link-library.json";

/// What gives a show box the site's media library over the site's link (its Node's,
/// [`crate::Server::library_over_link`], unless set with [`Mirror::set_link_source`]).
pub type LinkSource = Arc<dyn Fn(Duration) -> std::io::Result<Library> + Send + Sync>;

/// The way to a Codex for this box's requests: its channel on the site's network, or, for the
/// site's Codex while it doesn't answer there, a [`protocol::LINK_CODEX_SERVICE`] stream over
/// the site's link ([`super::link_stream::request_over`]). Requests to any other Codex (another
/// box's own) always take the channel.
#[derive(Clone)]
pub struct Way {
    channel: Arc<Channel>,
    /// The site's network path works ([`Mirror::set_lan_path`]): off, requests on the channel
    /// fail at once (as they would, after their wait).
    lan: bool,
    /// Over the site's link: the site's Codex's fingerprint, what opens the streams, and the
    /// runtime they run on.
    link: Option<(String, LinkStreams, tokio::runtime::Handle)>,
}

impl Way {
    /// The way on the site's network only.
    pub fn lan(channel: Arc<Channel>) -> Way {
        Way {
            channel,
            lan: true,
            link: None,
        }
    }

    /// The box's channel in its site (the media library is found on it).
    pub fn channel(&self) -> &Arc<Channel> {
        &self.channel
    }

    /// Requests to the site's Codex go over the site's link.
    pub fn over_link(&self) -> bool {
        self.link.is_some()
    }

    /// Request `kind` to the Codex `codex` (as `Channel::request`).
    pub fn request(
        &self,
        codex: &str,
        kind: &str,
        payload: &[u8],
        timeout: Duration,
    ) -> std::io::Result<Reply> {
        match &self.link {
            Some((fp, open, rt)) if fp == codex => {
                super::link_stream::request_over(open, rt, kind, payload, timeout)
            }
            _ if !self.lan => Err(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "the site's network path is off",
            )),
            _ => self.channel.request(codex, kind, payload, timeout),
        }
    }
}

/// The status words for media that come over the site's link.
pub const MEDIA_OVER_LINK: &str =
    "Media come over the site's link: the Codex's media library isn't found on this network";

/// The status words for media that come only on the site's network because the site's link
/// carries another Codex's library.
pub const MEDIA_LAN_ONLY: &str =
    "Media come only on the site's network: the site's link carries another Codex's media library";

/// The state file of a mirrored collection's folder.
pub fn state_path(dir: &Path) -> PathBuf {
    dir.join("state.json")
}

/// A mirrored collection's state, if it has one.
pub fn read_state(dir: &Path) -> Option<MirrorState> {
    let b = std::fs::read(state_path(dir)).ok()?;
    serde_json::from_slice(&b).ok()
}

fn write_state(dir: &Path, st: &MirrorState) -> Result<(), String> {
    let b = serde_json::to_vec_pretty(st).map_err(|e| e.to_string())?;
    crate::store::write_atomic(&state_path(dir), &b).map_err(|e| format!("{e:#}"))
}

fn now() -> String {
    crate::auth::rfc3339(std::time::SystemTime::now(), true)
}

/// What a sync did.
#[derive(Clone, Debug, Default)]
pub struct Synced {
    /// Documents written or removed (kind folder, ID).
    pub touched: Vec<(String, uuid::Uuid)>,
    /// It compared the whole index (a first copy or a resync).
    pub full: bool,
    /// The newest schema of documents it didn't copy because this build can't read them.
    pub held: Option<u32>,
    /// The collection document, when it changed (renamed, recoloured).
    pub collection: Option<Collection>,
}

/// The schema version of a document's bytes, when it is newer than this build reads.
fn too_new(body: &str) -> Option<u32> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        #[serde(default)]
        schema_version: u32,
    }
    let v = serde_json::from_str::<Head>(body).ok()?.schema_version;
    (v > model::NEWEST_SCHEMA_VERSION).then_some(v)
}

/// Counters (diagnostics and tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Syncs by the Codex's index (a first copy, a resync).
    pub index_syncs: u64,
    /// Batches of the change log applied.
    pub change_batches: u64,
    /// Pushes received from the Codex.
    pub pushes: u64,
    /// Swaps of the shown content after changes.
    pub swaps: u64,
}

/// The link to the site's Codex, once there is one.
#[derive(Default)]
struct Linked {
    /// The membership's fingerprint the channel runs with.
    member: Option<String>,
    channel: Option<Arc<Channel>>,
    /// The site's Codex's fingerprint (its settings backups, restores, presence, the site's
    /// Codexes and which Codex this box shows).
    codex: Option<String>,
    /// The site's Codex's media library.
    site_lib: Option<Arc<Library>>,
    /// The fingerprint of the Codex `site_lib` is of (one reached over the link names none
    /// itself).
    site_lib_fp: Option<String>,
    /// `site_lib` came over the site's link (the library wasn't found on the site's network).
    site_via_link: bool,
    /// The media cache's library came over the site's link.
    media_link: bool,
    /// Why media come only on the site's network (the link carries another Codex's library).
    media_note: Option<String>,
    /// The site's Codex is asked over the site's link (it didn't answer on the network).
    docs_link: bool,
    /// The fingerprint of the Codex this box shows a copy of: the site's, or another box's
    /// own ([`model::CodexFollow::Other`]).
    content: Option<String>,
    /// The media cache of that Codex's library.
    cache: Option<Arc<Cache>>,
    /// The library the cache copies from (its fonts are listed from it).
    cache_lib: Option<Arc<Library>>,
    /// The library's fonts as last listed, and when (asked at each poll).
    font_list: Option<Vec<idn_library::Item>>,
    /// That Codex's last [`link::HELLO`] answer.
    hello: Option<Hello>,
    /// No new search before this.
    find_at: Option<Instant>,
    /// When the Codex was last asked (the poll).
    polled: Option<Instant>,
    /// HELLOs in a row the Codex didn't answer (every [`REFIND_AFTER`], the site is searched
    /// for its Codex again: a reinstalled one answers with another fingerprint).
    failed_hellos: u32,
    /// The items pinned last.
    pins: BTreeSet<String>,
    /// The pins were set on the cache open now.
    pins_set: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StatusKey {
    reachable: bool,
    seq: u64,
    codex_seq: u64,
    problem: Option<String>,
    media: (u32, u32, u32, u32, u32),
    media_via: Option<CodexVia>,
    media_note: Option<String>,
    docs_via: Option<CodexVia>,
}

/// A show box's mirror (one per server, in [`crate::Server::mirror`]; see the module docs).
pub struct Mirror {
    me: Weak<Mirror>,
    options: super::CodexOptions,
    linked: Mutex<Linked>,
    status: Mutex<CodexSync>,
    announced: Mutex<Option<StatusKey>>,
    /// One sync at a time (the loop and an assignment).
    sync_lock: Mutex<()>,
    /// One poll at a time, its sync and the swap that follows together: a refresh after a
    /// write-through returns only once the copy it brought is shown.
    poll_lock: Mutex<()>,
    wake: Condvar,
    woken: Mutex<bool>,
    stop: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    counters: Mutex<Counters>,
    /// The show actor (taken at stop: it holds the shared state).
    show: Mutex<Option<(Arc<dyn Show>, tokio::runtime::Handle)>>,
    /// The server's state (the site's presence pushed by the Codex goes there).
    shared: Mutex<Option<Weak<Shared>>>,
    /// The library over the site's link, set instead of the Node's (tests).
    link_source: Mutex<Option<LinkSource>>,
    /// Streams to the site's Codex over the link, set instead of the Node's (tests).
    link_streams: Mutex<Option<LinkStreams>>,
    /// Whose library the site's link carries (server ID), as last heard (`None`: not read from
    /// [`LINK_OWNER_FILE`] yet).
    link_owner: Mutex<Option<Option<String>>>,
    /// The site's network path works ([`super::CodexOptions::lan_library`],
    /// [`Mirror::set_lan_path`]).
    lan_library: AtomicBool,
}

/// Answers the Codex's pushes on the show box's channel.
struct MirrorHandler {
    mirror: Weak<Mirror>,
}

impl MirrorHandler {
    /// On a box serving its own Codex to the boxes that show it: that Codex's handler.
    fn served(&self) -> Option<link::CodexHandler> {
        let m = self.mirror.upgrade()?;
        let sh = crate::lock(&m.shared).as_ref().and_then(Weak::upgrade)?;
        super::site_codexes::serves_own(&sh).then(|| link::CodexHandler::new(&sh, sh.codex_link()))
    }
}

impl Handler for MirrorHandler {
    fn on_request(&self, from: &Peer, kind: &str, payload: Vec<u8>) -> Reply {
        if kind != link::CHANGED
            && kind != link::RESTORE_QUEUED
            && kind != link::PRESENCE_CHANGED
            && kind != link::FOLLOW_CHANGED
            && kind != link::SERVICES
            && kind != link::FAULTS
        {
            return match self.served() {
                Some(h) => h.on_request(from, kind, payload),
                None => Reply::Unknown,
            };
        }
        let Some(m) = self.mirror.upgrade() else {
            return Reply::Unknown;
        };
        // (Changes come from the Codex this box shows; the rest from the site's.)
        let sender = {
            let l = crate::lock(&m.linked);
            if kind == link::CHANGED {
                l.content.clone().or_else(|| l.codex.clone())
            } else {
                l.codex.clone()
            }
        };
        if sender.as_deref() != Some(from.fingerprint.as_str()) {
            return Reply::Refused;
        }
        if kind == link::SERVICES {
            let sh = crate::lock(&m.shared).as_ref().and_then(Weak::upgrade);
            return match sh {
                Some(sh) => sh.services_asked(&payload),
                None => Reply::Unknown,
            };
        }
        if kind == link::FAULTS {
            let sh = crate::lock(&m.shared).as_ref().and_then(Weak::upgrade);
            return sh.map_or(Reply::Unknown, |sh| sh.faults_asked());
        }
        if kind == link::PRESENCE_CHANGED {
            let sh = crate::lock(&m.shared).as_ref().and_then(Weak::upgrade);
            return match sh {
                Some(sh) => sh.presence_pushed(&payload),
                None => Reply::Unknown,
            };
        }
        if kind == link::CHANGED {
            if serde_json::from_slice::<link::Changed>(&payload).is_err() {
                return Reply::Error("bad request".into());
            }
            crate::lock(&m.counters).pushes += 1;
        }
        if kind == link::FOLLOW_CHANGED {
            // (The next look asks HELLO at once.)
            crate::lock(&m.linked).polled = None;
        }
        m.poke();
        Reply::Ok(b"{}".to_vec())
    }

    fn file(
        &self,
        from: &Peer,
        id: &str,
        token: Option<&str>,
    ) -> Result<Option<std::path::PathBuf>, String> {
        match self.served() {
            Some(h) => h.file(from, id, token),
            None => Ok(None),
        }
    }

    fn on_push(
        &self,
        from: &Peer,
        offer: &idn_open_protocol::channel::FileInfo,
    ) -> Option<Box<dyn idn_open_protocol::channel::FileSink>> {
        self.served()?.on_push(from, offer)
    }

    fn on_received(
        &self,
        from: &Peer,
        offer: &idn_open_protocol::channel::FileInfo,
        result: std::io::Result<()>,
    ) {
        if let Some(h) = self.served() {
            h.on_received(from, offer, result);
        }
    }
}

impl Mirror {
    /// A mirror, not started.
    pub fn new(options: &super::CodexOptions) -> Arc<Mirror> {
        Arc::new_cyclic(|me| Mirror {
            me: me.clone(),
            options: options.clone(),
            linked: Mutex::new(Linked::default()),
            status: Mutex::new(CodexSync::default()),
            announced: Mutex::new(None),
            sync_lock: Mutex::new(()),
            poll_lock: Mutex::new(()),
            wake: Condvar::new(),
            woken: Mutex::new(false),
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
            counters: Mutex::new(Counters::default()),
            show: Mutex::new(None),
            shared: Mutex::new(None),
            link_source: Mutex::new(None),
            link_streams: Mutex::new(None),
            link_owner: Mutex::new(None),
            lan_library: AtomicBool::new(options.lan_library),
        })
    }

    fn lan(&self) -> bool {
        self.lan_library.load(Ordering::Relaxed)
    }

    /// The site's network path to the Codex works, or not (tests: a box as if behind a firewall
    /// or off site). Off, the box's requests on the network fail and nothing is looked for
    /// there; what it has open stays as it would (the media library found on the network, its
    /// cache): the box moves to the site's link at its next poll by itself, as it moves back once
    /// the path is on again.
    pub fn set_lan_path(&self, on: bool) {
        self.lan_library.store(on, Ordering::Relaxed);
        self.poke();
    }

    /// Gives the site's media library over the link with `source` instead of this server's
    /// Node (`None`: the Node's again). For tests, which run no Node of the box's own.
    pub fn set_link_source(&self, source: Option<LinkSource>) {
        *crate::lock(&self.link_source) = source;
    }

    /// Opens the streams to the site's Codex over the link with `streams` instead of this
    /// server's Node (`None`: the Node's again). For tests, which run no Node of the box's own.
    pub fn set_link_streams(&self, streams: Option<LinkStreams>) {
        *crate::lock(&self.link_streams) = streams;
    }

    /// What opens streams to the site's Codex over the link (the Node's, or a test's).
    fn streams(&self) -> LinkStreams {
        if let Some(s) = crate::lock(&self.link_streams).clone() {
            return s;
        }
        let sh = crate::lock(&self.shared).clone();
        Arc::new(move |bulk| match sh.as_ref().and_then(Weak::upgrade) {
            Some(sh) => sh.open_codex_stream(bulk),
            None => Box::pin(async {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    "the server is stopping",
                ))
            }),
        })
    }

    /// The way to the site's Codex `codex` from the box's channel `channel`: over the site's
    /// link while the box asks it there ([`Linked::docs_link`]).
    fn way_for(&self, channel: Arc<Channel>, codex: &str, over_link: bool) -> Way {
        let rt = self
            .show()
            .map(|(_, rt)| rt)
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        Way {
            channel,
            lan: self.lan(),
            link: over_link
                .then_some(rt)
                .flatten()
                .map(|rt| (codex.to_string(), self.streams(), rt)),
        }
    }

    /// The site's Codex's hello, on the site's network first (a short try while the box asks
    /// it over the link: back on the network once it answers there), else over the site's link.
    /// The way it answered on. Errors in words.
    fn hello_either(
        &self,
        lan: &Arc<Channel>,
        codex_fp: &str,
        req: &HelloRequest,
        try_lan: bool,
    ) -> Result<(Way, Hello), String> {
        let was_link = crate::lock(&self.linked).docs_link;
        let mut why = "not asked on the site's network".to_string();
        // (A refresh right after a write stays on the way it has: only polls look again.)
        if self.lan() && (!was_link || try_lan) {
            let way = Way::lan(lan.clone());
            let t = if was_link { LAN_AGAIN } else { ASK };
            match ask_within::<Hello>(&way, codex_fp, link::HELLO, req, t) {
                Ok(h) => {
                    if was_link {
                        tracing::info!(codex = %codex_fp, "Codex mirror: the site's Codex answers on this network again: asked here");
                        crate::lock(&self.linked).docs_link = false;
                    }
                    return Ok((way, h));
                }
                Err(e) => why = e,
            }
        }
        let way = self.way_for(lan.clone(), codex_fp, true);
        if !way.over_link() {
            return Err(why);
        }
        match ask::<Hello>(&way, codex_fp, link::HELLO, req) {
            Ok(h) => {
                if !was_link {
                    tracing::info!(codex = %codex_fp, "Codex mirror: the site's Codex doesn't answer on this network: asked over the site's link");
                }
                crate::lock(&self.linked).docs_link = true;
                Ok((way, h))
            }
            Err(e) => {
                crate::lock(&self.linked).docs_link = false;
                // (No Node of this server's own on the link: only the network's reason.)
                if e.contains("hosts no IDN Node") || e.contains("runs no link here") {
                    Err(why)
                } else {
                    Err(format!("{why}; over the site's link: {e}"))
                }
            }
        }
    }

    /// The site's media library over the site's link (blocking).
    fn link_library(&self, sh: &Shared) -> std::io::Result<Library> {
        let source = crate::lock(&self.link_source).clone();
        match source {
            Some(f) => f(FIND),
            None => sh.library_over_link(FIND),
        }
    }

    /// The server ID of the Codex whose library the site's link carries, as last heard.
    fn link_owner(&self, sh: &Shared) -> Option<String> {
        let mut o = crate::lock(&self.link_owner);
        if o.is_none() {
            let file = sh
                .codex()
                .layout
                .cache_media()
                .with_file_name(LINK_OWNER_FILE);
            let read = std::fs::read(file)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|v| v["serverId"].as_str().map(str::to_string));
            *o = Some(read);
        }
        o.clone().flatten()
    }

    /// The site's server said whose library its link carries (kept for a start off site).
    fn set_link_owner(&self, sh: &Shared, owner: Option<String>) {
        if self.link_owner(sh) == owner {
            return;
        }
        let file = sh
            .codex()
            .layout
            .cache_media()
            .with_file_name(LINK_OWNER_FILE);
        let body = serde_json::json!({ "serverId": owner });
        if let Err(e) = crate::store::write_atomic(&file, body.to_string().as_bytes()) {
            tracing::warn!("Codex mirror: saving whose library the site's link carries: {e:#}");
        }
        *crate::lock(&self.link_owner) = Some(owner);
    }

    /// The Codex of server `server_id` (fingerprint `fp`) can be reached over the site's link
    /// for its media: the link carries its library. Else why not, for the status.
    fn link_carries(&self, sh: &Shared, server_id: &str) -> bool {
        let owner = self.link_owner(sh);
        let carries = owner.as_deref() == Some(server_id);
        crate::lock(&self.linked).media_note =
            (!carries && owner.is_some()).then(|| MEDIA_LAN_ONLY.to_string());
        carries
    }

    /// Starts following the site (a thread of its own).
    pub fn start(&self, sh: &Arc<Shared>, show: Arc<dyn Show>) {
        *crate::lock(&self.show) = Some((show, tokio::runtime::Handle::current()));
        *crate::lock(&self.shared) = Some(Arc::downgrade(sh));
        let (me, weak) = (self.me.clone(), Arc::downgrade(sh));
        match std::thread::Builder::new()
            .name("codex-mirror".into())
            .spawn(move || run(me, weak))
        {
            Ok(h) => *crate::lock(&self.thread) = Some(h),
            Err(e) => tracing::error!("the Codex mirror didn't start: {e}"),
        }
    }

    /// Stops it: no more syncing; the link and the media cache go.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        drop(crate::lock(&self.show).take());
        self.poke();
        let old = std::mem::take(&mut *crate::lock(&self.linked));
        drop(old);
        // (Not waited for: a search for the Codex may take a few seconds; the thread ends
        // at its next look.)
        drop(crate::lock(&self.thread).take());
    }

    /// Wakes the loop now (a push, a join).
    pub fn poke(&self) {
        *crate::lock(&self.woken) = true;
        self.wake.notify_all();
    }

    /// The counters.
    pub fn counters(&self) -> Counters {
        *crate::lock(&self.counters)
    }

    /// The box is linked to the site's Codex (it found it and its channel runs): it offers
    /// its settings there.
    pub fn linked(&self) -> bool {
        let l = crate::lock(&self.linked);
        l.channel.is_some() && l.codex.is_some()
    }

    fn link(&self) -> Result<(Way, String), protocol::ApiError> {
        let (channel, codex, over) = {
            let l = crate::lock(&self.linked);
            (l.channel.clone(), l.codex.clone(), l.docs_link)
        };
        match (channel, codex) {
            (Some(c), Some(f)) => Ok((self.way_for(c, &f, over), f)),
            _ => Err(protocol::ApiError::new(
                protocol::ErrorCode::Unavailable,
                "the site's Codex can't be reached from this box now",
            )),
        }
    }

    /// The handler for the Codex requests that reach this box over its machine's link
    /// ([`super::link_stream`], `protocol::LINK_CODEX_SERVICE`): the one its channel has (the
    /// Codex's pushes; its own Codex, when it shows it, to the boxes that show it).
    pub fn link_handler(&self) -> Arc<dyn Handler> {
        Arc::new(MirrorHandler {
            mirror: self.me.clone(),
        })
    }

    /// The site's Codex's fingerprint, as this box found it (`None`: not yet): the sender a
    /// stream the site's server opens to this box over the link stands for.
    pub fn site_codex(&self) -> Option<String> {
        crate::lock(&self.linked).codex.clone()
    }

    /// The way to the site's Codex and its fingerprint (`503` while it can't be reached).
    pub fn channel(&self) -> Result<(Way, String), protocol::ApiError> {
        self.link()
    }

    /// The site's Codex's `hello` now (its server and collections; blocking).
    pub fn site_hello(&self) -> Result<Hello, protocol::ApiError> {
        let (channel, codex) = self.link()?;
        ask_api(&channel, &codex, link::HELLO, &HelloRequest::default(), ASK)
    }

    /// The channel to the Codex this box shows a copy of and its fingerprint (the site's, or
    /// another box's own; `503` while it can't be reached).
    fn content_link(&self) -> Result<(Way, String), protocol::ApiError> {
        let (channel, content, site, over) = {
            let l = crate::lock(&self.linked);
            (
                l.channel.clone(),
                l.content.clone(),
                l.codex.clone(),
                l.docs_link,
            )
        };
        match (channel, content) {
            // (Over the link only to the site's Codex: the way sends any other on the channel.)
            (Some(c), Some(f)) => Ok((self.way_for(c, site.as_deref().unwrap_or(""), over), f)),
            _ => Err(protocol::ApiError::new(
                protocol::ErrorCode::Unavailable,
                "the Codex this box shows can't be reached from it now",
            )),
        }
    }

    /// Forwards a REST request to the site's Codex (write-through; blocking): its answer. A
    /// write whose answer never came (cut on the way, no answer in time) is tried once more
    /// with the same id, the other way to the site's Codex when it has two (the Codex answers
    /// a repeat with its first answer: never applied twice).
    pub fn forward(
        &self,
        req: &super::write_through::WriteRequest,
    ) -> Result<super::write_through::WriteAnswer, protocol::ApiError> {
        use super::write_through::{TIMEOUT, WRITE, valid_for};
        let (way, codex) = self.content_link()?;
        let first = request_api(&way, &codex, WRITE, req, TIMEOUT);
        let why = match first {
            Err(Unanswered(why)) => why,
            other => return other.map_err(AskError::into_api),
        };
        tracing::info!(
            write = %req.id,
            "Codex: a forwarded write got no answer ({why}): tried once more"
        );
        let site = crate::lock(&self.linked).codex.clone();
        let again_way = match site {
            // (The site's Codex: the other way, the network or its link.)
            Some(site) if site == codex => {
                let other = self.way_for(way.channel().clone(), &site, !way.over_link());
                if other.over_link() == way.over_link() {
                    way
                } else {
                    other
                }
            }
            _ => way,
        };
        let mut again = req.clone();
        again.valid_ms = valid_for(RETRY_WRITE);
        request_api(&again_way, &codex, WRITE, &again, RETRY_WRITE).map_err(AskError::into_api)
    }

    /// A search beyond this box's collection, asked of the site's Codex (blocking).
    pub fn forward_search(
        &self,
        req: &super::write_through::SearchRequest,
    ) -> Result<protocol::SearchResults, protocol::ApiError> {
        let (channel, codex) = self.content_link()?;
        ask_api(&channel, &codex, super::write_through::SEARCH, req, ASK)
    }

    /// Brings the copy of the shown collection up to date now (after a write went through;
    /// blocking).
    pub fn refresh(&self, sh: &Arc<Shared>) {
        let Ok((way, _)) = self.link() else {
            return;
        };
        self.poll(sh, way.channel(), false);
    }

    /// The box that holds the site's Codex, as this box knows it (for a client to send
    /// uploads and Codex management there).
    pub fn codex_box(&self, sh: &Shared) -> Option<protocol::CodexBox> {
        let config = sh.codex().config.clone();
        let (hello, fingerprint) = {
            let l = crate::lock(&self.linked);
            (l.hello.clone(), l.content.clone())
        };
        let server_id = hello
            .as_ref()
            .map(|h| h.server_id.clone())
            .or_else(|| config.codex.as_ref().map(|c| c.server_id.clone()))
            .filter(|s| !s.is_empty())?;
        let mut addresses = Vec::new();
        if let Some(h) = &hello {
            // (The site's server at the address this box reached its site at.)
            if let (Some(port), Some(host), false) = (
                h.api_port,
                sh.site().membership().server.as_deref().and_then(host_of),
                config.follow == model::CodexFollow::Other,
            ) {
                addresses.push(base_url(&host, port));
            }
            for a in &h.addresses {
                if !addresses.contains(a) {
                    addresses.push(a.clone());
                }
            }
        }
        Some(protocol::CodexBox {
            server_id,
            name: hello.map(|h| h.server_name).filter(|n| !n.is_empty()),
            fingerprint: fingerprint.or_else(|| {
                config
                    .follow_codex
                    .filter(|_| config.follow == model::CodexFollow::Other)
                    .or(config.codex)
                    .map(|c| c.fingerprint)
            }),
            addresses,
        })
    }

    /// Offers this box's settings to the site's Codex (blocking): its answer.
    pub fn offer_backup(
        &self,
        offer: super::backups::SnapshotOffer,
    ) -> Result<protocol::SnapshotTaken, protocol::ApiError> {
        let (channel, codex) = self.link()?;
        let wire = super::backups::remote::OfferWire::from_offer(&offer).map_err(|e| {
            protocol::ApiError::new(
                protocol::ErrorCode::Internal,
                format!("this box's settings can't be sent: {e}"),
            )
        })?;
        ask_api(
            &channel,
            &codex,
            super::backups::remote::BACKUP_OFFER,
            &wire,
            ASK,
        )
    }

    /// The site's Codexes, asked of the site's server over the link (blocking;
    /// [`super::site_codexes`]).
    pub fn site_codexes(&self) -> Result<protocol::SiteCodexes, protocol::ApiError> {
        let (channel, codex) = self.link()?;
        ask_api(
            &channel,
            &codex,
            link::SITE_CODEXES,
            &serde_json::json!({ "v": link::VERSION }),
            ASK,
        )
    }

    /// Has the site's server set this box to show its own Codex, or the site's (blocking).
    pub fn set_follow(&self, own: bool) -> Result<(), protocol::ApiError> {
        let (channel, codex) = self.link()?;
        let v = link::VERSION;
        let ask = link::SetFollow { v, own };
        ask_api::<serde_json::Value>(&channel, &codex, link::SET_FOLLOW, &ask, ASK)?;
        // (It is told so too; whichever comes first.)
        crate::lock(&self.linked).polled = None;
        self.poke();
        Ok(())
    }

    /// Asks the site's server whether `password` is the site's admin password; one that is
    /// wrong is `403` (blocking).
    pub fn check_admin_password(&self, password: &str) -> Result<(), protocol::ApiError> {
        let (channel, codex) = self.link().map_err(|e| {
            protocol::ApiError::new(
                e.code,
                "The site's admin password can't be checked: the site's server can't be reached from here now",
            )
        })?;
        let ask = link::AdminPassword {
            v: link::VERSION,
            password: password.to_owned(),
        };
        ask_api::<serde_json::Value>(&channel, &codex, link::ADMIN_PASSWORD, &ask, ASK).map(drop)
    }

    /// The items pinned now.
    pub fn pins(&self) -> BTreeSet<String> {
        crate::lock(&self.linked).pins.clone()
    }

    /// The library this box's media cache copies from (the Codex's), while reached: preview
    /// copies are fetched from it ([`super::previews`]).
    pub fn cache_library(&self) -> Option<Arc<Library>> {
        crate::lock(&self.linked).cache_lib.clone()
    }

    /// `GET /codex`'s `sync`: on a show box (or one finding its site's Codex).
    pub fn status(&self, sh: &Shared) -> Option<CodexSync> {
        let config = &sh.codex().config;
        let role = config.role;
        let linked = crate::lock(&self.linked);
        // (A box showing its own Codex is linked for its backups and the site's Codexes, but
        // follows nothing.)
        if role == CodexRole::Host && (linked.member.is_none() || config.follow.is_own()) {
            return None;
        }
        let mut s = crate::lock(&self.status).clone();
        if let Some(h) = linked.hello.as_ref().filter(|h| !h.server_name.is_empty()) {
            s.name = Some(h.server_name.clone());
        }
        let cache = linked.cache.clone();
        let pins = linked.pins.len() as u32;
        let (media_link, media_note) = (linked.media_link, linked.media_note.clone());
        let docs_link = linked.docs_link;
        drop(linked);
        s.docs_via = s.reachable.then_some(if docs_link {
            CodexVia::Link
        } else {
            CodexVia::Lan
        });
        if let Some(c) = cache {
            s.media = cache_status(&c, pins);
            s.media_via = Some(if media_link {
                CodexVia::Link
            } else {
                CodexVia::Lan
            });
            s.media_note = if media_link {
                Some(MEDIA_OVER_LINK.to_string())
            } else {
                media_note
            };
        } else {
            s.media_note = media_note;
        }
        s.behind = s.codex_seq.saturating_sub(s.seq);
        Some(s)
    }

    fn set_status(&self, f: impl FnOnce(&mut CodexSync)) {
        f(&mut crate::lock(&self.status));
    }

    /// `PUT /codex/assignment` on a show box: copies collection `id` of the site's Codex
    /// (blocking; the caller holds the Codex writer and switches after).
    pub fn prepare_assignment(
        &self,
        sh: &Shared,
        id: CollectionId,
    ) -> Result<(), protocol::ApiError> {
        use protocol::{ApiError, ErrorCode};
        let (channel, codex, site, over) = {
            let l = crate::lock(&self.linked);
            (
                l.channel.clone(),
                l.content.clone(),
                l.codex.clone(),
                l.docs_link,
            )
        };
        let channel = channel.map(|c| self.way_for(c, site.as_deref().unwrap_or(""), over));
        let (Some(channel), Some(codex)) = (channel, codex) else {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the site's Codex can't be reached from this box now: the collection it shows can't change",
            ));
        };
        let hello = ask::<Hello>(
            &channel,
            &codex,
            link::HELLO,
            &HelloRequest {
                v: link::VERSION,
                collection: Some(id),
                ..HelloRequest::default()
            },
        )
        .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("the site's Codex: {e}")))?;
        if !hello.collections.iter().any(|c| c.collection.id == id) {
            return Err(ApiError::invalid(
                "collection",
                format!("collection {id} is not in the site's Codex"),
            ));
        }
        self.sync(sh, &channel, &codex, &hello, id).map_err(|e| {
            ApiError::new(
                ErrorCode::Unavailable,
                format!("copying the collection: {e}"),
            )
        })?;
        crate::lock(&self.linked).hello = Some(hello);
        Ok(())
    }

    /// Brings the copy of collection `col` up to date (see the module docs). Blocking.
    fn sync(
        &self,
        sh: &Shared,
        channel: &Way,
        codex: &str,
        hello: &Hello,
        col: CollectionId,
    ) -> Result<Synced, String> {
        let _g = crate::lock(&self.sync_lock);
        let layout = sh.codex().layout.clone();
        let dir = layout.mirror_collection(col);
        let Some(entry) = hello.collections.iter().find(|c| c.collection.id == col) else {
            return Err(format!("collection {col} is not in the site's Codex"));
        };
        // The collection document, as the Codex has it.
        let cj = dir.join("collection.json");
        let mut out = Synced::default();
        if read_doc::<Collection>(&cj).ok().flatten().as_ref() != Some(&entry.collection) {
            write_doc(&cj, &entry.collection).map_err(|e| format!("{e:#}"))?;
            out.collection = Some(entry.collection.clone());
        }
        let mut seq = match read_state(&dir) {
            // (Documents held back for a newer schema are fetched once this build reads it.)
            Some(st)
                if st.codex_id == hello.codex_id
                    && st.held.is_none_or(|v| v > model::NEWEST_SCHEMA_VERSION) =>
            {
                out.held = st.held;
                st.seq
            }
            _ => {
                let seq = self.index_sync(channel, codex, col, &dir, hello.codex_id, &mut out)?;
                out.full = true;
                seq
            }
        };
        self.set_status(|s| s.seq = seq);
        if seq == entry.seq {
            // (Nothing new by the Codex's hello.)
            return Ok(out);
        }
        let mut resyncs = 0;
        loop {
            let ch: CollectionChanges = ask(
                channel,
                codex,
                link::CHANGES,
                &link::ChangesRequest {
                    v: link::VERSION,
                    collection: col,
                    since: seq,
                    limit: None,
                },
            )?;
            let gap = ch.changes.first().is_some_and(|c| c.seq != seq + 1);
            if ch.resync || gap {
                resyncs += 1;
                if resyncs > 3 {
                    return Err("the Codex's change log keeps asking for a resync".into());
                }
                tracing::info!(collection = %col, since = seq, "Codex mirror: resync by the Codex's index");
                seq = self.index_sync(channel, codex, col, &dir, hello.codex_id, &mut out)?;
                out.full = true;
                self.set_status(|s| s.seq = seq);
                continue;
            }
            if ch.changes.is_empty() {
                break;
            }
            // The last word on each document, in order.
            let mut last: BTreeMap<(String, uuid::Uuid), bool> = BTreeMap::new();
            for c in &ch.changes {
                let kind = crate::data::kind_dir(c.kind);
                if link::collection_kind(&kind).is_none() {
                    continue;
                }
                last.insert((kind, c.id), c.change == model::DocChange::Removed);
            }
            let mut fetch: BTreeMap<String, Vec<uuid::Uuid>> = BTreeMap::new();
            for ((kind, id), removed) in last {
                if removed {
                    remove_doc(&dir, &kind, id)?;
                    out.touched.push((kind, id));
                } else {
                    fetch.entry(kind).or_default().push(id);
                }
            }
            for (kind, ids) in fetch {
                self.fetch(channel, codex, col, &dir, &kind, &ids, &mut out)?;
            }
            seq = ch.to;
            write_state(
                &dir,
                &MirrorState {
                    codex_id: hello.codex_id,
                    seq,
                    held: out.held,
                },
            )?;
            crate::lock(&self.counters).change_batches += 1;
            self.set_status(|s| s.seq = seq);
        }
        Ok(out)
    }

    /// Compares the Codex's index with the local files and fetches or removes what differs.
    /// The position the copy is at.
    #[allow(clippy::too_many_arguments)]
    fn index_sync(
        &self,
        channel: &Way,
        codex: &str,
        col: CollectionId,
        dir: &Path,
        codex_id: CodexId,
        out: &mut Synced,
    ) -> Result<u64, String> {
        let idx: Index = ask(
            channel,
            codex,
            link::INDEX,
            &IndexRequest {
                v: link::VERSION,
                collection: col,
            },
        )?;
        crate::lock(&self.counters).index_syncs += 1;
        let local = local_files(dir);
        // The whole index is compared: only what this sync holds back stays held.
        out.held = None;
        let mut theirs: HashSet<(String, uuid::Uuid)> = HashSet::new();
        let mut fetch: BTreeMap<String, Vec<uuid::Uuid>> = BTreeMap::new();
        for e in idx.docs {
            if link::collection_kind(&e.kind).is_none() {
                continue;
            }
            let key = (e.kind.clone(), e.id);
            if local.get(&key) != Some(&e.sha256) {
                fetch.entry(e.kind).or_default().push(e.id);
            }
            theirs.insert(key);
        }
        for key in local.keys() {
            if !theirs.contains(key) {
                remove_doc(dir, &key.0, key.1)?;
                out.touched.push(key.clone());
            }
        }
        for (kind, ids) in fetch {
            self.fetch(channel, codex, col, dir, &kind, &ids, out)?;
        }
        write_state(
            dir,
            &MirrorState {
                codex_id,
                seq: idx.seq,
                held: out.held,
            },
        )?;
        Ok(idx.seq)
    }

    /// Fetches documents of one kind into the copy (removing those the Codex no longer has).
    #[allow(clippy::too_many_arguments)]
    fn fetch(
        &self,
        channel: &Way,
        codex: &str,
        col: CollectionId,
        dir: &Path,
        kind: &str,
        ids: &[uuid::Uuid],
        out: &mut Synced,
    ) -> Result<(), String> {
        let mut left: Vec<uuid::Uuid> = ids.to_vec();
        while !left.is_empty() {
            let page: Vec<uuid::Uuid> = left.iter().take(DOCS_PAGE).copied().collect();
            let docs: Docs = ask(
                channel,
                codex,
                link::DOCS,
                &DocsRequest {
                    v: link::VERSION,
                    collection: col,
                    kind: kind.to_string(),
                    ids: page.clone(),
                },
            )?;
            let mut done: HashSet<uuid::Uuid> = HashSet::new();
            for d in docs.docs {
                if !page.contains(&d.id) {
                    continue;
                }
                if link::sha_hex(d.body.as_bytes()) != d.sha256 {
                    return Err(format!("{kind} {}: its SHA-256 doesn't match", d.id));
                }
                if let Some(v) = too_new(&d.body) {
                    // This build can't read it: keep the copy it has (still shown) rather
                    // than replace it with one that would drop out of the content.
                    tracing::warn!(kind, id = %d.id, schema = v, "Codex mirror: a document of a newer schema kept at its older copy: update this server");
                    out.held = out.held.max(Some(v));
                    done.insert(d.id);
                    continue;
                }
                let path = doc_path(dir, kind, d.id);
                crate::store::write_atomic(&path, d.body.as_bytes())
                    .map_err(|e| format!("{e:#}"))?;
                out.touched.push((kind.to_string(), d.id));
                done.insert(d.id);
            }
            for id in docs.missing {
                if page.contains(&id) {
                    remove_doc(dir, kind, id)?;
                    out.touched.push((kind.to_string(), id));
                    done.insert(id);
                }
            }
            if done.is_empty() {
                return Err(format!(
                    "the Codex answered none of {} {kind} documents",
                    page.len()
                ));
            }
            left.retain(|id| !done.contains(id));
        }
        Ok(())
    }
}

/// The host of a site server's address (`host`, `host:port`, `[v6]:port`).
fn host_of(server: &str) -> Option<String> {
    let s = server.trim();
    if let Ok(a) = s.parse::<std::net::SocketAddr>() {
        return Some(a.ip().to_string());
    }
    if let Some(rest) = s.strip_prefix('[') {
        return rest.split(']').next().map(str::to_string);
    }
    let host = match s.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => h,
        _ => s,
    };
    (!host.is_empty()).then(|| host.to_string())
}

/// `http://host:port` (IPv6 in brackets).
fn base_url(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    }
}

fn doc_path(dir: &Path, kind: &str, id: uuid::Uuid) -> PathBuf {
    dir.join("portable").join(kind).join(format!("{id}.json"))
}

fn remove_doc(dir: &Path, kind: &str, id: uuid::Uuid) -> Result<(), String> {
    match std::fs::remove_file(doc_path(dir, kind, id)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("removing {kind} {id}: {e}")),
    }
}

/// The copy's documents: (kind folder, ID) → SHA-256 of the file.
fn local_files(dir: &Path) -> HashMap<(String, uuid::Uuid), String> {
    let mut out = HashMap::new();
    for kind in crate::data::COLLECTION_KINDS {
        let name = crate::data::kind_dir(*kind);
        let Ok(rd) = std::fs::read_dir(dir.join("portable").join(&name)) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Some(id) = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse::<uuid::Uuid>().ok())
            else {
                continue;
            };
            if let Ok(b) = std::fs::read(&p) {
                out.insert((name.clone(), id), link::sha_hex(&b));
            }
        }
    }
    out
}

/// How long a forwarded write's second try may take ([`Mirror::forward`]).
const RETRY_WRITE: Duration = Duration::from_secs(15);

/// Why [`request_api`] failed.
enum AskError {
    /// The Codex answered with this error (or the request wasn't sent).
    Answered(protocol::ApiError),
    /// No answer came (it may have been applied).
    Unanswered(String),
}
use AskError::{Answered, Unanswered};

impl AskError {
    fn into_api(self) -> protocol::ApiError {
        match self {
            Answered(e) => e,
            Unanswered(e) => protocol::ApiError::new(
                protocol::ErrorCode::Unavailable,
                format!("the site's Codex can't be reached from this box now: {e}"),
            ),
        }
    }
}

/// A request to the Codex and its answer, its errors as `ApiError`s (the Codex's own, or
/// `unavailable` when it can't be reached).
pub(crate) fn ask_api<T: serde::de::DeserializeOwned>(
    channel: &Way,
    codex: &str,
    kind: &str,
    body: &impl Serialize,
    timeout: Duration,
) -> Result<T, protocol::ApiError> {
    request_api(channel, codex, kind, body, timeout).map_err(AskError::into_api)
}

/// [`ask_api`], telling an answer that never came from the Codex's own errors.
fn request_api<T: serde::de::DeserializeOwned>(
    channel: &Way,
    codex: &str,
    kind: &str,
    body: &impl Serialize,
    timeout: Duration,
) -> Result<T, AskError> {
    use protocol::{ApiError, ErrorCode};
    let payload = serde_json::to_vec(body)
        .map_err(|e| Answered(ApiError::new(ErrorCode::Internal, e.to_string())))?;
    if payload.len() > idn_open_protocol::channel::MAX_PAYLOAD {
        return Err(Answered(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "too large to send to the site's Codex ({} bytes; at most {})",
                payload.len(),
                idn_open_protocol::channel::MAX_PAYLOAD
            ),
        )));
    }
    let unavailable = |m: String| Answered(ApiError::new(ErrorCode::Unavailable, m));
    match channel.request(codex, kind, &payload, timeout) {
        Ok(Reply::Ok(b)) => serde_json::from_slice(&b).map_err(|e| {
            Answered(ApiError::new(
                ErrorCode::Internal,
                format!("{kind}: unreadable answer from the site's Codex: {e}"),
            ))
        }),
        Ok(Reply::Error(e)) => Err(Answered(super::backups::remote::error_of(kind, &e))),
        Ok(Reply::Refused) => Err(unavailable(format!(
            "the site's Codex refused this box ({kind}): is it still a machine of the site?"
        ))),
        Ok(Reply::Unknown) => Err(unavailable(format!(
            "the site's Codex doesn't answer {kind} (an older server?)"
        ))),
        Err(e) => Err(Unanswered(e.to_string())),
    }
}

/// A request to the Codex and its answer.
fn ask<T: serde::de::DeserializeOwned>(
    channel: &Way,
    codex: &str,
    kind: &str,
    body: &impl Serialize,
) -> Result<T, String> {
    ask_within(channel, codex, kind, body, ASK)
}

/// [`ask`] within `timeout`.
fn ask_within<T: serde::de::DeserializeOwned>(
    channel: &Way,
    codex: &str,
    kind: &str,
    body: &impl Serialize,
    timeout: Duration,
) -> Result<T, String> {
    let payload = serde_json::to_vec(body).map_err(|e| e.to_string())?;
    match channel.request(codex, kind, &payload, timeout) {
        Ok(Reply::Ok(b)) => {
            serde_json::from_slice(&b).map_err(|e| format!("{kind}: unreadable answer: {e}"))
        }
        Ok(Reply::Error(e)) => Err(format!("{kind}: {e}")),
        Ok(Reply::Refused) => Err(format!("{kind}: refused by the Codex")),
        Ok(Reply::Unknown) => Err(format!(
            "{kind}: the Codex doesn't answer it (an older server?)"
        )),
        Err(e) => Err(format!("{kind}: {e}")),
    }
}

fn cache_status(c: &Cache, pinned: u32) -> CodexCacheStatus {
    let mut s = CodexCacheStatus {
        pinned,
        ..CodexCacheStatus::default()
    };
    for st in c.states().values() {
        match st {
            ItemState::Local(_) => s.cached += 1,
            ItemState::Fetching { .. } | ItemState::Waiting => s.copying += 1,
            ItemState::Missing => s.missing += 1,
            ItemState::Failed(_) => s.failed += 1,
            // Not here and neither pinned nor wanted: nothing the box keeps.
            _ => {}
        }
    }
    (s.bytes, s.cap_bytes) = c.usage();
    s
}

/// The media assets `v` names (every `asset` in it).
fn named_assets(v: &impl Serialize) -> HashSet<model::MediaAssetId> {
    fn walk(v: &serde_json::Value, out: &mut HashSet<model::MediaAssetId>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, v) in m {
                    if k == "asset"
                        && let Some(id) = v.as_str().and_then(|s| s.parse::<uuid::Uuid>().ok())
                    {
                        out.insert(model::MediaAssetId::from(id));
                    } else {
                        walk(v, out);
                    }
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = HashSet::new();
    if let Ok(v) = serde_json::to_value(v) {
        walk(&v, &mut out);
    }
    out
}

/// The media a playlist item uses: what it triggers, or its presentation's.
pub fn playlist_item_assets(
    c: &crate::data::CollectionContent,
    it: &model::PlaylistItem,
) -> HashSet<model::MediaAssetId> {
    match &it.kind {
        PlaylistItemKind::Presentation { presentation, .. } => c
            .presentation(presentation.id)
            .map(|p| c.presentation_assets(p).into_iter().collect())
            .unwrap_or_default(),
        other => named_assets(other),
    }
}

/// Library items gathered in order, each once.
#[derive(Default)]
struct Gathered {
    items: Vec<String>,
    seen: HashSet<String>,
    /// (Each presentation once, however many playlists hold it.)
    presentations: HashSet<model::PresentationId>,
}

impl Gathered {
    fn assets(
        &mut self,
        c: &crate::data::CollectionContent,
        assets: impl IntoIterator<Item = model::MediaAssetId>,
    ) {
        let mut assets: Vec<_> = assets.into_iter().collect();
        assets.sort_by_key(|a| a.0);
        for id in assets.into_iter().filter_map(|a| library_item(c, a)) {
            if self.seen.insert(id.clone()) {
                self.items.push(id);
            }
        }
    }

    fn playlist_items<'a>(
        &mut self,
        c: &crate::data::CollectionContent,
        items: impl IntoIterator<Item = &'a model::PlaylistItem>,
    ) {
        for it in items {
            if let PlaylistItemKind::Presentation { presentation, .. } = &it.kind
                && !self.presentations.insert(presentation.id)
            {
                continue;
            }
            self.assets(c, playlist_item_assets(c, it));
        }
    }

    fn playlists(&mut self, c: &crate::data::CollectionContent, ids: &[model::PlaylistId]) {
        for id in ids {
            if let Some(PlaylistNodeKind::Playlist { items, .. }) =
                c.playlists.get(id).map(|n| &n.kind)
            {
                self.playlist_items(c, items);
            }
        }
    }
}

/// The library items the playlists `ids` use, in their order: the media they trigger, and the
/// media of the presentations they hold.
pub fn playlist_items(
    c: &crate::data::CollectionContent,
    ids: &[model::PlaylistId],
) -> Vec<String> {
    let mut g = Gathered::default();
    g.playlists(c, ids);
    g.items
}

/// The library items of the playlists `kept`, those to come first in front (how many), and of
/// the media bins.
pub(crate) fn scheduled_items(
    c: &crate::data::CollectionContent,
    kept: &super::keep::Kept,
) -> (Vec<String>, usize) {
    let mut g = Gathered::default();
    g.playlists(c, &kept.first);
    let first = g.items.len();
    g.playlists(c, &kept.rest);
    for b in c.media_bins.iter() {
        g.assets(c, named_assets(&b));
    }
    (g.items, first)
}

/// The library items of what is live or open on this box.
pub(crate) fn items_in_use(c: &crate::data::CollectionContent, used: &super::InUse) -> Vec<String> {
    let mut g = Gathered::default();
    g.assets(c, used.assets.iter().copied());
    for p in used.presentations.iter().filter_map(|p| c.presentation(*p)) {
        g.assets(c, c.presentation_assets(p));
    }
    for p in c.props.iter().filter(|p| used.props.contains(&p.id)) {
        g.assets(c, named_assets(p));
    }
    g.playlists(c, &used.playlists);
    g.items.extend(used.items.iter().cloned());
    g.items
}

/// The library item of asset `a`, when that is where it is.
fn library_item(c: &crate::data::CollectionContent, a: model::MediaAssetId) -> Option<String> {
    match &c.assets.get(&a)?.location {
        AssetLocation::Library { id, .. } => Some(id.clone()),
        _ => None,
    }
}

/// How the media of a playlist's items stand on this box, in the playlist's order; items
/// without media are left out.
pub fn playlist_media(
    c: &crate::data::CollectionContent,
    items: &[model::PlaylistItem],
) -> Vec<protocol::PlaylistItemMedia> {
    use super::library::Arrival;
    use protocol::PlaylistMediaState as S;
    items
        .iter()
        .filter_map(|it| {
            let assets = playlist_item_assets(c, it);
            if assets.is_empty() {
                return None;
            }
            let (mut here, mut missing, mut part) = (0, 0, 0.0);
            let mut state = S::Here;
            for a in &assets {
                let (s, p) = if c.asset_path(*a).is_ok() {
                    (S::Here, 1.0)
                } else {
                    match library_item(c, *a).map(|id| c.library.arrival(&id)) {
                        // (Here since the look for its file, or gone from the disk.)
                        None | Some(Arrival::Here | Arrival::Missing) => (S::Missing, 0.0),
                        Some(Arrival::Elsewhere) => (S::Elsewhere, 0.0),
                        Some(Arrival::Waiting) => (S::Waiting, 0.0),
                        Some(Arrival::Coming(p)) => (S::Arriving, p),
                    }
                };
                here += u32::from(s == S::Here);
                missing += u32::from(s == S::Missing);
                part += p;
                state = state.max(s);
            }
            let files = assets.len() as u32;
            Some(protocol::PlaylistItemMedia {
                id: it.id,
                state,
                files,
                here,
                missing,
                progress: part / files as f32,
            })
        })
        .collect()
}

/// The media files of a playlist that are only in the cloud ([`cloud_files`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudFiles {
    /// Videos, pictures and sounds.
    pub videos: usize,
    pub pictures: usize,
    pub sounds: usize,
    /// The storage they are in doesn't answer now.
    pub storage_silent: bool,
}

impl CloudFiles {
    /// How many.
    pub fn files(&self) -> usize {
        self.videos + self.pictures + self.sounds
    }

    /// "3 videos", or "4 files" of more than one kind (`None`: none).
    pub fn words(&self) -> Option<String> {
        let n = self.files();
        let what = match n {
            0 => return None,
            _ if n == self.videos => "video",
            _ if n == self.pictures => "picture",
            _ if n == self.sounds => "sound",
            _ => "file",
        };
        Some(format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
    }
}

/// The library files the playlist items `items` use that are only in the cloud (on the
/// library's own server).
pub fn cloud_files(
    c: &crate::data::CollectionContent,
    items: &[model::PlaylistItem],
) -> CloudFiles {
    let mut seen = HashSet::new();
    let mut out = CloudFiles::default();
    for a in items.iter().flat_map(|it| playlist_item_assets(c, it)) {
        let Some(id) = library_item(c, a) else {
            continue;
        };
        if !c.library.item(&id).is_some_and(|f| f.cloud) || !seen.insert(id) {
            continue;
        }
        match c.assets.get(&a).map(|a| a.kind) {
            Some(model::MediaKind::Image) => out.pictures += 1,
            Some(model::MediaKind::Audio) => out.sounds += 1,
            _ => out.videos += 1,
        }
    }
    out
}

/// Brings the media of playlist items `items` to this box before the rest, in their order.
/// Blocking.
pub fn playlist_media_first(c: &crate::data::CollectionContent, items: &[model::PlaylistItem]) {
    let mut g = Gathered::default();
    g.playlist_items(c, items.iter().filter(|i| i.enabled));
    c.library.bring_first(&g.items);
}

/// The mirror's loop (see the module docs).
fn run(me: Weak<Mirror>, sh: Weak<Shared>) {
    loop {
        let Some(m) = me.upgrade() else { return };
        {
            let mut w = crate::lock(&m.woken);
            if !*w {
                w = m
                    .wake
                    .wait_timeout(w, TICK)
                    .map(|(g, _)| g)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
            let pushed = std::mem::take(&mut *w);
            drop(w);
            if pushed {
                crate::lock(&m.linked).polled = None;
            }
        }
        if m.stop.load(Ordering::Relaxed) {
            return;
        }
        let Some(sh) = sh.upgrade() else { return };
        m.step(&sh);
        drop(sh);
    }
}

impl Mirror {
    /// The show actor and the server's runtime (once started).
    pub fn show(&self) -> Option<(Arc<dyn Show>, tokio::runtime::Handle)> {
        crate::lock(&self.show).clone()
    }

    /// One look at the site and the Codex.
    fn step(&self, sh: &Arc<Shared>) {
        let member = sh.site().member_enrollment();
        let role = sh.codex().config.role;
        let Some(member) = member else {
            if sh.site().has_member() {
                // In another site, its membership not ready (a start): wait for it.
                return;
            }
            // Not (or no longer) a machine of another site.
            sh.codex_link().serve_on_box(None);
            let had = {
                let mut l = crate::lock(&self.linked);
                let had = l.member.is_some();
                *l = Linked::default();
                had
            };
            if had {
                *crate::lock(&self.status) = CodexSync::default();
            }
            if matches!(role, CodexRole::Client | CodexRole::Dormant) {
                self.wake_own(sh, false);
            }
            return;
        };
        let fp = member.fingerprint();
        let ch = {
            let mut l = crate::lock(&self.linked);
            if l.member.as_deref() != Some(fp.as_str()) {
                // Another membership (or the first): everything anew.
                *l = Linked {
                    member: Some(fp.clone()),
                    ..Linked::default()
                };
            }
            l.channel.clone()
        };
        let channel = match ch {
            Some(c) => c,
            None => match self.start_channel(&member) {
                Ok(c) => c,
                Err(e) => {
                    self.problem(Some(format!("the box's channel didn't start: {e}")), false);
                    return;
                }
            },
        };
        // A box showing its own Codex serves it to the boxes that show it, on this channel.
        sh.codex_link()
            .serve_on_box(super::site_codexes::serves_own(sh).then(|| channel.clone()));
        if !self.ensure_codex(sh, &channel) {
            self.announce(sh);
            return;
        }
        let due = {
            let l = crate::lock(&self.linked);
            l.polled
                .is_none_or(|t| t.elapsed() >= self.options.mirror_poll)
                || role == CodexRole::Dormant
        };
        if due {
            self.poll(sh, &channel, true);
        }
        self.pin(sh);
        self.fonts(sh, due);
        self.announce(sh);
    }

    /// The library's fonts on this show box: listed from the Codex's library at each poll
    /// (`list`), their files as far as the cache has them (every step: a font copied here is
    /// taken in within a second).
    fn fonts(&self, sh: &Shared, list: bool) {
        if sh.codex().config.role != CodexRole::Client {
            return;
        }
        let (cache, lib, listed) = {
            let l = crate::lock(&self.linked);
            (l.cache.clone(), l.cache_lib.clone(), l.font_list.clone())
        };
        let (Some(cache), Some(lib)) = (cache, lib) else {
            return;
        };
        let listed = match listed {
            Some(items) if !list => items,
            _ => match lib.fonts(None, None) {
                Ok(items) => {
                    crate::lock(&self.linked).font_list = Some(items.clone());
                    items
                }
                Err(e) => {
                    tracing::debug!("Codex mirror: listing the library's fonts: {e}");
                    match listed {
                        Some(items) => items,
                        None => return,
                    }
                }
            },
        };
        let fonts = super::library::font_items(listed, |it| match cache.state(&it.id) {
            ItemState::Local(p) => (protocol::LibraryItemState::Local, Some(p)),
            s => (super::library::cache_state(&s), None),
        });
        sh.library().set_fonts(fonts);
    }

    fn start_channel(&self, member: &Arc<Enrollment>) -> std::io::Result<Arc<Channel>> {
        let cfg = ChannelConfig {
            port: self.options.channel_port,
            ..ChannelConfig::new(member.clone())
        };
        let ch = Channel::start(
            cfg,
            Arc::new(MirrorHandler {
                mirror: self.me.clone(),
            }),
        )?;
        tracing::info!(
            port = ch.port(),
            "Codex mirror: this box's channel in its site"
        );
        crate::lock(&self.linked).channel = Some(ch.clone());
        Ok(ch)
    }

    /// Finds the site's Codex once (and opens the media cache on it), over the box's own
    /// channel: one endpoint toward the Codex box, for Vesper's requests and the media
    /// library's. (No IDN Node runs on a show box, so the channel is a full endpoint: the
    /// Codex's pushes reach it.) Whether it is known.
    fn ensure_codex(&self, sh: &Shared, channel: &Arc<Channel>) -> bool {
        {
            let l = crate::lock(&self.linked);
            if l.codex.is_some() {
                return true;
            }
            if l.find_at.is_some_and(|t| Instant::now() < t) {
                return false;
            }
        }
        let codex = sh.codex();
        let saved = codex
            .config
            .codex
            .as_ref()
            .map(|c| c.fingerprint.clone())
            .filter(|f| !f.is_empty());
        let found = if self.lan() {
            saved
                .as_ref()
                .and_then(|fp| Library::find_on_via(channel.clone(), fp, FIND).ok())
                .map(Ok)
                .unwrap_or_else(|| find_site_codex(channel))
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "not looked for on the site's network",
            ))
        };
        let lib = match found {
            Ok(l) => Arc::new(l),
            Err(e) => {
                // Not on this network: over the site's link, for the Codex this box knows
                // (a box off site, or behind a firewall), when the link carries its library.
                let server_id = codex.config.codex.as_ref().map(|c| c.server_id.clone());
                if let (Some(fp), Some(server_id)) = (saved, server_id)
                    && self.link_carries(sh, &server_id)
                {
                    match self.link_library(sh) {
                        Ok(l) => return self.adopt_over_link(&fp, Arc::new(l)),
                        Err(le) => {
                            tracing::debug!("Codex mirror: the library over the site's link: {le}")
                        }
                    }
                }
                // Known from before: followed by its fingerprint without its library (the
                // documents may come over the site's link: the next poll asks it there).
                if let Some(fp) = codex
                    .config
                    .codex
                    .as_ref()
                    .map(|c| c.fingerprint.clone())
                    .filter(|f| !f.is_empty())
                    && crate::lock(&self.linked).codex.is_none()
                    && codex.config.role != CodexRole::Host
                {
                    crate::lock(&self.linked).codex = Some(fp);
                    return true;
                }
                crate::lock(&self.linked).find_at =
                    Some(Instant::now() + self.options.mirror_poll.min(Duration::from_secs(5)));
                self.problem(Some(format!("the site's Codex wasn't found: {e}")), false);
                return false;
            }
        };
        self.adopt(sh, lib)
    }

    /// Follows the site's Codex `codex_fp` with its library reached over the site's link
    /// (its media cache opens on it: [`Self::ensure_content`]).
    fn adopt_over_link(&self, codex_fp: &str, lib: Arc<Library>) -> bool {
        tracing::info!(codex = %codex_fp, "Codex mirror: the site's Codex's media library reached over the site's link");
        let mut l = crate::lock(&self.linked);
        if l.content.as_deref() == l.codex.as_deref() {
            l.content = None;
            l.cache = None;
            l.cache_lib = None;
            l.media_link = false;
        }
        l.codex = Some(codex_fp.to_string());
        l.site_lib = Some(lib);
        l.site_lib_fp = Some(codex_fp.to_string());
        l.site_via_link = true;
        true
    }

    /// While the media come over the site's link (at each poll, never while a file is being
    /// copied): the library found on the site's network again (looked for when `look`: the
    /// documents came on the network) → taken there from now on (the media cache opens again
    /// on it, its copies kept); the link no longer carrying the shown Codex's library → the
    /// cache over it goes.
    fn lan_again(&self, sh: &Shared, channel: &Arc<Channel>, look: bool) {
        let (content, site, busy) = {
            let l = crate::lock(&self.linked);
            if !l.media_link {
                return;
            }
            let busy = l.cache.as_ref().is_some_and(|c| {
                c.states()
                    .values()
                    .any(|s| matches!(s, ItemState::Fetching { .. }))
            });
            (l.content.clone(), l.content == l.codex, busy)
        };
        let Some(fp) = content else { return };
        let config = sh.codex().config.clone();
        let server_id = if site {
            config.codex.map(|c| c.server_id)
        } else {
            config.follow_codex.map(|c| c.server_id)
        };
        if !server_id.is_some_and(|id| self.link_carries(sh, &id)) {
            tracing::info!(codex = %fp, "Codex mirror: the site's link no longer carries the shown Codex's media library");
            self.drop_link_media();
            return;
        }
        if busy || !look || !self.lan() {
            return;
        }
        if let Ok(lib) = Library::find_on_via(channel.clone(), &fp, LAN_AGAIN) {
            tracing::info!(codex = %fp, "Codex mirror: the Codex's media library is on this network again: taken here");
            if site {
                self.adopt(sh, Arc::new(lib));
            } else {
                self.drop_link_media();
            }
        }
    }

    /// While the documents of the site's Codex come over the site's link and its media still on
    /// the site's network (their path there broken or flapping): the media too over the link
    /// when it carries that Codex's library (at a poll, never while a file is being copied; the
    /// same cache folder, its copies kept: [`Self::ensure_content`] opens it again on the
    /// library over the link). Another box's own Codex keeps to the network.
    fn link_again(&self, sh: &Shared) {
        let (fp, busy) = {
            let l = crate::lock(&self.linked);
            if l.media_link || l.cache.is_none() || l.content.is_none() || l.content != l.codex {
                return;
            }
            let busy = l.cache.as_ref().is_some_and(|c| {
                c.states()
                    .values()
                    .any(|s| matches!(s, ItemState::Fetching { .. }))
            });
            (l.content.clone().unwrap_or_default(), busy)
        };
        let Some(server_id) = sh.codex().config.codex.clone().map(|c| c.server_id) else {
            return;
        };
        if busy || !self.link_carries(sh, &server_id) {
            return;
        }
        match self.link_library(sh) {
            Ok(lib) => {
                tracing::info!(codex = %fp, "Codex mirror: the site's Codex answers over the site's link only: its media come that way too");
                self.adopt_over_link(&fp, Arc::new(lib));
            }
            Err(e) => {
                tracing::debug!("Codex mirror: the library over the site's link: {e}");
            }
        }
    }

    /// The media cache over the site's link goes (opened again by [`Self::ensure_content`]).
    fn drop_link_media(&self) {
        let mut l = crate::lock(&self.linked);
        l.content = None;
        l.cache = None;
        l.cache_lib = None;
        l.media_link = false;
        if l.site_via_link {
            l.site_lib = None;
            l.site_lib_fp = None;
            l.site_via_link = false;
        }
    }

    /// Follows the site's Codex found as `lib` from now on (its media cache opens when it is
    /// the Codex shown: [`Self::ensure_content`]).
    fn adopt(&self, _sh: &Shared, lib: Arc<Library>) -> bool {
        let codex_fp = lib.host_fingerprint().to_string();
        tracing::info!(codex = %codex_fp, "Codex mirror: the site's Codex found");
        let mut l = crate::lock(&self.linked);
        if l.content.as_deref() == l.codex.as_deref() {
            // (The site's was shown: its cache opens again on the library found now.)
            l.content = None;
            l.cache = None;
            l.cache_lib = None;
            l.media_link = false;
        }
        l.site_lib_fp = Some(codex_fp.clone());
        l.site_via_link = false;
        l.codex = Some(codex_fp);
        l.site_lib = Some(lib);
        true
    }

    /// After [`REFIND_AFTER`] failed HELLOs in a row, searches the site for its Codex by name:
    /// one answering with another fingerprint (reinstalled, a new device identity) is followed
    /// from now on. (A Codex that is just down isn't found: everything stays as it is.)
    fn refind(&self, sh: &Shared, channel: &Arc<Channel>, codex_fp: &str) {
        let failed = {
            let mut l = crate::lock(&self.linked);
            l.failed_hellos += 1;
            l.failed_hellos
        };
        if failed % REFIND_AFTER != 0 {
            return;
        }
        if !self.lan() {
            return;
        }
        let Ok(lib) = find_site_codex(channel) else {
            return;
        };
        if lib.host_fingerprint() == codex_fp {
            return;
        }
        tracing::info!(old = %codex_fp, new = %lib.host_fingerprint(), "Codex mirror: the site's Codex answers with another fingerprint now: following it");
        if self.adopt(sh, Arc::new(lib)) {
            crate::lock(&self.linked).failed_hellos = 0;
        }
    }

    fn problem(&self, problem: Option<String>, reachable: bool) {
        if let Some(p) = &problem {
            tracing::debug!("Codex mirror: {p}");
        }
        self.set_status(|s| {
            s.problem = problem;
            s.reachable = reachable;
        });
    }

    /// Asks the Codex what is new and follows it (`restores`: and whether a settings restore
    /// waits for this box).
    fn poll(&self, sh: &Arc<Shared>, lan: &Arc<Channel>, restores: bool) {
        let _p = crate::lock(&self.poll_lock);
        let codex_fp = {
            let mut l = crate::lock(&self.linked);
            l.polled = Some(Instant::now());
            l.codex.clone()
        };
        let Some(codex_fp) = codex_fp else { return };
        let config = sh.codex().config.clone();
        let mut following = (config.role == CodexRole::Client)
            .then_some(config.collection)
            .flatten();
        let showing_own = config.role == CodexRole::Host && config.follow.is_own();
        let own = super::site_codexes::own_offer(&**sh);
        // The Codex shown now, by its server's ID.
        let shows = if showing_own {
            Some(own.server_id.clone())
        } else if config.follow == model::CodexFollow::Other {
            config.follow_codex.as_ref().map(|c| c.server_id.clone())
        } else {
            config.codex.as_ref().map(|c| c.server_id.clone())
        };
        let (way, hello) = match self.hello_either(
            lan,
            &codex_fp,
            &HelloRequest {
                v: link::VERSION,
                // (The site's Codex pushes changes of the collection this box copies of it.)
                collection: following.filter(|_| config.follow == model::CodexFollow::Site),
                fonts: super::library::box_fonts(sh),
                shows,
                own: Some(own),
            },
            restores,
        ) {
            Ok(h) => h,
            Err(e) => {
                self.problem(
                    Some(format!("the site's Codex can't be reached: {e}")),
                    false,
                );
                let channel = lan;
                self.refind(sh, channel, &codex_fp);
                // The copy shown keeps getting its media, over the site's link when that's
                // the way to its Codex's library (a box off site).
                if config.role == CodexRole::Client {
                    let shown = if config.follow == model::CodexFollow::Other {
                        config.follow_codex.as_ref().map(|c| c.fingerprint.clone())
                    } else {
                        Some(codex_fp.clone())
                    };
                    if let Some(fp) = shown
                        && let Err(e) = self.ensure_content(sh, channel, &fp)
                    {
                        tracing::debug!("Codex mirror: media for the copy shown: {e}");
                    }
                }
                return;
            }
        };
        crate::lock(&self.linked).failed_hellos = 0;
        self.set_link_owner(sh, hello.link_library.clone());
        // Media follow the documents' way, at most one move a poll (a flapping network moves
        // them once per poll at most): onto the link when the documents went there, back on
        // the network when they came back.
        if way.over_link() {
            self.lan_again(sh, lan, false);
            self.link_again(sh);
        } else {
            self.lan_again(sh, lan, true);
        }
        let channel = &way;
        let link = CodexLink {
            server_id: hello.server_id.clone(),
            fingerprint: codex_fp.clone(),
        };
        let mut role = config.role;
        // Which Codex the site's server says this box shows (Vesper Site Manager ▸ Devices).
        let (follow, follow_codex) = match hello.follow {
            model::CodexFollow::Own => (model::CodexFollow::Own, None),
            model::CodexFollow::Other if hello.follow_codex.is_some() => {
                (model::CodexFollow::Other, hello.follow_codex.clone())
            }
            _ => (model::CodexFollow::Site, None),
        };
        let shown_before = (config.follow, config.follow_codex.clone());
        let switched = shown_before != (follow, follow_codex.clone());
        if switched || config.codex.as_ref() != Some(&link) {
            if !self.save_config(sh, |c| {
                c.follow = follow;
                c.follow_codex = follow_codex.clone();
                c.codex = Some(link.clone());
            }) {
                return;
            }
            if switched {
                tracing::info!(
                    ?follow,
                    codex = ?follow_codex.as_ref().map(|c| &c.server_id),
                    "Codex: the site's server set which Codex this box shows"
                );
                super::writer::codex_changed(sh, &[CodexPart::Status], None);
            }
        }
        if follow.is_own() {
            // This box shows its own Codex: awake (if it showed another), linked for its
            // settings backups and restores and the site's Codexes, and serving it to the
            // boxes that show it.
            self.drop_content();
            if matches!(role, CodexRole::Client | CodexRole::Dormant) {
                self.wake_own(sh, true);
                return;
            }
            self.set_status(|s| {
                s.reachable = true;
                s.problem = None;
                s.server_id = Some(hello.server_id.clone());
            });
            if restores {
                self.take_restore(sh, channel, &codex_fp);
            }
            return;
        }
        if restores && follow == model::CodexFollow::Other {
            // (Restores come from the site's server whichever Codex this box shows.)
            self.take_restore(sh, channel, &codex_fp);
        }
        // The Codex shown: the site's (its media cache on the site's library), or another
        // box's own (found by its fingerprint over this box's channel).
        let content = match &follow_codex {
            Some(c) => {
                let name = self.shown_name(&c.server_id);
                match self.ensure_content(sh, lan, &c.fingerprint) {
                    Ok(()) => {
                        match ask::<Hello>(
                            channel,
                            &c.fingerprint,
                            link::HELLO,
                            &HelloRequest {
                                v: link::VERSION,
                                collection: following.filter(|_| !switched),
                                ..HelloRequest::default()
                            },
                        ) {
                            Ok(h) => Some((c.fingerprint.clone(), h)),
                            Err(e) => {
                                self.away(&name, &e.to_string());
                                None
                            }
                        }
                    }
                    Err(e) => {
                        self.away(&name, &e);
                        None
                    }
                }
            }
            None => match self.ensure_content(sh, lan, &codex_fp) {
                Ok(()) => Some((codex_fp.clone(), hello.clone())),
                Err(e) => {
                    self.problem(Some(e), true);
                    None
                }
            },
        };
        let Some((content_fp, hello)) = content else {
            return;
        };
        let cache = crate::lock(&self.linked).cache.clone();
        self.set_status(|s| {
            s.reachable = true;
            s.problem = None;
            s.last_sync = Some(now());
            s.server_id = Some(hello.server_id.clone());
            s.fingerprint = Some(content_fp.clone());
        });
        crate::lock(&self.linked).hello = Some(hello.clone());
        if switched && role == CodexRole::Client {
            // Another Codex: its first collection is copied, then shown.
            following = None;
            role = CodexRole::Dormant;
        }
        if role == CodexRole::Host {
            // The site's server hosts a Codex: this box's own goes to sleep.
            if !self.save_config(sh, |c| {
                c.role = CodexRole::Dormant;
                c.codex = Some(link.clone());
            }) {
                return;
            }
            tracing::info!(codex = %hello.codex_id, server = %hello.server_name, "Codex: this box shows another Codex of its site: its own Codex is dormant while the collection is copied");
            super::writer::codex_changed(sh, &[CodexPart::Status], None);
            role = CodexRole::Dormant;
        }
        let site_fp = codex_fp;
        let codex_fp = content_fp;
        // The collection to follow: the one assigned, or the Codex's first.
        let target = match (role, following) {
            (CodexRole::Client, Some(c)) => {
                if !hello.collections.iter().any(|x| x.collection.id == c) {
                    self.problem(
                        Some(format!(
                            "collection {c} is no longer in the site's Codex: assign another"
                        )),
                        true,
                    );
                    return;
                }
                c
            }
            _ => match hello.collections.first() {
                Some(c) => c.collection.id,
                None => {
                    self.problem(Some("the site's Codex has no collection".into()), true);
                    return;
                }
            },
        };
        if let Some(e) = hello.collections.iter().find(|c| c.collection.id == target) {
            let seq = e.seq;
            self.set_status(|s| s.codex_seq = seq);
        }
        let hello_problem = (hello.writes > model::NEWEST_SCHEMA_VERSION).then_some(hello.writes);
        if hello_problem.is_some() {
            self.set_status(|s| {
                s.problem = Some(format!(
                    "the site's Codex writes documents of schema {}; this box reads up to {}: update this server",
                    hello.writes,
                    model::NEWEST_SCHEMA_VERSION
                ))
            });
        }
        let synced = match self.sync(sh, channel, &codex_fp, &hello, target) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(collection = %target, "Codex mirror: {e}");
                self.problem(Some(e), true);
                return;
            }
        };
        if let (Some(v), None) = (synced.held, hello_problem) {
            self.set_status(|s| {
                s.problem = Some(format!(
                    "some of the site's documents are of schema {v}; this box reads up to {}: update this server",
                    model::NEWEST_SCHEMA_VERSION
                ))
            });
        }
        if role == CodexRole::Dormant {
            self.become_client(sh, target, cache);
        } else {
            if !synced.touched.is_empty() {
                self.swap(sh, target);
            }
            if let Some(c) = synced.collection {
                self.collection_changed(sh, c);
            }
            if restores && follow == model::CodexFollow::Site {
                self.take_restore(sh, channel, &site_fp);
            }
        }
    }

    /// The name of the Codex of the server `server_id` (for the status), as last heard.
    fn shown_name(&self, server_id: &str) -> String {
        let l = crate::lock(&self.linked);
        l.hello
            .as_ref()
            .filter(|h| h.server_id == server_id && !h.server_name.is_empty())
            .map(|h| h.server_name.clone())
            .unwrap_or_else(|| "The Codex this box shows".to_string())
    }

    /// The Codex this box shows is away: it keeps showing the copy it has, and says so.
    fn away(&self, name: &str, e: &str) {
        self.problem(
            Some(format!(
                "{name} is away ({e}): this box shows the copy it has"
            )),
            false,
        );
    }

    /// Shows no other Codex (it shows its own): the shown Codex's link and cache go.
    fn drop_content(&self) {
        let mut l = crate::lock(&self.linked);
        if l.content.is_some() {
            l.content = None;
            l.cache = None;
            l.cache_lib = None;
            l.hello = None;
        }
    }

    /// The Codex of fingerprint `fp` is the one shown: found over this box's channel (the
    /// site's: its library found already) and its media cache open. Errors in words.
    fn ensure_content(&self, sh: &Shared, channel: &Arc<Channel>, fp: &str) -> Result<(), String> {
        let (site_lib, site_via_link, site) = {
            let l = crate::lock(&self.linked);
            if l.content.as_deref() == Some(fp) && l.cache.is_some() {
                return Ok(());
            }
            (
                l.site_lib
                    .clone()
                    .filter(|_| l.site_lib_fp.as_deref() == Some(fp)),
                l.site_via_link,
                // (The site's Codex, whichever way its library is reached: its one cache.)
                l.codex.as_deref() == Some(fp),
            )
        };
        let (lib, over_link) = match site_lib {
            Some(lib) => (lib, site_via_link),
            None => {
                let lan = if self.lan() {
                    Library::find_on_via(channel.clone(), fp, FIND)
                } else {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "not looked for on the site's network",
                    ))
                };
                match lan {
                    Ok(lib) => (Arc::new(lib), false),
                    Err(e) => {
                        // Another box's own Codex: over the site's link only when the link
                        // carries its library (one per site).
                        let config = sh.codex().config.clone();
                        let site_fp = crate::lock(&self.linked).codex.clone();
                        let server_id = if site_fp.as_deref() == Some(fp) {
                            config.codex.map(|c| c.server_id)
                        } else {
                            config
                                .follow_codex
                                .filter(|c| c.fingerprint == fp)
                                .map(|c| c.server_id)
                        };
                        match server_id {
                            Some(id) if self.link_carries(sh, &id) => (
                                Arc::new(
                                    self.link_library(sh)
                                        .map_err(|le| format!("{e}; over the site's link: {le}"))?,
                                ),
                                true,
                            ),
                            _ => return Err(e.to_string()),
                        }
                    }
                }
            }
        };
        let layout = &sh.codex().layout;
        // (Each Codex's media in a cache of its own.)
        let dir = if site {
            layout.cache_media()
        } else {
            layout
                .cache_media()
                .with_file_name(format!("media-{}", &fp[..fp.len().min(16)]))
        };
        let cache = Cache::open(&dir, self.options.cache_bytes, lib.clone())
            .map_err(|e| format!("the media cache didn't open: {e}"))?;
        tracing::info!(codex = %fp, dir = %dir.display(), "Codex mirror: the Codex shown found; media cache open");
        // Every font of the library is kept here, new ones included: every box renders them.
        if let Err(e) = cache.pin_kinds(
            super::library::HOLDER,
            &[super::library::FONT_KIND.to_string()],
        ) {
            tracing::warn!("Codex mirror: the library's fonts can't be kept on this box: {e}");
        }
        {
            let mut l = crate::lock(&self.linked);
            l.content = Some(fp.to_string());
            l.cache = Some(cache.clone());
            l.cache_lib = Some(lib);
            l.font_list = None;
            l.media_link = over_link;
            if over_link {
                l.media_note = None;
            }
            l.pins.clear();
            l.pins_set = false;
        }
        if sh.codex().config.role == CodexRole::Client {
            sh.library().set_remote(Some(cache));
        }
        Ok(())
    }

    /// Asks the Codex whether a settings restore is queued for this box; takes it when there
    /// is one: offers its settings now (the `beforeRestore` snapshot, the undo), applies the
    /// package it gets (files, then `reloadData`) and reports how it went.
    fn take_restore(&self, sh: &Arc<Shared>, channel: &Way, codex: &str) {
        use super::backups::remote;
        let pending: remote::PendingAnswer = match ask_api(
            channel,
            codex,
            remote::PENDING_RESTORE,
            &remote::PendingRequest { v: link::VERSION },
            ASK,
        ) {
            Ok(p) => p,
            Err(e) => {
                tracing::debug!("Codex mirror: asking for a settings restore: {}", e.message);
                return;
            }
        };
        let Some(job) = pending.restore else { return };
        let Some((show, rt)) = self.show() else {
            return;
        };
        tracing::info!(restore = %job.id, "settings restore: this box takes the one the Codex queued for it");
        let offer = match super::backups::this_box_offer(
            sh,
            model::SnapshotReason::BeforeRestore,
            job.by.clone(),
        )
        .map_err(|e| format!("{e:#}"))
        .and_then(|o| remote::OfferWire::from_offer(&o))
        {
            Ok(o) => o,
            Err(e) => {
                tracing::error!("settings restore: collecting this box's settings: {e}");
                self.report_restore(channel, codex, &job.id, Err(e));
                return;
            }
        };
        let begin: remote::BeginAnswer = match ask_api(
            channel,
            codex,
            remote::RESTORE_BEGIN,
            &remote::BeginRequest {
                v: link::VERSION,
                id: job.id.clone(),
                offer,
            },
            ASK.max(Duration::from_secs(60)),
        ) {
            Ok(b) => b,
            Err(e) => {
                // (Refused by the Codex: it marked the restore failed with why.)
                tracing::warn!(restore = %job.id, "settings restore: {}", e.message);
                return;
            }
        };
        let package = begin.package();
        let sh2 = sh.clone();
        let applied =
            rt.block_on(async move { super::backups::apply_here(&sh2, &show, package).await });
        match &applied {
            Ok(a) => {
                tracing::info!(restore = %job.id, files = a.files, restart = ?a.restart, "settings restored from the Codex")
            }
            Err(e) => tracing::error!(restore = %job.id, "settings restore: {}", e.message),
        }
        self.report_restore(
            channel,
            codex,
            &job.id,
            applied
                .map(|a| (a.restart, a.not_restored))
                .map_err(|e| e.message),
        );
    }

    fn report_restore(
        &self,
        channel: &Way,
        codex: &str,
        id: &str,
        r: Result<(Vec<String>, Vec<String>), String>,
    ) {
        use super::backups::remote;
        let (ok, error, (restart, not_restored)) = match r {
            Ok(r) => (true, None, r),
            Err(e) => (false, Some(e), Default::default()),
        };
        let report = remote::ResultRequest {
            v: link::VERSION,
            id: id.to_string(),
            ok,
            error,
            restart,
            not_restored,
        };
        if let Err(e) =
            ask_api::<serde_json::Value>(channel, codex, remote::RESTORE_RESULT, &report, ASK)
        {
            tracing::warn!(restore = %id, "settings restore: reporting the result: {}", e.message);
        }
    }

    /// Writes `machine/codex.json` changed by `f` (and uses it at once). Whether it was saved.
    fn save_config(&self, sh: &Shared, f: impl FnOnce(&mut CodexConfig)) -> bool {
        self.write_config(sh, f, true)
    }

    /// Writes `machine/codex.json` changed by `f`; `publish`: used at once (else by the reload
    /// that follows, so the status never shows a role with the other role's collection).
    fn write_config(&self, sh: &Shared, f: impl FnOnce(&mut CodexConfig), publish: bool) -> bool {
        let codex = sh.codex();
        let mut config = codex.config.clone();
        f(&mut config);
        config.schema_version = model::SCHEMA_VERSION;
        let path = codex.layout.config_json();
        if let Err(e) = crate::store::check_writable(&path)
            .map_err(|e| anyhow::anyhow!("{e:?}"))
            .and_then(|_| write_doc(&path, &config))
        {
            tracing::error!("Codex mirror: saving {}: {e:#}", path.display());
            self.problem(
                Some(format!("saving this box's Codex settings: {e:#}")),
                true,
            );
            return false;
        }
        if publish {
            let mut s = (*codex).clone();
            s.config = config;
            sh.set_codex(Arc::new(s));
        }
        true
    }

    /// The first copy is here: the box shows it (role `client`); its own Codex stays dormant.
    fn become_client(&self, sh: &Arc<Shared>, target: CollectionId, cache: Option<Arc<Cache>>) {
        let Some((show, rt)) = self.show() else {
            return;
        };
        let config = sh.codex().config.clone();
        // (From another Codex shown: the own Codex's collection stays the one kept.)
        let own = if config.role == CodexRole::Client {
            config.own_collection
        } else {
            config.collection
        };
        if !self.write_config(
            sh,
            |c| {
                c.role = CodexRole::Client;
                c.own_collection = own;
                c.collection = Some(target);
            },
            false,
        ) {
            return;
        }
        sh.library().set_remote(cache);
        let sh2 = sh.clone();
        let r = rt.block_on(async move { sh2.codex_writer().reload(&sh2, &show).await });
        match r {
            Ok(_) => {
                tracing::info!(collection = %target, "Codex: this box shows the site's collection (its own Codex is dormant)")
            }
            Err(e) => tracing::error!("Codex: showing the site's collection: {}", e.message),
        }
        super::writer::codex_changed(sh, &[CodexPart::Status, CodexPart::Collections], None);
    }

    /// Not in another site any more, or set to show its own Codex (`in_site`): the own Codex
    /// wakes (role `host`, its collection shown).
    fn wake_own(&self, sh: &Arc<Shared>, in_site: bool) {
        let Some((show, rt)) = self.show() else {
            return;
        };
        let own = sh.codex().config.own_collection;
        let role = sh.codex().config.role;
        if !self.write_config(
            sh,
            |c| {
                c.role = CodexRole::Host;
                if role == CodexRole::Client {
                    c.collection = own;
                }
                c.own_collection = None;
                if !in_site {
                    c.codex = None;
                    c.follow = model::CodexFollow::Site;
                    c.follow_codex = None;
                }
            },
            false,
        ) {
            return;
        }
        // An upload of the dormant collection was for that site.
        sh.adopt().forget(sh);
        let sh2 = sh.clone();
        let r = rt.block_on(async move { sh2.codex_writer().reload(&sh2, &show).await });
        match r {
            Ok(_) if in_site => {
                tracing::info!("Codex: this box shows its own Codex now (set on the site's server)")
            }
            Ok(_) => tracing::info!("Codex: this box left the site: its own Codex is awake again"),
            Err(e) => tracing::error!("Codex: waking this box's own Codex: {}", e.message),
        }
        super::writer::codex_changed(sh, &[CodexPart::Status, CodexPart::Collections], None);
    }

    /// The copy of the shown collection changed: its content is rebuilt from disk and swapped
    /// in like an edit (the show follows); `documentChanged` for what differs.
    fn swap(&self, sh: &Arc<Shared>, target: CollectionId) {
        let Some((show, rt)) = self.show() else {
            return;
        };
        let sh2 = sh.clone();
        rt.block_on(async move {
            let _w = sh2.codex_writer().exclusive().await;
            let codex = sh2.codex();
            if codex.config.role != CodexRole::Client || codex.active != target {
                return;
            }
            let old = sh2.data();
            let (root, media, lib, roots) = (
                codex.layout.mirror_collection(target),
                codex.layout.media(),
                sh2.library().clone(),
                old.content.media_roots.clone(),
            );
            let Ok(content) = tokio::task::spawn_blocking(move || {
                crate::data::CollectionContent::load(&root, media, lib, roots)
            })
            .await
            else {
                return;
            };
            let content = Arc::new(content);
            let changes = super::writer::diff(&old.content.hashes, &content.hashes);
            if let Err(e) = show.collection(CollectionUpdate::Mirror(content)).await {
                tracing::error!("Codex mirror: showing the changes: {}", e.message);
                return;
            }
            let counts = changes.iter().any(|c| c.2 != DocumentChange::Changed);
            for (kind, id, change) in changes {
                let _ = sh2.events().send(Arc::new(ServerMessage::DocumentChanged {
                    kind,
                    id: id.to_string(),
                    change,
                    revision: None,
                    client_id: None,
                    ops: None,
                    collection: Some(target),
                }));
            }
            if counts {
                super::writer::codex_changed(&sh2, &[CodexPart::Collections], Some(target));
            }
        });
        crate::lock(&self.counters).swaps += 1;
    }

    /// The shown collection's document changed on the Codex (a rename, a new colour): the
    /// box's status and collection list say so.
    fn collection_changed(&self, sh: &Arc<Shared>, collection: Collection) {
        let Some((_, rt)) = self.show() else {
            return;
        };
        let sh2 = sh.clone();
        rt.block_on(async move {
            let _w = sh2.codex_writer().exclusive().await;
            let codex = sh2.codex();
            if codex.config.role != CodexRole::Client || codex.active != collection.id {
                return;
            }
            let mut s = (*codex).clone();
            let Some(c) = s
                .collections
                .iter_mut()
                .find(|c| c.collection.id == collection.id)
            else {
                return;
            };
            if c.collection == collection {
                return;
            }
            c.collection = collection.clone();
            sh2.set_codex(Arc::new(s));
            super::writer::codex_changed(
                &sh2,
                &[CodexPart::Status, CodexPart::Collections],
                Some(collection.id),
            );
        });
    }

    /// Pins the items the shown collection's kept playlists and its bins use (when they
    /// changed), as holder `vesper-codex` ([`super::library::HOLDER`]), and has those of the
    /// upcoming, marked and recently used playlists copied first ([`super::keep`]). A box that doesn't keep
    /// every playlist also pins what is live or open on it, so that never goes to make room.
    /// (Pins of the holder `""` an earlier release made are let go of.)
    fn pin(&self, sh: &Shared) {
        let config = sh.codex().config.clone();
        if config.role != CodexRole::Client {
            return;
        }
        let Some(cache) = crate::lock(&self.linked).cache.clone() else {
            return;
        };
        let data = sh.data();
        let kept = super::keep::now(sh, &data.content, config.keep);
        let (scheduled, first) = scheduled_items(&data.content, &kept);
        let mut items: BTreeSet<String> = scheduled.iter().cloned().collect();
        if config.keep == model::CodexKeep::Upcoming {
            items.extend(items_in_use(&data.content, &sh.in_use()));
        }
        let changed = {
            let l = crate::lock(&self.linked);
            l.pins != items || !l.pins_set
        };
        if changed {
            let ids: Vec<String> = items.iter().cloned().collect();
            if let Err(e) = cache.pins(super::library::HOLDER, "set", &ids) {
                tracing::warn!("Codex mirror: the scheduled media aren't pinned: {e}");
                return;
            }
            let _ = cache.pins("", "set", &[]);
            tracing::debug!(items = ids.len(), "Codex mirror: scheduled media pinned");
            let mut l = crate::lock(&self.linked);
            l.pins = items;
            l.pins_set = true;
        }
        sh.library().bring_next(&scheduled[..first]);
    }

    /// `codexChanged` (status) when the status changed meaningfully (not on every byte).
    fn announce(&self, sh: &Shared) {
        let Some(s) = self.status(sh) else { return };
        let key = StatusKey {
            reachable: s.reachable,
            seq: s.seq,
            codex_seq: s.codex_seq,
            problem: s.problem.clone(),
            media: (
                s.media.pinned,
                s.media.cached,
                s.media.copying,
                s.media.missing,
                s.media.failed,
            ),
            media_via: s.media_via,
            media_note: s.media_note.clone(),
            docs_via: s.docs_via,
        };
        let mut a = crate::lock(&self.announced);
        if a.as_ref() != Some(&key) {
            *a = Some(key);
            drop(a);
            super::writer::codex_changed(sh, &[CodexPart::Status], None);
        }
    }
}

/// Finds the site's Codex over `channel`: the library named `Codex` that the site server's
/// Codex member serves (its device name is `Codex`, [`super::member::MEMBER_NAME`]). Boxes
/// showing their own Codex serve a library of that name too, on their own channels.
fn find_site_codex(channel: &Arc<Channel>) -> std::io::Result<Library> {
    let all = Library::list_via(channel.clone(), FIND)?;
    let named: Vec<_> = all
        .iter()
        .filter(|l| l.name == super::library::NAME)
        .collect();
    let pick = named
        .iter()
        .find(|l| l.machine == super::member::MEMBER_NAME)
        .or_else(|| (named.len() == 1).then(|| &named[0]))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no Codex in the site"))?;
    Library::find_on_via(channel.clone(), &pick.fingerprint, FIND)
}

/// Media of the shown collection a cue uses: the library items not on this box yet (on a show
/// box, or while a restore brings them back) are
/// wanted now (copied before the pinned ones still missing). Their names, for a notice. (An
/// item the cache doesn't list yet, just added to the Codex, counts: it is copied once the
/// cache has caught up with the library.)
pub fn want(sh: &Shared, assets: &[model::MediaAssetId]) -> Vec<String> {
    let data = sh.data();
    let mut copying = Vec::new();
    for a in assets {
        let Some(asset) = data.content.assets.get(a) else {
            continue;
        };
        // (A prepared asset whose copy is still copying plays its original meanwhile.)
        if let AssetLocation::Library { id, .. } = &asset.location
            && !wanted(sh.library(), id)
            && data.content.asset_path(*a).is_err()
        {
            copying.push(asset.name.clone());
        }
    }
    copying
}

/// Whether item `id` is here; wanted now when it isn't.
fn wanted(lib: &super::library::MediaLibrary, id: &str) -> bool {
    if lib.is_remote() {
        return lib.want(id);
    }
    if !lib.copying(id) {
        lib.note_read(id);
        return true;
    }
    lib.bring_first(&[id.to_string()]);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codex_box_addresses() {
        assert_eq!(host_of("10.0.0.5:5959").as_deref(), Some("10.0.0.5"));
        assert_eq!(host_of("site-server").as_deref(), Some("site-server"));
        assert_eq!(host_of("site-server:5959").as_deref(), Some("site-server"));
        assert_eq!(host_of("[fe80::1]:5959").as_deref(), Some("fe80::1"));
        assert_eq!(host_of("fe80::1").as_deref(), Some("fe80::1"));
        assert_eq!(host_of(""), None);
        assert_eq!(base_url("10.0.0.5", 7878), "http://10.0.0.5:7878");
        assert_eq!(base_url("fe80::1", 7878), "http://[fe80::1]:7878");
    }

    #[test]
    fn documents_of_a_newer_schema_are_held_back() {
        let newer = model::NEWEST_SCHEMA_VERSION + 1;
        assert_eq!(
            too_new(&format!(r#"{{"schemaVersion": {newer}, "id": "x"}}"#)),
            Some(newer)
        );
        let current = model::NEWEST_SCHEMA_VERSION;
        assert_eq!(too_new(&format!(r#"{{"schemaVersion": {current}}}"#)), None);
        assert_eq!(too_new(r#"{"name": "no version"}"#), None);
        // The held schema survives in the state file; an old state file reads without it.
        let st = MirrorState {
            codex_id: CodexId::new(),
            seq: 7,
            held: Some(newer),
        };
        let b = serde_json::to_vec(&st).unwrap();
        assert_eq!(serde_json::from_slice::<MirrorState>(&b).unwrap(), st);
        let old: MirrorState =
            serde_json::from_str(&format!(r#"{{"codexId": "{}", "seq": 3}}"#, st.codex_id.0))
                .unwrap();
        assert_eq!(old.held, None);
    }
}

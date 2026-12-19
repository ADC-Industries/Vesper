//! Sharing media between campuses (owner, 2026-12-15), on IDN's library sync (Beta65; the size
//! limit Beta67; driven by the program hosting the library, Beta68).
//!
//! Each campus is its own site with its own Codex; what campuses share is the media library's
//! **sets**, chosen per collection: a collection's top-level set (the one [`super::bin_sets`]
//! keeps, its bins nested under it) is synced through a **shared place** with the other
//! campuses, with its items, their files and their data, under the same ids everywhere.
//! **Playlists have their own switch** (owner Q2, stage 6): a collection's playlists are a
//! top-level set of their own (`<collection's set> · Playlists`,
//! [`super::content_sets::playlists_set_name`]), synced in
//! [`protocol::CollectionSharing::playlists`]' mode (not shared by default). Which other
//! campus's playlists' set belongs to a collection is told by **playlists links** in its
//! Presentations part ([`super::content_sets::LINK_KIND`], written by each campus while the
//! collection is shared, travelling with its set), never by the set's name (another
//! collection may have the same one): a campus syncs one playlists' set per collection, the
//! lowest id of its own and the linked ones the place holds ([`playlists_choice`]), the one
//! the publish pass settles on too (the lowest id, as for any part), so a set that would lose
//! is never sent. Two collections never joined have no links: their playlists pair with
//! nothing. The media the playlists use travel with them, in the "Playlist
//! media" set under theirs ([`super::content_publish`]); the presentations they name travel
//! only with the collection's own set.
//! A collection's presentations and themes (and playlists, as just said) travel with it on its part sets
//! (published by [`super::content_publish`], read back by [`super::content_readback`]; on an
//! attach the collection's own documents are copied to `pre-attach/` first and published into
//! the taken set's parts, the same document with other content at both waiting for a
//! person's choice); the bins' own settings stay each campus's own.
//!
//! - **Campus sync is a switch, off by default** (owner, 2026-12-17:
//!   [`protocol::LibrarySharingSettings::enabled`]): between Codexes things are sent by hand
//!   (Send to, Open from) unless an admin turns it on. While off, the settings below are kept
//!   as saved ([`load_saved`]) and applied as "no place, nothing shared" ([`load`]).
//!   **Deletes stay local** (IDN Beta70, `sync_set_with(set, mode, Some(true))` on every set
//!   Vesper syncs, checked at every pass): a media file or bin deleted at another campus stays
//!   here, and one deleted here stays there, unless a person deletes it "everywhere"
//!   ([`super::content_deletes`], IDN's `"everywhere": true` on that one delete). Such a delete
//!   from another campus is accepted here (into Vesper's trash, not while in use) unless
//!   [`protocol::LibrarySharingSettings::accept_deletes_everywhere`] is off (IDN's
//!   `sync {set, everywhere: "refuse"}` on every set Vesper syncs, checked at every pass).
//! - **Settings** (`<data>/codex/library-sharing.json`, [`protocol::LibrarySharingSettings`],
//!   admins): the shared place ([`protocol::SharedPlace`]: none, or a folder both campuses'
//!   Codex boxes reach: a network share both mount, or a folder a sync tool keeps the same),
//!   this campus's name, which files the Codex box keeps ([`protocol::KeepFiles`]: every file,
//!   or IDN's on-demand: only what is pinned or used), the sync's size limit
//!   ([`protocol::LibrarySharingSettings::sync_max_mb`], IDN's `sync_max_mb`: 1 GB by default,
//!   0 none), and per collection its mode (not shared, publish, take, both) and "keep ready on
//!   the boxes" (on by default).
//! - **Fetch on request.** A file over the size limit travels as an entry only: listed here
//!   `not_local` with IDN's `too_big` ([`protocol::LibraryItemStatus::too_big`]), fetched only by
//!   "Fetch now" ([`fetch_here`]) or a pin (IDN: the campus that has it puts it in the place
//!   when asked, a sync pass or two later). A person can pin single items by hand ([`pin`],
//!   `<data>/codex/`[`PINS_FILE`]), on top of what is kept ready.
//! - **Recordings** (library kind `recording`, a desk's multitrack) and **the files in the
//!   library's top-level `Exports/`** (IDN's `local_only`, Beta68) are never synced between
//!   campuses (IDN), whatever set holds them: no entry reaches another campus. A recording
//!   never becomes a collection's media (only videos, pictures and sounds do); a pin by hand
//!   refuses both.
//! - **Applied** ([`apply`]) on the box that hosts the library, at its open, after every change
//!   of the settings and every [`TICK`], with the host's own calls (`LibraryServer`, Beta68):
//!   the place given to the library (`set_sync_place` with IDN's `FolderPlace`; taken away
//!   while its folder can't be reached, given again when it can; no folder named in the
//!   library's own sync options, so the place given is the one used), the campus's name and
//!   on-demand (`sync_options`), the size limit (`set_sync_max_mb`), each shared collection's
//!   top-level set synced in its mode and every other set the library syncs stopped
//!   (`sync_status`, `sync_set` with a mode, `off`). The library keeps the place it is given
//!   for as long as it runs; nothing else must be kept alive for a folder place.
//! - **Taken sets reach Vesper as bins.** A campus that takes a set gets its items with the
//!   same ids and its nested sets. A set no collection here has yet is listed as available
//!   ([`protocol::LibrarySharing::available`], `LibraryServer::sync_in_place`: its name and how
//!   many campuses share it; the place names no campus; only once the place has its name:
//!   never shown or named by its id), and an admin attaches it to
//!   a new collection (named like it) or an existing one ([`attach_set`]): that collection's
//!   top-level set becomes the taken one (its own set, if it had one, is deleted; its bins'
//!   sets are made again under the taken one). From then on [`super::bin_sets`] treats the
//!   collection as shared: sets under its top-level set that the Codex doesn't know (made at
//!   another campus) become bins (a set with sets under it a bin folder, the set "Audio"
//!   directly under the top the audio bins' folder), once every item they hold is in the
//!   library; their items get media assets of the collection, seeded from the items' data.
//!   The taken top-level set is never renamed here. A bin's set (or its folder's) deleted at
//!   another campus "everywhere", accepted here, puts the bin into Vesper's trash (not while
//!   its media are live: then at a later pass; [`super::bin_sets::deleted_elsewhere`]); one
//!   deleted there only leaves the bin here as it is, its set kept here (deletes stay local).
//! - **Needs a choice.** An item changed at two campuses while out of contact waits for a
//!   person (`needs_choice`, from `LibraryServer::item_state`): Oriel's load-or-overwrite
//!   prompt (`POST /codex/library/{id}/choose`, `LibraryServer::choose`).
//! - **Pinning**: what is kept ready is everything a collection's
//!   playlists use (the media their items trigger and the media of their presentations) and
//!   the media its bins hold ([`super::mirror::scheduled_items`]), for each collection marked
//!   "keep ready" (default on), and the items pinned by hand. On the Codex box this is the
//!   library's pins (`LibraryServer::pins`; what is kept ready under holder `vesper-codex`, set
//!   while anything is shared or the library keeps only what is pinned, at most IDN's
//!   `MAX_PINS`; the items pinned by hand under their own holder [`HAND_HOLDER`]: a
//!   kept-ready or pinned file over the size limit is fetched too); each show box pins its
//!   shown collection's in its cache (`Cache::pins`). Fetches are IDN's, in the background; nothing is fetched while
//!   it plays: the library's `fetch_here` is called only by "Fetch now" ([`fetch_here`]).
//! - **Media ready** ([`readiness`]): per box, how many of the items asked about are local,
//!   being fetched, not local, failed (why), need a choice, and the space. The Codex box
//!   answers from its library; each show box tells the Codex its cache with its hello
//!   ([`BoxMedia`], when it changed and at least every [`MEDIA_REPORT_EVERY`]), the way the
//!   Codex learns of its show boxes today.
//!
//! **IDN gaps (Beta68):** the sync's status names no time of the last sync, so none is shown;
//! a program can't make the library let go of unpinned files (it does when its disk needs
//! room, 2 GB kept free). A cloud place (`idn_cloud::SyncPlace` given with `set_sync_place`)
//! would be a later variant of [`protocol::SharedPlace`].

use crate::Shared;
use crate::bin_sets::Record;
use crate::library::{HOLDER, MediaLibrary};
use idn_library::cache::{Cache, ItemState};
use idn_library::server::LibraryServer;
use idn_library::sync::MAX_PINS;
use model::CollectionId;
use protocol::{
    AvailableShared, BoxReadiness, CollectionSharing, ItemProblem, KeepFiles, LibrarySharing,
    LibrarySharingSettings, SharedCollectionStatus, SharedPlace, SharingMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// The settings' file in `<data>/codex/`.
pub const FILE: &str = "library-sharing.json";
/// The items pinned by hand, in `<data>/codex/` (a JSON list of library ids).
pub const PINS_FILE: &str = "library-pins.json";
/// At most this many items pinned by hand (IDN: at most 10,000 pins per holder).
pub const MAX_HAND_PINS: usize = 2_000;
/// The library's holder of the items pinned by hand on the Codex box (what is kept ready is
/// [`HOLDER`]'s: each holder has IDN's `MAX_PINS` to itself).
pub const HAND_HOLDER: &str = "vesper-codex-hand";
/// How often the settings are applied again (a set newly made, the place back).
pub const TICK: Duration = Duration::from_secs(15);
/// A show box tells the Codex its media cache at least this often, while it doesn't change.
pub const MEDIA_REPORT_EVERY: Duration = Duration::from_secs(300);
/// At most this many ids in each list of a box's report, and of an answer's `notReady`.
const MAX_LISTED: usize = 10_000;
const MAX_NOT_READY: usize = 500;

/// The settings as saved in `codex` (`<data>/codex/`); none there or unreadable: the defaults
/// (campus sync off, nothing shared, every file kept, every collection kept ready). What a
/// person edits; what is applied is [`load`].
pub fn load_saved(codex: &Path) -> LibrarySharingSettings {
    std::fs::read(codex.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The settings as they are applied: the saved ones ([`load_saved`]) while campus sync is on
/// ([`LibrarySharingSettings::enabled`]); while it is off, with no shared place and no
/// collection shared (which files are kept and what is kept ready stay as saved).
pub fn load(codex: &Path) -> LibrarySharingSettings {
    in_force(load_saved(codex))
}

/// `s` as it is applied (see [`load`]).
pub fn in_force(mut s: LibrarySharingSettings) -> LibrarySharingSettings {
    if !s.enabled {
        s.place = SharedPlace::None;
        for c in &mut s.collections {
            c.mode = SharingMode::NotShared;
        }
    }
    s
}

/// What an attach answers while campus sync is off.
const SYNC_OFF: &str = "campus sync is off on this server (Settings ▸ Campuses)";

/// Writes the settings (atomically).
pub fn save(codex: &Path, s: &LibrarySharingSettings) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    vesper_core::fs::write_atomic(&codex.join(FILE), &bytes)
        .map_err(|e| format!("keeping the campuses settings: {e}"))
}

/// The items pinned by hand (none there or unreadable: none).
pub fn load_pins(codex: &Path) -> BTreeSet<String> {
    std::fs::read(codex.join(PINS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_pins(codex: &Path, pins: &BTreeSet<String>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(pins).map_err(|e| e.to_string())?;
    vesper_core::fs::write_atomic(&codex.join(PINS_FILE), &bytes)
        .map_err(|e| format!("keeping the pinned media: {e}"))
}

/// Collection `c`'s entry in `s`, if it has one.
fn entry(s: &LibrarySharingSettings, c: CollectionId) -> Option<&CollectionSharing> {
    s.collections.iter().find(|x| x.collection == c)
}

/// How collection `c` is shared.
pub fn mode_of(s: &LibrarySharingSettings, c: CollectionId) -> SharingMode {
    entry(s, c).map(|x| x.mode).unwrap_or_default()
}

/// Whether collection `c` is shared with other campuses (any mode but not shared).
pub fn shared(s: &LibrarySharingSettings, c: CollectionId) -> bool {
    mode_of(s, c) != SharingMode::NotShared
}

/// Whether collection `c`'s media are kept ready on the boxes (default on).
pub fn keep_ready(s: &LibrarySharingSettings, c: CollectionId) -> bool {
    entry(s, c).is_none_or(|x| x.keep_ready)
}

/// IDN's name of a mode (`off` for not shared).
pub fn idn_mode(m: SharingMode) -> &'static str {
    match m {
        SharingMode::NotShared => "off",
        SharingMode::Publish => "publish",
        SharingMode::Take => "take",
        SharingMode::Both => "both",
    }
}

fn mode_from(s: &str) -> SharingMode {
    match s {
        "publish" => SharingMode::Publish,
        "take" => SharingMode::Take,
        "both" => SharingMode::Both,
        _ => SharingMode::NotShared,
    }
}

/// The settings with the entries of collections not in the Codex (`collections`) left out:
/// a collection deleted or in the collection trash isn't shared (in the trash, it is again
/// once restored, as long as the settings weren't saved meanwhile).
pub fn known_only(
    mut s: LibrarySharingSettings,
    collections: &BTreeSet<CollectionId>,
) -> LibrarySharingSettings {
    s.collections
        .retain(|c| collections.contains(&c.collection));
    s
}

/// Settings as a `PUT` sends them, checked and tidied: a folder place is a full path to a
/// folder that exists; the campus's name at most 100 characters; each collection listed
/// once (the last wins), defaults and collections not in the Codex (`collections`: one
/// deleted meanwhile) left out.
pub fn check(
    mut s: LibrarySharingSettings,
    collections: &BTreeSet<CollectionId>,
) -> Result<LibrarySharingSettings, (String, String)> {
    if let SharedPlace::Folder { path } = &mut s.place {
        *path = path.trim().to_string();
        let p = Path::new(path.as_str());
        if path.is_empty() || !p.is_absolute() {
            return Err((
                "place".into(),
                "the shared folder is a full path on the Codex box".into(),
            ));
        }
        if !p.is_dir() {
            return Err((
                "place".into(),
                format!("{path} is not a folder this box can reach"),
            ));
        }
    }
    if s.sync_max_mb > protocol::SYNC_MAX_MB_MOST {
        return Err((
            "syncMaxMb".into(),
            format!(
                "the size limit is at most {} MB (0: no limit)",
                protocol::SYNC_MAX_MB_MOST
            ),
        ));
    }
    s.campus_name = s.campus_name.trim().to_string();
    if s.campus_name.chars().count() > 100 {
        return Err((
            "campusName".into(),
            "the campus's name is at most 100 characters".into(),
        ));
    }
    let mut by: BTreeMap<CollectionId, CollectionSharing> = BTreeMap::new();
    for c in s
        .collections
        .drain(..)
        .filter(|c| collections.contains(&c.collection))
    {
        by.insert(c.collection, c);
    }
    // (A collection whose playlists alone are shared keeps its entry.)
    s.collections = by
        .into_values()
        .filter(|c| {
            c.mode != SharingMode::NotShared
                || !c.keep_ready
                || c.playlists != SharingMode::NotShared
        })
        .collect();
    Ok(s)
}

/// What the campuses' sharing last gave the library (per library opened) and its problems.
#[derive(Default)]
pub struct Runtime {
    /// The library instance it was given to (its address), and what. Forgotten whenever the
    /// library opens or closes ([`Runtime::forget_given`]): one opened again may sit at the
    /// same address and has been given nothing.
    given: Option<(usize, Given)>,
    /// Problems of the last [`apply`], in plain words.
    pub problems: Vec<String>,
}

impl Runtime {
    /// Nothing given to the library any more (it opened or closed): the next [`apply`] gives
    /// it everything.
    pub fn forget_given(&mut self) {
        self.given = None;
    }

    /// Whether anything is recorded as given (tests).
    pub fn has_given(&self) -> bool {
        self.given.is_some()
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Given {
    /// The folder given as the place (`Some(None)`: none; `None`: not given yet).
    place: Option<Option<String>>,
    name: String,
    on_demand: Option<bool>,
    sync_max_mb: Option<u64>,
    /// What is kept ready ([`HOLDER`]'s pins) and the items pinned by hand
    /// ([`HAND_HOLDER`]'s).
    pins: Option<BTreeSet<String>>,
    hand_pins: Option<BTreeSet<String>>,
}

/// Gives `holder`'s pins to the library when they differ from those last given (`given`):
/// `want` `None` wants none (pins given before are taken away then). A refusal is a problem
/// (`what`: whose pins, in words).
fn set_pins(
    srv: &LibraryServer,
    holder: &str,
    want: Option<BTreeSet<String>>,
    given: &mut Option<BTreeSet<String>>,
    what: &str,
    problems: &mut Vec<String>,
) {
    if *given == want {
        return;
    }
    let had = given.as_ref().is_some_and(|p| !p.is_empty());
    if want.is_some() || had {
        let ids: Vec<String> = want.iter().flatten().cloned().collect();
        if let Err(e) = srv.pins(holder, "set", &ids, &[], &BTreeMap::new()) {
            problems.push(format!("{what}: {}", refused(e)));
            return;
        }
    }
    *given = want;
}

fn refused(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Whether IDN says a place is there (`true`, or a place it describes).
fn there(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => false,
    }
}

/// A count IDN says as a number or as a list (or a map) of the things counted.
fn count(v: &Value) -> u32 {
    match v {
        Value::Number(n) => n.as_u64().unwrap_or(0) as u32,
        Value::Array(a) => a.len() as u32,
        Value::Object(o) => o.len() as u32,
        _ => 0,
    }
}

/// The campuses' names IDN lists (`[{"id", "name"}]` or names).
fn campus_names(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| match c {
                    Value::String(s) => Some(s.clone()),
                    o => o["name"]
                        .as_str()
                        .filter(|n| !n.is_empty())
                        .or(o["id"].as_str())
                        .map(str::to_owned),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The problems IDN tells in a set's `failed` (a list of `{id, why}` or of words; a count
/// tells none).
fn problems_of(v: &Value) -> Vec<String> {
    let one = |x: &Value| -> Option<String> {
        match x {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                let why = o
                    .get("why")
                    .or(o.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or("failed");
                Some(match o.get("id").and_then(Value::as_str) {
                    Some(id) => format!("{id}: {why}"),
                    None => why.to_string(),
                })
            }
            _ => None,
        }
    };
    match v {
        Value::Array(a) => a.iter().filter_map(one).take(20).collect(),
        Value::Object(o) => o
            .iter()
            .map(|(id, why)| format!("{id}: {}", why.as_str().unwrap_or("failed")))
            .take(20)
            .collect(),
        _ => Vec::new(),
    }
}

/// Applies the settings `s` to the open library (see the module docs): the place, the sync's
/// options, each shared collection's set in its mode (`sets`: each collection's top-level set,
/// [`Record::collections`]) and the Codex's pins (`kept`: what is kept ready, set while a
/// place is named or the library keeps only what is pinned, at most IDN's `MAX_PINS`; `hand`:
/// what is pinned by hand, under its own holder). `name`: the campus's name when the settings
/// give none. Changes only what differs from what the library was last given. Blocking.
pub fn apply(
    lib: &MediaLibrary,
    s: &LibrarySharingSettings,
    sets: &BTreeMap<CollectionId, String>,
    playlists: &BTreeMap<CollectionId, PlaylistsSync>,
    name: &str,
    kept: &BTreeSet<String>,
    hand: &BTreeSet<String>,
) {
    let Some(srv) = lib.server() else {
        crate::lock(&lib.sharing).given = None;
        return;
    };
    let key = Arc::as_ptr(&srv) as usize;
    let mut problems = Vec::new();
    let mut given = match &crate::lock(&lib.sharing).given {
        Some((k, g)) if *k == key => g.clone(),
        _ => Given::default(),
    };

    // The place: the folder while it can be reached.
    let place = match &s.place {
        SharedPlace::None => None,
        SharedPlace::Folder { path } => {
            if Path::new(path).is_dir() {
                Some(path.clone())
            } else {
                problems.push(format!(
                    "the shared folder {path} can't be reached now: nothing is shared until it can"
                ));
                None
            }
        }
    };
    if given.place.as_ref() != Some(&place) {
        match &place {
            Some(path) => srv.set_sync_place(Some(Arc::new(idn_library::sync::FolderPlace::new(
                path.as_str(),
            )))),
            None => srv.set_sync_place(None),
        }
        given.place = Some(place.clone());
    }

    // The sync's options: the campus's name, on-demand.
    let campus = if s.campus_name.is_empty() {
        name.to_string()
    } else {
        s.campus_name.clone()
    };
    let on_demand = s.keep_files == KeepFiles::PinnedOrUsed;
    if given.name != campus || given.on_demand != Some(on_demand) {
        // (`folder` "": none named, so the place given above is the one used.)
        match srv.sync_options(Some(&campus), None, Some(""), Some(on_demand)) {
            Ok(_) => {
                given.name = campus;
                given.on_demand = Some(on_demand);
            }
            Err(e) => problems.push(format!("the library's sync settings: {}", refused(e))),
        }
    }

    // The size limit (IDN keeps it; given again at every open).
    if given.sync_max_mb != Some(s.sync_max_mb) {
        match srv.set_sync_max_mb(s.sync_max_mb) {
            Ok(()) => given.sync_max_mb = Some(s.sync_max_mb),
            Err(e) => problems.push(format!("the sync's size limit: {e}")),
        }
    }

    // Each shared collection's set in its mode; every other synced set stopped.
    let mut wanted: BTreeMap<String, &'static str> = s
        .collections
        .iter()
        .filter(|c| c.mode != SharingMode::NotShared)
        .filter_map(|c| Some((sets.get(&c.collection)?.clone(), idn_mode(c.mode))))
        .collect();
    // Each collection's playlists' own set in their own mode (owner Q2).
    for c in s
        .collections
        .iter()
        .filter(|c| c.playlists != SharingMode::NotShared)
    {
        let Some(p) = playlists.get(&c.collection) else {
            continue;
        };
        // A probe is only read: taken, never sent to.
        for set in &p.probes {
            wanted.entry(set.clone()).or_insert("take");
        }
        if let Some(set) = &p.chosen {
            wanted.insert(set.clone(), idn_mode(c.playlists));
        }
    }
    for c in s
        .collections
        .iter()
        .filter(|c| c.mode != SharingMode::NotShared)
    {
        if !sets.contains_key(&c.collection) {
            problems.push(format!(
                "collection {} has no set in the media library yet: shared once it has",
                c.collection
            ));
        }
    }
    let st = srv.sync_status();
    // Each synced set's mode, whether its deletes stay local, and whether it accepts deletes
    // made everywhere at other campuses.
    let now: BTreeMap<String, (String, bool, bool)> = st["sets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            Some((
                x["set"].as_str()?.to_string(),
                (
                    x["mode"].as_str().unwrap_or("both").to_string(),
                    x["deletes"].as_str() == Some("local"),
                    x["everywhere"].as_str() != Some("refuse"),
                ),
            ))
        })
        .collect();
    for (set, mode) in &wanted {
        // Deletes stay local on every set Vesper syncs (owner, 2026-12-17; IDN Beta70): a
        // delete at another campus deletes nothing here, one here nothing elsewhere.
        let as_wanted = now
            .get(set)
            .is_some_and(|(m, local, _)| m.as_str() == *mode && *local);
        if !as_wanted && let Err(e) = srv.sync_set_with(set, mode, Some(true)) {
            problems.push(format!("sharing set {set}: {}", refused(e)));
        }
        // Deletes made everywhere at other campuses: accepted (IDN's default) or refused, as
        // the settings say (a set newly synced too). (`mode` sent: `sync` takes `both` when
        // it is left out.)
        let accepts = now.get(set).is_none_or(|(_, _, a)| *a);
        if accepts != s.accept_deletes_everywhere {
            let everywhere = if s.accept_deletes_everywhere {
                "accept"
            } else {
                "refuse"
            };
            let r = srv.local(&json!({"op": "sync", "set": set, "mode": mode,
                                      "everywhere": everywhere}));
            if let Err(e) = r {
                problems.push(format!(
                    "set {set}'s deletes made at other campuses: {}",
                    refused(e)
                ));
            }
        }
    }
    for set in now.keys().filter(|x| !wanted.contains_key(*x)) {
        if let Err(e) = srv.sync_set(set, "off") {
            problems.push(format!("no longer sharing set {set}: {}", refused(e)));
        }
    }

    // The Codex's pins (a file over the size limit is fetched then too): what is kept ready,
    // at most what one holder may pin; what is pinned by hand, under its own holder (so it is
    // pinned however much is kept ready).
    let pinning = on_demand || s.place != SharedPlace::None;
    let want_kept = pinning.then(|| {
        if kept.len() > MAX_PINS {
            problems.push(format!(
                "{} media are kept ready, more than the media library keeps ready ({MAX_PINS}): some aren't; turn \"Keep ready\" off for a collection",
                kept.len()
            ));
            kept.iter().take(MAX_PINS).cloned().collect::<BTreeSet<String>>()
        } else {
            kept.clone()
        }
    });
    set_pins(
        &srv,
        HOLDER,
        want_kept,
        &mut given.pins,
        "keeping media ready on this box",
        &mut problems,
    );
    set_pins(
        &srv,
        HAND_HOLDER,
        (!hand.is_empty()).then(|| hand.clone()),
        &mut given.hand_pins,
        "the media pinned by hand",
        &mut problems,
    );

    let mut rt = crate::lock(&lib.sharing);
    rt.given = Some((key, given));
    rt.problems = problems;
}

/// `GET /codex/library/sharing`: the settings `s` and how sharing stands, as the library
/// reports it (`record`: which set is which collection's). Blocking.
pub fn status(
    lib: &MediaLibrary,
    s: &LibrarySharingSettings,
    record: &Record,
    playlists: &BTreeMap<CollectionId, String>,
) -> LibrarySharing {
    let mut out = LibrarySharing {
        settings: s.clone(),
        ..LibrarySharing::default()
    };
    let Some(srv) = lib.server() else {
        out.problem = Some(
            lib.problem()
                .unwrap_or_else(|| "this box doesn't host the Codex's media library".into()),
        );
        return out;
    };
    let by_set: BTreeMap<&str, CollectionId> = record
        .collections
        .iter()
        .map(|(c, set)| (set.as_str(), *c))
        .collect();
    let by_playlists: BTreeMap<&str, CollectionId> = playlists
        .iter()
        .map(|(c, set)| (set.as_str(), *c))
        .collect();
    let problems = crate::lock(&lib.sharing).problems.clone();
    if !problems.is_empty() {
        out.problem = Some(problems.join("; "));
    }
    let mut synced = BTreeSet::new();
    let st = srv.sync_status();
    out.connected = there(&st["place"]);
    for x in st["sets"].as_array().into_iter().flatten() {
        let Some(set) = x["set"].as_str() else {
            continue;
        };
        synced.insert(set.to_string());
        let of_playlists = by_playlists.get(set).copied();
        out.shared.push(SharedCollectionStatus {
            collection: by_set.get(set).copied().or(of_playlists),
            playlists: of_playlists.is_some()
                || x["name"]
                    .as_str()
                    .is_some_and(|n| n.ends_with(super::content_sets::PLAYLISTS_SUFFIX)),
            set: set.to_string(),
            mode: mode_from(x["mode"].as_str().unwrap_or("both")),
            campuses: campus_names(&x["campuses"]),
            waiting: count(&x["fetching"]),
            needs_choice: count(&x["needs_choice"]),
            failed: count(&x["failed"]),
            errors: problems_of(&x["failed"]),
        });
    }
    if out.connected {
        match srv.sync_in_place() {
            Ok(v) => {
                out.available = v["sets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| {
                        let set = x["set"].as_str()?;
                        // (Offered once its name is known: a set is never shown, or a
                        // collection named, by its id.)
                        let name = offered_name(x)?;
                        // (A collection's playlists come with it: never offered alone.)
                        let playlists = name.ends_with(super::content_sets::PLAYLISTS_SUFFIX);
                        (!synced.contains(set) && !by_set.contains_key(set) && !playlists).then(
                            || AvailableShared {
                                set: set.to_string(),
                                name,
                                campuses: count(&x["campuses"]),
                            },
                        )
                    })
                    .collect();
            }
            Err(e) => {
                let p = format!("what the shared place holds: {}", refused(e));
                out.problem = Some(match out.problem.take() {
                    Some(o) => format!("{o}; {p}"),
                    None => p,
                });
            }
        }
    }
    out
}

/// A shared set another campus offers, as the place lists it now (`None`: not there).
pub fn offered(lib: &MediaLibrary, set: &str) -> Result<Option<AvailableShared>, String> {
    let srv = lib
        .server()
        .ok_or_else(|| "this box doesn't host the Codex's media library".to_string())?;
    let v = srv.sync_in_place()?;
    Ok(v["sets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["set"].as_str() == Some(set))
        .and_then(|x| {
            Some(AvailableShared {
                set: set.to_string(),
                name: offered_name(x)?,
                campuses: count(&x["campuses"]),
            })
        }))
}

/// The name of a set the shared place lists (`None` while it has none yet, or one that is
/// only its id: such a set is offered once its name is there).
fn offered_name(x: &Value) -> Option<String> {
    let set = x["set"].as_str()?;
    x["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty() && *n != set)
        .map(str::to_string)
}

/// Makes the shared set `set` collection `c`'s top-level set (see the module docs): the
/// collection's own set, if it had another, deleted with the sets under it; its folders' and
/// bins' sets forgotten, so the next pass of the bins' sets makes them under the taken one.
/// Blocking; the caller holds the Codex writer (no pass meanwhile).
pub fn attach_set(
    lib: &MediaLibrary,
    record: &mut Record,
    c: CollectionId,
    set: &str,
) -> Result<(), String> {
    if let Some(own) = record.collections.get(&c).cloned()
        && own != set
    {
        let r = lib.local_request(
            json!({"op": "set_delete", "id": own, "with_children": true, "holder": HOLDER}),
        );
        if let Err(e) = r {
            // (One already gone is no error; the sets read in brief.)
            let there = super::content_sets::sets_brief(lib)
                .map_err(refused)?
                .contains_key(own.as_str());
            if there {
                return Err(format!("the collection's own set can't be replaced: {e}"));
            }
        }
    }
    let prefix = format!("{c}/");
    record.folders.retain(|k, _| !k.starts_with(&prefix));
    record.bins.retain(|_, b| b.collection != Some(c));
    record.collections.insert(c, set.to_string());
    Ok(())
}

/// The sets the library syncs now (none when it can't say).
pub fn sets_synced(lib: &MediaLibrary) -> BTreeSet<String> {
    lib.server()
        .map(|srv| {
            srv.sync_status()["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["set"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// What the Codex keeps ready: every library item the playlists and bins of each collection
/// marked "keep ready" use.
pub fn kept_ready(sh: &Shared, s: &LibrarySharingSettings) -> BTreeSet<String> {
    let codex = sh.codex();
    let mut out = BTreeSet::new();
    for c in &codex.collections {
        if !keep_ready(s, c.collection.id) {
            continue;
        }
        if let Some(content) = sh.collection_content(c.collection.id) {
            out.extend(super::mirror::scheduled_items(&content));
        }
    }
    out
}

/// One application on the box that hosts the library ([`apply`] with this box's settings,
/// sets and collections). A Codex whose campuses settings were never saved and that has
/// nothing pinned by hand gives its library nothing (no writes to the library at every start
/// of a box that doesn't use campuses). Blocking.
pub fn apply_here(sh: &Shared) {
    let lib = sh.library().clone();
    if !lib.is_open() {
        return;
    }
    let dir = sh.codex().layout.codex();
    if !dir.join(FILE).exists() && !dir.join(PINS_FILE).exists() {
        return;
    }
    let s = known_only(load(&dir), &known_collections(sh));
    let record = Record::load(&dir);
    let hand = load_pins(&dir);
    *lib.hand_pins.write().unwrap_or_else(|e| e.into_inner()) = hand.clone();
    let kept = if s.keep_files == KeepFiles::PinnedOrUsed || s.place != SharedPlace::None {
        kept_ready(sh, &s)
    } else {
        BTreeSet::new()
    };
    let name = sh.auth().identity().name;
    let playlists = playlists_to_sync(&lib, &s, &content_parts(&dir));
    apply(
        &lib,
        &s,
        &record.collections,
        &playlists,
        &name,
        &kept,
        &hand,
    );
}

/// The collections in the Codex now (not those in the collection trash).
fn known_collections(sh: &Shared) -> BTreeSet<CollectionId> {
    sh.codex()
        .collections
        .iter()
        .map(|c| c.collection.id)
        .collect()
}

/// The campuses' sharing kept applied on the box that hosts the library: at the start, every
/// [`TICK`] and when due ([`MediaLibrary::sharing_due`]), until `stop`.
pub async fn run(sh: Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    loop {
        if sh.library().is_open() {
            let s = sh.clone();
            if let Err(e) = tokio::task::spawn_blocking(move || apply_here(&*s)).await {
                tracing::error!("Codex: the campuses' sharing: {e}");
            }
        }
        tokio::select! {
            _ = sh.library().wait_sharing_due() => {}
            _ = tokio::time::sleep(TICK) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
    }
}

/// A show box's media cache as it tells the Codex ([`super::link::HelloRequest::media`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxMedia {
    /// The collection it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionId>,
    /// Items on its disk.
    #[serde(default)]
    pub local: Vec<String>,
    /// Items being copied: (id, bytes done, bytes in all).
    #[serde(default)]
    pub fetching: Vec<(String, u64, u64)>,
    /// Items whose copy failed: (id, why).
    #[serde(default)]
    pub failed: Vec<(String, String)>,
    /// Items it keeps ready (Vesper's pins).
    #[serde(default)]
    pub pinned: u32,
    /// The bytes its copies take, and its cache's cap.
    #[serde(default)]
    pub bytes_used: u64,
    #[serde(default)]
    pub cap: u64,
}

impl BoxMedia {
    /// A digest of it (to send it again only when it changed).
    pub fn digest(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_vec(self).unwrap_or_default().hash(&mut h);
        h.finish()
    }
}

/// A show box's cache as it tells the Codex (IDN's `states()` and `space_of`).
pub fn box_media(cache: &Cache, collection: Option<CollectionId>) -> BoxMedia {
    let mut m = BoxMedia {
        collection,
        ..BoxMedia::default()
    };
    for (id, st) in cache.states() {
        match st {
            ItemState::Local(_) if m.local.len() < MAX_LISTED => m.local.push(id),
            ItemState::Fetching { done, total } if m.fetching.len() < MAX_LISTED => {
                m.fetching.push((id, done, total))
            }
            ItemState::Failed(why) if m.failed.len() < MAX_LISTED => m.failed.push((id, why)),
            _ => {}
        }
    }
    let space = cache.space_of(HOLDER);
    m.pinned = space.pinned as u32;
    let (used, cap) = cache.usage();
    m.bytes_used = used;
    m.cap = cap;
    m
}

/// How a show box stands for items `ids`, from its last report.
pub fn box_readiness(
    name: &str,
    fingerprint: &str,
    as_of: &str,
    m: &BoxMedia,
    ids: &BTreeSet<String>,
) -> BoxReadiness {
    let local: BTreeSet<&str> = m.local.iter().map(String::as_str).collect();
    let fetching: BTreeMap<&str, (u64, u64)> = m
        .fetching
        .iter()
        .map(|(id, d, t)| (id.as_str(), (*d, *t)))
        .collect();
    let failed: BTreeMap<&str, &str> = m
        .failed
        .iter()
        .map(|(id, w)| (id.as_str(), w.as_str()))
        .collect();
    let mut r = BoxReadiness {
        name: name.to_string(),
        fingerprint: fingerprint.to_string(),
        codex: false,
        as_of: as_of.to_string(),
        pinned: m.pinned,
        bytes_used: m.bytes_used,
        cap_bytes: m.cap,
        ..BoxReadiness::default()
    };
    for id in ids {
        if local.contains(id.as_str()) {
            r.local += 1;
            continue;
        }
        if let Some((d, t)) = fetching.get(id.as_str()) {
            r.fetching += 1;
            r.fetching_done += d;
            r.fetching_total += t;
        } else if let Some(why) = failed.get(id.as_str()) {
            r.failed.push(ItemProblem {
                id: id.clone(),
                why: why.to_string(),
            });
        } else {
            r.not_local += 1;
        }
        if r.not_ready.len() < MAX_NOT_READY {
            r.not_ready.push(id.clone());
        }
    }
    r
}

/// How the Codex box's library stands for items `ids` (blocking: a synced library's item
/// states are asked of it).
pub fn host_readiness(lib: &MediaLibrary, name: &str, ids: &BTreeSet<String>) -> BoxReadiness {
    use protocol::LibraryItemState as S;
    let mut r = BoxReadiness {
        name: name.to_string(),
        codex: true,
        as_of: crate::auth::rfc3339(std::time::SystemTime::now(), true),
        ..BoxReadiness::default()
    };
    let srv = lib.server();
    for id in ids {
        let state = lib.item_status(id).map(|s| s.state).unwrap_or(S::Missing);
        match state {
            S::Local => {
                r.local += 1;
                continue;
            }
            S::Fetching => r.fetching += 1,
            S::Failed => r.failed.push(ItemProblem {
                id: id.clone(),
                why: srv
                    .as_ref()
                    .and_then(|s| s.item_state(id))
                    .and_then(|v| v["why"].as_str().map(str::to_owned))
                    .filter(|w| !w.is_empty())
                    .unwrap_or_else(|| "the media library couldn't fetch it (tried again)".into()),
            }),
            S::NeedsChoice => r.needs_choice += 1,
            S::NotLocal | S::Waiting | S::Missing => {
                r.not_local += 1;
                if state == S::NotLocal && lib.item(id).is_some_and(|f| f.too_big) {
                    r.too_big += 1;
                }
            }
        }
        if r.not_ready.len() < MAX_NOT_READY {
            r.not_ready.push(id.clone());
        }
    }
    if let Some(srv) = srv {
        // (IDN's `idn.library.space` answer.)
        let space = srv.space();
        r.free_bytes = space["free_bytes"].as_u64().unwrap_or(0);
        r.bytes_used = space["library_bytes"].as_u64().unwrap_or(0);
        r.pinned = count(&space["sync"]["pinned"]);
    }
    r
}

/// "Fetch now" on the Codex box: the items of `ids` here only as entries fetched now (IDN's
/// `fetch`), in the background. How many are on their way. Blocking.
pub fn fetch_here(lib: &MediaLibrary, ids: &BTreeSet<String>) -> Result<u32, String> {
    let away: Vec<String> = ids
        .iter()
        .filter(|id| lib.item(id).is_some_and(|f| !f.local))
        .cloned()
        .collect();
    if away.is_empty() {
        return Ok(0);
    }
    let srv = lib
        .server()
        .ok_or_else(|| "this box doesn't host the Codex's media library".to_string())?;
    Ok(srv.fetch_here(&away) as u32)
}

/// `GET /codex/library/sharing` on this box (blocking): the settings without the entries of
/// collections no longer in the Codex (so a client saving them back isn't refused).
pub fn sharing_status(sh: &Shared) -> LibrarySharing {
    let dir = sh.codex().layout.codex();
    let s = known_only(load_saved(&dir), &known_collections(sh));
    let playlists = playlist_sets(&dir);
    status(sh.library(), &s, &Record::load(&dir), &playlists)
}

/// Each collection's playlists' own set, as the publish pass recorded it.
pub fn playlist_sets(codex: &Path) -> BTreeMap<CollectionId, String> {
    super::content_publish::Record::load(codex)
        .collections
        .into_iter()
        .filter(|(_, r)| !r.parts.playlists.is_empty())
        .map(|(c, r)| (c, r.parts.playlists))
        .collect()
}

/// A collection's part sets as the publish pass recorded them ([`content_parts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentParts {
    pub parts: super::content_sets::PartSets,
    /// This Codex made its playlists' set.
    pub ours: bool,
}

/// Each collection's part sets, as the publish pass recorded them.
pub fn content_parts(codex: &Path) -> BTreeMap<CollectionId, ContentParts> {
    super::content_publish::Record::load(codex)
        .collections
        .into_iter()
        .filter(|(_, r)| !r.parts.playlists.is_empty())
        .map(|(c, r)| {
            let ours = r.made.contains(&r.parts.playlists);
            (
                c,
                ContentParts {
                    parts: r.parts,
                    ours,
                },
            )
        })
        .collect()
}

/// The playlists' set a collection whose playlists are shared syncs, by its mode: published,
/// its own; taken, the other campuses' set that belongs to it; both ways, the one of those
/// and its own that every campus settles on. A set belongs to the collection when a
/// playlists link names it ([`super::content_sets::LINK_KIND`], in its Presentations part or
/// its playlists' set) and the shared place holds it; never by its name, which another
/// collection may have too. The one settled on is the earliest linked
/// ([`super::content_sets::PlaylistsLink::earliest`]: a set linked after another gives way,
/// so a campus that hasn't learnt the other's link yet still meets it; then the lowest id),
/// the one the publish pass keeps too ([`super::content_publish::PublishInput::playlists`]),
/// so a set that would lose is never sent. None found: its own only (published or both), or
/// nothing (taken).
///
/// `own`: the playlists' set the publish pass keeps for the collection now, `ours` when this
/// Codex made it (taken, a set of its own is never the one synced; one of another campus's
/// it keeps already is).
pub fn playlists_choice(
    mode: SharingMode,
    own: Option<&str>,
    ours: bool,
    links: &[super::content_sets::PlaylistsLink],
    in_place: &BTreeSet<String>,
) -> Option<String> {
    let theirs: BTreeSet<String> = links
        .iter()
        .map(|l| l.playlists.clone())
        .filter(|l| in_place.contains(l.as_str()) && !(ours && Some(l.as_str()) == own))
        .collect();
    let earliest = |c: &BTreeSet<String>| super::content_sets::PlaylistsLink::earliest(c, links);
    match mode {
        SharingMode::NotShared => None,
        SharingMode::Publish => own.map(str::to_string),
        SharingMode::Take => earliest(&theirs),
        SharingMode::Both => {
            let all: BTreeSet<String> = theirs.into_iter().chain(own.map(str::to_string)).collect();
            earliest(&all)
        }
    }
}

/// What a collection whose playlists are shared syncs of the playlists' sets
/// ([`playlists_to_sync`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistsSync {
    /// The one settled on ([`playlists_choice`]), synced in the playlists' mode.
    pub chosen: Option<String>,
    /// Sets in the place another campus wrote that carry the collection's playlists' set's
    /// name and haven't been read yet: taken (never sent to) only to read their marker, which
    /// names the collection they belong to, and their maker's link. This is how a campus
    /// meets the other's playlists' set when no link reached it (the collection switched to
    /// playlists only before its set carried the link over). Once read a set is let go (the
    /// publish pass deletes the copy here unless it is the one chosen) and counts as linked
    /// while the place holds it.
    pub probes: Vec<String>,
}

/// A probed set, once read: the collection's top-level set its marker names, and the
/// playlists links it holds (its maker's own among them: a set is read once that has arrived).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Probed {
    top: String,
    links: Vec<super::content_sets::PlaylistsLink>,
}

/// The probed sets read so far, by set (a set's marker and its maker's link never change, so
/// this holds for every library in the process, and a set read is never taken again to read
/// it).
fn probed() -> &'static std::sync::Mutex<BTreeMap<String, Probed>> {
    static P: std::sync::OnceLock<std::sync::Mutex<BTreeMap<String, Probed>>> =
        std::sync::OnceLock::new();
    P.get_or_init(Default::default)
}

/// Local set `set` read as a probe: `None` while it (its marker, or for a set of collection
/// `top` its maker's link) hasn't arrived.
fn probe_read(lib: &MediaLibrary, set: &str, top: &str) -> Option<Probed> {
    let marker = playlists_marker_top(lib, set)?;
    if marker != top {
        return Some(Probed {
            top: marker,
            links: Vec::new(),
        });
    }
    let links = super::content_sets::playlists_links(lib, set, top).ok()?;
    links
        .iter()
        .any(|l| l.playlists == set)
        .then_some(Probed { top: marker, links })
}

/// The top-level set the playlists' marker of local set `set` names: `None` while the set
/// (or its marker) hasn't arrived.
fn playlists_marker_top(lib: &MediaLibrary, set: &str) -> Option<String> {
    let cs =
        super::content_sets::list_raw(lib, set, &[super::content_sets::PART_KIND], None).ok()?;
    cs.iter()
        .filter(|e| {
            super::content_sets::part_of_marker(e) == Some(super::content_sets::Part::Playlists)
        })
        .find_map(|e| Some(e.data.as_ref()?.get("top")?.as_str()?.to_string()))
}

/// The playlists' sets to sync, per collection whose playlists are shared
/// ([`playlists_choice`], with the links read from each collection's Presentations part and
/// playlists' set, and the sets the shared place holds), and the sets probed
/// ([`PlaylistsSync::probes`]): a probed set whose marker names the collection counts as
/// linked (seen nothing), with the links it holds read too.
pub fn playlists_to_sync(
    lib: &MediaLibrary,
    s: &LibrarySharingSettings,
    parts: &BTreeMap<CollectionId, ContentParts>,
) -> BTreeMap<CollectionId, PlaylistsSync> {
    let shared: Vec<&CollectionSharing> = s
        .collections
        .iter()
        .filter(|c| c.playlists != SharingMode::NotShared)
        .collect();
    let taking = shared
        .iter()
        .any(|c| matches!(c.playlists, SharingMode::Take | SharingMode::Both));
    // The place's sets: id → (name, written by another campus).
    let place: BTreeMap<String, (String, bool)> = match lib.server() {
        Some(srv) if taking && s.place != SharedPlace::None => srv
            .sync_in_place()
            .ok()
            .map(|v| {
                v["sets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| {
                        let others = x["campuses"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|c| c["here"] != Value::Bool(true));
                        Some((
                            x["set"].as_str()?.to_owned(),
                            (x["name"].as_str().unwrap_or_default().to_owned(), others),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        _ => BTreeMap::new(),
    };
    let in_place: BTreeSet<String> = place.keys().cloned().collect();
    let briefs = if in_place.is_empty() {
        BTreeMap::new()
    } else {
        super::content_sets::sets_brief(lib).unwrap_or_default()
    };
    shared
        .iter()
        .map(|c| {
            let p = parts.get(&c.collection);
            let own = p
                .map(|p| p.parts.playlists.as_str())
                .filter(|s| !s.is_empty());
            let mut links = match p {
                Some(p) if !in_place.is_empty() => collection_links(lib, &p.parts),
                _ => Vec::new(),
            };
            let mut probes = Vec::new();
            let top = p.map(|p| p.parts.top.as_str()).unwrap_or_default();
            let taken = matches!(c.playlists, SharingMode::Take | SharingMode::Both);
            if taken
                && !top.is_empty()
                && let Some(b) = briefs.get(top)
            {
                let name = super::content_sets::playlists_set_name(&b.set.name);
                for (set, (n, others)) in &place {
                    if *n != name
                        || !*others
                        || Some(set.as_str()) == own
                        || links.iter().any(|l| l.playlists == *set)
                    {
                        continue;
                    }
                    let known = crate::lock(probed()).get(set).cloned();
                    let read = known.or_else(|| {
                        let r = probe_read(lib, set, top)?;
                        crate::lock(probed()).insert(set.clone(), r.clone());
                        Some(r)
                    });
                    match read {
                        Some(r) if r.top == top => links.extend(r.links),
                        Some(_) => {}
                        None => probes.push(set.clone()),
                    }
                }
                links.sort_by(|a, b| a.playlists.cmp(&b.playlists).then(a.seen.cmp(&b.seen)));
                links.dedup();
            }
            let ours = p.is_some_and(|p| p.ours);
            let chosen = playlists_choice(c.playlists, own, ours, &links, &in_place);
            probes.sort();
            probes.dedup();
            (c.collection, PlaylistsSync { chosen, probes })
        })
        .collect()
}

/// The playlists links of a collection whose part sets are `p`: those in its Presentations
/// part and in its playlists' set, each once.
pub fn collection_links(
    lib: &MediaLibrary,
    p: &super::content_sets::PartSets,
) -> Vec<super::content_sets::PlaylistsLink> {
    let mut links: Vec<super::content_sets::PlaylistsLink> = [&p.presentations, &p.playlists]
        .into_iter()
        .filter(|s| !s.is_empty())
        .flat_map(|s| super::content_sets::playlists_links(lib, s, &p.top).unwrap_or_default())
        .collect();
    links.sort_by(|a, b| a.playlists.cmp(&b.playlists).then(a.seen.cmp(&b.seen)));
    links.dedup();
    links
}

/// The playlists' set each collection whose playlists are shared settles on
/// ([`playlists_to_sync`]), as the sharing settings in `codex` (`<data>/codex/`) say: for the
/// publish pass, which keeps that one when two are there
/// ([`super::content_publish::PublishInput::playlists`]). Blocking.
pub fn playlists_chosen(lib: &MediaLibrary, codex: &Path) -> BTreeMap<CollectionId, String> {
    let s = load(codex);
    if s.collections
        .iter()
        .all(|c| c.playlists == SharingMode::NotShared)
    {
        return BTreeMap::new();
    }
    playlists_to_sync(lib, &s, &content_parts(codex))
        .into_iter()
        .filter_map(|(c, v)| Some((c, v.chosen?)))
        .collect()
}

/// `PUT /codex/library/sharing`: the settings checked, saved and applied at once (and the
/// bins' sets a pass). The status then. A refusal names the field. Blocking.
pub fn set_sharing(
    sh: &Shared,
    s: LibrarySharingSettings,
) -> Result<LibrarySharing, (String, String)> {
    let s = check(s, &known_collections(sh))?;
    let dir = sh.codex().layout.codex();
    save(&dir, &s).map_err(|e| (String::new(), e))?;
    tracing::info!(enabled = s.enabled, place = ?s.place, shared = s.collections.iter().filter(|c| c.mode != SharingMode::NotShared).count(), "Codex: the campuses settings changed");
    apply_here(sh);
    sh.library().bins_due();
    sh.library().sharing_due();
    Ok(sharing_status(sh))
}

/// `POST /codex/library/pin` (see the module docs): items pinned by hand on the Codex box, or
/// no longer; applied at once (a pin fetches in the background). Items the library doesn't
/// have, recordings and exports (never synced between campuses) are refused, naming the first.
/// Blocking.
pub fn pin(
    sh: &Shared,
    body: &protocol::PinMedia,
) -> Result<protocol::PinnedMedia, (String, String)> {
    let lib = sh.library();
    let srv = lib.server().ok_or_else(|| {
        (
            String::new(),
            lib.problem()
                .unwrap_or_else(|| "this box doesn't host the Codex's media library".into()),
        )
    })?;
    let dir = sh.codex().layout.codex();
    let mut pins = load_pins(&dir);
    for id in &body.items {
        let id = lib.canonical(id);
        if !body.pin {
            pins.remove(&id);
            continue;
        }
        match srv.item(&id) {
            None => {
                return Err((
                    "items".into(),
                    format!("item {id} is not in the media library"),
                ));
            }
            Some(i) if i.kind == "recording" => {
                return Err((
                    "items".into(),
                    format!(
                        "{} is a recording: recordings stay at the campus that made them",
                        i.title
                    ),
                ));
            }
            Some(i) if i.local_only => {
                return Err((
                    "items".into(),
                    format!(
                        "{} is in the library's Exports folder: exports stay at the campus that made them",
                        if i.title.is_empty() {
                            &i.path
                        } else {
                            &i.title
                        }
                    ),
                ));
            }
            Some(_) => {
                pins.insert(id);
            }
        }
    }
    if pins.len() > MAX_HAND_PINS {
        return Err((
            "items".into(),
            format!("at most {MAX_HAND_PINS} files are pinned by hand"),
        ));
    }
    save_pins(&dir, &pins).map_err(|e| (String::new(), e))?;
    let n = pins.len() as u32;
    apply_here(sh);
    lib.sharing_due();
    Ok(protocol::PinnedMedia { pinned: n })
}

/// Why an attach is refused: the answer's code and words.
#[derive(Debug)]
pub enum AttachRefusal {
    /// The library isn't open here, or the set isn't offered (`404`).
    NotFound(String),
    /// The set or the collection is shared already (`409`).
    Conflict(String),
    /// Anything else (`500`).
    Failed(String),
}

const ATTACHED_ALREADY: &str = "that collection from another campus is attached here already";
const SHARED_ALREADY: &str = "that collection is shared already: stop sharing it first";

/// The collection an attach made, removed again (into the collection trash, then for good)
/// when the attach failed after making it: no empty collection is left behind.
async fn forget_new_collection(sh: &Arc<Shared>, c: CollectionId) {
    let w = sh.codex_writer();
    let r = match w
        .delete_collection(sh, c, None, model::ChangeBy::default())
        .await
    {
        Ok(()) => w.purge_collection(sh, c, None).await.map(|_| ()),
        Err(e) => Err(e),
    };
    if let Err(e) = r {
        tracing::warn!(%c, "Codex: the collection made for one from another campus that couldn't be attached stays: {}", e.error.message);
    }
}

/// `POST /codex/library/sharing/attach` (see [`attach_set`] and the module docs): the
/// collection it was attached to. Looked at again while holding the writer, so two attaches
/// of one set at once attach it once; a collection made for it is removed again when the
/// attach fails.
pub async fn attach(
    sh: &Arc<Shared>,
    body: protocol::AttachSharedSet,
) -> Result<CollectionId, AttachRefusal> {
    let lib = sh.library().clone();
    if !lib.is_open() {
        return Err(AttachRefusal::NotFound(
            "this box doesn't host the Codex's media library".into(),
        ));
    }
    if !matches!(body.mode, SharingMode::Take | SharingMode::Both) {
        return Err(AttachRefusal::Conflict(
            "a collection from another campus is taken (`take`) or shared both ways (`both`)"
                .into(),
        ));
    }
    let dir = sh.codex().layout.codex();
    if !load_saved(&dir).enabled {
        return Err(AttachRefusal::Conflict(SYNC_OFF.into()));
    }
    let (l, set) = (lib.clone(), body.set.clone());
    let offer = tokio::task::spawn_blocking(move || offered(&l, &set))
        .await
        .map_err(|e| AttachRefusal::Failed(e.to_string()))?
        .map_err(AttachRefusal::Failed)?
        .ok_or_else(|| {
            AttachRefusal::NotFound(format!(
                "no campus shares {} through the shared place now",
                body.set
            ))
        })?;
    // (Looked at again below, holding the writer: two attaches at once.)
    if Record::load(&dir)
        .collections
        .values()
        .any(|s| *s == body.set)
    {
        return Err(AttachRefusal::Conflict(ATTACHED_ALREADY.into()));
    }
    let collection = match body.collection {
        Some(c) => {
            if sh.codex().collection(c).is_none() {
                return Err(AttachRefusal::NotFound(format!(
                    "collection {c} is not in the Codex"
                )));
            }
            if shared(&load(&dir), c) {
                return Err(AttachRefusal::Conflict(SHARED_ALREADY.into()));
            }
            c
        }
        None => {
            let name: String = offer.name.chars().take(100).collect();
            let created = sh
                .codex_writer()
                .create_collection(
                    sh,
                    protocol::CreateCollection {
                        name: if name.trim().is_empty() {
                            "From another campus".into()
                        } else {
                            name
                        },
                        description: None,
                        color: None,
                        purpose: None,
                        sort_key: None,
                    },
                )
                .await
                .map_err(|e| AttachRefusal::Failed(e.error.message))?;
            created.collection.id
        }
    };
    // This Codex's own documents of the collection kept as they are before it takes the
    // other campus's set (its content is published into the taken set's parts after, then
    // the other side read in: the same document with other content at both waits for a
    // choice, [`super::content_publish`], [`super::content_readback`]).
    if let Some(c) = sh.collection_content(collection) {
        let root = c.root.clone();
        let copied = tokio::task::spawn_blocking(move || {
            super::content_publish::copy_documents(&root, super::content_publish::PRE_ATTACH, true)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()));
        if let Err(e) = copied {
            return Err(AttachRefusal::Failed(format!(
                "keeping a copy of the collection's documents: {e}"
            )));
        }
    }
    let attached = {
        // (No pass of the bins' sets, and no other attach, meanwhile.)
        let _w = sh.codex_writer().exclusive().await;
        let (l, d, set, mode) = (lib.clone(), dir.clone(), body.set.clone(), body.mode);
        tokio::task::spawn_blocking(move || -> Result<(), AttachRefusal> {
            let mut record = Record::load(&d);
            if record.collections.values().any(|s| *s == set) {
                return Err(AttachRefusal::Conflict(ATTACHED_ALREADY.into()));
            }
            let before = load_saved(&d);
            if !before.enabled {
                return Err(AttachRefusal::Conflict(SYNC_OFF.into()));
            }
            if shared(&before, collection) {
                return Err(AttachRefusal::Conflict(SHARED_ALREADY.into()));
            }
            attach_set(&l, &mut record, collection, &set).map_err(AttachRefusal::Failed)?;
            let mut s = before.clone();
            // An existing collection keeps its "keep ready on this box" choice.
            let keep_ready = keep_ready(&s, collection);
            s.collections.retain(|c| c.collection != collection);
            s.collections.push(CollectionSharing {
                collection,
                mode,
                keep_ready,
                playlists: SharingMode::NotShared,
            });
            save(&d, &s).map_err(AttachRefusal::Failed)?;
            if let Err(e) = record.save(&d) {
                // (The settings as they were: the collection isn't shared.)
                let _ = save(&d, &before);
                return Err(AttachRefusal::Failed(e));
            }
            Ok(())
        })
        .await
        .map_err(|e| AttachRefusal::Failed(e.to_string()))
        .and_then(|r| r)
    };
    if let Err(e) = attached {
        if body.collection.is_none() {
            forget_new_collection(sh, collection).await;
        }
        return Err(e);
    }
    tracing::info!(%collection, set = %body.set, name = %offer.name, "Codex: a collection shared by another campus attached");
    let s = sh.clone();
    let _ = tokio::task::spawn_blocking(move || apply_here(&*s)).await;
    lib.sharing_due();
    lib.bins_due();
    Ok(collection)
}

/// The library items a readiness or a fetch is about, and their collection: a playlist's
/// (found in any collection), a collection's playlists' and bins', or the items given.
fn items_asked(
    sh: &Shared,
    playlist: Option<&str>,
    collection: Option<CollectionId>,
    items: &[String],
) -> Result<(BTreeSet<String>, Option<CollectionId>), (String, String)> {
    if let Some(p) = playlist {
        let id: model::PlaylistId = p.parse().map_err(|_| {
            (
                "playlist".to_string(),
                format!("{p:?} is not a playlist id"),
            )
        })?;
        for c in &sh.codex().collections {
            if let Some(content) = sh.collection_content(c.collection.id)
                && content.playlists.contains_key(&id)
            {
                return Ok((
                    super::mirror::playlist_items(&content, id),
                    Some(c.collection.id),
                ));
            }
        }
        return Err(("playlist".into(), format!("no playlist {p} in the Codex")));
    }
    if let Some(c) = collection {
        let content = sh.collection_content(c).ok_or_else(|| {
            (
                "collection".to_string(),
                format!("collection {c} is not in the Codex"),
            )
        })?;
        return Ok((super::mirror::scheduled_items(&content), Some(c)));
    }
    if !items.is_empty() {
        return Ok((items.iter().take(MAX_LISTED).cloned().collect(), None));
    }
    Err((
        "playlist".into(),
        "say a playlist, a collection or the items".into(),
    ))
}

/// `GET /codex/library/ready?playlist=` / `?collection=` (see the module docs): the Codex box,
/// then each show box showing that collection that told the Codex lately. Blocking.
pub fn readiness(
    sh: &Shared,
    playlist: Option<&str>,
    collection: Option<CollectionId>,
) -> Result<protocol::MediaReadiness, (String, String)> {
    let (ids, of) = items_asked(sh, playlist, collection, &[])?;
    let mut out = protocol::MediaReadiness {
        items: ids.len() as u32,
        boxes: Vec::new(),
    };
    out.boxes.push(host_readiness(
        sh.library(),
        &sh.auth().identity().name,
        &ids,
    ));
    let link = sh.codex_link();
    for (fp, m, at, name) in reports_of(link.box_media(), &online_boxes(link), of) {
        let as_of = crate::auth::rfc3339(at, true);
        out.boxes.push(box_readiness(&name, &fp, &as_of, &m, &ids));
    }
    Ok(out)
}

/// A show box's last report: fingerprint, report, when, name ([`super::link::Link::box_media`]).
type Report = (String, BoxMedia, std::time::SystemTime, String);

/// The show boxes heard from in the last [`super::link::MIRROR_TTL`] (online), by fingerprint.
fn online_boxes(link: &super::link::Link) -> BTreeSet<String> {
    link.mirror_boxes()
        .into_iter()
        .filter(|(_, b)| b.at.elapsed() < super::link::MIRROR_TTL)
        .map(|(f, _)| f)
        .collect()
}

/// The reports of the boxes online (`online`) showing collection `of` (any: `None`): a box
/// gone quiet isn't counted, nor asked to fetch.
fn reports_of(
    all: Vec<Report>,
    online: &BTreeSet<String>,
    of: Option<CollectionId>,
) -> Vec<Report> {
    all.into_iter()
        .filter(|(fp, m, _, _)| online.contains(fp) && (of.is_none() || m.collection == of))
        .collect()
}

/// `POST /codex/library/fetch` (see the module docs): on the Codex box, the items here only
/// as entries fetched (IDN's `fetch`); each show box showing their collection (any, for items
/// given) that lacks some is asked to copy those now. Blocking.
pub fn fetch(
    sh: &Shared,
    body: &protocol::FetchMedia,
) -> Result<protocol::FetchStarted, (String, String)> {
    let (ids, of) = items_asked(sh, body.playlist.as_deref(), body.collection, &body.items)?;
    let fetching = fetch_here(sh.library(), &ids).map_err(|e| (String::new(), e))?;
    let mut boxes = 0;
    let link = sh.codex_link();
    for (fp, m, _, _) in reports_of(link.box_media(), &online_boxes(link), of) {
        let local: BTreeSet<&str> = m.local.iter().map(String::as_str).collect();
        let lacking: Vec<String> = ids
            .iter()
            .filter(|id| !local.contains(id.as_str()))
            .cloned()
            .collect();
        if !lacking.is_empty() {
            link.fetch_now(&fp, &lacking);
            boxes += 1;
        }
    }
    Ok(protocol::FetchStarted { fetching, boxes })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A collection's playlists pair only with a set its links name and the place holds,
    /// never one found by its name: two collections with the same name in one place each
    /// take their own counterpart's set, or none. Both ways, the earliest linked of its own
    /// and the other campuses' (then the lowest id): the set every campus settles on, even
    /// one that hasn't learnt the other's link, so a set that would lose is never sent.
    #[test]
    fn the_playlists_set_synced_is_the_collections_own_counterpart() {
        use crate::content_sets::PlaylistsLink;
        use SharingMode::*;
        let (own, low, high, stranger) = ("5555", "1111", "9999", "0000");
        let place: BTreeSet<String> = [low, high, stranger, own]
            .into_iter()
            .map(str::to_string)
            .collect();
        let link = |p: &str, seen: &[&str]| PlaylistsLink {
            playlists: p.into(),
            seen: seen.iter().map(|x| x.to_string()).collect(),
        };
        let first = |v: &[&str]| -> Vec<PlaylistsLink> { v.iter().map(|x| link(x, &[])).collect() };
        // Published: its own only, whatever is linked.
        assert_eq!(
            playlists_choice(Publish, Some(own), true, &first(&[low]), &place),
            Some(own.into())
        );
        // Taken: the linked set in the place (the lowest of several made apart), never its own,
        // never a stranger's set with the same name (unlinked).
        assert_eq!(
            playlists_choice(Take, Some(own), true, &first(&[own, high, low]), &place),
            Some(low.into())
        );
        assert_eq!(
            playlists_choice(Take, Some(own), true, &first(&[own]), &place),
            None
        );
        assert_eq!(playlists_choice(Take, None, false, &[], &place), None);
        // Taken, the other campus's set kept already (not this Codex's): still that one.
        assert_eq!(
            playlists_choice(Take, Some(high), false, &first(&[high]), &place),
            Some(high.into())
        );
        // A link to a set the place doesn't hold (never published, or retired) is passed by.
        assert_eq!(
            playlists_choice(Take, Some(own), true, &first(&["2222", high]), &place),
            Some(high.into())
        );
        // Both ways, links made apart: the lower of its own and the linked one.
        assert_eq!(
            playlists_choice(Both, Some(own), true, &first(&[own, low]), &place),
            Some(low.into())
        );
        assert_eq!(
            playlists_choice(Both, Some(own), true, &first(&[own, high]), &place),
            Some(own.into())
        );
        assert_eq!(
            playlists_choice(Both, Some(own), true, &[], &place),
            Some(own.into())
        );
        assert_eq!(
            playlists_choice(Both, None, false, &first(&[high]), &place),
            Some(high.into())
        );
        assert_eq!(
            playlists_choice(NotShared, Some(own), true, &first(&[low]), &place),
            None
        );
        // Both ways, its own linked after the other campus's (it had seen that one): the other
        // campus's, though its id is higher; and the same at the other campus, which only
        // knows its own link (it never learnt this one's).
        let here = [link(high, &[]), link(low, &[high])];
        assert_eq!(
            playlists_choice(Both, Some(low), true, &here, &place),
            Some(high.into())
        );
        assert_eq!(
            playlists_choice(Both, Some(high), true, &[link(high, &[])], &place),
            Some(high.into())
        );
        // Each linked having seen the other (can't be, but a loop): the lowest id.
        let looped = [link(high, &[own]), link(own, &[high])];
        assert_eq!(
            playlists_choice(Both, Some(own), true, &looped, &place),
            Some(own.into())
        );
        // Two collections with one name, each with its own links: each pairs with its own.
        let (a_links, b_links) = (first(&[own, high]), first(&["7777", low]));
        let place2: BTreeSet<String> = place.iter().cloned().chain(["7777".into()]).collect();
        assert_eq!(
            playlists_choice(Take, Some(own), true, &a_links, &place2),
            Some(high.into())
        );
        assert_eq!(
            playlists_choice(Take, Some("7777"), true, &b_links, &place2),
            Some(low.into())
        );
    }

    #[test]
    fn a_set_is_offered_once_its_name_is_there() {
        let named = json!({"set": "0a1b2c3d4e5f6a7b", "name": "Example Collection"});
        assert_eq!(offered_name(&named).as_deref(), Some("Example Collection"));
        for x in [
            json!({"set": "0a1b2c3d4e5f6a7b"}),
            json!({"set": "0a1b2c3d4e5f6a7b", "name": null}),
            json!({"set": "0a1b2c3d4e5f6a7b", "name": "  "}),
            json!({"set": "0a1b2c3d4e5f6a7b", "name": "0a1b2c3d4e5f6a7b"}),
        ] {
            assert_eq!(offered_name(&x), None, "{x}");
        }
    }

    #[test]
    fn settings_are_checked_and_tidied() {
        let (a, b) = (CollectionId::new(), CollectionId::new());
        let known: BTreeSet<CollectionId> = [a, b].into_iter().collect();
        let dir = std::env::temp_dir().join(format!("vesper-campuses-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = LibrarySharingSettings {
            enabled: true,
            place: SharedPlace::Folder {
                path: format!(" {} ", dir.display()),
            },
            campus_name: "  North  ".into(),
            keep_files: KeepFiles::PinnedOrUsed,
            sync_max_mb: 0,
            collections: vec![
                CollectionSharing {
                    collection: a,
                    mode: SharingMode::Take,
                    keep_ready: true,
                    playlists: SharingMode::NotShared,
                },
                CollectionSharing {
                    collection: b,
                    mode: SharingMode::NotShared,
                    keep_ready: true,
                    playlists: SharingMode::NotShared,
                },
                CollectionSharing {
                    collection: a,
                    mode: SharingMode::Both,
                    keep_ready: false,
                    playlists: SharingMode::NotShared,
                },
            ],
            accept_deletes_everywhere: false,
        };
        let s = check(s, &known).unwrap();
        assert!(!s.accept_deletes_everywhere);
        assert_eq!(s.campus_name, "North");
        assert_eq!(
            s.place,
            SharedPlace::Folder {
                path: dir.display().to_string()
            }
        );
        // The last entry of a wins; b's is the default and left out.
        assert_eq!(s.collections.len(), 1);
        assert_eq!(mode_of(&s, a), SharingMode::Both);
        assert!(!keep_ready(&s, a) && keep_ready(&s, b) && !shared(&s, b));
        // A place that isn't a folder: refused, saying which field.
        let bad = LibrarySharingSettings {
            place: SharedPlace::Folder {
                path: dir.join("missing").display().to_string(),
            },
            ..LibrarySharingSettings::default()
        };
        assert_eq!(check(bad, &known).unwrap_err().0, "place");
        let rel = LibrarySharingSettings {
            place: SharedPlace::Folder {
                path: "relative/place".into(),
            },
            ..LibrarySharingSettings::default()
        };
        assert_eq!(check(rel, &known).unwrap_err().0, "place");
        // A collection deleted meanwhile (a client sends back what it read): left out, the
        // rest saved.
        let gone = CollectionId::new();
        let with_gone = LibrarySharingSettings {
            collections: vec![
                CollectionSharing {
                    collection: gone,
                    mode: SharingMode::Publish,
                    keep_ready: true,
                    playlists: SharingMode::NotShared,
                },
                CollectionSharing {
                    collection: b,
                    mode: SharingMode::Take,
                    keep_ready: true,
                    playlists: SharingMode::NotShared,
                },
            ],
            ..LibrarySharingSettings::default()
        };
        let tidied = check(with_gone.clone(), &known).unwrap();
        assert_eq!(tidied.collections.len(), 1, "{:?}", tidied.collections);
        assert_eq!(mode_of(&tidied, b), SharingMode::Take);
        assert!(!shared(&tidied, gone));
        // Read from the file the same way (`GET`, applying).
        let read = known_only(with_gone, &known);
        assert_eq!(read.collections.len(), 1);
        assert!(!shared(&read, gone) && shared(&read, b));
        // Only the playlists shared: the entry is kept (the collection itself not shared).
        let lists_only = LibrarySharingSettings {
            collections: vec![CollectionSharing {
                collection: a,
                mode: SharingMode::NotShared,
                keep_ready: true,
                playlists: SharingMode::Both,
            }],
            ..LibrarySharingSettings::default()
        };
        let kept = check(lists_only, &known).unwrap();
        assert_eq!(kept.collections.len(), 1, "{:?}", kept.collections);
        assert_eq!(kept.collections[0].playlists, SharingMode::Both);
        assert!(!shared(&kept, a));
        // The size limit: 1 GB by default (also when an older file lacks it), 0 none, at most
        // IDN's most.
        assert_eq!(LibrarySharingSettings::default().sync_max_mb, 1024);
        let old: LibrarySharingSettings = serde_json::from_str(r#"{"campusName": "x"}"#).unwrap();
        assert_eq!(old.sync_max_mb, 1024);
        assert_eq!(s.sync_max_mb, 0);
        let big = LibrarySharingSettings {
            sync_max_mb: protocol::SYNC_MAX_MB_MOST + 1,
            ..LibrarySharingSettings::default()
        };
        assert_eq!(check(big, &known).unwrap_err().0, "syncMaxMb");
        // Saved and read back.
        save(&dir, &s).unwrap();
        assert_eq!(load(&dir), s);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn counts_and_names_read_either_form() {
        assert_eq!(count(&json!(3)), 3);
        assert_eq!(count(&json!(["a", "b"])), 2);
        assert_eq!(count(&json!({"a": 1})), 1);
        assert_eq!(count(&Value::Null), 0);
        assert!(
            there(&json!(true)) && there(&json!("folder /x")) && there(&json!({"kind": "folder"}))
        );
        assert!(!there(&json!(false)) && !there(&Value::Null) && !there(&json!("")));
        assert_eq!(
            campus_names(&json!([{"id": "c1", "name": "North"}, {"id": "c2"}, "South"])),
            vec!["North", "c2", "South"]
        );
        assert_eq!(
            problems_of(&json!([{"id": "i1", "why": "no room"}, "place away"])),
            vec!["i1: no room", "place away"]
        );
    }

    #[test]
    fn a_box_report_counts_the_items_asked_about() {
        let m = BoxMedia {
            collection: None,
            local: vec!["a".into(), "b".into()],
            fetching: vec![("c".into(), 10, 40)],
            failed: vec![("d".into(), "no room".into())],
            pinned: 4,
            bytes_used: 100,
            cap: 1000,
        };
        let ids: BTreeSet<String> = ["a", "c", "d", "e"].iter().map(|s| s.to_string()).collect();
        let r = box_readiness("Lobby", "fp", "now", &m, &ids);
        assert_eq!(r.too_big, 0, "show boxes don't say it");
        assert_eq!((r.local, r.fetching, r.not_local), (1, 1, 1));
        assert_eq!((r.fetching_done, r.fetching_total), (10, 40));
        assert_eq!(r.failed[0].why, "no room");
        assert_eq!(r.not_ready, vec!["c", "d", "e"]);
        assert_eq!((r.pinned, r.cap_bytes), (4, 1000));
        assert_ne!(m.digest(), BoxMedia::default().digest());
    }

    /// A library in a fresh folder holding synthetic files `files` (path, words): its folder,
    /// the library and the files' item ids, in order.
    fn open_library(
        tag: &str,
        files: &[&str],
    ) -> (std::path::PathBuf, Arc<MediaLibrary>, Vec<String>) {
        let dir =
            std::env::temp_dir().join(format!("vesper-campuses-{tag}-{}", uuid::Uuid::new_v4()));
        for (i, f) in files.iter().enumerate() {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("synthetic picture {tag} {i} ").repeat(40)).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        let srv = lib.server().unwrap();
        let ids = wait("the files are items", Duration::from_secs(30), || {
            let found: Vec<String> = files.iter().filter_map(|f| srv.id_of(f)).collect();
            (found.len() == files.len()).then_some(found)
        });
        (dir, lib, ids)
    }

    /// Waits up to `most` for `f` to give something (panics saying `what` otherwise).
    fn wait<T>(what: &str, most: Duration, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = std::time::Instant::now() + most;
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    #[test]
    fn campus_sync_off_shares_nothing_and_keeps_the_rest() {
        let c = CollectionId::new();
        let mut s = settings(Path::new("/mnt/share"), "North", c, SharingMode::Both);
        s.keep_files = KeepFiles::PinnedOrUsed;
        s.collections[0].keep_ready = false;
        assert_eq!(in_force(s.clone()), s);
        s.enabled = false;
        let f = in_force(s.clone());
        assert_eq!(f.place, SharedPlace::None);
        assert!(!shared(&f, c));
        assert!(!keep_ready(&f, c));
        assert_eq!(f.keep_files, KeepFiles::PinnedOrUsed);
        assert!(!LibrarySharingSettings::default().enabled);
    }

    fn settings(
        place: &Path,
        name: &str,
        c: CollectionId,
        mode: SharingMode,
    ) -> LibrarySharingSettings {
        LibrarySharingSettings {
            enabled: true,
            place: SharedPlace::Folder {
                path: place.display().to_string(),
            },
            campus_name: name.into(),
            collections: vec![CollectionSharing {
                collection: c,
                mode,
                keep_ready: true,
                playlists: SharingMode::NotShared,
            }],
            ..LibrarySharingSettings::default()
        }
    }

    /// Two campuses' libraries in one process sharing a folder (the host's own sync calls,
    /// Beta68): A publishes a collection's set; B is offered it, takes it, and gets its items
    /// with the same ids; a file in A's `Exports/` in that set never reaches B (IDN hasn't
    /// lab-checked this one); on-demand, the campus's name and the pins are what was applied;
    /// stopped, the set is no longer synced.
    #[test]
    fn two_campuses_share_a_set_and_exports_stay_home() {
        const SYNC: Duration = Duration::from_secs(150);
        let place =
            std::env::temp_dir().join(format!("vesper-campuses-place-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&place).unwrap();
        let (dir_a, lib_a, a_ids) = open_library(
            "north",
            &["Still one.png", "Still two.png", "Exports/Mix one.png"],
        );
        let (dir_b, lib_b, _) = open_library("south", &["Own.png"]);
        let (srv_a, srv_b) = (lib_a.server().unwrap(), lib_b.server().unwrap());
        let (one, two, export) = (a_ids[0].clone(), a_ids[1].clone(), a_ids[2].clone());
        assert!(
            srv_a.item(&export).unwrap().local_only,
            "an export is local_only"
        );
        assert!(!srv_a.item(&one).unwrap().local_only);

        // A: a collection's top-level set holding a still and the export, published.
        let set = lib_a
            .local_request(json!({"op": "set_make", "name": "Sunday", "holder": HOLDER}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        srv_a
            .local(&json!({"op": "set_items", "id": set, "how": "set", "ids": [one, export]}))
            .unwrap();
        let (ca, cb) = (CollectionId::new(), CollectionId::new());
        let sa = settings(&place, "North", ca, SharingMode::Publish);
        let sets_a: BTreeMap<CollectionId, String> = [(ca, set.clone())].into_iter().collect();
        let pins: BTreeSet<String> = [one.clone()].into_iter().collect();
        let hand: BTreeSet<String> = [two.clone()].into_iter().collect();
        apply(
            &lib_a,
            &sa,
            &sets_a,
            &BTreeMap::new(),
            "Box A",
            &pins,
            &hand,
        );
        assert!(
            crate::lock(&lib_a.sharing).problems.is_empty(),
            "{:?}",
            crate::lock(&lib_a.sharing).problems
        );
        let st = srv_a.sync_status();
        assert_eq!(st["on_demand"], false, "{st}");
        assert!(sets_synced(&lib_a).contains(&set), "{st}");
        // Pins set while a place is named: the holder's count; the items pinned by hand
        // under their own holder.
        assert_eq!(
            srv_a
                .pins(HOLDER, "add", &[], &[], &BTreeMap::new())
                .unwrap(),
            1
        );
        assert_eq!(
            srv_a
                .pins(HAND_HOLDER, "add", &[], &[], &BTreeMap::new())
                .unwrap(),
            1
        );
        let record_a = Record {
            collections: sets_a.clone(),
            ..Record::default()
        };
        let status_a = wait("A's status says the set is shared", SYNC, || {
            let s = status(&lib_a, &sa, &record_a, &BTreeMap::new());
            (s.connected
                && s.shared.iter().any(|x| {
                    x.set == set && x.collection == Some(ca) && x.mode == SharingMode::Publish
                }))
            .then_some(s)
        });
        assert!(status_a.problem.is_none(), "{status_a:?}");

        // B: offered A's set by name and campus, then takes it into its collection.
        let sb0 = LibrarySharingSettings {
            place: SharedPlace::Folder {
                path: place.display().to_string(),
            },
            campus_name: "South".into(),
            keep_files: KeepFiles::PinnedOrUsed,
            ..LibrarySharingSettings::default()
        };
        apply(
            &lib_b,
            &sb0,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "Box B",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert_eq!(
            srv_b.sync_status()["on_demand"],
            true,
            "{}",
            srv_b.sync_status()
        );
        let offer = wait("B is offered A's set", SYNC, || {
            offered(&lib_b, &set).ok().flatten()
        });
        assert_eq!(
            (offer.name.as_str(), offer.campuses),
            ("Sunday", 1),
            "{offer:?}"
        );
        let listed = status(&lib_b, &sb0, &Record::default(), &BTreeMap::new());
        assert!(listed.available.iter().any(|a| a.set == set), "{listed:?}");
        let sb = LibrarySharingSettings {
            keep_files: KeepFiles::All,
            ..settings(&place, "South", cb, SharingMode::Take)
        };
        let sets_b: BTreeMap<CollectionId, String> = [(cb, set.clone())].into_iter().collect();
        apply(
            &lib_b,
            &sb,
            &sets_b,
            &BTreeMap::new(),
            "Box B",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert!(
            crate::lock(&lib_b.sharing).problems.is_empty(),
            "{:?}",
            crate::lock(&lib_b.sharing).problems
        );
        assert_eq!(srv_b.sync_status()["on_demand"], false);
        wait(
            "A's still reaches B with its id, its file too",
            SYNC,
            || srv_b.item(&one).filter(|i| !i.away).map(|_| ()),
        );
        // The export stays at North, whatever set holds it; the still not in the set too.
        std::thread::sleep(Duration::from_secs(20));
        assert!(
            srv_b.item(&export).is_none(),
            "an export reached another campus: {:?}",
            srv_b.item(&export)
        );
        assert!(
            srv_b.item(&two).is_none(),
            "an item in no shared set reached B"
        );
        let record_b = Record {
            collections: sets_b.clone(),
            ..Record::default()
        };
        let sh = status(&lib_b, &sb, &record_b, &BTreeMap::new());
        let x = sh
            .shared
            .iter()
            .find(|x| x.set == set)
            .expect("shared on B");
        assert_eq!((x.collection, x.mode), (Some(cb), SharingMode::Take));
        assert!(x.campuses.iter().any(|c| c == "North"), "{sh:?}");
        assert!(
            sh.available.iter().all(|a| a.set != set),
            "taken, no longer offered: {sh:?}"
        );
        let r = host_readiness(
            &lib_b,
            "Box B",
            &[one.clone(), two.clone()].into_iter().collect(),
        );
        assert_eq!((r.local, r.not_local, r.codex), (1, 1, true), "{r:?}");
        assert_eq!(
            fetch_here(&lib_b, &[one.clone()].into_iter().collect()).unwrap(),
            0,
            "here already"
        );

        // Deletes stay local (Beta70): both campuses sync the set that way, and the still
        // deleted at North stays at South.
        for (who, srv) in [("A", &srv_a), ("B", &srv_b)] {
            let st = srv.sync_status();
            let x = st["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["set"].as_str() == Some(set.as_str()))
                .unwrap_or_else(|| panic!("{who} syncs the set: {st}"));
            assert_eq!(x["deletes"], "local", "{who}: {st}");
        }
        srv_a.delete(&one, "probe", None).expect("deleted at North");
        assert!(srv_a.item(&one).is_none(), "gone at North");
        std::thread::sleep(Duration::from_secs(20));
        assert!(
            srv_b.item(&one).is_some_and(|i| !i.away),
            "a delete at North deleted at South: {:?}",
            srv_b.item(&one)
        );

        // Stopped at B: no longer synced there; its items stay.
        let off = LibrarySharingSettings {
            collections: Vec::new(),
            ..sb.clone()
        };
        apply(
            &lib_b,
            &off,
            &sets_b,
            &BTreeMap::new(),
            "Box B",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert!(!sets_synced(&lib_b).contains(&set));
        assert!(srv_b.item(&one).is_some());

        lib_a.stop();
        lib_b.stop();
        for d in [dir_a, dir_b, place] {
            std::fs::remove_dir_all(&d).ok();
        }
    }

    /// "Media ready" and "Fetch now" count only the show boxes online (heard from in the last
    /// few minutes) that show the collection asked about (any, when none is).
    #[test]
    fn readiness_counts_only_boxes_online_showing_the_collection() {
        let (c, other) = (CollectionId::new(), CollectionId::new());
        let report = |fp: &str, col: CollectionId| -> Report {
            (
                fp.to_string(),
                BoxMedia {
                    collection: Some(col),
                    ..BoxMedia::default()
                },
                std::time::SystemTime::now(),
                format!("Box {fp}"),
            )
        };
        let all = vec![
            report("lobby", c),
            report("quiet", c),
            report("chapel", other),
        ];
        let online: BTreeSet<String> = ["lobby", "chapel"].iter().map(|s| s.to_string()).collect();
        let fps = |v: Vec<Report>| v.into_iter().map(|x| x.0).collect::<Vec<_>>();
        assert_eq!(
            fps(reports_of(all.clone(), &online, Some(c))),
            vec!["lobby"]
        );
        assert_eq!(fps(reports_of(all, &online, None)), vec!["lobby", "chapel"]);
    }

    /// "Accept deletes made everywhere at other campuses" reaches every set Vesper syncs:
    /// accepted by default, refused when off (IDN's `sync {set, everywhere}`), the set's mode
    /// and local deletes kept.
    #[test]
    fn deletes_made_everywhere_elsewhere_are_refused_when_the_setting_is_off() {
        let place =
            std::env::temp_dir().join(format!("vesper-campuses-place-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&place).unwrap();
        let (dir, lib, _) = open_library("refuse", &["Still.png"]);
        let srv = lib.server().unwrap();
        let set = lib
            .local_request(json!({"op": "set_make", "name": "Sunday", "holder": HOLDER}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let c = CollectionId::new();
        let sets: BTreeMap<CollectionId, String> = [(c, set.clone())].into_iter().collect();
        let everywhere = |srv: &idn_library::server::LibraryServer| {
            srv.sync_status()["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["set"].as_str() == Some(set.as_str()))
                .map(|x| x["everywhere"].as_str().unwrap_or("accept").to_string())
        };
        // On by default: a newly synced set accepts them.
        let mut s = settings(&place, "North", c, SharingMode::Both);
        assert!(s.accept_deletes_everywhere);
        apply(
            &lib,
            &s,
            &sets,
            &BTreeMap::new(),
            "Box",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert_eq!(everywhere(&srv).as_deref(), Some("accept"));
        // Off: every set Vesper syncs refuses them.
        s.accept_deletes_everywhere = false;
        apply(
            &lib,
            &s,
            &sets,
            &BTreeMap::new(),
            "Box",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert!(
            crate::lock(&lib.sharing).problems.is_empty(),
            "{:?}",
            crate::lock(&lib.sharing).problems
        );
        assert_eq!(everywhere(&srv).as_deref(), Some("refuse"));
        let st = srv.sync_status();
        let x = st["sets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["set"].as_str() == Some(set.as_str()))
            .cloned()
            .unwrap();
        assert_eq!(x["mode"], "both", "the mode stays: {x}");
        assert_eq!(x["deletes"], "local", "deletes stay local: {x}");
        // On again.
        s.accept_deletes_everywhere = true;
        apply(
            &lib,
            &s,
            &sets,
            &BTreeMap::new(),
            "Box",
            &BTreeSet::new(),
            &BTreeSet::new(),
        );
        assert_eq!(everywhere(&srv).as_deref(), Some("accept"));
        drop(srv);
        lib.stop();
        for d in [dir, place] {
            std::fs::remove_dir_all(&d).ok();
        }
    }

    /// A library closed and opened again on this box is given everything again (what was
    /// given is forgotten when it closes and opens, whatever address the new one has); kept-
    /// ready media past what one holder may pin are said, and the items pinned by hand are
    /// pinned all the same (their own holder).
    #[test]
    fn a_library_opened_again_is_given_everything_again() {
        const SYNC: Duration = Duration::from_secs(60);
        let place =
            std::env::temp_dir().join(format!("vesper-campuses-place-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&place).unwrap();
        let (dir, lib, ids) = open_library("again", &["Still.png"]);
        let s = LibrarySharingSettings {
            place: SharedPlace::Folder {
                path: place.display().to_string(),
            },
            campus_name: "North".into(),
            ..LibrarySharingSettings::default()
        };
        let hand: BTreeSet<String> = ids.iter().cloned().collect();
        let too_many: BTreeSet<String> = (0..=MAX_PINS).map(|i| format!("{i:016x}")).collect();
        apply(
            &lib,
            &s,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "Box",
            &too_many,
            &hand,
        );
        let problems = crate::lock(&lib.sharing).problems.clone();
        assert!(
            problems
                .iter()
                .any(|p| p.contains("more than the media library keeps ready")),
            "{problems:?}"
        );
        let srv = lib.server().unwrap();
        assert_eq!(
            srv.pins(HAND_HOLDER, "add", &[], &[], &BTreeMap::new())
                .unwrap(),
            1,
            "pinned by hand however much is kept ready"
        );
        wait("the place is given", SYNC, || {
            there(&srv.sync_status()["place"]).then_some(())
        });
        assert!(crate::lock(&lib.sharing).has_given());
        drop(srv);

        lib.close();
        assert!(
            !crate::lock(&lib.sharing).has_given(),
            "closed: nothing given any more"
        );
        lib.ensure_open(&dir);
        let srv = lib.server().expect("the library opens again");
        assert!(
            !crate::lock(&lib.sharing).has_given(),
            "opened again: given nothing yet"
        );
        apply(
            &lib,
            &s,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "Box",
            &BTreeSet::new(),
            &hand,
        );
        assert!(crate::lock(&lib.sharing).has_given());
        wait("the library opened again has the place too", SYNC, || {
            there(&srv.sync_status()["place"]).then_some(())
        });
        drop(srv);
        lib.stop();
        for d in [dir, place] {
            std::fs::remove_dir_all(&d).ok();
        }
    }
}

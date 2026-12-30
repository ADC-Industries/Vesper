//! The media library in the cloud (`docs/CLOUD-LIBRARY-PLAN.md`): one switch, off by default,
//! for a server with a small disk. IDN's archive (`idn_library::archive`) moves the bytes and
//! checks them; this module says what and when.
//!
//! - **Sent**: every file, five minutes after it came in or changed (IDN's rule). Nothing during
//!   a service, a recording or a stream ([`crate::Server::nothing_sent`]).
//! - **Stays here**: the media of the playlists [`super::keep`] puts first, all media bins, in
//!   every collection; fonts; what is live or open (held); files of media used in the last 14
//!   days; what someone asked for lately; files under 1 MB.
//! - **Goes** only while the disk has less free than asked for: files in both places that needn't
//!   stay, the longest unused first, as many as it takes. IDN's own rule for that leaves every
//!   item a program marks as in use, which is each one a document names ([`super::storage`]), so
//!   it would free next to nothing: it is off, and each file is asked for by itself, with every
//!   check IDN makes before it removes one.
//! - **Comes back**: what someone asked for ([`Keeper::ask`]: a cue, an opened playlist), then
//!   what stays here.
//!
//! The setting is `<data>/codex/cloud-library.json`: which storage location, no sign-in. It goes
//! along in the encrypted exports, so a server that takes a lost one's place finds its files.

use crate::Shared;
use crate::disk::DiskSpace;
use idn_library::Item;
use idn_library::archive::{ArchiveSettings, Hold};
use idn_library::server::LibraryServer;
use model::{AssetLocation, CodexKeep};
use protocol::{
    ApiError, CLOUD_LIBRARY_FREE_GB, CloudLibrary, CloudLibraryFiles, CloudLibraryMoving,
    CloudLibraryPut, CloudLibraryState as State, ErrorCode, StorageState,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// The setting's file in `<data>/codex/` (and in an export's).
pub const FILE: &str = "cloud-library.json";
/// The folder in the storage location.
const FOLDER: &str = "Vesper media library";
/// A file is sent this long after it came in or changed (minutes).
const COPY_AFTER_MIN: u32 = 5;
/// Smaller files stay.
const MIN_BYTES: u64 = 1 << 20;
/// What is used now is looked at this often...
const TICK: Duration = Duration::from_secs(1);
/// ...and everything else this often, or at once when someone asks for a file.
const LOOK: Duration = Duration::from_secs(5);
/// A file that didn't come back or go is tried again after this.
const AGAIN: Duration = Duration::from_secs(600);
/// A file someone asked for stays at least this long.
const ASKED: Duration = Duration::from_secs(24 * 3600);
/// The most files asked back, or sent off, at one look.
const AT_ONCE: usize = 200;
/// The most files whose turn IDN is told.
const ORDER: usize = 1000;
/// Left free when everything comes back.
const SPARE: u64 = 2 * GB;
/// A GB, as the setting counts it.
const GB: u64 = 1_000_000_000;

/// Whether a file that failed with `code` can't come back at all.
pub(crate) fn lost(code: &str) -> bool {
    matches!(code, "copy_missing" | "copy_differs")
}

/// The setting as it is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(default)]
    state: State,
    #[serde(default)]
    location: String,
    #[serde(default)]
    keep_free_gb: u32,
    #[serde(default)]
    recordings: bool,
    /// It came with another server's backup, and nobody has said yet that this one takes its
    /// place.
    #[serde(default)]
    restored: bool,
}

/// What the library in the cloud needs between two looks.
#[derive(Default)]
struct Inner {
    saved: Option<Saved>,
    /// The library and the setting IDN was last given.
    applied: Option<(Weak<LibraryServer>, Saved)>,
    /// What IDN refused of the setting.
    refused: Option<String>,
    /// Uploads were last told to wait, or not.
    paused: Option<bool>,
    /// The files used now, held in their place.
    holds: HashMap<String, Hold>,
    /// When each file was last asked back or sent off.
    tried: HashMap<String, Instant>,
    /// Files on their way off this disk, with their bytes.
    going: HashMap<String, u64>,
    /// The order IDN was last given.
    order: Vec<String>,
    looked: Option<Instant>,
    /// Nothing more can go, and the disk still has less free than asked for.
    short: bool,
    /// How many copies couldn't be deleted when it was turned off.
    kept_copies: usize,
}

/// The library in the cloud, on the server that has the library
/// ([`super::library::MediaLibrary::cloud`]).
#[derive(Default)]
pub struct Keeper {
    inner: Mutex<Inner>,
    /// What people asked for, the newest first, and when.
    asked: Mutex<Vec<(String, Instant)>>,
    wake: tokio::sync::Notify,
    /// A file someone needs now is on its way back.
    needed: AtomicBool,
    /// The copies are being deleted.
    deleting: AtomicBool,
}

impl Keeper {
    /// Someone needs the files of items `ids` now: they come back before the others, those
    /// asked for last first. Answers at once.
    pub(crate) fn ask(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut a = crate::lock(&self.asked);
        a.retain(|(id, at)| !ids.contains(id) && at.elapsed() < ASKED);
        a.splice(0..0, ids.iter().map(|id| (id.clone(), now)));
        a.truncate(ORDER);
        drop(a);
        self.needed.store(true, Ordering::Relaxed);
        self.wake.notify_one();
    }

    /// Item `id` was asked for lately.
    pub(crate) fn asked(&self, id: &str) -> bool {
        (crate::lock(&self.asked).iter()).any(|(a, at)| a == id && at.elapsed() < ASKED)
    }

    /// A file someone needs now is on its way back: transfers aren't paused for a service
    /// meanwhile.
    pub fn needed(&self) -> bool {
        self.needed.load(Ordering::Relaxed)
    }

    /// Whether the library is kept in the cloud (files may be only there).
    pub fn active(&self) -> bool {
        (crate::lock(&self.inner).saved.as_ref()).is_some_and(|s| s.state != State::Off)
    }
}

/// Looks after the library in the cloud until the server stops.
pub async fn run(sh: Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    loop {
        let mut woken = false;
        tokio::select! {
            _ = sh.library().cloud.wake.notified() => woken = true,
            _ = tokio::time::sleep(TICK) => {}
            _ = stop.wait_for(|s| *s) => break,
        }
        let s = sh.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || look(&s, woken)).await {
            tracing::warn!("the media library in the cloud: {e}");
        }
    }
    // (The holds go before the library closes.)
    crate::lock(&sh.library().cloud.inner).holds.clear();
}

fn file(sh: &Shared) -> PathBuf {
    sh.codex().layout.codex().join(FILE)
}

fn load(path: &Path) -> Saved {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            tracing::error!("{}: {e}", path.display());
            Saved::default()
        }),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::error!("{}: {e}", path.display());
            }
            Saved::default()
        }
    }
}

impl Inner {
    fn saved(&mut self, sh: &Shared) -> Saved {
        self.saved.get_or_insert_with(|| load(&file(sh))).clone()
    }

    fn save(&mut self, sh: &Shared, s: Saved) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(&s).unwrap_or_default();
        crate::store::write_atomic(&file(sh), &bytes).map_err(|e| {
            ApiError::new(ErrorCode::Internal, format!("keeping the setting: {e:#}"))
        })?;
        self.saved = Some(s);
        Ok(())
    }

    /// Gives IDN the setting when it or the library changed. Whether the library has its place
    /// in the cloud now.
    fn apply(&mut self, sh: &Shared, server: &Arc<LibraryServer>, s: &Saved) -> bool {
        let same = (self.applied.as_ref())
            .is_some_and(|(l, a)| a == s && std::ptr::eq(l.as_ptr(), Arc::as_ptr(server)));
        if same {
            return self.refused.is_none() && s.state != State::Off;
        }
        self.applied = Some((Arc::downgrade(server), s.clone()));
        self.refused = None;
        self.paused = None;
        self.order.clear();
        self.going.clear();
        self.holds.clear();
        if s.state == State::Off {
            server.clear_archive();
            return false;
        }
        if let Err(e) = server.set_archive(archive_settings(s), &sh.site().storages()) {
            tracing::warn!("the media library in the cloud: {e}");
            self.refused = Some(e);
        }
        self.refused.is_none()
    }

    /// `id` may be asked for again.
    fn due(&self, id: &str, asked: Option<&Instant>) -> bool {
        self.tried
            .get(id)
            .is_none_or(|t| t.elapsed() >= AGAIN || asked.is_some_and(|a| a > t))
    }
}

fn archive_settings(s: &Saved) -> ArchiveSettings {
    let mut a = ArchiveSettings {
        location: s.location.clone(),
        folder: FOLDER.into(),
        copy_after_min: if s.state == State::On {
            COPY_AFTER_MIN
        } else {
            0
        },
        min_bytes: MIN_BYTES,
        after_days: 0,
        recordings_after_days: 0,
        free_min_gb: 0,
        restore_on_open: true,
        keep_copy_on_restore: true,
        verify_before_drop: true,
        drop_needs_content_check: true,
        ..ArchiveSettings::default()
    };
    a.copy_kinds.retain(|k| k != "recording");
    if s.recordings {
        a.copy_kinds.push("recording".into());
    }
    a
}

/// What is needed on this server, by item.
struct Needed {
    /// What stays here, in the order it is to come back.
    stays: Vec<String>,
    /// The files of media used lately, besides.
    recent: HashSet<String>,
}

fn needed(sh: &Shared, items: &[Item]) -> Needed {
    let lib = sh.library();
    let data = sh.data();
    let mut stays: Vec<String> = super::mirror::items_in_use(&data.content, &sh.in_use());
    let codex = sh.codex();
    let mut collections: Vec<_> = codex.collections.iter().map(|c| c.collection.id).collect();
    // (The collection shown here first.)
    collections.sort_by_key(|id| *id != codex.active);
    let contents: Vec<_> = collections
        .into_iter()
        .filter_map(|id| sh.collection_content(id))
        .collect();
    let mut bins = Vec::new();
    let mut recent = HashSet::new();
    let used: HashSet<uuid::Uuid> = {
        let today = chrono::Local::now().date_naive();
        (sh.playlist_uses().into_iter())
            .filter(|(_, day)| (0..=super::keep::DAYS_USED).contains(&(today - *day).num_days()))
            .map(|(id, _)| id.0)
            .collect()
    };
    for c in &contents {
        let kept = super::keep::now(sh, c, CodexKeep::Upcoming);
        let (scheduled, first) = super::mirror::scheduled_items(c, &kept);
        stays.extend_from_slice(&scheduled[..first]);
        bins.extend_from_slice(&scheduled[first..]);
        recent.extend(
            (c.assets.iter())
                .filter(|(id, _)| used.contains(&id.0))
                .filter_map(|(_, a)| match &a.location {
                    AssetLocation::Library { id, .. } => Some(lib.canonical(id)),
                    _ => None,
                }),
        );
    }
    stays.extend(bins);
    stays.extend(
        (items.iter())
            .filter(|i| i.kind == super::library::FONT_KIND)
            .map(|i| i.id.clone()),
    );
    let mut seen = HashSet::new();
    let stays = (stays.iter())
        .map(|id| lib.canonical(id))
        .filter(|id| seen.insert(id.clone()))
        .collect();
    Needed { stays, recent }
}

/// One look (see the module docs). Blocking.
fn look(sh: &Shared, woken: bool) {
    let lib = sh.library();
    let me = &lib.cloud;
    let mut k = crate::lock(&me.inner);
    let server = lib.server().filter(|_| sh.codex_is_host());
    let Some(server) = server else {
        k.holds.clear();
        k.applied = None;
        me.needed.store(false, Ordering::Relaxed);
        return;
    };
    let s = k.saved(sh);
    if !k.apply(sh, &server, &s) {
        me.needed.store(false, Ordering::Relaxed);
        return;
    }
    // Nothing is sent, and nothing leaves, during a service.
    let busy = sh.nothing_sent();
    if k.paused != Some(busy) {
        match server.archive_hold_uploads(busy) {
            Ok(_) => k.paused = Some(busy),
            Err(e) => tracing::warn!("the media library in the cloud: {e}"),
        }
    }
    let content = &sh.data().content;
    let now: HashSet<String> = super::mirror::items_in_use(content, &sh.in_use())
        .iter()
        .map(|id| lib.canonical(id))
        .collect();
    k.hold(&server, &now);
    if !woken && k.looked.is_some_and(|t| t.elapsed() < LOOK) {
        return;
    }
    k.looked = Some(Instant::now());
    let items = server.catalog().items;
    let need = needed(sh, &items);
    let asked: HashMap<String, Instant> = {
        let mut a = crate::lock(&me.asked);
        a.retain(|(_, at)| at.elapsed() < ASKED);
        a.iter().cloned().collect()
    };
    let order: Vec<String> = {
        let a = crate::lock(&me.asked);
        a.iter().map(|(id, _)| id.clone()).collect()
    };
    let urgent = k.bring_back(&server, &s, &items, &need, (&order, &asked), &now);
    me.needed.store(urgent, Ordering::Relaxed);
    k.make_room(sh, &server, &s, &items, &need, &asked, busy);
    k.move_on(sh, &server, &s, &items);
}

impl Inner {
    /// Holds the files used now in their place, and lets the others go.
    fn hold(&mut self, server: &Arc<LibraryServer>, now: &HashSet<String>) {
        self.holds.retain(|id, _| now.contains(id));
        for id in now {
            // One that was about to go stays.
            if self.going.remove(id).is_some() {
                let _ = server.archive_cancel(Some(id), None);
            }
            if !self.holds.contains_key(id)
                && let Ok(h) = server.hold(id, "Vesper is using it")
            {
                self.holds.insert(id.clone(), h);
            }
        }
    }

    /// Asks for the files that are to be here. Whether one that is needed now isn't.
    fn bring_back(
        &mut self,
        server: &LibraryServer,
        s: &Saved,
        items: &[Item],
        need: &Needed,
        (order, asked): (&[String], &HashMap<String, Instant>),
        now: &HashSet<String>,
    ) -> bool {
        let cloud: HashMap<&str, &Item> = (items.iter())
            .filter(|i| i.archived)
            .map(|i| (i.id.as_str(), i))
            .collect();
        let mut seen = HashSet::new();
        let mut want: Vec<&Item> = (order.iter().chain(&need.stays))
            .filter_map(|id| cloud.get(id.as_str()).copied())
            .filter(|i| seen.insert(i.id.as_str()))
            .collect();
        if s.state == State::BringingBack {
            want.extend((items.iter()).filter(|i| i.archived && seen.insert(i.id.as_str())));
        }
        let mut urgent = false;
        let mut sent = 0;
        for i in &want {
            let gone = i.cloud.failed.as_ref().is_some_and(|f| lost(&f.code));
            urgent |= !gone && (asked.contains_key(&i.id) || now.contains(&i.id));
            let under_way = i.cloud.waiting || i.cloud.moving.is_some();
            if under_way || sent >= AT_ONCE || !self.due(&i.id, asked.get(&i.id)) {
                continue;
            }
            sent += 1;
            self.tried.insert(i.id.clone(), Instant::now());
            if let Err(e) = server.archive_restore(Some(&i.id), None, Some(true)) {
                tracing::debug!(item = %i.id, "back from the cloud: {e}");
            }
        }
        let turns: Vec<String> = want.iter().take(ORDER).map(|i| i.id.clone()).collect();
        if sent > 0 || turns != self.order {
            if !turns.is_empty() {
                server.archive_order(&turns);
            }
            self.order = turns;
        }
        urgent
    }

    /// Sends files off this disk while it has less free than asked for.
    #[allow(clippy::too_many_arguments)]
    fn make_room(
        &mut self,
        sh: &Shared,
        server: &LibraryServer,
        s: &Saved,
        items: &[Item],
        need: &Needed,
        asked: &HashMap<String, Instant>,
        busy: bool,
    ) {
        let by_id: HashMap<&str, &Item> = items.iter().map(|i| (i.id.as_str(), i)).collect();
        self.going.retain(|id, _| {
            by_id.get(id.as_str()).is_some_and(|i| {
                i.cloud.state == "both" && (i.cloud.waiting || i.cloud.moving.is_some())
            })
        });
        let stays: HashSet<&str> = need.stays.iter().map(String::as_str).collect();
        // One that was on its way off and is needed after all.
        let back: Vec<String> = (self.going.keys())
            .filter(|id| stays.contains(id.as_str()) || asked.contains_key(*id))
            .cloned()
            .collect();
        for id in back {
            let _ = server.archive_cancel(Some(&id), None);
            self.going.remove(&id);
        }
        if s.state != State::On || busy {
            return;
        }
        let Ok(DiskSpace { available, .. }) = crate::disk::space(server.dir()) else {
            return;
        };
        let going: u64 = self.going.values().sum();
        let mut lacks = (u64::from(s.keep_free_gb) * GB).saturating_sub(available + going);
        if lacks == 0 {
            self.short = false;
            return;
        }
        let may_go = |i: &&Item| {
            i.size >= MIN_BYTES
                && i.coming.is_none()
                && !i.growing
                && (s.recordings || i.kind != "recording")
                && !stays.contains(i.id.as_str())
                && !need.recent.contains(&i.id)
                && !asked.contains_key(&i.id)
        };
        let mut can: Vec<&Item> = (items.iter())
            .filter(may_go)
            .filter(|i| i.cloud.state == "both" && !self.going.contains_key(&i.id))
            // (A copy only its size was compared with: IDN keeps the file.)
            .filter(|i| i.cloud.verified.as_deref() != Some("size"))
            .collect();
        can.sort_by_key(|i| (i.used.max(i.modified), i.id.clone()));
        let codex_dir = sh.codex().layout.codex();
        for i in can.into_iter().take(AT_ONCE) {
            if lacks == 0 {
                break;
            }
            if !self.due(&i.id, None) {
                continue;
            }
            self.tried.insert(i.id.clone(), Instant::now());
            // Its picture stays.
            if let (Some(sha), Some(path)) = (&i.sha256, server.path_of(&i.id)) {
                let ending = crate::blobs::split_name(i.name()).1;
                let name = crate::blobs::blob_name(sha, &ending);
                let _ = crate::worker::stored_thumbnail(&codex_dir, &name, &path);
            }
            match server.archive(Some(&i.id), None) {
                Ok(a) if a["queued"].as_array().is_some_and(|q| !q.is_empty()) => {
                    self.going.insert(i.id.clone(), i.size);
                    lacks = lacks.saturating_sub(i.size);
                }
                Ok(a) => tracing::debug!(item = %i.id, "stays here: {}", a["skipped"]),
                Err(e) => tracing::debug!(item = %i.id, "stays here: {e}"),
            }
        }
        // (While copies are still being sent, room is on its way.)
        let sending = (items.iter().filter(may_go))
            .any(|i| i.cloud.state == "local" && i.cloud.failed.is_none());
        self.short = lacks > 0 && self.going.is_empty() && !sending;
    }

    /// Turning it off goes on: everything here, then the copies deleted, then off.
    fn move_on(&mut self, sh: &Shared, server: &Arc<LibraryServer>, s: &Saved, items: &[Item]) {
        let of = |state: &str| items.iter().filter(|i| i.cloud.state == state).count();
        let next = match s.state {
            State::BringingBack if of("cloud") == 0 && of("both") == 0 => State::Off,
            State::BringingBack if of("cloud") == 0 => State::CopiesLeft,
            State::CopiesLeft if of("cloud") == 0 && of("both") == 0 => State::Deleting,
            State::Deleting if !sh.library().cloud.deleting.load(Ordering::Relaxed) => {
                if of("both") > 0 || of("cloud") > 0 {
                    // (The server stopped in the middle, or some couldn't be deleted.)
                    State::CopiesLeft
                } else if (server.archive_status()["delete_waiting"].as_u64()).unwrap_or(0) == 0 {
                    State::Off
                } else {
                    return;
                }
            }
            _ => return,
        };
        let saved = Saved {
            state: next,
            restored: s.restored && next != State::Off,
            ..s.clone()
        };
        match self.save(sh, saved.clone()) {
            Ok(()) => {
                tracing::info!("the media library in the cloud: {next:?}");
                self.apply(sh, server, &saved);
            }
            Err(e) => tracing::warn!("{}", e.message),
        }
    }
}

// ---- the administrators' part ---------------------------------------------------------------

fn conflict(why: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Conflict, why)
}

/// The library, on the server that has both it and the site.
fn library_here(sh: &Shared) -> Result<Arc<LibraryServer>, ApiError> {
    if !sh.codex_is_host() {
        return Err(conflict(
            "the media library is on another server: change this there",
        ));
    }
    sh.library().server().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            (sh.library().problem()).unwrap_or_else(|| "the media library isn't open yet".into()),
        )
    })
}

fn storages_here(sh: &Shared) -> Result<protocol::SiteStorage, ApiError> {
    sh.site().storage_stand().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "this server doesn't run the site: the media library can't be in the cloud here",
        )
    })
}

/// `n` bytes in words ("12.5 GB").
pub fn size(n: u64) -> String {
    let gb = n as f64 / GB as f64;
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{} MB", n.div_ceil(1_000_000))
    }
}

fn files<'a>(items: impl Iterator<Item = &'a Item>) -> CloudLibraryFiles {
    let mut f = CloudLibraryFiles::default();
    for i in items {
        f.items += 1;
        f.bytes += i.size;
    }
    f
}

/// Changes the setting. Blocking.
pub fn put(sh: &Shared, want: CloudLibraryPut) -> Result<CloudLibrary, ApiError> {
    let server = library_here(sh)?;
    let storage = storages_here(sh)?;
    let me = &sh.library().cloud;
    {
        let mut k = crate::lock(&me.inner);
        let had = k.saved(sh);
        let items = server.catalog().items;
        let in_cloud = files(items.iter().filter(|i| i.archived));
        let there = items.iter().any(|i| i.cloud.state != "local");
        let mut now = had.clone();
        if want.on {
            let (least, most) = CLOUD_LIBRARY_FREE_GB;
            if !(least..=most).contains(&want.keep_free_gb) {
                return Err(ApiError::invalid(
                    "keepFreeGb",
                    format!("choose at least {least} GB to keep free"),
                ));
            }
            if had.state == State::Deleting {
                return Err(conflict(
                    "the copies in the cloud are being deleted: try again in a moment",
                ));
            }
            if !storage.locations.iter().any(|l| l.id == want.location) {
                return Err(ApiError::invalid("location", "choose a storage location"));
            }
            if there && had.location != want.location {
                return Err(conflict(
                    "files are in the storage chosen before: turn this off and delete them there first, then choose another",
                ));
            }
            now.state = State::On;
            now.location = want.location;
            now.keep_free_gb = want.keep_free_gb;
            now.recordings = want.recordings;
        } else if had.state == State::On {
            let free = crate::disk::space(server.dir()).map_or(0, |d| d.available);
            if !fits(in_cloud.bytes, free) {
                return Err(conflict(format!(
                    "{} are only in the cloud, and this server has {} free: they don't fit. Free up space on this server first",
                    size(in_cloud.bytes),
                    size(free)
                )));
            }
            now.state = if there {
                State::BringingBack
            } else {
                State::Off
            };
        }
        if now != had {
            k.tried.clear();
            k.kept_copies = 0;
            k.save(sh, now.clone())?;
            k.apply(sh, &server, &now);
        }
    }
    me.wake.notify_one();
    status(sh)
}

/// Deletes the copies in the cloud once it is off and everything is here. Answers at once.
pub fn delete_copies(sh: &Arc<Shared>) -> Result<CloudLibrary, ApiError> {
    let server = library_here(sh)?;
    let me = &sh.library().cloud;
    {
        let mut k = crate::lock(&me.inner);
        let had = k.saved(sh);
        if had.state != State::CopiesLeft {
            return Err(conflict(
                "turn this off first, and wait until every file is back on this server",
            ));
        }
        let now = Saved {
            state: State::Deleting,
            ..had
        };
        me.deleting.store(true, Ordering::Relaxed);
        k.kept_copies = 0;
        if let Err(e) = k.save(sh, now.clone()) {
            me.deleting.store(false, Ordering::Relaxed);
            return Err(e);
        }
        k.apply(sh, &server, &now);
    }
    let s = sh.clone();
    let spawned = std::thread::Builder::new()
        .name("cloud-library".into())
        .spawn(move || {
            crate::disk::lower_thread_priority();
            // (Every file is read before its copy goes.)
            if let Err(e) = server.archive_forget_copy(None, Some("")) {
                tracing::warn!("deleting the media library's copies in the cloud: {e}");
            }
            drop(server);
            let me = &s.library().cloud;
            let kept = (s.library().server()).map_or(0, |l| {
                let items = l.catalog().items;
                items.iter().filter(|i| i.cloud.state != "local").count()
            });
            crate::lock(&me.inner).kept_copies = kept;
            me.deleting.store(false, Ordering::Relaxed);
            me.wake.notify_one();
        });
    if let Err(e) = spawned {
        me.deleting.store(false, Ordering::Relaxed);
        return Err(ApiError::new(ErrorCode::Internal, e.to_string()));
    }
    status(sh)
}

/// This server takes the place of the one its library came from: that one's files in the cloud
/// are its own from now on, and may be deleted. There is no undo. Blocking.
pub fn take_over(sh: &Shared, by: &str) -> Result<CloudLibrary, ApiError> {
    let server = library_here(sh)?;
    {
        let mut k = crate::lock(&sh.library().cloud.inner);
        let had = k.saved(sh);
        if !had.restored && server.archived_from_copy().is_empty() {
            return Err(conflict("this server's library is its own already"));
        }
        let n = (server.archive_take_over(by))
            .map_err(|e| conflict(format!("taking the old server's place didn't work: {e}")))?;
        tracing::warn!(
            files = n,
            by,
            "this server's library takes the old one's place"
        );
        k.save(
            sh,
            Saved {
                restored: false,
                ..had
            },
        )?;
    }
    status(sh)
}

/// The setting and how it does. Blocking.
pub fn status(sh: &Shared) -> Result<CloudLibrary, ApiError> {
    let server = library_here(sh)?;
    let storage = storages_here(sh)?;
    let mut k = crate::lock(&sh.library().cloud.inner);
    let s = k.saved(sh);
    let items = server.catalog().items;
    let st = server.archive_status();
    let part = |state: &str| {
        files((items.iter()).filter(|i| {
            i.cloud.state == state && (s.recordings || i.kind != "recording" || state != "local")
        }))
    };
    let moving = |way: &str| {
        let run = &st[way]["running"];
        let id = run["id"].as_str();
        CloudLibraryMoving {
            waiting: st[way]["queued"].as_u64().unwrap_or(0) as u32,
            name: id.map(|id| {
                (items.iter().find(|i| i.id == id))
                    .map_or_else(|| "a file".to_string(), |i| i.name().to_string())
            }),
            done: run["done"].as_u64().unwrap_or(0),
            total: run["total"].as_u64().unwrap_or(0),
        }
    };
    Ok(CloudLibrary {
        state: s.state,
        location: s.location.clone(),
        keep_free_gb: s.keep_free_gb,
        recordings: s.recordings,
        here: part("local"),
        both: part("both"),
        cloud: part("cloud"),
        up: moving("up"),
        down: moving("down"),
        paused: s.state == State::On && k.paused == Some(true),
        free: crate::disk::space(server.dir()).ok().map(|d| d.available),
        problems: problems(sh, &k, &s, &items, &storage),
        take_over: s.restored || !server.archived_from_copy().is_empty(),
    })
}

/// "“Walk in.mp4”, “Loop.mov” and 3 more".
fn names(items: &[&Item]) -> String {
    let mut out: Vec<String> = (items.iter().take(3))
        .map(|i| format!("“{}”", i.name()))
        .collect();
    let more = items.len().saturating_sub(3);
    if more > 0 {
        return format!("{} and {more} more", out.join(", "));
    }
    let last = out.pop().unwrap_or_default();
    if out.is_empty() {
        last
    } else {
        format!("{} and {last}", out.join(", "))
    }
}

/// Why the storage chosen can't be used now (`None`: it can, or nothing tried it yet).
fn storage_problem(s: &Saved, storage: &protocol::SiteStorage) -> Option<String> {
    let Some(l) = storage.locations.iter().find(|l| l.id == s.location) else {
        return Some(
            "The storage the library is kept in isn't in the list any more. Add it again under Storage.".into(),
        );
    };
    match l.state {
        StorageState::Ok | StorageState::NeverUsed => None,
        StorageState::Refused => Some(format!(
            "“{}” refuses its sign-in. Sign in to it again under Storage.",
            l.name
        )),
        StorageState::Failing | StorageState::NotMounted | StorageState::NotThere => Some(format!(
            "“{}” doesn't answer. Files that are only there can't be used until it does; the others can.",
            l.name
        )),
    }
}

/// What went wrong with files on their way there or back.
fn file_problems(items: &[Item]) -> Vec<String> {
    let mut out = Vec::new();
    let failed = |codes: &[&str], archived: bool| -> Vec<&Item> {
        (items.iter())
            .filter(|i| i.archived == archived)
            .filter(|i| (i.cloud.failed.as_ref()).is_some_and(|f| codes.contains(&f.code.as_str())))
            .collect()
    };
    let gone = failed(&["copy_missing", "copy_differs"], true);
    if !gone.is_empty() {
        out.push(format!(
            "{} can't come back: the copy in the cloud is gone or damaged. If you have the file, add it again.",
            names(&gone)
        ));
    }
    let no_room = failed(&["no_room"], true);
    if !no_room.is_empty() {
        out.push(format!(
            "There isn't enough room on this server to bring back {}.",
            names(&no_room)
        ));
    }
    if !failed(&["store_full"], false).is_empty() {
        out.push("The storage is full: nothing more can be sent there.".into());
    }
    let refused = failed(&["refused_by_store", "failed"], false);
    if !refused.is_empty() {
        out.push(format!(
            "{} couldn't be sent to the cloud. {} on this server.",
            names(&refused),
            if refused.len() == 1 {
                "It stays"
            } else {
                "They stay"
            }
        ));
    }
    out
}

/// Whether `bytes` more fit on this server with `free` left on its disk (some stay free).
fn fits(bytes: u64, free: u64) -> bool {
    bytes == 0 || bytes + SPARE <= free
}

fn problems(
    sh: &Shared,
    k: &Inner,
    s: &Saved,
    items: &[Item],
    storage: &protocol::SiteStorage,
) -> Vec<String> {
    let mut out = Vec::new();
    if s.state == State::Off {
        return out;
    }
    out.extend(k.refused.clone());
    out.extend(storage_problem(s, storage));
    out.extend(file_problems(items));
    if k.short {
        out.push(
            if items
                .iter()
                .any(|i| i.cloud.verified.as_deref() == Some("size"))
            {
                "This storage can't confirm that a copy is exactly right, so files aren't removed from this server.".into()
            } else {
                "This server has less space free than you asked for: everything still on it is needed soon.".to_string()
            },
        );
    }
    if k.kept_copies > 0 && s.state == State::CopiesLeft {
        out.push(format!(
            "{} not deleted: the files on this server are different now, or couldn't be read.",
            match k.kept_copies {
                1 => "One copy in the cloud was".to_string(),
                n => format!("{n} copies in the cloud were"),
            }
        ));
    }
    if s.state == State::On
        && !(sh.site().backups_stand()).is_some_and(|b| b.settings.on && b.settings.library)
    {
        out.push(
            "The nightly backup of the media library is off. Turn it on above: without it, a new server can't find the files in the cloud.".into(),
        );
    }
    out
}

/// The media files a package of `docs` needs have to be on this server: those only in the cloud
/// are asked for, and the package refused until they are here (`omit`: files it leaves out, by
/// SHA-256). Blocking.
pub(crate) fn files_here(
    c: &crate::data::CollectionContent,
    docs: &[(model::DocumentKind, serde_json::Value)],
    omit: &HashSet<String>,
) -> Result<(), ApiError> {
    let mut away: HashMap<String, u64> = HashMap::new();
    for (_, v) in (docs.iter()).filter(|(k, _)| *k == model::DocumentKind::MediaAsset) {
        let asset = (v["id"].as_str())
            .and_then(|id| id.parse::<uuid::Uuid>().ok())
            .and_then(|id| c.assets.get(&id.into()));
        if let Some(AssetLocation::Library { id, .. }) = asset.map(|a| &a.location)
            && let Some(f) = c.library.item(id).filter(|f| f.cloud)
            && !f.sha256.is_some_and(|s| omit.contains(&s))
        {
            away.insert(c.library.canonical(id), f.size);
        }
    }
    if away.is_empty() {
        return Ok(());
    }
    let bytes: u64 = away.values().sum();
    let n = match away.len() {
        1 => "One of its media files is".to_string(),
        n => format!("{n} of its media files are"),
    };
    let free = (c.library.server())
        .and_then(|l| crate::disk::space(l.dir()).ok())
        .map_or(0, |d| d.available);
    if !fits(bytes, free) {
        return Err(conflict(format!(
            "{n} only in the cloud ({}), and this server has {} free. Choose fewer items at a time",
            size(bytes),
            size(free)
        )));
    }
    let ids: Vec<String> = away.into_keys().collect();
    c.library.bring_first(&ids);
    Err(conflict(format!(
        "{n} in the cloud ({}) and on the way back to this server. Try again in a few minutes",
        size(bytes)
    )))
}

/// How the library in the cloud stands for the "Check Ready" check: `None` while it is off,
/// else whether its storage answers. Blocking.
pub fn storage_answers(sh: &Shared) -> Option<bool> {
    let me = &sh.library().cloud;
    let s = crate::lock(&me.inner).saved.clone()?;
    if s.state == State::Off || !sh.codex_is_host() {
        return None;
    }
    let storage = sh.site().storage_stand()?;
    Some(storage_problem(&s, &storage).is_none())
}

// ---- in an export ---------------------------------------------------------------------------

/// The setting into an export's `codex/` folder.
pub(crate) fn export_to(layout: &crate::Layout, to: &Path) -> std::io::Result<()> {
    match std::fs::copy(layout.codex().join(FILE), to.join(FILE)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The setting out of a lost server's export, as this server
/// takes its place: the same storage; that server's files in it stay its own until an
/// administrator says otherwise ([`take_over`]).
pub(crate) fn take(sh: &Shared, setting: &[u8]) -> Result<(), String> {
    let s: Saved = serde_json::from_slice(setting).map_err(|e| e.to_string())?;
    if s.state == State::Off {
        return Ok(());
    }
    let mut k = crate::lock(&sh.library().cloud.inner);
    k.save(
        sh,
        Saved {
            restored: true,
            ..s
        },
    )
    .map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_last_comes_first_and_wakes_the_keeper() {
        let k = Keeper::default();
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        k.ask(&ids(&["a", "b"]));
        k.ask(&ids(&["c", "a"]));
        let order: Vec<String> = crate::lock(&k.asked).iter().map(|x| x.0.clone()).collect();
        assert_eq!(order, ["c", "a", "b"]);
        assert!(k.asked("b") && !k.asked("d") && k.needed());
    }

    #[test]
    fn idn_is_given_the_owners_rules() {
        let s = |state, recordings| {
            archive_settings(&Saved {
                state,
                location: "nas".into(),
                keep_free_gb: 50,
                recordings,
                restored: false,
            })
        };
        let on = s(State::On, false);
        assert!(on.check().is_ok());
        assert_eq!(
            (on.copy_after_min, on.after_days, on.free_min_gb),
            (5, 0, 0)
        );
        assert!(on.keep_copy_on_restore && on.verify_before_drop && on.drop_needs_content_check);
        assert!(!on.copy_kinds.iter().any(|k| k == "recording"));
        assert!(on.copy_kinds.iter().any(|k| k == "video"));
        assert!(
            s(State::On, true)
                .copy_kinds
                .iter()
                .any(|k| k == "recording")
        );
        // Turned off: nothing more is sent.
        assert_eq!(s(State::BringingBack, false).copy_after_min, 0);
        assert_eq!(s(State::CopiesLeft, false).copy_after_min, 0);
    }

    #[test]
    fn a_full_disk_and_full_storage_are_said_in_words() {
        let item = |path: &str, archived: bool, code: &str| {
            let mut i = Item {
                path: path.into(),
                archived,
                ..Item::default()
            };
            i.cloud.failed = Some(Default::default());
            if let Some(f) = &mut i.cloud.failed {
                f.code = code.into();
            }
            i
        };
        let said = |items: &[Item]| file_problems(items);
        let no_room: Vec<Item> = ["a/One.mp4", "a/Two.mp4", "Three.mp4", "Four.mp4"]
            .iter()
            .map(|p| item(p, true, "no_room"))
            .collect();
        assert_eq!(
            said(&no_room),
            [
                "There isn't enough room on this server to bring back “One.mp4”, “Two.mp4”, “Three.mp4” and 1 more."
            ]
        );
        assert_eq!(
            said(&[item("One.mp4", false, "store_full")]),
            ["The storage is full: nothing more can be sent there."]
        );
        assert_eq!(
            said(&[item("One.mp4", false, "refused_by_store")]),
            ["“One.mp4” couldn't be sent to the cloud. It stays on this server."]
        );
        assert!(said(&[item("One.mp4", false, "no_room")]).is_empty());
        // Everything back: only when it fits with some to spare.
        assert!(fits(0, 0) && fits(GB, 3 * GB));
        assert!(!fits(2 * GB, 3 * GB));
    }

    #[test]
    fn sizes_in_words() {
        assert_eq!(size(0), "0 MB");
        assert_eq!(size(5_000_000), "5 MB");
        assert_eq!(size(3 * GB / 2), "1.5 GB");
        assert_eq!(size(240 * GB), "240 GB");
    }
}

//! The Codex's media library: IDN's site media library (`idn_library`), hosted
//! by the Codex box in `<data>/codex/library/` (owner, 2026-11-22: **IDN hosts the media
//! files**). Media assets refer to its items as [`AssetLocation::Library`]`{id, sha256}`: the
//! item's lasting ID (it survives renames and moves) and the SHA-256 of its file.
//!
//! - **Opening** ([`MediaLibrary::ensure_open`], at every load of the Codex on the box that
//!   hosts it): `LibraryServer::open(<data>/codex/library, "Codex")`. IDN refuses a library whose
//!   index can't be read; the Codex then says so in its status (`mediaLibrary.problem`), its
//!   library media are unavailable, and nothing is wiped or recreated. A later load (a reload,
//!   a restart) tries again.
//! - **Serving**: once the Codex is a member of its site ([`super::member`]), the library is
//!   served to the site's machines on the Codex's channel ([`super::link`]), which answers the
//!   library's requests and the box-to-Codex link's.
//! - **Show boxes** (Codex role `client`) have no library of their own: their library items
//!   come from IDN's cache of the site's Codex's library ([`MediaLibrary::set_remote`],
//!   [`super::mirror`]); an item not copied yet is unavailable (never fetched while it plays).
//! - **Paths**: an asset's file is the item's file now. The Codex keeps a copy of IDN's
//!   item → file map ([`MediaLibrary::resolve`]), brought up to date by following the library's
//!   changes ([`follow`]), so the render threads never wait on IDN's index. Items the
//!   collections use that change or vanish are announced (`codexChanged` with `media`).
//!   An item is in the map while the library lists it: one whose file went is dropped when
//!   the library's look at the folder tells `removed` (and taken back on its `added`), not
//!   when its file is missing a moment (`path_of` looks at the disk at the time of the call;
//!   a file back before the library's next look is told nothing at all).
//! - **Probing**: IDN probes every item once in the background with the Codex's prober (the
//!   media crate's probe); the probe of an asset after an upload or a relink shares it
//!   ([`ProbeMemo`]: one probe per file, whoever asks first).
//! - **Preview copies**: a small copy of each video, made by the library itself on this box
//!   for looking (never for playout; [`super::previews`]).
//! - **In use**: the Codex marks every item a document uses (holder [`HOLDER`],
//!   [`MediaLibrary::set_marks`]); IDN refuses to delete a marked item unless a person types
//!   its name back. The Codex never deletes library items itself.
//! - **Fonts** (IDN's kind `font`, uploaded into the [`FONTS_FOLDER`] folder): not media of
//!   the Codex's (the media browser lists only [`MEDIA_KINDS`]), but every render box takes them
//!   in ([`MediaLibrary::set_font_sink`]: the server hands the files to its renderers). On the
//!   box hosting the Codex they are the library's own files, followed with its changes; on a
//!   show box the cache keeps every font of the library (`pin_kinds` for [`HOLDER`],
//!   [`super::mirror`]), and a font not copied yet is simply not there yet.
//! - **Transcripts** of its sound and the desk's recordings are the library's own (kept beside
//!   what they are of), made by the transcriber the server gives it
//!   ([`MediaLibrary::set_transcriber`]), only when a person asks.
//! - **Originals** (an imported PowerPoint deck's own file, kept beside what it became): an
//!   item of kind `document` in the [`ORIGINALS_FOLDER`] folder, attached to the import's first
//!   new picture with the role [`ORIGINAL_ROLE`] (IDN's `attach`: it goes into the trash and
//!   comes back with that picture). Not media (never listed); the presentation names it
//!   (`originalFile`), which marks it in use ([`super::storage`]).

use crate::blobs;
use idn_library::cache::{Cache, ItemState};
use idn_library::server::LibraryServer;
use model::{CollectionId, MediaKind, MediaProbe};
use protocol::{CodexPart, ServerMessage};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::Duration;

/// `<data>/codex/<DIR>`: the library's folder.
pub const DIR: &str = "library";
/// The library's name in the site.
pub const NAME: &str = "Codex";
/// The Codex's name as the holder of "in use" marks.
pub const HOLDER: &str = "vesper-codex";
/// The end of [`MediaLibrary::resolve`]'s answer for an item the library doesn't list (now):
/// a file still copying or just put back is listed again once the library has looked at it,
/// so a player may try again then.
pub const NOT_IN_LIBRARY: &str = "is not in the media library";
/// A restore of a version that is of a set, not of a media item, is refused with this.
pub const NOT_AN_ITEM: &str = "that version is of a set, not a media item";

/// The library folder imported presentations' original files go into.
pub const ORIGINALS_FOLDER: &str = "Originals";
/// The role of an original file attached to its presentation's picture (IDN's `attach`).
pub const ORIGINAL_ROLE: &str = "original";

/// The library's kind of font files.
pub const FONT_KIND: &str = "font";
/// The library folder uploaded fonts go into.
pub const FONTS_FOLDER: &str = "Fonts";

/// The most items one holder marks in use (IDN Beta8: 10 000 per holder).
pub const MAX_MARKS: usize = 10_000;
/// How long one wait for the library's changes lasts (the follower looks at `stop` between:
/// a stopping server lets go of the library within it).
const FOLLOW_WAIT: Duration = Duration::from_millis(500);

/// One item as the Codex knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemFile {
    /// Its file now.
    pub path: PathBuf,
    /// Its SHA-256, once IDN worked it out.
    pub sha256: Option<String>,
    /// Its revision in the library (IDN's `rev`: up with every change to it).
    pub rev: u64,
    /// Its file's bytes.
    pub size: u64,
    /// A restore from a backup is bringing its file back: listed, not here yet.
    pub coming: bool,
    /// Its file is only in the cloud ([`super::cloud_library`]).
    pub cloud: bool,
    /// It is on its way back from there. (Kept so that clients are told when that starts.)
    pub returning: bool,
}

impl ItemFile {
    fn of(path: PathBuf, it: &idn_library::Item) -> ItemFile {
        ItemFile {
            path,
            sha256: it.sha256.clone(),
            rev: it.rev,
            size: it.size,
            coming: it.coming.is_some(),
            cloud: it.archived,
            returning: it.archived && it.cloud.moving.is_some(),
        }
    }
}

/// How much of an item's file is on this box ([`MediaLibrary::arrival`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrival {
    /// Here.
    Here,
    /// On its way: the part of it that is here, 0 to 1.
    Coming(f32),
    /// Its turn hasn't come.
    Waiting,
    /// Kept elsewhere, and copied here only when a cue wants it.
    Elsewhere,
    /// Not in the library, or copying it failed.
    Missing,
}

/// One font of the library as this box knows it ([`MediaLibrary::fonts`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontItem {
    /// The item's lasting ID.
    pub id: String,
    /// Its family, as its file gives it (its title when the library couldn't read its names).
    pub family: String,
    /// Its style ("Bold Italic"; "Regular" when not known).
    pub style: String,
    /// Its weight, 100–900 (400 when not known).
    pub weight: u16,
    /// Its path in the library.
    pub path: String,
    /// Where its file stands on this box.
    pub state: protocol::LibraryItemState,
    /// Its file on this box, when here.
    pub file: Option<PathBuf>,
}

impl FontItem {
    /// Library item `it` (a font), its file standing as `state` here (`file` when here).
    pub fn of(
        it: &idn_library::Item,
        state: protocol::LibraryItemState,
        file: Option<PathBuf>,
    ) -> FontItem {
        let names = it.font.clone().unwrap_or_default();
        FontItem {
            id: it.id.clone(),
            family: if names.family.trim().is_empty() {
                it.title.clone()
            } else {
                names.family
            },
            style: if names.style.trim().is_empty() {
                "Regular".into()
            } else {
                names.style
            },
            weight: if names.weight == 0 { 400 } else { names.weight },
            path: it.path.clone(),
            state,
            file: file.filter(|_| state == protocol::LibraryItemState::Local),
        }
    }

    /// As the Codex tells clients (`boxes` filled by the caller).
    pub fn to_protocol(&self) -> protocol::LibraryFont {
        protocol::LibraryFont {
            id: self.id.clone(),
            family: self.family.clone(),
            style: self.style.clone(),
            weight: self.weight,
            path: self.path.clone(),
            state: self.state,
            boxes: Vec::new(),
        }
    }
}

/// The fonts of library items `items` (others left out), by family, weight and style; each
/// item's state and file here from `here`.
pub fn font_items(
    items: impl IntoIterator<Item = idn_library::Item>,
    here: impl Fn(&idn_library::Item) -> (protocol::LibraryItemState, Option<PathBuf>),
) -> Vec<FontItem> {
    let mut out: Vec<FontItem> = items
        .into_iter()
        .filter(|it| it.kind == FONT_KIND)
        .map(|it| {
            let (state, file) = here(&it);
            FontItem::of(&it, state, file)
        })
        .collect();
    out.sort_by(|a, b| {
        a.family
            .to_lowercase()
            .cmp(&b.family.to_lowercase())
            .then(a.weight.cmp(&b.weight))
            .then(a.style.cmp(&b.style))
            .then(a.id.cmp(&b.id))
    });
    out
}

/// The local font files of `fonts`.
fn font_files(fonts: &[FontItem]) -> Vec<PathBuf> {
    fonts.iter().filter_map(|f| f.file.clone()).collect()
}

/// Where the library's fonts go on this box (the server's renderers).
pub type FontSink = Box<dyn Fn(Vec<PathBuf>) + Send + Sync>;

/// A change of a library item refused ([`MediaLibrary::set_file_data`],
/// [`MediaLibrary::restore_version`]).
#[derive(Clone, Debug, PartialEq)]
pub enum LibraryRefusal {
    /// Made against a revision the item no longer has (IDN's `changed_elsewhere`): the item
    /// as it is now, in the library's form.
    ChangedElsewhere(Value),
    /// Any other refusal, in IDN's words (or this box has no library open).
    Refused(String),
}

impl LibraryRefusal {
    /// IDN's refusal `e`: a `changed_elsewhere` with the thing as it is now, or any other.
    pub(crate) fn of(e: String) -> LibraryRefusal {
        if let Some(rest) = e.strip_prefix(idn_library::index::CHANGED_ELSEWHERE)
            && let Ok(now) = serde_json::from_str::<Value>(rest.trim())
        {
            return LibraryRefusal::ChangedElsewhere(now);
        }
        LibraryRefusal::Refused(e)
    }
}

impl std::fmt::Display for LibraryRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LibraryRefusal::ChangedElsewhere(_) => {
                f.write_str("the media library's item was changed elsewhere meanwhile")
            }
            LibraryRefusal::Refused(e) => f.write_str(e),
        }
    }
}

/// Where the file of the open library's item `i` is.
fn item_state(i: &idn_library::Item) -> protocol::LibraryItemState {
    use protocol::LibraryItemState as S;
    match () {
        _ if i.coming.is_some() => S::Waiting,
        _ if !i.archived => S::Local,
        _ if i.cloud.moving.as_deref() == Some("down") => S::Fetching,
        _ if i.cloud.waiting => S::Waiting,
        _ => S::Cloud,
    }
}

/// How far the library that answered a show box is with bringing item `s` back from the cloud,
/// 0 to 1 (`None`: it isn't).
fn coming_back(s: &ItemState) -> Option<f32> {
    let ItemState::Failed(e) = s else { return None };
    let at = e.find(idn_library::RESTORING)?;
    let (done, total) = idn_library::archive::restoring_progress(&e[at..])?;
    Some(part(done, total))
}

/// The library's item `i` as the Codex tells clients.
pub fn to_library_item(i: idn_library::Item) -> protocol::LibraryItem {
    protocol::LibraryItem {
        state: item_state(&i),
        rev: i.rev,
        id: i.id,
        path: i.path,
        title: i.title,
        kind: i.kind,
        size: i.size,
        sha256: i.sha256,
        duration: i.duration,
    }
}

/// `p` (0 to 1) as percent, 100 only when it is all here.
fn per_cent(p: f32) -> u8 {
    (p * 100.0).clamp(0.0, 99.0) as u8
}

/// `done` of `total`, 0 to 1.
fn part(done: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (done as f64 / total as f64).clamp(0.0, 1.0) as f32
}

/// A show box's cache state of an item, as the Codex tells clients.
pub(crate) fn cache_state(s: &ItemState) -> protocol::LibraryItemState {
    use protocol::LibraryItemState as S;
    match s {
        ItemState::Local(_) => S::Local,
        ItemState::Fetching { .. } => S::Fetching,
        ItemState::Waiting => S::Waiting,
        ItemState::Missing => S::Missing,
        ItemState::Failed(_) if coming_back(s).is_some() => S::Fetching,
        ItemState::Failed(_) => S::Failed,
        // (Any state newer than this server: not known to be here.)
        _ => S::NotLocal,
    }
}

enum State {
    /// Not opened (this box doesn't host the Codex, or nothing loaded yet).
    Closed,
    Open(Arc<LibraryServer>),
    /// IDN refused to open it: why.
    Failed(String),
    /// A show box (Codex role `client`): library items come from the site's Codex through
    /// IDN's cache on this box (`None` until the Codex has been found; see
    /// [`super::mirror`]).
    Remote(Option<Arc<Cache>>),
}

/// The Codex's media library (one per server, in [`crate::Server::library`]; see the module
/// docs).
pub struct MediaLibrary {
    state: RwLock<State>,
    /// Item ID → its file, as last looked at.
    items: RwLock<HashMap<String, ItemFile>>,
    /// The items to come first ([`MediaLibrary::bring_first`], [`MediaLibrary::bring_next`]).
    turns: std::sync::Mutex<Turns>,
    /// Merged ID → the ID of the item it was merged into (IDN's merge: a dropped copy's ID
    /// answers as the kept item for ever), as last looked at.
    aliases: RwLock<HashMap<String, String>>,
    /// Item ID → the collections whose documents use it (live ones; from the last marks).
    used: RwLock<HashMap<String, BTreeSet<CollectionId>>>,
    stop: Arc<AtomicBool>,
    /// The thread following the library's changes.
    follower: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// The marks are due again (a write changed media references).
    marks_due: tokio::sync::Notify,
    /// Items in use past [`MAX_MARKS`] at the last marks (said once per change).
    marks_over: std::sync::atomic::AtomicUsize,
    events: OnceLock<tokio::sync::broadcast::Sender<Arc<ServerMessage>>>,
    /// Probes of the library's files, shared by IDN's prober and the media worker.
    pub probes: Arc<ProbeMemo>,
    /// What the site's link was last set to carry ([`super::link_library::apply`]).
    pub link_served: Mutex<Option<String>>,
    /// Sets and items' data the library's feed told changed, not taken yet
    /// ([`MediaLibrary::take_changed`]).
    changed: Mutex<Followed>,
    /// Woken when the feed told such a change.
    followed: tokio::sync::Notify,
    /// The bins' sets are due a pass ([`super::bin_sets`]): a write, a set's change.
    bins_due: tokio::sync::Notify,
    /// The sets the Codex holds for its bins (at the last pass), for the limits' check.
    sets_in_use: std::sync::atomic::AtomicUsize,
    /// The library's fonts as this box has them ([`MediaLibrary::fonts`]).
    fonts: RwLock<Vec<FontItem>>,
    /// Where their files on this box go when they change.
    font_sink: OnceLock<FontSink>,
    /// What writes the library's sound out ([`MediaLibrary::set_transcriber`]).
    transcriber: OnceLock<Arc<dyn idn_library::Transcriber>>,
    /// The library in the cloud ([`super::cloud_library`]).
    pub cloud: super::cloud_library::Keeper,
}

/// The most items IDN's cache takes in its list of those to come first.
const MAX_FIRST: usize = 1000;

/// Whose turn it is to be copied here.
#[derive(Default)]
struct Turns {
    /// Asked for by people (an opened playlist, a cue), the newest first, until they are here.
    asked: Vec<String>,
    /// The upcoming, marked and recently used playlists', in order (a restore; a show box is told anew every
    /// second).
    planned: Vec<String>,
    /// The order IDN was last given, for a restore or a show box's cache.
    sent: Vec<String>,
}

impl Turns {
    /// People asked for `ids`: before what was asked for earlier.
    fn ask(&mut self, ids: &[String]) {
        self.asked.retain(|a| !ids.contains(a));
        self.asked.splice(0..0, ids.iter().cloned());
    }
}

/// Gives a show box's cache the order: what people asked for, then the planned items. (The
/// cache keeps the list and works through it; it is told again when it changes.)
fn first_to_cache(cache: &Cache, t: &mut Turns) {
    t.asked.truncate(MAX_FIRST);
    let mut seen = HashSet::new();
    let now: Vec<String> = (t.asked.iter().chain(&t.planned))
        .filter(|id| seen.insert(id.as_str()))
        .take(MAX_FIRST)
        .cloned()
        .collect();
    if t.sent == now {
        return;
    }
    match cache.fetch_first(&now) {
        Ok(_) => t.sent = now,
        Err(e) => tracing::warn!("media first: {e}"),
    }
}

/// Sets and items' data the library's feed told changed ([`MediaLibrary::take_changed`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    /// Sets told `set_changed`, by id.
    pub sets: BTreeSet<String>,
    /// Items told `data_changed` (some program's data on them), by id.
    pub data: BTreeSet<String>,
    /// Some changes are no longer kept (the feed said `missed`): every set and item may have
    /// changed.
    pub all: bool,
}

impl Followed {
    /// Nothing was told.
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.data.is_empty() && !self.all
    }
}

fn read<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(|e| e.into_inner())
}

fn write<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(|e| e.into_inner())
}

/// Has the media library take every ending Vesper plays ([`blobs::IMAGE_ENDINGS`] and the
/// others) beside its own (`idn_library::take_endings`; once per program), so
/// what Vesper plays, the library takes.
pub fn take_vesper_endings() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        for (endings, kind) in [
            (blobs::IMAGE_ENDINGS, "picture"),
            (blobs::VIDEO_ENDINGS, "video"),
            (blobs::AUDIO_ENDINGS, "sound"),
        ] {
            if let Err(e) = idn_library::take_endings(endings, kind) {
                tracing::error!("the media library won't take Vesper's {kind} endings: {e}");
            }
        }
    });
}

impl MediaLibrary {
    /// A library not opened yet.
    pub fn new() -> Arc<MediaLibrary> {
        take_vesper_endings();
        Arc::new(MediaLibrary {
            state: RwLock::new(State::Closed),
            items: RwLock::new(HashMap::new()),
            turns: std::sync::Mutex::default(),
            aliases: RwLock::new(HashMap::new()),
            used: RwLock::new(HashMap::new()),
            stop: Arc::new(AtomicBool::new(false)),
            follower: Mutex::new(None),
            marks_due: tokio::sync::Notify::new(),
            marks_over: std::sync::atomic::AtomicUsize::new(0),
            events: OnceLock::new(),
            probes: Arc::new(ProbeMemo::default()),
            link_served: Mutex::new(None),
            changed: Mutex::new(Followed::default()),
            followed: tokio::sync::Notify::new(),
            bins_due: tokio::sync::Notify::new(),
            sets_in_use: std::sync::atomic::AtomicUsize::new(0),
            fonts: RwLock::new(Vec::new()),
            font_sink: OnceLock::new(),
            transcriber: OnceLock::new(),
            cloud: super::cloud_library::Keeper::default(),
        })
    }

    /// Where the library's font files on this box go whenever they change (the server's
    /// renderers; called at once with those known now).
    pub fn set_font_sink(&self, sink: FontSink) {
        let files = font_files(&read(&self.fonts));
        if self.font_sink.set(sink).is_ok()
            && let Some(s) = self.font_sink.get()
        {
            s(files);
        }
    }

    /// What makes the transcripts of the library's sound when a person asks for one (the
    /// server's, once): given to the library open now and at every later opening.
    pub fn set_transcriber(&self, t: Arc<dyn idn_library::Transcriber>) {
        let _ = self.transcriber.set(t.clone());
        if let Some(server) = self.server() {
            server.set_transcriber(Some(t));
        }
    }

    /// The library's fonts as this box has them: on the box hosting the Codex its own items;
    /// on a show box the site's Codex's, with their files as far as copied here.
    pub fn fonts(&self) -> Vec<FontItem> {
        read(&self.fonts).clone()
    }

    /// The library's fonts now (the files that are here go to the font sink when they
    /// changed). A show box's mirror sets them from the site's Codex and its cache.
    pub fn set_fonts(&self, fonts: Vec<FontItem>) {
        let mut cur = write(&self.fonts);
        if *cur == fonts {
            return;
        }
        let changed_files = font_files(&cur) != font_files(&fonts);
        tracing::debug!(
            fonts = fonts.len(),
            "Codex: the media library's fonts changed"
        );
        *cur = fonts;
        let files = font_files(&cur);
        drop(cur);
        if changed_files && let Some(s) = self.font_sink.get() {
            s(files);
        }
    }

    /// The fonts of the open library `srv`, read again.
    fn refresh_fonts(&self, srv: &LibraryServer) {
        self.set_fonts(font_items(srv.catalog().items, |it| {
            (item_state(it), file_of(srv, it))
        }));
    }

    /// The library of content loaded outside a Codex (tools, tests): never opened.
    pub fn detached() -> Arc<MediaLibrary> {
        static NONE: OnceLock<Arc<MediaLibrary>> = OnceLock::new();
        NONE.get_or_init(MediaLibrary::new).clone()
    }

    /// Where `codexChanged` goes when items the collections use change or vanish.
    pub fn set_events(&self, events: tokio::sync::broadcast::Sender<Arc<ServerMessage>>) {
        let _ = self.events.set(events);
    }

    /// Opens the library at `dir` unless it is open (see the module docs). Blocking: IDN looks
    /// at the folder. A library IDN refuses stays closed, with the reason
    /// ([`MediaLibrary::problem`]); nothing in its folder is touched.
    pub fn ensure_open(self: &Arc<Self>, dir: &Path) {
        if matches!(*read(&self.state), State::Open(_)) || self.stop.load(Ordering::Relaxed) {
            return;
        }
        // A show box woken (it left the site whose Codex it followed): its cache goes.
        if matches!(*read(&self.state), State::Remote(_)) {
            *write(&self.state) = State::Closed;
        }
        match LibraryServer::open(dir, NAME) {
            Ok(server) => {
                let memo = self.probes.clone();
                server.set_prober(Arc::new(move |p: &Path| memo.facts(p)));
                crate::previews::start(&server);
                // Changes from here on are followed; the map is read after, so none is lost.
                let (_, since, _) = server.changes(0, Duration::ZERO);
                let (items, aliases) = whole_map(&server);
                tracing::info!(
                    dir = %dir.display(),
                    items = items.len(),
                    "Codex: media library open"
                );
                *write(&self.items) = items;
                *write(&self.aliases) = aliases;
                *write(&self.state) = State::Open(server.clone());
                if let Some(t) = self.transcriber.get() {
                    server.set_transcriber(Some(t.clone()));
                }
                self.refresh_fonts(&server);
                let (me, weak) = (Arc::downgrade(self), Arc::downgrade(&server));
                let spawned = std::thread::Builder::new()
                    .name("codex-library".into())
                    .spawn(move || follow(me, weak, since));
                match spawned {
                    Ok(h) => *crate::lock(&self.follower) = Some(h),
                    Err(e) => tracing::error!("following the media library: {e}"),
                }
            }
            Err(e) => {
                let why = if e.kind() == std::io::ErrorKind::AlreadyExists {
                    format!(
                        "another program on this computer still has the media library open (an earlier Vesper server that is still ending, say): once it has ended, start this server again ({e})"
                    )
                } else {
                    format!("the media library can't be opened: {e}")
                };
                tracing::error!(dir = %dir.display(), "Codex: {why} (its media are unavailable; nothing was changed)");
                *write(&self.state) = State::Failed(why);
            }
        }
    }

    /// The library, while open.
    pub fn server(&self) -> Option<Arc<LibraryServer>> {
        match &*read(&self.state) {
            State::Open(s) => Some(s.clone()),
            _ => None,
        }
    }

    /// Why the library isn't available (`None` while it is open or this box doesn't host one).
    pub fn problem(&self) -> Option<String> {
        match &*read(&self.state) {
            State::Failed(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// The library is open.
    pub fn is_open(&self) -> bool {
        matches!(*read(&self.state), State::Open(_))
    }

    /// The file of item `id` now (from the Codex's copy of the library's map; on a show box,
    /// its copy in the cache, never the network).
    pub fn resolve(&self, id: &str) -> Result<PathBuf, String> {
        match &*read(&self.state) {
            State::Open(_) => {}
            State::Failed(why) => return Err(why.clone()),
            State::Closed => return Err("this box has no media library".into()),
            State::Remote(None) => {
                return Err("not on this box yet (the site's Codex hasn't been reached)".into());
            }
            State::Remote(Some(cache)) => {
                if let Some(p) = cache.path(id) {
                    return Ok(p);
                }
                // Not on this box: unavailable to play now, never read from the network.
                return Err(match cache.state(id) {
                    ItemState::Missing => "not in the site's media library".to_string(),
                    ref s if coming_back(s).is_some() => {
                        "on its way back from the cloud".to_string()
                    }
                    ItemState::Failed(e) => {
                        format!("copying it to this box failed ({e}); tried again")
                    }
                    // Here a moment after the look for its file: asked again, it plays.
                    ItemState::Local(_) => "on this box just now: try again".to_string(),
                    _ => "still copying to this box".to_string(),
                });
            }
        }
        match self.item(id) {
            Some(f) if f.coming => Err("still coming back from the backup".into()),
            Some(f) if f.cloud => Err("in the cloud, not on this server now".into()),
            Some(f) => Ok(f.path),
            None => Err(format!("item {id} {NOT_IN_LIBRARY}")),
        }
    }

    /// Item `id` as this box sees it (for clients: "not on this box"):
    /// on the library's box from the Codex's map, on a show box from its cache (no
    /// revision there). `None` where this box has no library.
    pub fn item_status(&self, id: &str) -> Option<protocol::LibraryItemStatus> {
        use protocol::LibraryItemState as S;
        match &*read(&self.state) {
            State::Open(_) => {
                let file = self.item(id);
                let mut percent = None;
                let (state, rev) = match &file {
                    Some(f) if f.coming => (S::Waiting, Some(f.rev)),
                    Some(f) if f.cloud => {
                        let state = match self.arrival(id) {
                            Arrival::Here => S::Local,
                            Arrival::Coming(p) => {
                                percent = Some(per_cent(p));
                                S::Fetching
                            }
                            Arrival::Waiting => S::Waiting,
                            Arrival::Elsewhere => S::Cloud,
                            Arrival::Missing => S::Failed,
                        };
                        (state, Some(f.rev))
                    }
                    Some(f) => (S::Local, Some(f.rev)),
                    None => (S::Missing, None),
                };
                Some(protocol::LibraryItemStatus {
                    id: id.to_string(),
                    size: file.as_ref().map(|f| f.size),
                    state,
                    rev,
                    percent,
                })
            }
            State::Remote(Some(cache)) => Some(protocol::LibraryItemStatus {
                id: id.to_string(),
                state: cache_state(&cache.state(id)),
                rev: None,
                size: None,
                percent: self.percent(id),
            }),
            State::Remote(None) => Some(protocol::LibraryItemStatus {
                id: id.to_string(),
                state: S::Waiting,
                rev: None,
                size: None,
                percent: None,
            }),
            State::Closed | State::Failed(_) => None,
        }
    }

    /// Item `id` was merged into item `into` (a merge this box asked for): the map takes it
    /// at once, before the library's feed tells it, so a media asset naming `id` plays the
    /// kept item's file from now on.
    pub fn note_merged(&self, id: &str, into: &str) {
        let into = self.canonical(into);
        write(&self.items).remove(id);
        write(&self.aliases).insert(id.to_string(), into);
    }

    /// `GET /codex/library/{id}`: item `id` as the library lists it now (a client's "load
    /// theirs" after a conflict). `None`: no library open here, or no such item.
    pub fn library_item(&self, id: &str) -> Option<protocol::LibraryItem> {
        self.server()?.item(id).map(to_library_item)
    }

    /// A request of the library's own (`LibraryServer::local`: a program on the library's
    /// machine, by a request's name: `sets`, `set_items`, `item_data`, `replaced`…), made as
    /// holder [`HOLDER`] acting as an operator (never an administrator's powers: a set
    /// another program owns stays its own). Blocking (IDN writes its index).
    pub fn local_request(&self, mut v: Value) -> Result<Value, LibraryRefusal> {
        let server = self.server().ok_or_else(|| {
            LibraryRefusal::Refused(
                self.problem()
                    .unwrap_or_else(|| "this box has no media library".into()),
            )
        })?;
        v["as"] = json!({"role": "operator", "user": HOLDER});
        server.local(&v).map_err(LibraryRefusal::of)
    }

    /// Writes the Codex's own data on item `id` (IDN's `item_data` for holder [`HOLDER`];
    /// `null` removes it), made against revision `rev` as the caller saw it (`None`: the
    /// latest wins; `overwrite`: over a change made elsewhere, what it replaces kept as a
    /// version). The item now. Blocking.
    pub fn set_file_data(
        &self,
        id: &str,
        data: &Value,
        rev: Option<u64>,
        overwrite: bool,
    ) -> Result<idn_library::Item, LibraryRefusal> {
        let mut v = json!({"op": "item_data", "id": id, "holder": HOLDER, "data": data});
        if let Some(r) = rev {
            v["rev"] = json!(r);
        }
        if overwrite {
            v["overwrite"] = json!(true);
        }
        let now = self.local_request(v)?;
        let item = idn_library::Item::from_json(&now).ok_or_else(|| {
            LibraryRefusal::Refused("the media library's answer can't be read".into())
        })?;
        self.note_item(&item);
        Ok(item)
    }

    /// The Codex's own data on item `id` as the library has it now (`None`: none, or no
    /// such item).
    pub fn file_data(&self, id: &str) -> Option<Value> {
        self.server()?.item(id)?.data.get(HOLDER).cloned()
    }

    /// `GET /codex/library/{id}/versions`: what overwrites of item `id` replaced, newest
    /// first (IDN's `replaced`). Blocking.
    pub fn versions(&self, id: &str) -> Result<protocol::LibraryVersions, LibraryRefusal> {
        let v = self.local_request(json!({"op": "replaced", "of": id}))?;
        let versions = v["versions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|x| x["what"] == "item")
                    .filter_map(|x| {
                        Some(protocol::LibraryVersion {
                            id: x["id"].as_str()?.to_string(),
                            of: x["of"].as_str()?.to_string(),
                            at: x["at"].as_u64().unwrap_or(0),
                            // A name (read loosely: `{name}` too).
                            by: x["by"]
                                .as_str()
                                .or(x["by"]["name"].as_str())
                                .unwrap_or_default()
                                .to_string(),
                            was: x["was"].clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(protocol::LibraryVersions { versions })
    }

    /// `POST /codex/library/versions/{version}/restore`: gives the item that `version` is of
    /// back what the version had (IDN's `replaced_restore`: title, tags, kind, programs'
    /// data; not its file), made against the item's revision `rev` as the caller saw it.
    /// The item now. A version of a set is refused before anything is restored (IDN's
    /// `replaced` list says what each version is of). Blocking.
    pub fn restore_version(
        &self,
        version: &str,
        rev: Option<u64>,
    ) -> Result<protocol::LibraryItem, LibraryRefusal> {
        let listed = self.local_request(json!({"op": "replaced"}))?;
        let what = listed["versions"].as_array().and_then(|a| {
            a.iter()
                .find(|x| x["id"].as_str() == Some(version))
                .map(|x| x["what"].clone())
        });
        if what.is_some_and(|w| w != "item") {
            return Err(LibraryRefusal::Refused(NOT_AN_ITEM.into()));
        }
        // (A version not listed: the library refuses it as no longer there.)
        let mut v = json!({"op": "replaced_restore", "id": version, "holder": HOLDER});
        if let Some(r) = rev {
            v["rev"] = json!(r);
        }
        let now = self.local_request(v)?;
        let item = idn_library::Item::from_json(&now)
            .ok_or_else(|| LibraryRefusal::Refused(NOT_AN_ITEM.into()))?;
        self.note_item(&item);
        Ok(to_library_item(item))
    }

    /// Item `item` as the library answered a change of it: the map takes its revision at
    /// once (the feed tells it too, a moment later).
    pub(crate) fn note_item(&self, item: &idn_library::Item) {
        if let Some(f) = write(&self.items).get_mut(&item.id) {
            f.rev = item.rev;
            f.sha256 = item.sha256.clone();
        }
    }

    /// An item with this SHA-256 (the first by ID), if the library has one.
    pub fn by_sha(&self, sha: &str) -> Option<(String, PathBuf)> {
        if !self.is_open() {
            return None;
        }
        read(&self.items)
            .iter()
            .filter(|(_, f)| f.sha256.as_deref() == Some(sha))
            .map(|(id, f)| (id.clone(), f.path.clone()))
            .min_by(|a, b| a.0.cmp(&b.0))
    }

    /// Item `id` as the Codex knows it (an ID merged into another item: that item's).
    pub fn item(&self, id: &str) -> Option<ItemFile> {
        let items = read(&self.items);
        if let Some(f) = items.get(id) {
            return Some(f.clone());
        }
        let kept = read(&self.aliases).get(id).cloned()?;
        items.get(&kept).cloned()
    }

    /// `GET /codex/library`: the items whose path or title holds every word of `q` (any case),
    /// of `kind` (`video`, `picture`, `sound`; `None`: any of those three, never the library's
    /// other kinds such as fonts or documents), by
    /// path, at most `limit`. Blocking (IDN looks at the folder for files copied in by hand). `None` while the
    /// library isn't open.
    pub fn list(
        &self,
        q: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Option<protocol::LibraryItems> {
        let server = self.server()?;
        let words: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
        let mut items: Vec<protocol::LibraryItem> = server
            .catalog()
            .items
            .into_iter()
            .filter(|i| match kind {
                Some(k) => i.kind == k,
                None => MEDIA_KINDS.contains(&i.kind.as_str()),
            })
            .filter(|i| {
                let hay = format!("{} {}", i.path, i.title).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .map(to_library_item)
            .collect();
        items.sort_by_key(|i| i.path.to_lowercase());
        let total = items.len() as u32;
        items.truncate(limit);
        Some(protocol::LibraryItems { items, total })
    }

    /// Every item: ID → its file (a copy).
    pub fn items(&self) -> HashMap<String, ItemFile> {
        read(&self.items).clone()
    }

    /// Takes the file `path` (on this box, its name the item's name) into the library's
    /// `folder`, moved (IDN's `import`; blocking: IDN reads the file for its SHA-256). The
    /// item, and whether the library had the same bytes already (then nothing was moved: the
    /// file is still at `path`).
    pub fn import(&self, path: &Path, folder: &str) -> std::io::Result<(String, String, bool)> {
        let server = self.server().ok_or_else(|| {
            std::io::Error::other(
                self.problem()
                    .unwrap_or_else(|| "this box has no media library".into()),
            )
        })?;
        let e = server.import(path, folder, false)?;
        let existed = path.exists();
        let sha = e.sha256.clone().unwrap_or_default();
        if let Some(p) = server.path_of(&e.id) {
            write(&self.items).insert(
                e.id.clone(),
                ItemFile {
                    path: p,
                    sha256: e.sha256.clone(),
                    rev: e.rev,
                    size: e.size,
                    coming: false,
                    cloud: false,
                    returning: false,
                },
            );
        }
        Ok((e.id, sha, existed))
    }

    /// Attaches item `id` to item `to` with `role` (IDN's `attach`, as the Codex): it goes with
    /// `to` from now on (into the trash and back). The item now. Blocking.
    pub fn attach(
        &self,
        id: &str,
        to: &str,
        role: &str,
    ) -> Result<idn_library::Item, LibraryRefusal> {
        let now = self.local_request(json!({"op": "attach", "id": id, "to": to, "role": role}))?;
        let item = idn_library::Item::from_json(&now).ok_or_else(|| {
            LibraryRefusal::Refused("the media library's answer can't be read".into())
        })?;
        self.note_item(&item);
        Ok(item)
    }

    /// Item `id` as the library lists it now (on the box hosting the library; `None`
    /// elsewhere, or no such item).
    pub fn catalog_item(&self, id: &str) -> Option<idn_library::Item> {
        self.server()?.item(id)
    }

    /// Deletes item `id` into the library's trash, by `by`, although the Codex marks it in use
    /// (its id typed back: a person asked for it, such as an admin removing a presentation's
    /// original file). Restorable from the library's trash for its days. Blocking.
    pub fn delete_item(&self, id: &str, by: &str) -> Result<(), String> {
        let server = self.server().ok_or_else(|| {
            self.problem()
                .unwrap_or_else(|| "this box has no media library".into())
        })?;
        server.delete(id, by, Some(id)).map(|_| ())
    }

    /// Replaces the Codex's "in use" marks with `ids` (`used`: which live collections use
    /// which item, for the change announcements). Blocking (IDN writes its index).
    ///
    /// IDN keeps only marks of items in the library or its trash (Beta8: other ids are
    /// dropped silently), so ids the documents name that the library doesn't have (a missing
    /// item) are left out here: the marks then match, and nothing is written again at every
    /// refresh. At most [`MAX_MARKS`] are marked (the rest said once, as a warning).
    pub fn set_marks(
        &self,
        ids: &BTreeSet<String>,
        used: HashMap<String, BTreeSet<CollectionId>>,
    ) -> Result<usize, String> {
        *write(&self.used) = used;
        let Some(server) = self.server() else {
            return Ok(0);
        };
        let now: BTreeSet<String> = server.marked(HOLDER).into_iter().collect();
        let trash: HashSet<String> = if ids.iter().any(|id| !now.contains(id)) {
            server.trash()["items"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|t| t["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        let (want, over) = marks_wanted(ids, &now, |id| {
            server.rel_path(id).is_some() || trash.contains(id)
        });
        if self.marks_over.swap(over, Ordering::Relaxed) != over && over > 0 {
            tracing::warn!(
                over,
                "more media in use than the library marks ({MAX_MARKS}): {over} items aren't marked in use (the library may delete them without asking)"
            );
        }
        // (Nothing to write when they are what they should be.)
        if now == want {
            return Ok(want.len());
        }
        let want: Vec<String> = want.into_iter().collect();
        // (`want` holds only items the library has, so `unknown` is empty but for one deleted
        // in between: the next look drops it.)
        server.marks(HOLDER, "set", &want).map(|m| m.count)
    }

    /// The items the Codex marks in use now, sorted (IDN's `marked`, read only).
    pub fn marked(&self) -> Vec<String> {
        let mut v = self.server().map(|s| s.marked(HOLDER)).unwrap_or_default();
        v.sort();
        v
    }

    /// Adds `ids` to the Codex's "in use" marks (an upload's new item, a relink).
    pub fn add_marks(&self, ids: &[String]) {
        if let Some(server) = self.server()
            && !ids.is_empty()
            && let Err(e) = server.marks(HOLDER, "add", ids)
        {
            tracing::warn!("marking media in use: {e}");
        }
    }

    /// The sets and items' data the library's feed told changed since the last call (the
    /// bins' sets read them back, the files' settings follow them).
    pub fn take_changed(&self) -> Followed {
        std::mem::take(&mut *crate::lock(&self.changed))
    }

    /// Waits until the feed told a change of a set or of an item's data.
    pub async fn wait_changed(&self) {
        self.followed.notified().await;
    }

    fn note_followed(&self, f: impl FnOnce(&mut Followed)) {
        let mut changed = crate::lock(&self.changed);
        f(&mut changed);
        let sets = !changed.sets.is_empty() || changed.all;
        drop(changed);
        self.followed.notify_one();
        if sets {
            self.bins_due.notify_one();
        }
    }

    /// The bins' sets are due a pass (after a write; [`super::bin_sets`]).
    pub fn bins_due(&self) {
        self.bins_due.notify_one();
    }

    /// Waits until the bins' sets are due a pass.
    pub async fn wait_bins_due(&self) {
        self.bins_due.notified().await;
    }

    /// The sets the Codex holds for its bins, as its last pass left them (`None` before the
    /// first, or where this box hosts no library).
    pub fn sets_in_use(&self) -> Option<usize> {
        if !self.is_open() {
            return None;
        }
        match self.sets_in_use.load(Ordering::Relaxed) {
            0 => None,
            n => Some(n),
        }
    }

    /// The bins' sets' pass counted the sets the Codex holds.
    pub fn note_sets_in_use(&self, n: usize) {
        self.sets_in_use.store(n, Ordering::Relaxed);
    }

    /// The id item `id` answers as (a copy merged into another: that item's), as last looked
    /// at.
    pub fn canonical(&self, id: &str) -> String {
        if read(&self.items).contains_key(id) {
            return id.to_string();
        }
        read(&self.aliases)
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    /// The id the library lists item `id` under now (itself, or the item a merged copy
    /// answers as), `None` when it lists no such item.
    pub fn listed_as(&self, id: &str) -> Option<String> {
        let c = self.canonical(id);
        read(&self.items).contains_key(&c).then_some(c)
    }

    /// Asks for the marks to be set again (after writes that change media references), and
    /// the bins' sets a pass.
    pub fn marks_due(&self) {
        self.marks_due.notify_one();
        self.bins_due.notify_one();
    }

    /// Waits until the marks are due.
    pub async fn wait_marks_due(&self) {
        self.marks_due.notified().await;
    }

    /// This box is a show box (Codex role `client`): its own library (if open) closes, and
    /// library items come from `cache` (IDN's cache of the site's Codex's library; `None`
    /// until the Codex is found).
    pub fn set_remote(&self, cache: Option<Arc<Cache>>) {
        if self.is_open() {
            self.close();
        }
        if self.stop.load(Ordering::Relaxed) {
            return;
        }
        let was_remote = self.is_remote();
        *write(&self.state) = State::Remote(cache);
        // (Another cache: nothing is asked of it yet.)
        *crate::lock(&self.turns) = Turns::default();
        // (A show box's fonts come from its mirror; another Codex's are another list.)
        if !was_remote {
            self.set_fonts(Vec::new());
        }
    }

    /// This box is a show box (Codex role `client`).
    pub fn is_remote(&self) -> bool {
        matches!(*read(&self.state), State::Remote(_))
    }

    /// The show box's cache, once the site's Codex has been found.
    pub fn cache(&self) -> Option<Arc<Cache>> {
        match &*read(&self.state) {
            State::Remote(c) => c.clone(),
            _ => None,
        }
    }

    /// On a show box: item `id` is wanted now (a cue that uses it was triggered); copied
    /// before the pinned items still missing. Whether it is here already.
    pub fn want(&self, id: &str) -> bool {
        let Some(cache) = self.cache() else {
            return false;
        };
        if matches!(cache.state(id), ItemState::Local(_)) {
            return true;
        }
        cache.want(id);
        let mut t = crate::lock(&self.turns);
        t.ask(&[id.to_string()]);
        first_to_cache(&cache, &mut t);
        false
    }

    /// Brings the files of items `ids` here before the others still on their way: copies on a
    /// show box; on the library's box files a restore from a backup fetches, and those only in
    /// the cloud. What was asked for before comes right after them. Those here already are
    /// passed over.
    pub fn bring_first(&self, ids: &[String]) {
        if let Some(cache) = self.cache() {
            let mut t = crate::lock(&self.turns);
            t.ask(ids);
            first_to_cache(&cache, &mut t);
            return;
        }
        if !self.is_open() {
            return;
        }
        let ids: Vec<String> = ids.iter().map(|id| self.canonical(id)).collect();
        let (cloud, ids): (Vec<String>, Vec<String>) =
            (ids.into_iter()).partition(|id| self.item(id).is_some_and(|f| f.cloud));
        self.cloud.ask(&cloud);
        let mut t = crate::lock(&self.turns);
        t.ask(&ids);
        self.send_turns(&mut t);
    }

    /// Item `id`'s file is about to be used from its path: it isn't sent off to the cloud just
    /// now (on the library's box).
    pub fn note_read(&self, id: &str) {
        if let Some(server) = self.server() {
            server.note_item_read(&self.canonical(id));
        }
    }

    /// The files of items `ids` (the upcoming, marked and recently used playlists', [`super::keep`]) come in
    /// this order right after those people asked for ([`MediaLibrary::bring_first`]), before the
    /// others.
    pub fn bring_next(&self, ids: &[String]) {
        let mut t = crate::lock(&self.turns);
        t.planned = ids.to_vec();
        match self.cache() {
            Some(cache) => {
                t.asked.retain(|id| {
                    !matches!(cache.state(id), ItemState::Local(_) | ItemState::Missing)
                });
                first_to_cache(&cache, &mut t);
            }
            None => self.send_turns(&mut t),
        }
    }

    /// Tells IDN the order of a restore's items: those asked for, then the planned ones. (IDN
    /// forgets the earlier list with each new one: it is kept here.)
    fn send_turns(&self, t: &mut Turns) {
        let Some(server) = self.server() else { return };
        let coming = |ids: &[String]| -> Vec<String> {
            ids.iter()
                .map(|id| self.canonical(id))
                .filter(|id| self.item(id).is_some_and(|f| f.coming))
                .collect()
        };
        let mut seen = HashSet::new();
        t.asked = coming(&t.asked);
        t.asked.retain(|id| seen.insert(id.clone()));
        let mut now = t.asked.clone();
        now.extend(
            coming(&t.planned)
                .into_iter()
                .filter(|id| seen.insert(id.clone())),
        );
        if t.sent == now {
            return;
        }
        if !now.is_empty()
            && let Err(e) = server.coming_first(&now)
        {
            // The restore ended meanwhile.
            tracing::debug!("media first: {e}");
        }
        t.sent = now;
    }

    /// A restore from a backup is bringing items' files back.
    pub fn restoring(&self) -> bool {
        self.server().is_some_and(|s| s.coming_now().is_some())
    }

    /// How much of item `id` is on this box.
    pub fn arrival(&self, id: &str) -> Arrival {
        match &*read(&self.state) {
            State::Open(server) => match self.item(id) {
                None => Arrival::Missing,
                Some(f) if f.cloud => self.cloud_arrival(server, &self.canonical(id)),
                Some(f) if !f.coming => Arrival::Here,
                Some(_) => match server.item(&self.canonical(id)).and_then(|i| i.coming) {
                    None => Arrival::Here,
                    // (Partly here already: its other files wait for their turn.)
                    Some(c) if !c.fetching && c.owed_bytes >= c.bytes => Arrival::Waiting,
                    Some(c) => Arrival::Coming(part(c.bytes.saturating_sub(c.owed_bytes), c.bytes)),
                },
            },
            State::Remote(None) => Arrival::Waiting,
            State::Remote(Some(cache)) => match cache.state(id) {
                ItemState::Local(_) => Arrival::Here,
                ItemState::Fetching { done, total } => Arrival::Coming(part(done, total)),
                ItemState::Waiting => Arrival::Waiting,
                ref s @ ItemState::Failed(_) => {
                    coming_back(s).map_or(Arrival::Missing, Arrival::Coming)
                }
                ItemState::Missing => Arrival::Missing,
                _ => Arrival::Elsewhere,
            },
            State::Closed | State::Failed(_) => Arrival::Missing,
        }
    }

    /// How far item `id`, whose file is only in the cloud, is on its way back.
    fn cloud_arrival(&self, server: &LibraryServer, id: &str) -> Arrival {
        let Some(i) = server.item(id) else {
            return Arrival::Missing;
        };
        if !i.archived {
            return Arrival::Here;
        }
        if i.cloud.moving.as_deref() == Some("down") {
            return Arrival::Coming(part(i.cloud.done, i.cloud.total));
        }
        if (i.cloud.failed.as_ref()).is_some_and(|f| super::cloud_library::lost(&f.code)) {
            return Arrival::Missing;
        }
        if i.cloud.waiting || self.cloud.asked(id) {
            return Arrival::Waiting;
        }
        Arrival::Elsewhere
    }

    /// How much of item `id`, on its way here now, has come, percent.
    pub fn percent(&self, id: &str) -> Option<u8> {
        match self.arrival(id) {
            Arrival::Coming(p) => Some(per_cent(p)),
            _ => None,
        }
    }

    /// Item `id` is only in the cloud, and not on its way back.
    pub fn in_cloud(&self, id: &str) -> bool {
        self.is_open()
            && self.item(id).is_some_and(|f| f.cloud)
            && self.arrival(id) == Arrival::Elsewhere
    }

    /// Item `id` is in the library but not on this box yet: on a show box being copied,
    /// waiting, or copied when triggered; on the library's box still being restored, or in the
    /// cloud.
    pub fn copying(&self, id: &str) -> bool {
        match &*read(&self.state) {
            State::Remote(None) => true,
            State::Remote(Some(cache)) => match cache.state(id) {
                ItemState::Fetching { .. } | ItemState::Waiting | ItemState::NotLocal => true,
                s => coming_back(&s).is_some(),
            },
            State::Open(_) => self.item(id).is_some_and(|f| f.coming || f.cloud),
            _ => false,
        }
    }

    /// The server stops: no more following, and the library closes (see
    /// [`MediaLibrary::close`]); a show box's cache stops.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.close();
        let state = std::mem::replace(&mut *write(&self.state), State::Closed);
        drop(state);
    }

    /// Closes the library (`LibraryServer::close`: IDN writes what it hadn't yet), so it can
    /// be opened again at once (by a server started next on the same folder, or this one when
    /// the box hosts the Codex again). No more following.
    pub fn close(&self) {
        let state = {
            let mut st = write(&self.state);
            if !matches!(*st, State::Open(_)) {
                return;
            }
            std::mem::replace(&mut *st, State::Closed)
        };
        let follower = crate::lock(&self.follower).take();
        if let Some(h) = follower
            && h.thread().id() != std::thread::current().id()
        {
            let _ = h.join();
        }
        self.set_fonts(Vec::new());
        if let State::Open(server) = state {
            // IDN's close: returns once its work has stopped and its index is saved (up to
            // 10 s while a request still holds it; then it ends with that request).
            match server.close() {
                Ok(()) => tracing::info!("Codex: media library closed"),
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => tracing::warn!(
                    "Codex: the media library is still in use while the server stops; it closes when that ends: {e}"
                ),
                Err(e) => tracing::warn!("Codex: closing the media library: {e}"),
            }
        }
    }

    fn announce(&self, ids: &HashSet<String>) {
        let Some(events) = self.events.get() else {
            return;
        };
        let used = read(&self.used);
        let mut collections = BTreeSet::new();
        for id in ids {
            if let Some(c) = used.get(id) {
                collections.extend(c.iter().copied());
            }
        }
        for c in collections {
            let _ = events.send(Arc::new(ServerMessage::CodexChanged {
                parts: vec![CodexPart::Media],
                collection: Some(c),
            }));
        }
    }
}

/// Follows the library's changes into the Codex's map (see the module docs), until the server
/// stops or the library closes.
fn follow(
    me: std::sync::Weak<MediaLibrary>,
    server: std::sync::Weak<LibraryServer>,
    mut since: u64,
) {
    loop {
        let (Some(lib), Some(srv)) = (me.upgrade(), server.upgrade()) else {
            return;
        };
        if lib.stop.load(Ordering::Relaxed) || !lib.is_open() {
            return;
        }
        drop(lib);
        let (changes, next, missed) = srv.changes(since, FOLLOW_WAIT);
        let Some(lib) = me.upgrade() else { return };
        let mut touched = HashSet::new();
        // A font came, changed or went: the fonts are read again.
        let mut fonts = missed;
        if missed {
            // Some changes are no longer kept: the whole map again.
            let (items, aliases) = whole_map(&srv);
            let mut map = write(&lib.items);
            for (id, f) in map.iter() {
                if items.get(id) != Some(f) {
                    touched.insert(id.clone());
                }
            }
            for id in items.keys() {
                if !map.contains_key(id) {
                    touched.insert(id.clone());
                }
            }
            *map = items;
            drop(map);
            let mut known = write(&lib.aliases);
            for (id, kept) in known.iter().chain(aliases.iter()) {
                if known.get(id) != aliases.get(id) {
                    touched.insert(id.clone());
                    touched.insert(kept.clone());
                }
            }
            *known = aliases;
            drop(known);
            lib.note_followed(|f| f.all = true);
        } else {
            // Each change's item looked at again, whatever its kind (kinds this Codex doesn't
            // know, such as a set's change, are only that: a set's id is no item). A merge
            // makes its id an alias of the kept item, never a removal; an unmerge ends that.
            let mut ids: BTreeSet<String> = BTreeSet::new();
            for c in changes {
                match c.kind {
                    "merged" => {
                        let into = c
                            .detail
                            .as_ref()
                            .and_then(|d| d.get("into"))
                            .and_then(Value::as_str);
                        if let Some(into) = into {
                            write(&lib.aliases).insert(c.id.clone(), into.to_string());
                            touched.insert(c.id.clone());
                            ids.insert(into.to_string());
                        }
                    }
                    "unmerged" => {
                        let was = write(&lib.aliases).remove(&c.id);
                        if was.is_some() {
                            touched.insert(c.id.clone());
                        }
                    }
                    // A set's change: no item (its id is a set's), for the bins' sets.
                    "set_changed" => {
                        let id = c.id.clone();
                        lib.note_followed(|f| {
                            f.sets.insert(id);
                        });
                        continue;
                    }
                    // Some program's data on the item (its `rev` is read again below).
                    "data_changed" => {
                        let id = c.id.clone();
                        lib.note_followed(|f| {
                            f.data.insert(id);
                        });
                    }
                    _ => {}
                }
                ids.insert(c.id);
            }
            for id in ids {
                // Whether the item is in the map follows the library's listing (its index,
                // brought up to date by its looks at the folder and told on the feed), never
                // a momentary `path_of`: that one looks at the disk at the time of the call
                // and says `None` while a file is away, before the library has looked. A file
                // back before the library's next look is told nothing more (no `removed`,
                // no `added`): the item must still be here then. So an item listed with its
                // file away stays, at the file the library lists for it ("file not found"
                // when opened), until the library's look tells `removed`.
                let item = srv.item(&id);
                fonts |= match &item {
                    Some(it) => it.kind == FONT_KIND,
                    None => read(&lib.fonts).iter().any(|f| f.id == id),
                };
                // (An id merged into another is no item of its own: its alias says where.)
                let now = item
                    .as_ref()
                    .filter(|it| it.id == id)
                    .and_then(|it| file_of(&srv, it).map(|path| ItemFile::of(path, it)));
                // Its merged copies' ids follow it.
                if let Some(it) = &item {
                    let mut known = write(&lib.aliases);
                    for a in it.aliases.iter().filter(|a| **a != id) {
                        if known.insert(a.clone(), id.clone()).as_ref() != Some(&id) {
                            touched.insert(a.clone());
                        }
                    }
                }
                let mut map = write(&lib.items);
                let before = match &now {
                    Some(f) => map.insert(id.clone(), f.clone()),
                    None => map.remove(&id),
                };
                if before != now {
                    // Its merged copies' ids change with it.
                    let known = read(&lib.aliases);
                    touched.extend(
                        known
                            .iter()
                            .filter(|(_, kept)| **kept == id)
                            .map(|(a, _)| a.clone()),
                    );
                    touched.insert(id);
                }
            }
        }
        since = next;
        if fonts {
            lib.refresh_fonts(&srv);
        }
        if !touched.is_empty() {
            lib.announce(&touched);
        }
    }
}

/// The kinds of library items the Codex's media are: the library also indexes fonts,
/// documents, subtitles and other files (IDN Beta64), which are no media of ours.
pub const MEDIA_KINDS: [&str; 3] = ["video", "picture", "sound"];

/// The library's whole map: item ID → its file, and merged ID → the item it answers as.
fn whole_map(srv: &LibraryServer) -> (HashMap<String, ItemFile>, HashMap<String, String>) {
    let mut items = HashMap::new();
    let mut aliases = HashMap::new();
    for it in srv.catalog().items {
        for a in &it.aliases {
            aliases.insert(a.clone(), it.id.clone());
        }
        if let Some(path) = file_of(srv, &it) {
            items.insert(it.id.clone(), ItemFile::of(path, &it));
        }
    }
    (items, aliases)
}

/// The file of listed item `it`: where it is now (`path_of`), else, while the library still
/// lists it with its file away (the file gone a moment, the library not looked yet), the file
/// its listed path names: in the library's folder, or for `@NAME/…` in the indexed folder
/// `NAME` (`roots`). `None` only for an item of an indexed folder no longer indexed.
fn file_of(srv: &LibraryServer, it: &idn_library::Item) -> Option<PathBuf> {
    if let Some(p) = srv.path_of(&it.id) {
        return Some(p);
    }
    match it.path.strip_prefix('@') {
        None => Some(srv.dir().join(&it.path)),
        Some(rest) => {
            let (root, inner) = rest.split_once('/')?;
            let base = srv.roots()["roots"][root].as_str().map(PathBuf::from)?;
            Some(base.join(inner))
        }
    }
}

/// The library folder an import into a collection goes to: the collection's name, made a
/// plain folder name (no `/`, `\`, `:` or characters Windows refuses; not hidden, not `@`).
pub fn folder_for(name: &str, id: CollectionId) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\<>:"|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    let s = s
        .trim()
        .trim_start_matches(['.', '@'])
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string();
    if s.is_empty() {
        format!("Collection {}", &id.to_string()[..8])
    } else {
        s
    }
}

/// The font files the Codex takes (the endings the renderer's font database reads).
pub const FONT_ENDINGS: &[&str] = &["ttf", "otf", "ttc", "otc"];

/// A font file's name (an ending of [`FONT_ENDINGS`], any case): uploaded into
/// [`FONTS_FOLDER`], no media asset of the Codex's. (`idn_library::kind_of` names only media
/// kinds, so the Codex decides this itself; the library makes such a file an item of kind
/// `font` when it takes it in.)
pub fn takes_font(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| FONT_ENDINGS.iter().any(|f| e.eq_ignore_ascii_case(f)))
}

/// The library's fonts as the Codex tells clients (`GET /codex/fonts`): this box's, each
/// with where it stands on the show boxes that told it at their last poll (on the box hosting
/// the Codex).
pub fn library_fonts(sh: &crate::Shared) -> protocol::LibraryFonts {
    let boxes = if sh.codex_is_host() {
        sh.codex_link().box_fonts()
    } else {
        Vec::new()
    };
    protocol::LibraryFonts {
        fonts: sh
            .library()
            .fonts()
            .iter()
            .map(|f| {
                let mut p = f.to_protocol();
                p.boxes = boxes
                    .iter()
                    .filter_map(|b| {
                        b.fonts.items.get(&f.id).map(|s| protocol::LibraryFontBox {
                            name: b.name.clone(),
                            state: *s,
                        })
                    })
                    .collect();
                p
            })
            .collect(),
    }
}

/// What a show box tells the site's Codex of its fonts at each poll ([`super::link::HELLO`]):
/// where the library's fonts stand here, and the fonts its collection uses that it lacks
/// (`None` on a box that isn't a show box).
pub fn box_fonts(sh: &crate::Shared) -> Option<super::link::BoxFonts> {
    if !sh.library().is_remote() {
        return None;
    }
    Some(super::link::BoxFonts {
        items: sh
            .library()
            .fonts()
            .into_iter()
            .map(|f| (f.id, f.state))
            .collect(),
        missing: sh.fonts_missing(),
    })
}

/// A file name the library takes as media: IDN knows its ending as video, picture or sound
/// (its own endings and Vesper's, [`take_vesper_endings`]); its other kinds (fonts,
/// documents, …) are no media of ours.
pub fn takes(name: &str) -> bool {
    take_vesper_endings();
    idn_library::kind_of(name).is_some_and(|k| MEDIA_KINDS.contains(&k))
}

type ProbeKey = (PathBuf, u64, u128);

/// Probes of media files, each file probed once (by its path, size and modification time),
/// whoever asks first: IDN's background prober or the media worker. Bounded.
#[derive(Default)]
pub struct ProbeMemo {
    m: Mutex<Memo>,
    cv: Condvar,
}

#[derive(Default)]
struct Memo {
    done: HashMap<ProbeKey, Result<MediaProbe, String>>,
    order: VecDeque<ProbeKey>,
    running: HashSet<ProbeKey>,
    /// Probes run per file (diagnostics and tests).
    runs: HashMap<PathBuf, u32>,
}

/// Probes kept.
const MEMO_SIZE: usize = 4096;

fn key_of(path: &Path) -> Option<ProbeKey> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((path.to_path_buf(), m.len(), t))
}

impl ProbeMemo {
    /// The media facts of `path` (`kind` from its name): probed now unless probed already
    /// (or being probed: then waited for). Run it at low priority (the caller's thread).
    pub fn probe(&self, path: &Path, kind: MediaKind) -> Result<MediaProbe, String> {
        let Some(key) = key_of(path) else {
            return Err(format!("{} can't be read", path.display()));
        };
        {
            let mut m = crate::lock(&self.m);
            loop {
                if let Some(r) = m.done.get(&key) {
                    return r.clone();
                }
                if !m.running.contains(&key) {
                    m.running.insert(key.clone());
                    break;
                }
                m = self
                    .cv
                    .wait_timeout(m, Duration::from_millis(500))
                    .map(|(g, _)| g)
                    .unwrap_or_else(|e| e.into_inner().0);
            }
        }
        let r = super::worker::probe_file(path, kind);
        let mut m = crate::lock(&self.m);
        m.running.remove(&key);
        *m.runs.entry(key.0.clone()).or_default() += 1;
        if m.done.insert(key.clone(), r.clone()).is_none() {
            m.order.push_back(key);
        }
        while m.order.len() > MEMO_SIZE {
            if let Some(old) = m.order.pop_front() {
                m.done.remove(&old);
            }
        }
        drop(m);
        self.cv.notify_all();
        r
    }

    /// How many times the file at `path` was probed (each change of it once).
    pub fn runs(&self, path: &Path) -> u32 {
        crate::lock(&self.m).runs.get(path).copied().unwrap_or(0)
    }

    /// IDN's prober: the facts the library lists (duration, size in pixels, codec, alpha,
    /// sound tracks), probed on a thread of its own at low priority. `None` when the file
    /// can't be read.
    pub fn facts(&self, path: &Path) -> Option<Value> {
        let name = path.file_name()?.to_string_lossy().to_string();
        let (_, ext) = blobs::split_name(&name);
        let kind = blobs::kind_for(&ext).unwrap_or(MediaKind::Unknown);
        let probed = std::thread::scope(|s| {
            s.spawn(|| {
                super::disk::lower_thread_priority();
                self.probe(path, kind)
            })
            .join()
            .ok()
        })?;
        let p = probed.ok()?;
        let (audio_tracks, sound_tracks) = sound_tracks(path, p.has_audio);
        Some(json!({
            "duration": p.duration,
            "width": p.width,
            "height": p.height,
            "codec": p.codec,
            "alpha": p.has_alpha,
            "audio_tracks": audio_tracks,
            "sound_tracks": sound_tracks,
        }))
    }
}

/// How many sound tracks the file at `path` has and what it says of each, as IDN's media
/// worker reads them (a transcript can be of any). Our own probe only tells whether there is
/// sound (`has`): without the worker's word, one track.
fn sound_tracks(path: &Path, has: Option<bool>) -> (Value, Value) {
    if has == Some(true) {
        let stop = AtomicBool::new(false);
        match idn_common::media_worker::facts(path, Duration::from_secs(30), &stop) {
            Ok(mut f) if f["audio_tracks"].is_u64() => {
                return (f["audio_tracks"].take(), f["sound_tracks"].take());
            }
            Ok(_) => {}
            Err(e) => tracing::debug!("the sound tracks of {}: {e}", path.display()),
        }
    }
    (json!(has.map(u32::from)), Value::Null)
}

/// The marks to hold, from the items the documents use (`ids`): the ones the library has
/// (`known`: in it or its trash), at most [`MAX_MARKS`], the ones marked `now` first (a clipped
/// set doesn't change at every refresh). With how many were left out past the limit.
fn marks_wanted(
    ids: &BTreeSet<String>,
    now: &BTreeSet<String>,
    known: impl Fn(&str) -> bool,
) -> (BTreeSet<String>, usize) {
    let (kept, new): (Vec<&String>, Vec<&String>) = ids
        .iter()
        .filter(|id| now.contains(*id) || known(id))
        .partition(|id| now.contains(*id));
    let all = kept.len() + new.len();
    let want: BTreeSet<String> = kept
        .into_iter()
        .chain(new)
        .take(MAX_MARKS)
        .cloned()
        .collect();
    (want, all.saturating_sub(MAX_MARKS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn marks_leave_out_items_the_library_doesnt_have() {
        let known = |id: &str| id != "gone";
        // An id the library doesn't have: not asked for, so the marks match.
        let (want, over) = marks_wanted(&set(&["a", "b", "gone"]), &set(&["a", "b"]), known);
        assert_eq!((want, over), (set(&["a", "b"]), 0));
        // A new one it has is added; one no longer used goes.
        let (want, _) = marks_wanted(&set(&["a", "c", "gone"]), &set(&["a", "b"]), known);
        assert_eq!(want, set(&["a", "c"]));
    }

    #[test]
    fn marks_stay_inside_the_limit() {
        let ids: BTreeSet<String> = (0..MAX_MARKS + 5).map(|i| format!("i{i:05}")).collect();
        // The ones marked now are kept first: the set doesn't change at every refresh.
        let now: BTreeSet<String> = ids.iter().rev().take(10).cloned().collect();
        let (want, over) = marks_wanted(&ids, &now, |_| true);
        assert_eq!((want.len(), over), (MAX_MARKS, 5));
        assert!(now.is_subset(&want));
        let (again, _) = marks_wanted(&ids, &want, |_| true);
        assert_eq!(again, want);
    }

    /// A library written by IDN Beta63 (its `.library/index.json`, as that release wrote it
    /// for these three synthetic files) opens on the pinned release with every item under
    /// its old ID: the assets' `AssetLocation::Library {id, sha256}` keep finding their
    /// files after the upgrade (IDN writes the index in a new form at the first start).
    #[test]
    fn a_library_from_idn_beta63_keeps_its_item_ids() {
        const MTIME: u64 = 1_797_322_095;
        const INDEX: &str = r#"{"items":[{"added":1797322095,"id":"5431907d9966f020","mtime":1797322095,"path":"synthetic-three.wav","sha256":"ad71b362fa922f900f3de60d59102620d55391c2daad2bb08c7e36c9536aa8c4","size":660,"tags":[],"title":""},{"added":1797322095,"id":"6602201d383a7eee","mtime":1797322095,"path":"Backgrounds/synthetic-two.mp4","sha256":"ec116822b478976c0efc4b3db6237ad27e1a04e4c85166abda1e58ebcd0ab356","size":1000,"tags":[],"title":""},{"added":1797322095,"id":"ef3e31795d2df7e2","mtime":1797322095,"path":"Backgrounds/synthetic-one.png","sha256":"c7541996d00fc6b14efad07597da8fbd009204451a638501f235ef33d882aad4","size":880,"tags":[],"title":""}],"marks":{},"roots":{},"seq":6,"trash":[],"trash_days":30}"#;
        let files: [(&str, Vec<u8>, &str, &str); 3] = [
            (
                "Backgrounds/synthetic-one.png",
                b"synthetic picture one ".repeat(40),
                "ef3e31795d2df7e2",
                "c7541996d00fc6b14efad07597da8fbd009204451a638501f235ef33d882aad4",
            ),
            (
                "Backgrounds/synthetic-two.mp4",
                b"synthetic video two ".repeat(50),
                "6602201d383a7eee",
                "ec116822b478976c0efc4b3db6237ad27e1a04e4c85166abda1e58ebcd0ab356",
            ),
            (
                "synthetic-three.wav",
                b"synthetic sound three ".repeat(30),
                "5431907d9966f020",
                "ad71b362fa922f900f3de60d59102620d55391c2daad2bb08c7e36c9536aa8c4",
            ),
        ];
        let dir =
            std::env::temp_dir().join(format!("vesper-codex-beta63-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("Backgrounds")).unwrap();
        std::fs::create_dir_all(dir.join(".library")).unwrap();
        let then = std::time::UNIX_EPOCH + Duration::from_secs(MTIME);
        for (path, bytes, _, _) in &files {
            std::fs::write(dir.join(path), bytes).unwrap();
            let f = std::fs::File::options()
                .write(true)
                .open(dir.join(path))
                .unwrap();
            f.set_modified(then).unwrap();
        }
        std::fs::write(dir.join(".library/index.json"), INDEX).unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        assert!(lib.server().is_some(), "the old library opens");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        for (path, _, id, sha256) in &files {
            loop {
                if let Some(item) = lib.item(id) {
                    assert_eq!(item.path, dir.join(path), "item {id}");
                    assert_eq!(item.sha256.as_deref(), Some(*sha256), "item {id}");
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "item {id} ({path}) is not in the library under its old ID"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        assert_eq!(lib.list("", None, 100).unwrap().total, 3, "no item twice");
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A restore from a backup lists items before their files are here: the Codex says they
    /// are on their way (never "missing"), brings the asked ones first with what was asked
    /// before right after them, and plays them once they are in. Synthetic files.
    #[test]
    fn a_restores_items_are_on_their_way_until_their_files_are_here() {
        let root =
            std::env::temp_dir().join(format!("vesper-codex-coming-{}", uuid::Uuid::new_v4()));
        let (from, to) = (root.join("lost"), root.join("new"));
        let wait = |what: &str, ok: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while !ok() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for n in ["one", "two", "three"] {
            let bytes = format!("synthetic picture {n} ").repeat(64);
            std::fs::write(from.join(format!("{n}.png")), bytes).unwrap();
        }
        let lost = MediaLibrary::new();
        lost.ensure_open(&from);
        wait("the lost library lists its files", &|| {
            lost.items().len() == 3
        });
        let ids: HashMap<String, String> = lost
            .server()
            .unwrap()
            .catalog()
            .items
            .into_iter()
            .map(|i| (i.path, i.id))
            .collect();
        lost.stop();
        let copy: Value =
            serde_json::from_str(&idn_library::index::readable_index(&from).unwrap()).unwrap();

        let lib = MediaLibrary::new();
        lib.ensure_open(&to);
        let srv = lib.server().unwrap();
        let paths: Vec<(String, String)> = ids.keys().map(|p| (p.clone(), p.clone())).collect();
        let expected = srv.expect_back(&copy, &paths).unwrap();
        assert_eq!(expected.expected, 3);
        let files: Vec<(String, u64)> = ids
            .keys()
            .map(|p| (p.clone(), std::fs::metadata(from.join(p)).unwrap().len()))
            .collect();
        srv.coming_begin(&files).unwrap();
        let (one, two, three) = (&ids["one.png"], &ids["two.png"], &ids["three.png"]);
        wait("the items are on their way", &|| {
            [one, two, three]
                .iter()
                .all(|i| lib.arrival(i) == Arrival::Waiting)
        });
        assert!(lib.copying(one));
        assert!(lib.resolve(one).unwrap_err().contains("coming back"));

        lib.bring_first(std::slice::from_ref(two));
        lib.bring_first(std::slice::from_ref(three));
        let turns = ["three.png", "two.png", "one.png"].map(|p| srv.coming_turn(p));
        assert!(
            turns.is_sorted_by(|a, b| a < b),
            "newest asked first: {turns:?}"
        );
        // The planned ones come after those asked for, whichever was said first.
        lib.bring_first(std::slice::from_ref(one));
        lib.bring_next(&[two.clone(), three.clone()]);
        let turns = ["one.png", "three.png", "two.png"].map(|p| srv.coming_turn(p));
        assert!(turns.is_sorted_by(|a, b| a < b), "asked first: {turns:?}");

        for (path, time, _) in &expected.times {
            let part = to.join(format!(".{path}.part"));
            std::fs::copy(from.join(path), &part).unwrap();
            let f = std::fs::File::options().write(true).open(&part).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(*time))
                .unwrap();
            drop(f);
            std::fs::rename(&part, to.join(path)).unwrap();
            srv.coming_fetched(path);
        }
        wait("the items are here", &|| {
            [one, two, three]
                .iter()
                .all(|i| lib.arrival(i) == Arrival::Here && lib.resolve(i).is_ok())
        });
        srv.coming_end();
        assert!(!lib.copying(one));
        assert_eq!(lib.arrival("no such item"), Arrival::Missing);
        drop(srv);
        lib.stop();
        std::fs::remove_dir_all(&root).ok();
    }

    /// IDN Beta64's merge: a dropped copy's ID answers as the kept item for ever. The Codex
    /// resolves it to the kept item's file (an asset that used the dropped copy keeps
    /// playing), as soon as the merge is in the library's changes and after the library is
    /// opened again (its whole map read anew). The library's other kinds (here a document)
    /// are no media: not listed. Synthetic files.
    #[test]
    fn a_merged_copy_answers_as_the_kept_item() {
        let dir = std::env::temp_dir().join(format!("vesper-codex-merge-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = b"synthetic picture bytes for a merge test ".repeat(64);
        std::fs::write(dir.join("first.png"), &bytes).unwrap();
        std::fs::write(dir.join("second.png"), &bytes).unwrap();
        std::fs::write(dir.join("notes.txt"), b"synthetic notes").unwrap();
        let wait = |what: &str, mut ok: Box<dyn FnMut() -> bool + '_>| {
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while !ok() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        let srv = lib.server().expect("the library opens");
        let mut pair: Vec<String> = Vec::new();
        wait(
            "the two copies are found",
            Box::new(|| {
                srv.catalog();
                let d = srv.duplicates(None, None);
                pair = d["groups"]
                    .as_array()
                    .and_then(|g| g.first())
                    .and_then(|g| g["items"].as_array())
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|i| i["id"].as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                pair.len() == 2
            }),
        );
        let (keep, dropped) = (pair[0].clone(), pair[1].clone());
        wait(
            "the Codex maps both",
            Box::new(|| lib.resolve(&keep).is_ok() && lib.resolve(&dropped).is_ok()),
        );
        let kept_file = lib.resolve(&keep).unwrap();
        let listed = lib.list("", None, 100).unwrap();
        assert_eq!(listed.total, 2, "only the two pictures: {:?}", listed.items);
        let admin = idn_library::server::Caller {
            role: "admin".into(),
            ..Default::default()
        };
        let merged = srv
            .merge(
                &admin,
                &keep,
                std::slice::from_ref(&dropped),
                "test",
                None,
                false,
            )
            .unwrap();
        assert_eq!(merged["merged"][0], dropped.as_str(), "{merged}");
        wait(
            "the dropped copy answers as the kept item",
            Box::new(|| lib.resolve(&dropped).ok().as_ref() == Some(&kept_file)),
        );
        lib.stop();
        drop(srv);
        // Opened again: the whole map, the alias in it.
        let again = MediaLibrary::new();
        again.ensure_open(&dir);
        assert_eq!(again.resolve(&dropped).ok(), Some(kept_file.clone()));
        assert_eq!(again.resolve(&keep).ok(), Some(kept_file));
        again.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file away a moment (moved out and back before the library's next look at the
    /// folder) stays in the Codex's map: a change told for its item meanwhile (here a new
    /// title; in the field the library's hash or its prober's facts) finds `path_of` saying
    /// `None`, but the library still lists it, and nothing more is told when the file comes
    /// back. Dropping it then lost it for good (bug run 4, X1). Synthetic file.
    #[test]
    fn an_item_whose_file_is_away_a_moment_stays_in_the_map() {
        let dir = std::env::temp_dir().join(format!("vesper-codex-away-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("lib")).unwrap();
        let file = dir.join("lib/clip.mp4");
        std::fs::write(
            &file,
            b"synthetic video bytes for the away test ".repeat(64),
        )
        .unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir.join("lib"));
        let srv = lib.server().expect("the library opens");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let id = loop {
            if let Some(i) = srv.catalog().items.into_iter().find(|i| i.sha256.is_some())
                && lib.item(&i.id).is_some()
            {
                break i.id;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the file is never mapped"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let away = dir.join("away.mp4");
        std::fs::rename(&file, &away).unwrap();
        assert_eq!(srv.path_of(&id), None, "path_of looks at the disk");
        srv.set_info(&id, "Renamed while away", &[]).unwrap();
        // The follower has read the change (it waits at most FOLLOW_WAIT for one).
        std::thread::sleep(FOLLOW_WAIT * 4);
        assert_eq!(
            lib.item(&id).map(|f| f.path),
            Some(file.clone()),
            "still listed by the library: still in the map, at its listed file"
        );
        std::fs::rename(&away, &file).unwrap();
        assert_eq!(lib.resolve(&id).ok(), Some(file.clone()));
        lib.stop();
        drop(srv);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A library opened on `files` (synthetic) in a new folder, once the Codex maps each of
    /// them: the folder, the library, the items' ids in the order given.
    fn library_with(files: &[(&str, Vec<u8>)]) -> (PathBuf, Arc<MediaLibrary>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("vesper-codex-lib-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        let srv = lib.server().expect("the library opens");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let ids = loop {
            let ids: Vec<Option<String>> = files
                .iter()
                .map(|(name, _)| {
                    srv.id_of(name)
                        .filter(|id| lib.item(id).is_some_and(|f| f.sha256.is_some()))
                })
                .collect();
            if ids.iter().all(Option::is_some) {
                break ids.into_iter().flatten().collect();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the files are never mapped"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        (dir, lib, ids)
    }

    /// The Codex's data on an item is written against the revision the writer saw: a change
    /// made elsewhere since is refused with the item as it is now; an overwrite goes ahead and
    /// keeps what it replaced as a version, which can be given back. The item's state and
    /// revision reach clients (listed, and as an asset's library status).
    #[test]
    fn file_data_is_written_against_the_revision_seen() {
        let (dir, lib, ids) = library_with(&[("clip.mp4", b"synthetic clip ".repeat(64))]);
        let id = &ids[0];
        let rev0 = lib.item(id).unwrap().rev;
        let st = lib.item_status(id).unwrap();
        assert_eq!(
            (st.state, st.rev),
            (protocol::LibraryItemState::Local, Some(rev0))
        );
        let a = json!({"relink": {"name": "A"}});
        let now = lib.set_file_data(id, &a, Some(rev0), false).unwrap();
        assert!(now.rev > rev0);
        assert_eq!(
            lib.item(id).unwrap().rev,
            now.rev,
            "the map takes the new revision"
        );
        match lib.set_file_data(id, &json!({"relink": {"name": "B"}}), Some(rev0), false) {
            Err(LibraryRefusal::ChangedElsewhere(theirs)) => {
                assert_eq!(theirs["data"][HOLDER], a, "{theirs}");
                assert_eq!(theirs["rev"], now.rev);
            }
            other => panic!("not refused as changed elsewhere: {other:?}"),
        }
        lib.set_file_data(id, &json!({"relink": {"name": "B"}}), Some(rev0), true)
            .unwrap();
        assert_eq!(lib.file_data(id).unwrap()["relink"]["name"], "B");
        let versions = lib.versions(id).unwrap().versions;
        assert_eq!(versions.len(), 1, "{versions:?}");
        assert_eq!(versions[0].was["data"][HOLDER], a);
        let back = lib.restore_version(&versions[0].id, None).unwrap();
        assert_eq!(lib.file_data(id).unwrap(), a, "given back");
        let listed = lib.list("", None, 10).unwrap();
        assert_eq!(listed.items[0].rev, back.rev);
        assert_eq!(listed.items[0].state, protocol::LibraryItemState::Local);
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A version an overwrite of a set kept is refused as a media item's version before
    /// anything is given back: the set stays as it is.
    #[test]
    fn a_sets_version_is_refused_before_anything_is_restored() {
        let (dir, lib, _) = library_with(&[("clip.mp4", b"synthetic clip ".repeat(64))]);
        let made = lib
            .local_request(json!({"op": "set_make", "name": "First", "holder": HOLDER}))
            .unwrap();
        let set = idn_library::Set::from_json(&made).unwrap();
        lib.local_request(json!({"op": "set_change", "id": set.id, "holder": HOLDER,
                                 "rev": set.rev, "name": "Second"}))
            .unwrap();
        lib.local_request(json!({"op": "set_change", "id": set.id, "holder": HOLDER,
                                 "rev": set.rev, "name": "Third", "overwrite": true}))
            .unwrap();
        let listed = lib.local_request(json!({"op": "replaced"})).unwrap();
        let version = listed["versions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["what"] == "set")
            .expect("the overwrite kept the set's version")["id"]
            .as_str()
            .unwrap()
            .to_string();
        match lib.restore_version(&version, None) {
            Err(LibraryRefusal::Refused(e)) => assert_eq!(e, NOT_AN_ITEM),
            other => panic!("not refused: {other:?}"),
        }
        let sets = lib.local_request(json!({"op": "sets"})).unwrap();
        let now = sets["sets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == set.id.as_str())
            .cloned()
            .unwrap();
        assert_eq!(now["name"], "Third", "nothing was given back: {now}");
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// What was deleted is kept beside the versions of overwrites: a deleted set is no
    /// version of a media item, neither listed as one nor restored as one.
    #[test]
    fn a_deleted_set_is_no_version_of_an_item() {
        let (dir, lib, ids) = library_with(&[("clip.mp4", b"synthetic clip ".repeat(64))]);
        let made = lib
            .local_request(json!({"op": "set_make", "name": "Gone",
                                  "holder": HOLDER}))
            .unwrap();
        let set = idn_library::Set::from_json(&made).unwrap();
        lib.local_request(json!({"op": "set_delete", "id": set.id, "holder": HOLDER}))
            .unwrap();
        let listed = lib.local_request(json!({"op": "replaced"})).unwrap();
        let kept = &listed["versions"][0];
        assert_eq!(
            (&kept["what"], &kept["deleted"]),
            (&json!("set"), &json!(true)),
            "{listed}"
        );
        assert!(lib.versions(&ids[0]).unwrap().versions.is_empty());
        match lib.restore_version(kept["id"].as_str().unwrap(), None) {
            Err(LibraryRefusal::Refused(e)) => assert_eq!(e, NOT_AN_ITEM),
            other => panic!("not refused: {other:?}"),
        }
        let sets = lib.local_request(json!({"op": "sets"})).unwrap();
        assert_eq!(sets["sets"], json!([]), "nothing was given back");
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A library somebody else has open stays closed here, and says so plainly.
    #[test]
    fn a_library_open_elsewhere_says_so() {
        let (dir, lib, _) = library_with(&[]);
        let second = MediaLibrary::new();
        second.ensure_open(&dir);
        assert!(!second.is_open());
        let why = second.problem().unwrap();
        assert!(why.contains("still has the media library open"), "{why}");
        lib.stop();
        second.ensure_open(&dir);
        assert!(second.is_open(), "{:?}", second.problem());
        second.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn folder_names() {
        let id = CollectionId::new();
        assert_eq!(folder_for("Youth", id), "Youth");
        assert_eq!(folder_for(" a/b:c ", id), "a_b_c");
        assert_eq!(folder_for("@NAS", id), "NAS");
        assert_eq!(
            folder_for("..", id),
            format!("Collection {}", &id.to_string()[..8])
        );
        assert!(takes("Clip.MP4") && !takes("notes.txt"));
        for name in [
            "Made-up Serif.ttf",
            "Made-up Serif.TTF",
            "x.otf",
            "x.ttc",
            "x.otc",
        ] {
            assert!(takes_font(name) && !takes(name), "{name}");
        }
        assert!(!takes_font("Clip.mp4") && !takes_font("x.woff2") && !takes_font("ttf"));
    }

    /// IDN's font items (its `fonts` answer, a catalog's items of kind `font`) become the
    /// Codex's fonts: the names the library read from the file, the title when it read none,
    /// a file only where the item is here; other kinds left out; by family, weight, style.
    #[test]
    fn the_librarys_font_names_are_mapped() {
        use protocol::LibraryItemState as S;
        let font = |id: &str, title: &str, names: Option<(&str, &str, u16)>| idn_library::Item {
            id: id.into(),
            path: format!("Fonts/{title}.ttf"),
            title: title.into(),
            kind: FONT_KIND.into(),
            font: names.map(|(family, style, weight)| idn_library::FontNames {
                family: family.into(),
                style: style.into(),
                weight,
            }),
            ..idn_library::Item::default()
        };
        let items = vec![
            font(
                "b",
                "MadeUpSerif-Bold",
                Some(("Made-up Serif", "Bold", 700)),
            ),
            font("a", "MadeUpSerif", Some(("Made-up Serif", "Regular", 400))),
            font("c", "Unreadable", None),
            idn_library::Item {
                id: "d".into(),
                kind: "picture".into(),
                ..idn_library::Item::default()
            },
            font("e", "Odd", Some(("", "", 0))),
        ];
        let fonts = font_items(items, |it| match it.id.as_str() {
            "a" => (S::Local, Some(PathBuf::from("/lib/a.ttf"))),
            // (A file named but not here: none taken.)
            "b" => (S::Fetching, Some(PathBuf::from("/lib/b.ttf"))),
            _ => (S::NotLocal, None),
        });
        type Row<'a> = (&'a str, &'a str, &'a str, u16, S, Option<&'a Path>);
        let got: Vec<Row> = fonts
            .iter()
            .map(|f| {
                (
                    f.id.as_str(),
                    f.family.as_str(),
                    f.style.as_str(),
                    f.weight,
                    f.state,
                    f.file.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (
                    "a",
                    "Made-up Serif",
                    "Regular",
                    400,
                    S::Local,
                    Some(Path::new("/lib/a.ttf"))
                ),
                ("b", "Made-up Serif", "Bold", 700, S::Fetching, None),
                ("e", "Odd", "Regular", 400, S::NotLocal, None),
                ("c", "Unreadable", "Regular", 400, S::NotLocal, None),
            ]
        );
        assert_eq!(font_files(&fonts), vec![PathBuf::from("/lib/a.ttf")]);
        let p = fonts[1].to_protocol();
        assert_eq!(
            (p.id.as_str(), p.path.as_str(), p.weight),
            ("b", "Fonts/MadeUpSerif-Bold.ttf", 700)
        );
    }

    /// The font sink hears the files on this box when they change, not otherwise.
    #[test]
    fn the_font_sink_hears_changed_files_only() {
        let lib = MediaLibrary::new();
        let heard: Arc<Mutex<Vec<Vec<PathBuf>>>> = Arc::default();
        let h = heard.clone();
        lib.set_font_sink(Box::new(move |files| h.lock().unwrap().push(files)));
        let item = |id: &str, file: Option<&str>| FontItem {
            id: id.into(),
            family: "Made-up Sans".into(),
            style: "Regular".into(),
            weight: 400,
            path: format!("Fonts/{id}.ttf"),
            state: if file.is_some() {
                protocol::LibraryItemState::Local
            } else {
                protocol::LibraryItemState::Fetching
            },
            file: file.map(PathBuf::from),
        };
        lib.set_fonts(vec![item("a", None)]);
        lib.set_fonts(vec![item("a", Some("/c/a.ttf"))]);
        lib.set_fonts(vec![item("a", Some("/c/a.ttf"))]);
        lib.set_fonts(Vec::new());
        assert_eq!(
            *heard.lock().unwrap(),
            vec![vec![], vec![PathBuf::from("/c/a.ttf")], vec![]]
        );
        assert!(lib.fonts().is_empty());
    }
}

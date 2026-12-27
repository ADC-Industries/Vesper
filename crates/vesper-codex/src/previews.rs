//! Preview copies of the Codex's media library (owner, Beta68 round): a small copy of each
//! video, made by IDN's media library itself on the box that hosts the Codex, so Oriel and the
//! site's other machines can look at a video without its original. Outputs always play the
//! original: nothing here is used by playout.
//!
//! - **Making** ([`start`], at every open of the library; [`set`]): IDN's
//!   `LibraryServer::make_previews` makes this box the library's maker (IDN's `docs/MEDIA-API.md`,
//!   "A host serving a library of its own makes the copies itself"), with the library's own
//!   settings (`set_previews`: `on`, IDN's default on; `height`; `kbps`). The Codex's setting
//!   "Make preview copies" is the library's `on`, and the maker follows it (`make_previews(on)`).
//!   IDN's media worker makes them, a process of its own (`idn-codec` in IDN's programs folder,
//!   set at the server's start, `vesper_idn_host::programs::init`); a missing one is named by IDN
//!   and shown as the maker waiting ([`protocol::PreviewMaker::Waiting`]).
//! - **Status** ([`status`]): the setting, the maker's state, and the copies on disk (IDN keeps
//!   them at `.library/proxies/HASH.mp4`, `idn_library::proxy_file`; counted at most every
//!   [`USAGE_EVERY`]).
//! - **A copy to serve** ([`copy`]): on the box hosting the Codex IDN's `preview_file`; on
//!   a show box a copy fetched from the Codex's library (`Library::proxy_fetch`) into
//!   `<data>/codex-cache/previews/` on the first `GET`, at most [`FETCH_MAX`] each, the folder
//!   kept under [`CACHE_CAP`] (oldest first). A `HEAD` there fetches nothing: the Codex's word
//!   on the item (its copy ready, its length) answers it ([`Found::AtCodex`]). One fetch per copy
//!   at a time: another ask meanwhile answers `503` at once. While the Codex's library can't be
//!   asked, a copy fetched before still plays. The server's route answers a file with IDN's
//!   `proxy::file_answer` (byte ranges).

use crate::Shared;
use idn_library::Library;
use idn_library::server::LibraryServer;
use protocol::{PreviewCopies, PreviewMaker};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant, SystemTime};

/// The copies on disk are counted again after this long.
pub const USAGE_EVERY: Duration = Duration::from_secs(30);
/// A show box fetches no copy bigger than this for a look.
pub const FETCH_MAX: u64 = 512 << 20;
/// A show box keeps its fetched copies under this many bytes (the oldest go first).
pub const CACHE_CAP: u64 = 2 << 30;
/// A show box asks the Codex's library about an item again after this long.
pub const ITEM_EVERY: Duration = Duration::from_secs(60);
/// `<data>/codex-cache/<DIR>`: a show box's fetched copies.
pub const DIR: &str = "previews";

/// Why there is no copy to serve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoCopy {
    /// The item has none (yet), or isn't known: `404`.
    None(String),
    /// It can't be had now (the Codex's library not reached, a fetch failed): `503`.
    Unavailable(String),
}

impl std::fmt::Display for NoCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoCopy::None(s) | NoCopy::Unavailable(s) => f.write_str(s),
        }
    }
}

/// The copy to answer with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// On this box's disk.
    Here(PathBuf),
    /// A show box's `HEAD` of a copy it hasn't fetched: the Codex's library has it ready, this
    /// many bytes (fetched at the first `GET`).
    AtCodex(u64),
}

/// The library just opened makes its preview copies here when its setting says so. Blocking
/// (IDN looks for its programs).
pub fn start(srv: &Arc<LibraryServer>) {
    let on = setting(&srv.space());
    match srv.make_previews(on) {
        Ok(()) if on => tracing::info!("Codex: the media library makes preview copies"),
        Ok(()) => tracing::info!("Codex: the media library's preview copies are off"),
        Err(why) => tracing::warn!("Codex: preview copies wait for a program: {why}"),
    }
}

/// What an admin is told when IDN answers `code: "no_media_worker"` (previews, thumbnails
/// and exports are made by its media worker, `idn-codec`).
pub const WORKER_MISSING: &str = "a part of Vesper that reads media files is missing on this server: repair or reinstall Vesper's server package";

/// The library's "make preview copies" setting in its `space()` (IDN's default: on).
pub fn setting(space: &Value) -> bool {
    space["previews"]["on"].as_bool().unwrap_or(true)
}

/// The preview copies as IDN's `space()` and `preview_maker()` tell them, with `usage`
/// (bytes, files) of the copies on disk.
pub fn of(space: &Value, maker: Option<Result<(), String>>, usage: (u64, u64)) -> PreviewCopies {
    let p = &space["previews"];
    let on = setting(space);
    let told = p["error"]
        .as_str()
        .filter(|e| !e.is_empty())
        .map(|e| match p["code"].as_str() {
            // IDN's code for its media worker missing: what to do about it, with its words.
            Some("no_media_worker") => format!("{WORKER_MISSING} ({e})"),
            _ => e.to_string(),
        });
    let (maker, error) = match maker {
        Some(Err(why)) => (PreviewMaker::Waiting, Some(why)),
        Some(Ok(())) if told.is_some() && on => (PreviewMaker::Waiting, told),
        Some(Ok(())) if on => (PreviewMaker::Working, None),
        _ => (PreviewMaker::Off, None),
    };
    PreviewCopies {
        on,
        height: p["height"].as_u64().unwrap_or(540) as u32,
        kbps: p["kbps"].as_u64().unwrap_or(1500) as u32,
        maker,
        error,
        copies: usage.1.min(u64::from(u32::MAX)) as u32,
        bytes: usage.0,
    }
}

/// The folder IDN keeps the library's copies in (`.library/proxies/`, beside each copy's
/// `idn_library::proxy_file`).
pub fn copies_dir(library_dir: &Path) -> PathBuf {
    let one = idn_library::proxy_file(library_dir, "0000000000000000");
    one.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| library_dir.to_path_buf())
}

/// Per library folder: when its copies were counted, and their bytes and files.
type Counted = Mutex<HashMap<PathBuf, (Instant, (u64, u64))>>;

/// Bytes and files of the copies in `library_dir`, counted at most every [`USAGE_EVERY`]
/// (`fresh`: now).
fn usage(library_dir: &Path, fresh: bool) -> (u64, u64) {
    static LAST: OnceLock<Counted> = OnceLock::new();
    let last = LAST.get_or_init(Default::default);
    if !fresh
        && let Some((at, u)) = crate::lock(last).get(library_dir)
        && at.elapsed() < USAGE_EVERY
    {
        return *u;
    }
    let u = crate::disk::dir_usage(&copies_dir(library_dir));
    crate::lock(last).insert(library_dir.to_path_buf(), (Instant::now(), u));
    u
}

/// `MediaLibraryStatus.previews` and `GET /codex/previews`: while the library is open on this
/// box. Blocking (it may count the copies on disk).
pub fn status(sh: &Shared) -> Option<PreviewCopies> {
    let srv = sh.library().server()?;
    let dir = sh.codex().layout.library();
    Some(of(&srv.space(), srv.preview_maker(), usage(&dir, false)))
}

/// `PUT /codex/previews`: makes preview copies or stops (the library's setting, and the maker
/// follows it). The copies now. Blocking.
pub fn set(sh: &Shared, on: bool) -> Result<PreviewCopies, String> {
    let srv = sh.library().server().ok_or_else(|| {
        sh.library()
            .problem()
            .unwrap_or_else(|| "this box has no media library".into())
    })?;
    srv.set_previews(&json!({ "on": on }))?;
    // An error only says a program is missing: the maker waits for it, as the status says.
    if let Err(why) = srv.make_previews(on) {
        tracing::warn!("Codex: preview copies wait for a program: {why}");
    }
    let dir = sh.codex().layout.library();
    Ok(of(&srv.space(), srv.preview_maker(), usage(&dir, true)))
}

/// Item `id`'s preview copy, to serve: the library's own on the box hosting the Codex; on a
/// show box one fetched from the Codex's library at the first `GET` (`head`: a `HEAD`, which
/// fetches nothing), or one fetched before while the Codex's library can't be asked. Blocking
/// (a show box's first `GET` waits for the fetch).
pub fn copy(sh: &Shared, id: &str, head: bool) -> Result<Found, NoCopy> {
    let lib = sh.library();
    if let Some(srv) = lib.server() {
        return srv
            .preview_file(&lib.canonical(id))
            .map(Found::Here)
            .ok_or_else(|| NoCopy::None(format!("item {id} has no preview copy (yet)")));
    }
    if sh.codex().config.role != model::CodexRole::Client {
        return Err(NoCopy::None(
            lib.problem()
                .unwrap_or_else(|| "this box has no media library".into()),
        ));
    }
    let dir = sh.codex().layout.codex_cache().join(DIR);
    match sh.mirror().cache_library() {
        Some(remote) => fetched(&*remote, &dir, id, head),
        // The Codex not reached: a copy fetched before still plays.
        None => on_disk(&dir, id).map(Found::Here).ok_or_else(|| {
            NoCopy::Unavailable("the site's Codex hasn't been reached from this box".into())
        }),
    }
}

/// Only the letters and digits of `s` (at most 64): an id from a request in a file name.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(64)
        .collect()
}

/// The name a fetched copy of item `id` is kept under: its id, its file's SHA-256 (start), and
/// the copy's lines and bytes, so a copy made again (the file or the settings changed) is
/// fetched again. Only letters, digits and `-` (an id from a request).
pub fn fetched_name(id: &str, it: &idn_library::Item) -> Option<String> {
    let p = it.proxy.as_ref()?;
    let size = p.size?;
    let id = clean(id);
    if id.is_empty() {
        return None;
    }
    let sha: String = clean(it.sha256.as_deref().unwrap_or(""))
        .chars()
        .take(16)
        .collect();
    Some(format!("{id}-{sha}-{}-{size}.mp4", p.height.unwrap_or(0)))
}

/// Item `id`'s copy as the Codex's library tells it (`it`): the name it is fetched under and
/// its bytes. None while it isn't ready, or when it is too big to fetch for a look.
pub fn ready_copy(id: &str, it: &idn_library::Item) -> Result<(String, u64), NoCopy> {
    let ready = it.proxy.as_ref().is_some_and(|p| p.state == "ready");
    let name = fetched_name(id, it)
        .filter(|_| ready)
        .ok_or_else(|| NoCopy::None(format!("item {id} has no preview copy (yet)")))?;
    let size = it.proxy.as_ref().and_then(|p| p.size).unwrap_or(0);
    if size > FETCH_MAX {
        return Err(NoCopy::None(format!(
            "item {id}'s preview copy is too big to fetch for a look ({} MB)",
            size >> 20
        )));
    }
    Ok((name, size))
}

/// A copy of item `id` fetched into `dir` before (the newest when there are more): what plays
/// while the Codex's library can't be asked.
pub fn on_disk(dir: &Path, id: &str) -> Option<PathBuf> {
    let id = clean(id);
    if id.is_empty() {
        return None;
    }
    let prefix = format!("{id}-");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&prefix) && name.ends_with(".mp4")
        })
        .filter_map(|e| {
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            Some((m.modified().unwrap_or(SystemTime::UNIX_EPOCH), e.path()))
        })
        .max()
        .map(|(_, p)| p)
}

/// One fetch per copy at a time (another ask meanwhile answers at once, [`fetched`]).
fn fetch_lock(key: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut l = crate::lock(LOCKS.get_or_init(Default::default));
    l.retain(|_, v| Arc::strong_count(v) > 1);
    l.entry(key.to_path_buf()).or_default().clone()
}

/// What a show box asks the Codex's library ([`Library`]; a stand-in in tests).
trait Remote {
    /// Item `id` as the library lists it.
    fn ask_item(&self, id: &str) -> std::io::Result<idn_library::Item>;
    /// Item `id`'s preview copy fetched to the file `to`.
    fn fetch_copy(&self, id: &str, to: &Path) -> Result<(), String>;
}

impl Remote for Library {
    fn ask_item(&self, id: &str) -> std::io::Result<idn_library::Item> {
        self.item(id)
    }

    fn fetch_copy(&self, id: &str, to: &Path) -> Result<(), String> {
        self.proxy_fetch(id, to, &mut |_, _| {})
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// A show box's copy of item `id` in `dir`: there, or fetched from the Codex's library `lib`
/// (not for a `head`: the library's word on it answers that); while `lib` can't be asked, one
/// fetched before.
fn fetched(lib: &impl Remote, dir: &Path, id: &str, head: bool) -> Result<Found, NoCopy> {
    // What the Codex's library said of the item lately (asked again after ITEM_EVERY).
    static ASKED: OnceLock<Mutex<HashMap<PathBuf, (Instant, PathBuf)>>> = OnceLock::new();
    let asked = ASKED.get_or_init(Default::default);
    let key = dir.join(id);
    if let Some((at, path)) = crate::lock(asked).get(&key).cloned()
        && at.elapsed() < ITEM_EVERY
        && path.is_file()
    {
        return Ok(Found::Here(path));
    }
    let it = match lib.ask_item(id) {
        Ok(it) => it,
        Err(e) => {
            return on_disk(dir, id).map(Found::Here).ok_or_else(|| {
                NoCopy::Unavailable(format!("the Codex's library can't be asked: {e}"))
            });
        }
    };
    let (name, size) = ready_copy(id, &it)?;
    let path = dir.join(&name);
    if !path.is_file() {
        if head {
            return Ok(Found::AtCodex(size));
        }
        // A fetch of this copy under way: answer now rather than wait for it with no deadline.
        let lock = fetch_lock(&path);
        let _one = match lock.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return Err(NoCopy::Unavailable(format!(
                    "item {id}'s preview copy is being fetched; try again in a moment"
                )));
            }
        };
        if !path.is_file() {
            std::fs::create_dir_all(dir)
                .map_err(|e| NoCopy::Unavailable(format!("{}: {e}", dir.display())))?;
            let part = dir.join(format!("{name}.part"));
            lib.fetch_copy(id, &part).map_err(|e| {
                let _ = std::fs::remove_file(&part);
                NoCopy::Unavailable(format!("fetching item {id}'s preview copy: {e}"))
            })?;
            std::fs::rename(&part, &path)
                .map_err(|e| NoCopy::Unavailable(format!("{}: {e}", path.display())))?;
            prune(dir, &path, id, CACHE_CAP);
        }
    }
    crate::lock(asked).insert(key, (Instant::now(), path.clone()));
    Ok(Found::Here(path))
}

/// Keeps a show box's fetched copies in `dir` under `cap` bytes, the oldest going first, and
/// drops item `id`'s older copies; `keep` (just fetched) stays.
pub fn prune(dir: &Path, keep: &Path, id: &str, cap: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let prefix = format!("{prefix}-");
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() || p == keep {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(&prefix) && name.ends_with(".mp4") {
            let _ = std::fs::remove_file(&p);
            continue;
        }
        let at = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        files.push((at, m.len(), p));
    }
    let kept = std::fs::metadata(keep).map(|m| m.len()).unwrap_or(0);
    let mut total: u64 = kept + files.iter().map(|f| f.1).sum::<u64>();
    files.sort();
    for (_, len, p) in files {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space(previews: Value) -> Value {
        json!({ "library_bytes": 0, "previews": previews })
    }

    /// The maker as the Codex tells it: working, off, waiting with the program IDN named.
    #[test]
    fn the_maker_from_idns_answers() {
        let on = space(json!({"on": true, "height": 540, "kbps": 1500, "made_here": true}));
        let p = of(&on, Some(Ok(())), (1234, 2));
        assert_eq!(p.maker, PreviewMaker::Working);
        assert!(p.on && p.error.is_none());
        assert_eq!((p.height, p.kbps, p.copies, p.bytes), (540, 1500, 2, 1234));

        let why = "no ffmpeg in IDN's programs folder (/x) or on the PATH".to_string();
        let p = of(&on, Some(Err(why.clone())), (0, 0));
        assert_eq!(
            (p.maker, p.error.as_deref()),
            (PreviewMaker::Waiting, Some(why.as_str()))
        );

        // `space()` saying the error while the maker answers Ok: still waiting.
        let told = space(
            json!({"on": true, "height": 720, "kbps": 2000, "made_here": true, "error": "no ffprobe"}),
        );
        let p = of(&told, Some(Ok(())), (0, 0));
        assert_eq!(
            (p.maker, p.error.as_deref()),
            (PreviewMaker::Waiting, Some("no ffprobe"))
        );
        assert_eq!((p.height, p.kbps), (720, 2000));

        // IDN's code for its media worker missing: what to do, then IDN's own words.
        let gone =
            space(json!({"on": true, "error": "idn-codec: not found", "code": "no_media_worker"}));
        let p = of(&gone, Some(Ok(())), (0, 0));
        assert_eq!(p.maker, PreviewMaker::Waiting);
        assert_eq!(
            p.error.as_deref(),
            Some(format!("{WORKER_MISSING} (idn-codec: not found)").as_str())
        );

        let off = space(json!({"on": false, "height": 540, "kbps": 1500}));
        let p = of(&off, None, (10, 1));
        assert_eq!(p.maker, PreviewMaker::Off);
        assert!(!p.on && p.error.is_none());
        // Off but the maker still running (it follows the setting at the next change): off.
        assert_eq!(of(&off, Some(Ok(())), (0, 0)).maker, PreviewMaker::Off);
    }

    /// IDN's defaults when `space()` says nothing of previews: on, 540 lines, 1500 kbit/s.
    #[test]
    fn idns_defaults_when_not_told() {
        assert!(setting(&json!({})));
        let p = of(&json!({}), None, (0, 0));
        assert!(p.on);
        assert_eq!((p.height, p.kbps, p.maker), (540, 1500, PreviewMaker::Off));
    }

    /// The copies' folder is the one IDN's `proxy_file` puts a copy in.
    #[test]
    fn copies_live_where_idn_puts_them() {
        let lib = Path::new("/data/codex/library");
        let one = idn_library::proxy_file(lib, "00000000000000ab");
        assert_eq!(one.parent(), Some(copies_dir(lib).as_path()));
        assert!(copies_dir(lib).starts_with(lib));
    }

    fn item(id: &str, proxy: Option<(&str, Option<u64>, Option<u32>)>) -> idn_library::Item {
        idn_library::Item {
            id: id.into(),
            path: "Videos/Clip.mp4".into(),
            title: "Clip".into(),
            kind: "video".into(),
            sha256: Some("ab".repeat(32)),
            size: 1000,
            rev: 1,
            proxy: proxy.map(|(state, size, height)| idn_library::Proxy {
                state: state.into(),
                size,
                height,
                error: None,
            }),
            ..idn_library::Item::default()
        }
    }

    /// A fetched copy's name: safe characters only, changing with the copy.
    #[test]
    fn fetched_names() {
        let it = item("00000000000000a1", Some(("ready", Some(4096), Some(540))));
        assert_eq!(
            fetched_name("00000000000000a1", &it).as_deref(),
            Some("00000000000000a1-abababababababab-540-4096.mp4")
        );
        // An id from a request can't leave the folder.
        let n = fetched_name("../../etc/passwd", &it).unwrap();
        assert!(!n.contains('/') && !n.contains(".."), "{n}");
        // No size known (not ready): no name.
        let making = item("00000000000000a1", Some(("making", None, None)));
        assert_eq!(fetched_name("00000000000000a1", &making), None);
        assert_eq!(
            fetched_name("00000000000000a1", &item("00000000000000a1", None)),
            None
        );
        assert_eq!(fetched_name("///", &it), None);
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vesper-previews-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A show box's fetched copies stay under the cap, the oldest going first; an item's older
    /// copies go at once; the one just fetched stays.
    #[test]
    fn fetched_copies_are_pruned() {
        let d = tmp("prune");
        let put = |name: &str, len: usize, age_s: u64| {
            let p = d.join(name);
            std::fs::write(&p, vec![0u8; len]).unwrap();
            let t = SystemTime::now() - Duration::from_secs(age_s);
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(t)
                .unwrap();
            p
        };
        let oldest = put("a1-x-540-100.mp4", 100, 300);
        let older = put("b2-x-540-100.mp4", 100, 200);
        let stale = put("c3-x-540-50.mp4", 50, 100);
        let new = put("c3-y-540-100.mp4", 100, 0);
        prune(&d, &new, "c3", 250);
        assert!(!stale.exists(), "the item's older copy goes");
        assert!(new.exists(), "the copy just fetched stays");
        assert!(!oldest.exists(), "the oldest goes first");
        assert!(older.exists(), "under the cap: the rest stay");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The Codex's library as a show box asks it: the item it tells (none: it can't be asked),
    /// and the copies fetched from it.
    struct FakeCodex {
        item: Option<idn_library::Item>,
        fetches: std::sync::atomic::AtomicUsize,
    }

    impl FakeCodex {
        fn new(item: Option<idn_library::Item>) -> Self {
            FakeCodex {
                item,
                fetches: Default::default(),
            }
        }
        fn fetches(&self) -> usize {
            self.fetches.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Remote for FakeCodex {
        fn ask_item(&self, _: &str) -> std::io::Result<idn_library::Item> {
            self.item
                .clone()
                .ok_or_else(|| std::io::Error::other("the Codex isn't reached"))
        }
        fn fetch_copy(&self, _: &str, to: &Path) -> Result<(), String> {
            self.fetches
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            std::fs::write(to, vec![7u8; 4096]).map_err(|e| e.to_string())
        }
    }

    const ID: &str = "00000000000000a1";
    const NAME: &str = "00000000000000a1-abababababababab-540-4096.mp4";

    /// A ready copy has a name and a length; one being made, or too big, has none to fetch.
    #[test]
    fn a_ready_copy_and_none() {
        let ready = item(ID, Some(("ready", Some(4096), Some(540))));
        assert_eq!(ready_copy(ID, &ready), Ok((NAME.to_string(), 4096)));
        let making = item(ID, Some(("making", Some(4096), Some(540))));
        assert!(matches!(ready_copy(ID, &making), Err(NoCopy::None(_))));
        let big = item(ID, Some(("ready", Some(FETCH_MAX + 1), Some(540))));
        assert!(matches!(ready_copy(ID, &big), Err(NoCopy::None(_))));
    }

    /// A `HEAD` is answered from the Codex's word, fetching nothing (bug run 6: a show box
    /// fetched the whole copy for Oriel's `HEAD`); the first `GET` fetches it, once.
    #[test]
    fn a_head_fetches_nothing_and_a_get_fetches_once() {
        let d = tmp("head");
        let codex = FakeCodex::new(Some(item(ID, Some(("ready", Some(4096), Some(540))))));
        assert_eq!(fetched(&codex, &d, ID, true), Ok(Found::AtCodex(4096)));
        assert_eq!(codex.fetches(), 0, "a HEAD fetches nothing");
        assert!(!d.join(NAME).exists());
        // Not ready, or not known: none (a 404), for a HEAD as for a GET.
        let making = FakeCodex::new(Some(item(ID, Some(("making", None, None)))));
        assert!(matches!(
            fetched(&making, &d, ID, true),
            Err(NoCopy::None(_))
        ));

        assert_eq!(
            fetched(&codex, &d, ID, false),
            Ok(Found::Here(d.join(NAME)))
        );
        assert_eq!(codex.fetches(), 1);
        assert_eq!(std::fs::metadata(d.join(NAME)).unwrap().len(), 4096);
        // Fetched: a HEAD and a GET answer with the file; nothing is fetched again.
        assert_eq!(fetched(&codex, &d, ID, true), Ok(Found::Here(d.join(NAME))));
        assert_eq!(
            fetched(&codex, &d, ID, false),
            Ok(Found::Here(d.join(NAME)))
        );
        assert_eq!(codex.fetches(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// While the Codex's library can't be asked, a copy fetched before still plays (bug run 6:
    /// it answered 503); a copy half fetched or another item's doesn't.
    #[test]
    fn a_fetched_copy_plays_while_the_codex_cant_be_asked() {
        let d = tmp("offline");
        let down = FakeCodex::new(None);
        std::fs::write(d.join(format!("{NAME}.part")), b"half").unwrap();
        std::fs::write(d.join("00000000000000b2-cd-540-10.mp4"), b"other").unwrap();
        assert!(matches!(
            fetched(&down, &d, ID, false),
            Err(NoCopy::Unavailable(_))
        ));
        assert_eq!(on_disk(&d, ID), None);

        std::fs::write(d.join(NAME), b"copy").unwrap();
        assert_eq!(on_disk(&d, ID), Some(d.join(NAME)));
        assert_eq!(fetched(&down, &d, ID, false), Ok(Found::Here(d.join(NAME))));
        assert_eq!(fetched(&down, &d, ID, true), Ok(Found::Here(d.join(NAME))));
        assert_eq!(down.fetches(), 0);
        // An id from a request with nothing of its own left: none.
        assert_eq!(on_disk(&d, "../"), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A fetch of the copy under way: another `GET` answers 503 at once instead of waiting
    /// (bug run 6: it queued behind the fetch, which has no deadline).
    #[test]
    fn a_get_during_a_fetch_answers_at_once() {
        let d = tmp("busy");
        let codex = FakeCodex::new(Some(item(ID, Some(("ready", Some(4096), Some(540))))));
        let lock = fetch_lock(&d.join(NAME));
        let fetching = crate::lock(&lock);
        assert!(matches!(
            fetched(&codex, &d, ID, false),
            Err(NoCopy::Unavailable(_))
        ));
        assert_eq!(codex.fetches(), 0);
        // A HEAD meanwhile still answers from the Codex's word.
        assert_eq!(fetched(&codex, &d, ID, true), Ok(Found::AtCodex(4096)));
        drop(fetching);
        assert_eq!(
            fetched(&codex, &d, ID, false),
            Ok(Found::Here(d.join(NAME)))
        );
        assert_eq!(codex.fetches(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}

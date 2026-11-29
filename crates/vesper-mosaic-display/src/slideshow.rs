//! A screen's fallback slideshow (plan §5, "Signage"): the stills of the signage its feed
//! shows, rendered by the site's server at the screen's size and put on the box, played in
//! order and looping when the feed is lost beyond the screen's hold. The fallback order is
//! hold → slideshow (if the screen has one) → the logo → black ([`crate::fallback`]); a screen
//! whose fallback is `last` keeps holding its last picture instead. While it plays, the
//! screen's status is `fallback`.
//!
//! - **Kept** in the state folder's `slideshow/`: the stills by SHA-256 (`stills/<sha>.png`,
//!   each checked against its hash and written atomically, shared by every screen that shows
//!   it) and `slideshows.json` (each screen's set by connector, with its hash, size and when
//!   it was put), so the box plays it with the site's server down and after a restart.
//! - **API**: `PUT slideshow/stills/{sha256}` puts a still, `POST slideshow` a screen's set
//!   (every still on the box first, else `409` naming those that aren't; no items: none),
//!   `GET slideshow` lists the sets and stills (the site's server sends only what differs).
//!   Stills no set uses are removed once they are [`GRACE`] old (a still put for a set that
//!   comes next isn't removed by the set before it).
//! - **Playback** ([`Playback`]) is a function of the time since the screen's fallback began,
//!   so it is tested with a fake clock; the player asks it every tick while the feed is lost
//!   and sends a still only when it changes.

use protocol::mosaic_box::{
    BoxSlide, BoxSlideshow, BoxSlideshowInfo, BoxSlideshows, MAX_SLIDES, MAX_STILL_BYTES,
};
use protocol::{ApiError, ErrorCode};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The folder in the state folder.
pub const FOLDER: &str = "slideshow";
/// The sets' file in [`FOLDER`].
pub const FILE: &str = "slideshows.json";
/// The stills' folder in [`FOLDER`].
pub const STILLS: &str = "stills";
/// The shortest time a still shows.
pub const MIN_SLIDE_MS: u32 = 1000;
/// How old a still no set uses must be before it is removed.
pub const GRACE: Duration = Duration::from_secs(600);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn bad(m: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, m)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A SHA-256 as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A screen's set as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Kept {
    hash: String,
    items: Vec<BoxSlide>,
    bytes: u64,
    pushed_at: u64,
    /// No "offline" mark over its stills ([`BoxSlideshow::no_mark`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_mark: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct File {
    version: u32,
    /// By connector (`HDMI-A-1`), as `screens.json` keeps screens.
    screens: BTreeMap<String, Kept>,
}

struct Inner {
    file: File,
    playing: HashSet<String>,
}

/// The box's slideshows ([module docs](self)).
pub struct Slideshows {
    dir: PathBuf,
    inner: Mutex<Inner>,
}

impl Slideshows {
    /// The slideshows kept in `state_dir` (a damaged file: none, with a warning).
    pub fn open(state_dir: &Path) -> Arc<Slideshows> {
        let dir = state_dir.join(FOLDER);
        let file = match std::fs::read(dir.join(FILE)) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!("{}: {e}: starting without slideshows", FILE);
                File::default()
            }),
            Err(_) => File::default(),
        };
        let s = Arc::new(Slideshows {
            dir,
            inner: Mutex::new(Inner {
                file,
                playing: HashSet::new(),
            }),
        });
        // A set whose stills went (removed by hand) isn't played.
        {
            let mut inner = lock(&s.inner);
            inner
                .file
                .screens
                .retain(|_, k| k.items.iter().all(|i| s.still_path(&i.sha256).is_file()));
        }
        s.gc(GRACE);
        s
    }

    fn stills_dir(&self) -> PathBuf {
        self.dir.join(STILLS)
    }

    /// Where the still `sha` is kept.
    pub fn still_path(&self, sha: &str) -> PathBuf {
        self.stills_dir().join(format!("{sha}.png"))
    }

    /// `PUT slideshow/stills/{sha}`: a still (a PNG whose SHA-256 is `sha`), written atomically.
    pub fn put_still(&self, sha: &str, bytes: &[u8]) -> Result<(), ApiError> {
        if !is_sha(sha) {
            return Err(bad(
                "a still is named by its SHA-256 (64 lowercase hex digits)",
            ));
        }
        if bytes.len() > MAX_STILL_BYTES {
            return Err(bad(format!(
                "a still is at most {} MB",
                MAX_STILL_BYTES >> 20
            )));
        }
        if sha256_hex(bytes) != sha {
            return Err(bad(
                "the still isn't whole: its SHA-256 isn't the one it is put under",
            ));
        }
        if image::guess_format(bytes).ok() != Some(image::ImageFormat::Png) {
            return Err(bad("a still is a PNG"));
        }
        let path = self.still_path(sha);
        if path.is_file() {
            return Ok(());
        }
        std::fs::create_dir_all(self.stills_dir())
            .and_then(|()| crate::state::write_atomic(&path, bytes))
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("keeping the still: {e}")))
    }

    /// The stills the box has, by SHA-256.
    pub fn stills(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.stills_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                n.strip_suffix(".png")
                    .filter(|s| is_sha(s))
                    .map(str::to_string)
            })
            .collect();
        out.sort();
        out
    }

    /// `POST slideshow` for the screen on `connector`: its set (no items: none).
    pub fn set(&self, connector: &str, show: &BoxSlideshow) -> Result<(), ApiError> {
        if show.items.len() > MAX_SLIDES {
            return Err(bad(format!("a slideshow has at most {MAX_SLIDES} stills")));
        }
        if let Some(i) = show.items.iter().find(|i| i.duration_ms < MIN_SLIDE_MS) {
            return Err(bad(format!(
                "a still shows for at least {MIN_SLIDE_MS} ms ({} has {})",
                i.sha256, i.duration_ms
            )));
        }
        let mut bytes = 0;
        let mut missing = Vec::new();
        for i in &show.items {
            match std::fs::metadata(self.still_path(&i.sha256)) {
                Ok(m) if is_sha(&i.sha256) => bytes += m.len(),
                _ => missing.push(i.sha256.clone()),
            }
        }
        if !missing.is_empty() {
            missing.dedup();
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("stills not on the box: {}", missing.join(", ")),
            ));
        }
        {
            let mut inner = lock(&self.inner);
            if show.items.is_empty() {
                inner.file.screens.remove(connector);
            } else {
                inner.file.screens.insert(
                    connector.to_string(),
                    Kept {
                        hash: show.hash.clone(),
                        items: show.items.clone(),
                        bytes,
                        pushed_at: unix_now(),
                        no_mark: show.no_mark,
                    },
                );
            }
            inner.file.version = 1;
            let json = serde_json::to_vec_pretty(&inner.file).unwrap_or_default();
            std::fs::create_dir_all(&self.dir)
                .and_then(|()| crate::state::write_atomic(&self.dir.join(FILE), &json))
                .map_err(|e| {
                    ApiError::new(ErrorCode::Internal, format!("keeping the slideshow: {e}"))
                })?;
        }
        self.gc(GRACE);
        Ok(())
    }

    /// Removes the stills no set uses that are older than `grace`.
    pub fn gc(&self, grace: Duration) {
        let used: HashSet<String> = lock(&self.inner)
            .file
            .screens
            .values()
            .flat_map(|k| k.items.iter().map(|i| i.sha256.clone()))
            .collect();
        for sha in self.stills() {
            if used.contains(&sha) {
                continue;
            }
            let p = self.still_path(&sha);
            let old = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_none_or(|age| age >= grace);
            if old {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    /// The set of the screen on `connector`: its hash and stills.
    pub fn slides(&self, connector: &str) -> Option<(String, Vec<BoxSlide>)> {
        lock(&self.inner)
            .file
            .screens
            .get(connector)
            .map(|k| (k.hash.clone(), k.items.clone()))
    }

    /// The screen on `connector` has a slideshow.
    pub fn has(&self, connector: &str) -> bool {
        lock(&self.inner).file.screens.contains_key(connector)
    }

    /// The screen on `connector` has a slideshow whose stills carry the "offline" mark
    /// ([`crate::offline_mark`]; on unless the site's server sent `noMark`).
    pub fn marked(&self, connector: &str) -> bool {
        lock(&self.inner)
            .file
            .screens
            .get(connector)
            .is_some_and(|k| !k.no_mark)
    }

    /// Notes whether the screen on `connector` plays its slideshow.
    pub fn set_playing(&self, connector: &str, playing: bool) {
        let mut inner = lock(&self.inner);
        if playing {
            inner.playing.insert(connector.to_string());
        } else {
            inner.playing.remove(connector);
        }
    }

    /// Each screen's set (`screens`: connector and number of every screen the box knows).
    pub fn list(&self, screens: &[(String, u32)]) -> Vec<BoxSlideshowInfo> {
        let inner = lock(&self.inner);
        let mut out: Vec<BoxSlideshowInfo> = screens
            .iter()
            .filter_map(|(c, n)| {
                let k = inner.file.screens.get(c)?;
                Some(BoxSlideshowInfo {
                    screen: *n,
                    hash: k.hash.clone(),
                    images: k.items.len() as u32,
                    bytes: k.bytes,
                    pushed_at: k.pushed_at,
                    playing: inner.playing.contains(c),
                    no_mark: k.no_mark,
                })
            })
            .collect();
        out.sort_by_key(|s| s.screen);
        out
    }

    /// `GET slideshow`.
    pub fn report(&self, screens: &[(String, u32)]) -> BoxSlideshows {
        BoxSlideshows {
            slideshows: self.list(screens),
            stills: self.stills(),
        }
    }
}

/// The still that shows `elapsed` into a slideshow of `items`, looping (none: no items).
pub fn at(items: &[BoxSlide], elapsed: Duration) -> Option<usize> {
    let total: u64 = items
        .iter()
        .map(|i| i.duration_ms.max(MIN_SLIDE_MS) as u64)
        .sum();
    if total == 0 {
        return None;
    }
    let mut t = (elapsed.as_millis() as u64) % total;
    for (n, i) in items.iter().enumerate() {
        let d = i.duration_ms.max(MIN_SLIDE_MS) as u64;
        if t < d {
            return Some(n);
        }
        t -= d;
    }
    Some(items.len() - 1)
}

/// A still ready for the screen: straight RGBA, opaque.
#[derive(Clone, Debug, PartialEq)]
pub struct Still {
    /// Width, px.
    pub width: u32,
    /// Height, px.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// Reads the still at `path` for a screen turned `rotation` degrees clockwise whose picture is
/// `size` (the still turns as far the other way, then is fitted into `size`, its aspect kept;
/// the sink centres it).
pub fn load_still(path: &Path, size: (u32, u32), rotation: u16) -> anyhow::Result<Still> {
    let img = image::open(path)?.to_rgba8();
    let img = match rotation % 360 {
        90 => image::imageops::rotate270(&img),
        180 => image::imageops::rotate180(&img),
        270 => image::imageops::rotate90(&img),
        _ => img,
    };
    let (w, h) = img.dimensions();
    let (tw, th) = (size.0.max(1), size.1.max(1));
    let img = if (w, h) == (tw, th) || w == 0 || h == 0 {
        img
    } else {
        let k = (tw as f64 / w as f64).min(th as f64 / h as f64);
        let nw = ((w as f64 * k).round() as u32).clamp(1, tw);
        let nh = ((h as f64 * k).round() as u32).clamp(1, th);
        image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle)
    };
    let (width, height) = img.dimensions();
    let mut rgba = img.into_raw();
    // Screens are opaque.
    for p in rgba.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    Ok(Still {
        width,
        height,
        rgba,
    })
}

/// What a screen's slideshow does at a tick ([`Playback::step`]).
#[derive(Debug, PartialEq)]
pub enum Step {
    /// The screen has no slideshow (the fallback goes on to the logo, else black).
    None,
    /// The still up stays.
    Same,
    /// This still goes up now.
    Show(Arc<Still>),
}

/// One screen's slideshow playback, from when its fallback began.
#[derive(Default)]
pub struct Playback {
    started: Option<Instant>,
    /// The set's hash and the still's place in it, as shown last.
    shown: Option<(String, usize)>,
    /// The size and rotation it was loaded for (another: the same still is loaded again,
    /// turned and fitted anew).
    fitted: Option<((u32, u32), u16)>,
}

impl Playback {
    /// At `now`, while the screen's feed is lost beyond its hold: what goes up. `size` and
    /// `rotation` are the screen's ([`load_still`]). A still that can't be read is skipped
    /// (logged once, until the set changes).
    pub fn step(
        &mut self,
        store: &Slideshows,
        connector: &str,
        now: Instant,
        size: (u32, u32),
        rotation: u16,
    ) -> Step {
        let Some((hash, items)) = store.slides(connector) else {
            self.stop(store, connector);
            return Step::None;
        };
        let started = *self.started.get_or_insert(now);
        let other_set = self.shown.as_ref().is_some_and(|(h, _)| *h != hash);
        if other_set {
            // A new set while playing: from its first still.
            self.started = Some(now);
            self.shown = None;
            return self.step(store, connector, now, size, rotation);
        }
        let Some(i) = at(&items, now.saturating_duration_since(started)) else {
            self.stop(store, connector);
            return Step::None;
        };
        if self.shown.as_ref() == Some(&(hash.clone(), i)) && self.fitted == Some((size, rotation))
        {
            return Step::Same;
        }
        self.fitted = Some((size, rotation));
        store.set_playing(connector, true);
        self.shown = Some((hash, i));
        match load_still(&store.still_path(&items[i].sha256), size, rotation) {
            Ok(s) => Step::Show(Arc::new(s)),
            Err(e) => {
                tracing::warn!(display = %connector, "slideshow still {}: {e:#}", items[i].sha256);
                Step::Same
            }
        }
    }

    /// The feed is back (or the screen has no slideshow now): the next fallback starts afresh.
    pub fn stop(&mut self, store: &Slideshows, connector: &str) {
        self.fitted = None;
        let was = self.started.take().is_some() | self.shown.take().is_some();
        if was {
            store.set_playing(connector, false);
        }
    }

    /// A still is up (since the last [`Playback::stop`]).
    pub fn active(&self) -> bool {
        self.shown.is_some()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "vesper-mosaic-display-slideshow-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A synthetic still: `w`×`h` of one colour.
    pub(crate) fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn slide(sha: &str, ms: u32) -> BoxSlide {
        BoxSlide {
            sha256: sha.into(),
            duration_ms: ms,
        }
    }

    #[test]
    fn stills_are_checked_and_sets_need_their_stills() {
        let dir = temp("store");
        let s = Slideshows::open(&dir);
        let red = png(32, 18, [200, 0, 0]);
        let sha = sha256_hex(&red);
        // A still whose bytes aren't its hash, or that isn't a PNG, is refused.
        let e = s.put_still(&sha, &red[..red.len() - 1]).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        let text = b"not a picture";
        assert_eq!(
            s.put_still(&sha256_hex(text), text).unwrap_err().code,
            ErrorCode::BadRequest
        );
        assert!(s.put_still("XYZ", &red).is_err());
        // A set whose still isn't there is refused, naming it.
        let show = BoxSlideshow {
            screen: 1,
            hash: "set-1".into(),
            items: vec![slide(&sha, 5000)],
            no_mark: false,
        };
        let e = s.set("HDMI-A-1", &show).unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains(&sha), "{}", e.message);
        s.put_still(&sha, &red).unwrap();
        assert_eq!(s.stills(), vec![sha.clone()]);
        s.set("HDMI-A-1", &show).unwrap();
        // Too short a still is refused.
        let quick = BoxSlideshow {
            items: vec![slide(&sha, 10)],
            ..show.clone()
        };
        assert_eq!(
            s.set("HDMI-A-1", &quick).unwrap_err().code,
            ErrorCode::BadRequest
        );
        let list = s.list(&[("HDMI-A-1".into(), 1), ("HDMI-A-2".into(), 2)]);
        assert_eq!(list.len(), 1);
        assert_eq!(
            (
                list[0].screen,
                list[0].images,
                list[0].bytes,
                list[0].hash.as_str()
            ),
            (1, 1, red.len() as u64, "set-1")
        );
        assert!(list[0].pushed_at > 0 && !list[0].playing);

        assert!(s.marked("HDMI-A-1") && !s.marked("HDMI-A-2"));
        // The mark switched off (the same stills): kept across a restart.
        s.set(
            "HDMI-A-1",
            &BoxSlideshow {
                no_mark: true,
                ..show.clone()
            },
        )
        .unwrap();
        let again = Slideshows::open(&dir);
        assert_eq!(again.slides("HDMI-A-1").unwrap().0, "set-1");
        assert!(!again.marked("HDMI-A-1"));

        // No items: the set goes; its still is removed once no set uses it.
        again
            .set(
                "HDMI-A-1",
                &BoxSlideshow {
                    screen: 1,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(again.slides("HDMI-A-1").is_none());
        assert_eq!(again.stills().len(), 1, "young: kept for a set to come");
        again.gc(Duration::ZERO);
        assert!(again.stills().is_empty());
    }

    #[test]
    fn the_timeline_loops_over_the_durations() {
        let items = [slide("a", 2000), slide("b", 1000), slide("c", 3000)];
        let at_s = |s: f64| at(&items, Duration::from_secs_f64(s));
        assert_eq!(at_s(0.0), Some(0));
        assert_eq!(at_s(1.99), Some(0));
        assert_eq!(at_s(2.0), Some(1));
        assert_eq!(at_s(3.5), Some(2));
        assert_eq!(at_s(6.0), Some(0), "loops");
        assert_eq!(at_s(6.0 * 100.0 + 2.5), Some(1));
        assert_eq!(at(&[], Duration::from_secs(1)), None);
        // A duration under the minimum counts as the minimum.
        assert_eq!(
            at(&[slide("a", 0), slide("b", 0)], Duration::from_millis(1500)),
            Some(1)
        );
    }

    #[test]
    fn playback_follows_a_fake_clock_and_new_sets() {
        let dir = temp("play");
        let s = Slideshows::open(&dir);
        let (a, b) = (png(64, 36, [255, 0, 0]), png(64, 36, [0, 0, 255]));
        let (sa, sb) = (sha256_hex(&a), sha256_hex(&b));
        s.put_still(&sa, &a).unwrap();
        s.put_still(&sb, &b).unwrap();
        let mut p = Playback::default();
        let t0 = Instant::now();
        let at = |secs: f64| t0 + Duration::from_secs_f64(secs);
        let c = "HDMI-A-1";
        // No set: nothing (the logo, else black).
        assert_eq!(p.step(&s, c, at(0.0), (64, 36), 0), Step::None);
        s.set(
            c,
            &BoxSlideshow {
                screen: 1,
                hash: "one".into(),
                items: vec![slide(&sa, 2000), slide(&sb, 1000)],
                no_mark: false,
            },
        )
        .unwrap();
        let red = |st: &Step| matches!(st, Step::Show(x) if x.rgba[..3] == [255, 0, 0]);
        let blue = |st: &Step| matches!(st, Step::Show(x) if x.rgba[..3] == [0, 0, 255]);
        let st = p.step(&s, c, at(10.0), (64, 36), 0);
        assert!(red(&st), "the first still when the fallback begins: {st:?}");
        assert!(s.list(&[(c.into(), 1)])[0].playing);
        assert_eq!(p.step(&s, c, at(11.0), (64, 36), 0), Step::Same);
        assert!(blue(&p.step(&s, c, at(12.0), (64, 36), 0)));
        assert_eq!(p.step(&s, c, at(12.9), (64, 36), 0), Step::Same);
        assert!(red(&p.step(&s, c, at(13.0), (64, 36), 0)), "loops");
        // A new set while playing starts from its first still.
        s.set(
            c,
            &BoxSlideshow {
                screen: 1,
                hash: "two".into(),
                items: vec![slide(&sb, 4000)],
                no_mark: true,
            },
        )
        .unwrap();
        assert!(blue(&p.step(&s, c, at(13.5), (64, 36), 0)));
        // That set came without the "offline" mark; the one before had it.
        assert!(!s.marked(c) && s.list(&[(c.into(), 1)])[0].no_mark);
        assert_eq!(p.step(&s, c, at(17.0), (64, 36), 0), Step::Same);
        // The feed is back: stopped; the next fallback starts afresh.
        p.stop(&s, c);
        assert!(!p.active() && !s.list(&[(c.into(), 1)])[0].playing);
        assert!(blue(&p.step(&s, c, at(30.0), (64, 36), 0)));
    }

    #[test]
    fn a_still_up_is_turned_again_when_the_screen_turns() {
        let dir = temp("return");
        let s = Slideshows::open(&dir);
        let a = png(64, 36, [255, 0, 0]);
        let sa = sha256_hex(&a);
        s.put_still(&sa, &a).unwrap();
        let c = "HDMI-A-1";
        s.set(
            c,
            &BoxSlideshow {
                screen: 1,
                hash: "one".into(),
                items: vec![slide(&sa, 60_000)],
                no_mark: false,
            },
        )
        .unwrap();
        let mut p = Playback::default();
        let t0 = Instant::now();
        let size = |st: &Step| match st {
            Step::Show(x) => Some((x.width, x.height)),
            _ => None,
        };
        assert_eq!(size(&p.step(&s, c, t0, (64, 36), 0)), Some((64, 36)));
        assert_eq!(p.step(&s, c, t0, (64, 36), 0), Step::Same);
        // Turned 90°: the same still at once, turned and fitted to the new picture.
        let later = t0 + Duration::from_secs(1);
        assert_eq!(size(&p.step(&s, c, later, (36, 64), 90)), Some((36, 64)));
        assert_eq!(p.step(&s, c, later, (36, 64), 90), Step::Same);
        // Another overscan (render size) too.
        assert_eq!(
            size(&p.step(&s, c, later, (32, 58), 90)),
            Some((32, 57)),
            "fitted, aspect kept"
        );
        // Still the first still of the set (the timeline goes on).
        assert!(p.active() && s.list(&[(c.into(), 1)])[0].playing);
    }

    #[test]
    fn a_still_is_turned_and_fitted_to_the_screen() {
        let dir = temp("fit");
        // A landscape still for a screen turned 90°: it turns back and fits.
        let mut img = image::RgbaImage::from_pixel(40, 20, image::Rgba([0, 0, 0, 255]));
        img.put_pixel(0, 0, image::Rgba([255, 255, 255, 255]));
        let p = dir.join("s.png");
        img.save(&p).unwrap();
        let s = load_still(&p, (20, 40), 90).unwrap();
        assert_eq!((s.width, s.height), (20, 40));
        // Turned counter-clockwise: the top-left corner is now bottom-left.
        let px = |x: u32, y: u32| s.rgba[((y * s.width + x) * 4) as usize];
        assert_eq!((px(0, 39), px(0, 0)), (255, 0));
        // Fitted with its aspect kept (the sink centres it).
        let s = load_still(&p, (80, 80), 0).unwrap();
        assert_eq!((s.width, s.height), (80, 40));
    }
}

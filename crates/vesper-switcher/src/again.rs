//! What a switcher that ended by itself (a crash, a power cut) had on air, for the next start:
//! Transept's streams and recording ([`Running`]) and those of Vesper's screens ([`Screens`]).
//!
//! IDN's engine brings no stream and no recording back, so Vesper keeps a mark
//! ([`RUNNING_FILE`]) while something streams, records or is faded to black: the destinations'
//! and targets' IDs (never a key or an address), the recordings, the fade. An orderly end takes
//! it away ([`Service::shutdown`]). A start that finds one not older than [`FRESH`] goes on with
//! the screens at once ([`Service::resume_screens`]); then it fades to black again, goes live
//! again and records on, in a new file ([`Service::start_saved`]); and it says so
//! ([`Host::notice`]).
//! [`TOO_OFTEN`] early ends in a row, and it starts without: streaming may be what ends it.
//!
//! All of it is here, but for the calls: should IDN's engine do this one day, this goes.
//!
//! [`Host::notice`]: crate::Host::notice

use crate::Service;
use crate::host::Discovery;
use model::ScreenId;
use protocol::ApiError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vesper_core::lock;

/// Where the mark is kept, under the data folder.
pub const RUNNING_FILE: &str = "machine/transept-running.json";

/// How often the mark is written again while nothing about it changes.
const RENEW: Duration = Duration::from_secs(30);
/// How old a mark may be to go on from.
const FRESH: Duration = Duration::from_secs(300);
/// A run shorter than this ended early.
const STEADY: Duration = Duration::from_secs(60);
/// So many early ends in a row, and nothing goes live or records again by itself.
const TOO_OFTEN: u32 = 3;
/// How long the fade to black may take before anything is sent.
const BLACK: Duration = Duration::from_secs(3);

/// The keys of the notices.
pub const NOTICE_KEY: &str = "transeptAgain";
pub const SCREENS_NOTICE_KEY: &str = "screensAgain";

const SCREENS_GIVEN_UP: &str = "Recording and streaming the screens stopped by itself several \
     times in a row, and wasn't started again: start it in Vesper Oriel.";
const GIVEN_UP: &str = "The livestream switcher stopped by itself several times in a row. It \
     runs again, but the livestream and the recording were not started again: start them in \
     Vesper Transept.";

/// What of Vesper's screens ends with the switcher.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Screens {
    /// The recorded screen.
    pub recording: Option<ScreenId>,
    /// The IDs of the stream targets, and the screen each gets.
    pub streams: Vec<(String, ScreenId)>,
}

/// What of Transept ends with the switcher.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Running {
    /// The IDs of the destinations that are live.
    pub live: Vec<String>,
    pub recording: bool,
    /// The recording is paused.
    pub paused: bool,
    /// The program is faded to black.
    pub black: bool,
}

/// [`RUNNING_FILE`].
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Mark {
    at_ms: u64,
    /// How many runs in a row have ended early, should this one do too.
    ends: u32,
    #[serde(flatten)]
    on: OnAir,
}

/// All that ends with the switcher.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct OnAir {
    #[serde(flatten)]
    transept: Running,
    screens: Screens,
}

/// What the run before this one left.
#[derive(Debug, PartialEq)]
enum Before {
    Nothing,
    OnAir(OnAir),
    /// It ended early too often, this on air.
    TooOften(OnAir),
}

/// The mark of this run.
pub(crate) struct Again {
    path: PathBuf,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    /// It is kept up: the last run's was seen to, and this one hasn't ended.
    on: bool,
    /// As things are.
    now: OnAir,
    written: Option<(OnAir, u32, Instant)>,
    /// [`Mark::ends`], until this run is [`STEADY`].
    ends: u32,
    since: Option<Instant>,
}

fn now_ms() -> u64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH);
    d.unwrap_or_default().as_millis() as u64
}

/// The mark in `data` when there is a fresh one. (A clock set back meanwhile: taken for now.)
fn read(path: &Path) -> Option<Mark> {
    let bytes = std::fs::read(path).ok()?;
    let mark: Mark = serde_json::from_slice(&bytes)
        .inspect_err(|e| tracing::warn!("{} is not readable, ignored: {e}", path.display()))
        .ok()?;
    (now_ms().saturating_sub(mark.at_ms) <= FRESH.as_millis() as u64).then_some(mark)
}

/// The switcher of data folder `data` ended by itself a moment ago with something on air: its
/// start is in a hurry.
pub fn waits(data: &Path) -> bool {
    read(&data.join(RUNNING_FILE)).is_some()
}

impl Again {
    pub fn new(data: &Path) -> Again {
        Again {
            path: data.join(RUNNING_FILE),
            kept: Mutex::default(),
        }
    }

    /// What the last run left; from here on counted as gone on from (an end before
    /// [`Again::on`] is an early one).
    fn take(&self) -> Before {
        let Some(mut mark) = read(&self.path) else {
            self.remove();
            return Before::Nothing;
        };
        if mark.ends >= TOO_OFTEN {
            self.remove();
            return Before::TooOften(mark.on);
        }
        mark.ends += 1;
        self.write(&mark);
        lock(&self.kept).ends = mark.ends;
        Before::OnAir(mark.on)
    }

    /// Keeps the mark up from now on.
    fn on(&self) {
        let mut k = lock(&self.kept);
        k.on = true;
        k.since = Some(Instant::now());
    }

    /// Keeps the mark as things are now with Transept (at each change, and about once a
    /// second, which renews it for the screens too).
    pub fn keep(&self, now: Running) {
        self.keep_with(|on| on.transept = now);
    }

    /// ... and with the screens (at each change).
    pub fn keep_screens(&self, now: Screens) {
        self.keep_with(|on| on.screens = now);
    }

    fn keep_with(&self, change: impl FnOnce(&mut OnAir)) {
        let mut k = lock(&self.kept);
        change(&mut k.now);
        let now = k.now.clone();
        if !k.on {
            return;
        }
        if k.since.is_some_and(|t| t.elapsed() >= STEADY) {
            k.ends = 0;
        }
        let idle = now == OnAir::default();
        match &k.written {
            // (Also what the last run left, which nothing went on from.)
            None if idle => {
                k.written = Some((now, k.ends, Instant::now()));
                return self.remove();
            }
            Some((was, _, _)) if idle && *was == now => return,
            Some((was, ends, at)) if *was == now && *ends == k.ends && at.elapsed() < RENEW => {
                return;
            }
            _ => {}
        }
        if idle {
            self.remove();
        } else {
            self.write(&Mark {
                at_ms: now_ms(),
                ends: k.ends,
                on: now.clone(),
            });
        }
        k.written = Some((now, k.ends, Instant::now()));
    }

    /// The switcher ends. `told`: it was told to, so nothing of it is to go on; otherwise (the
    /// whole server is going down by itself) the next start goes on from here.
    pub fn end(&self, told: bool) {
        let mut k = lock(&self.kept);
        k.on = false;
        if told {
            self.remove();
        }
    }

    fn write(&self, mark: &Mark) {
        let written = serde_json::to_vec(mark)
            .map_err(|e| e.to_string())
            .and_then(|b| vesper_core::fs::write_atomic(&self.path, &b).map_err(|e| e.to_string()));
        if let Err(e) = written {
            // (Tried again with the next renewal.)
            tracing::warn!("what is on air couldn't be kept: {e}");
        }
    }

    fn remove(&self) {
        if let Err(e) = std::fs::remove_file(&self.path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("{} can't be removed: {e}", self.path.display());
        }
    }
}

/// What became of what was on air.
#[derive(Default)]
pub(crate) struct WentOn {
    /// The names of the destinations that are live again.
    pub live: Vec<String>,
    /// How many aren't.
    pub not_live: usize,
    /// It records again (`None`: it didn't record).
    pub records: Option<bool>,
}

/// What people are told of the screens (`None`: nothing was on air).
fn said_of_screens(w: &WentOn) -> Option<String> {
    if w.live.is_empty() && w.not_live == 0 && w.records.is_none() {
        return None;
    }
    let mut s = "Recording and streaming the screens was interrupted for a moment.".to_owned();
    if !w.live.is_empty() {
        s.push_str(&format!(" The stream goes on: {}.", w.live.join(", ")));
    }
    if w.not_live > 0 {
        s.push_str(if w.live.is_empty() {
            " The stream couldn't be started again: start it in Vesper Oriel."
        } else {
            " Not every stream could be started again: check them in Vesper Oriel."
        });
    }
    match w.records {
        Some(true) => s.push_str(" The recording goes on in a second file."),
        Some(false) => {
            s.push_str(" The recording couldn't be started again: start it in Vesper Oriel.")
        }
        None => {}
    }
    Some(s)
}

/// What people are told (`None`: nothing was on air).
fn said(w: &WentOn) -> Option<String> {
    if w.live.is_empty() && w.not_live == 0 && w.records.is_none() {
        return None;
    }
    let mut s = "The livestream switcher stopped by itself and runs again.".to_owned();
    if !w.live.is_empty() {
        s.push_str(&format!(
            " The livestream was cut off for a moment and goes on: {}.",
            w.live.join(", ")
        ));
    }
    if w.not_live > 0 {
        s.push_str(if w.live.is_empty() {
            " The livestream couldn't be started again: go live in Vesper Transept."
        } else {
            " Not every destination could be started again: check them in Vesper Transept."
        });
    }
    match w.records {
        Some(true) => s.push_str(" The recording goes on in a second file."),
        Some(false) => {
            s.push_str(" The recording couldn't be started again: press Record in Vesper Transept.")
        }
        None => {}
    }
    Some(s)
}

/// What is still to go on after [`Service::resume_screens`].
pub struct Resume(Before);

impl Service {
    /// Goes on with the recording and the streams of Vesper's screens that the last run's end
    /// cut off (blocking). They need no engine, so they don't wait for it.
    pub fn resume_screens(&self) -> Resume {
        let before = self.again.take();
        let message = match &before {
            Before::Nothing => None,
            Before::OnAir(on) => said_of_screens(&self.gateways.go_on(&on.screens)),
            Before::TooOften(on) if on.screens == Screens::default() => None,
            Before::TooOften(_) => Some(SCREENS_GIVEN_UP.to_owned()),
        };
        self.tell(SCREENS_NOTICE_KEY, message);
        Resume(before)
    }

    /// Starts the engine if the setting is on, and goes on with what of Transept was on air
    /// when the last run ended by itself (blocking). `discovery`: what the engine is handed.
    pub fn start_saved(&self, before: Resume, discovery: &Discovery) {
        self.transept.start_saved(discovery);
        let message = match before.0 {
            // (Turned off meanwhile, by restored settings.)
            _ if !self.transept.status().enabled => None,
            Before::Nothing => None,
            Before::OnAir(on) => said(&self.go_on(&on.transept)),
            Before::TooOften(on) if on.transept == Running::default() => None,
            Before::TooOften(_) => Some(GIVEN_UP.to_owned()),
        };
        self.again.on();
        self.tell(NOTICE_KEY, message);
    }

    fn tell(&self, key: &'static str, message: Option<String>) {
        let Some(m) = message else { return };
        tracing::warn!("{m}");
        if let Some(host) = self.transept.host() {
            host.notice(key, m);
        }
    }

    fn go_on(&self, r: &Running) -> WentOn {
        if r.black && !self.black_again() {
            // Whoever went to black hid something: nothing is sent or recorded without it.
            return WentOn {
                live: Vec::new(),
                not_live: r.live.len(),
                records: r.recording.then_some(false),
            };
        }
        let mut w = WentOn::default();
        let failed = |what: &str, e: ApiError| {
            tracing::warn!("Transept: {what} wasn't started again: {}", e.message);
        };
        for id in &r.live {
            match self.streams.live_again(id) {
                Ok(name) => w.live.push(name),
                Err(e) => {
                    failed("a stream", e);
                    w.not_live += 1;
                }
            }
        }
        if r.recording {
            let started = self.streams.start_recording().and_then(|s| {
                if r.paused {
                    return self.streams.pause_recording(true);
                }
                Ok(s)
            });
            w.records = Some(started.is_ok());
            if let Err(e) = started {
                failed("the recording", e);
            }
        }
        w
    }

    /// Fades to black, and waits until nothing else is to be seen; whether it is so.
    fn black_again(&self) -> bool {
        let end = Instant::now() + BLACK;
        let mut now = self.transept.ftb(Some(true));
        loop {
            match now {
                Ok(s) if s.ftb_level >= 1.0 => return true,
                Err(e) => {
                    tracing::warn!("Transept: not faded to black again: {}", e.message);
                    return false;
                }
                Ok(_) if Instant::now() >= end => {
                    tracing::warn!("Transept: not faded to black again in time");
                    return false;
                }
                Ok(_) => {}
            }
            std::thread::sleep(Duration::from_millis(40));
            now = self.transept.ftb(Some(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_air() -> Running {
        Running {
            live: vec!["a".into()],
            recording: true,
            ..Running::default()
        }
    }

    fn all() -> OnAir {
        OnAir {
            transept: on_air(),
            screens: Screens::default(),
        }
    }

    /// The screens' part is kept beside Transept's, and goes on without it.
    #[test]
    fn the_screens_go_on_too() {
        let dir = tempfile::tempdir().unwrap();
        let screens = Screens {
            recording: Some(uuid::Uuid::from_u128(1).into()),
            streams: vec![("t1".into(), uuid::Uuid::from_u128(2).into())],
        };
        let a = again(dir.path());
        a.on();
        a.keep_screens(screens.clone());
        a.keep(on_air());
        a.keep(Running::default());
        let left = OnAir {
            transept: Running::default(),
            screens,
        };
        assert_eq!(again(dir.path()).take(), Before::OnAir(left));
        a.keep_screens(Screens::default());
        assert!(!waits(dir.path()));
    }

    fn again(dir: &Path) -> Again {
        std::fs::create_dir_all(dir.join("machine")).unwrap();
        Again::new(dir)
    }

    #[test]
    fn a_crash_is_gone_on_from_and_an_orderly_end_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let a = again(dir.path());
        assert_eq!(a.take(), Before::Nothing);
        // (Nothing is kept before the last run's was seen to.)
        a.keep(on_air());
        assert!(!waits(dir.path()));
        a.on();
        a.keep(on_air());
        assert!(waits(dir.path()));
        // The program is gone without a word.
        let b = again(dir.path());
        assert_eq!(b.take(), Before::OnAir(all()));
        b.on();
        b.keep(on_air());
        // The starter is gone: kept. Told to end: not.
        b.end(false);
        assert!(waits(dir.path()));
        b.end(true);
        assert!(!waits(dir.path()));
        // (A late look of the watcher.)
        b.keep(on_air());
        assert!(!waits(dir.path()));
    }

    #[test]
    fn what_was_stopped_by_hand_is_not_gone_on_from() {
        let dir = tempfile::tempdir().unwrap();
        let a = again(dir.path());
        a.on();
        a.keep(on_air());
        a.keep(Running::default());
        assert_eq!(again(dir.path()).take(), Before::Nothing);
    }

    #[test]
    fn after_three_early_ends_nothing_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let a = again(dir.path());
        a.on();
        a.keep(on_air());
        for _ in 0..TOO_OFTEN {
            let b = again(dir.path());
            assert_eq!(b.take(), Before::OnAir(all()));
        }
        assert_eq!(again(dir.path()).take(), Before::TooOften(all()));
        assert_eq!(again(dir.path()).take(), Before::Nothing);
    }

    #[test]
    fn a_run_that_lasts_starts_the_count_again() {
        let dir = tempfile::tempdir().unwrap();
        let a = again(dir.path());
        a.on();
        a.keep(on_air());
        let b = again(dir.path());
        b.take();
        b.on();
        b.keep(on_air());
        assert_eq!(read(&b.path).unwrap().ends, 1);
        lock(&b.kept).since = Instant::now().checked_sub(STEADY);
        b.keep(on_air());
        assert_eq!(read(&b.path).unwrap().ends, 0);
    }

    #[test]
    fn an_old_mark_says_nothing_about_now() {
        let dir = tempfile::tempdir().unwrap();
        let a = again(dir.path());
        a.write(&Mark {
            at_ms: now_ms() - FRESH.as_millis() as u64 - 1000,
            ends: 0,
            on: all(),
        });
        assert!(!waits(dir.path()));
        assert_eq!(a.take(), Before::Nothing);
        assert!(!a.path.exists());
    }

    #[test]
    fn people_are_told_what_became_of_what_was_on_air() {
        assert_eq!(said(&WentOn::default()), None);
        let s = said(&WentOn {
            live: vec!["Main".into(), "Backup".into()],
            not_live: 0,
            records: Some(true),
        });
        let s = s.unwrap();
        assert!(s.contains("goes on: Main, Backup.") && s.contains("in a second file"));
        let s = said(&WentOn {
            not_live: 1,
            records: Some(false),
            ..WentOn::default()
        });
        let s = s.unwrap();
        assert!(s.contains("go live in Vesper Transept") && s.contains("press Record"));
    }
}

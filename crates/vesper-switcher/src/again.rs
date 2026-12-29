//! What a switcher that ended by itself (a crash, a power cut) had on air, for the next start.
//!
//! IDN's engine brings no stream and no recording back, so Vesper keeps a mark
//! ([`RUNNING_FILE`]) while something streams, records or is faded to black: the destinations'
//! IDs (never a key or an address), the recording, the fade. An orderly end takes it away
//! ([`Service::shutdown`]). A start that finds one not older than [`FRESH`] fades to black
//! again, goes live again and records on, in a new file, and says so ([`Host::notice`]).
//! [`TOO_OFTEN`] early ends in a row, and it starts without: streaming may be what ends it.
//!
//! All of it is here, but for the calls: should IDN's engine do this one day, this goes.
//!
//! [`Host::notice`]: crate::Host::notice

use crate::Service;
use crate::host::Discovery;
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

const GIVEN_UP: &str = "The livestream switcher stopped by itself several times in a row. It \
     runs again, but the livestream and the recording were not started again: start them in \
     Vesper Transept.";

/// What ends with the switcher.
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
    running: Running,
}

/// What the run before this one left.
#[derive(Debug, PartialEq)]
enum Before {
    Nothing,
    Running(Running),
    /// It ended early too often.
    TooOften,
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
    written: Option<(Running, u32, Instant)>,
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
            return Before::TooOften;
        }
        mark.ends += 1;
        self.write(&mark);
        lock(&self.kept).ends = mark.ends;
        Before::Running(mark.running)
    }

    /// Keeps the mark up from now on.
    fn on(&self) {
        let mut k = lock(&self.kept);
        k.on = true;
        k.since = Some(Instant::now());
    }

    /// Keeps the mark as things are now (at each change, and about once a second).
    pub fn keep(&self, now: Running) {
        let mut k = lock(&self.kept);
        if !k.on {
            return;
        }
        if k.since.is_some_and(|t| t.elapsed() >= STEADY) {
            k.ends = 0;
        }
        let idle = now == Running::default();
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
                running: now.clone(),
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
            tracing::warn!("Transept: what is on air couldn't be kept: {e}");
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
struct WentOn {
    /// The names of the destinations that are live again.
    live: Vec<String>,
    /// How many aren't.
    not_live: usize,
    /// It records again (`None`: it didn't record).
    records: Option<bool>,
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

impl Service {
    /// Starts the engine if the setting is on, and goes on with what was on air when the last
    /// run ended by itself (blocking).
    pub fn start_saved(&self, discovery: &Discovery) {
        let again = &self.streams.again;
        let before = again.take();
        self.transept.start_saved(discovery);
        let message = match before {
            // (Turned off meanwhile, by restored settings.)
            _ if !self.transept.status().enabled => None,
            Before::Nothing => None,
            Before::Running(r) => said(&self.go_on(&r)),
            Before::TooOften => Some(GIVEN_UP.to_owned()),
        };
        again.on();
        if let Some(m) = message {
            tracing::warn!("{m}");
            if let Some(host) = self.transept.host() {
                host.notice(m);
            }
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
        assert_eq!(b.take(), Before::Running(on_air()));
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
            assert_eq!(b.take(), Before::Running(on_air()));
        }
        assert_eq!(again(dir.path()).take(), Before::TooOften);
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
            running: on_air(),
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

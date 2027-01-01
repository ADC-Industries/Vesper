//! The desk's warnings for people (IDN's typed events and the state's `problems`).
//!
//! - **A recording that stopped by itself** ([`CantorRecordingStopped`], the status's
//!   `recordingStopped`): IDN's event `recorder_failed` with level `error` (`folder`, `path`,
//!   `error`). IDN keeps such a recording open until `record_stop` closes it (no other can
//!   start before), so Vesper closes it at once: its files are finished, and Record works
//!   again. How much of it can be played is then read from the desk's list. Every client of
//!   the server gets a notice too ([`NOTICE_KEY`]; Oriel shows notices).
//! - **One the desk couldn't start** when a person pressed Record: the same warning, not
//!   `started` (no notice: that person is looking).
//! - The warning stays until a person puts it aside
//!   ([`commands::RECORDING_STOPPED_DISMISS`]) or a recording runs again, and is kept in
//!   [`STOPPED_FILE`] across a restart (not in settings backups). A disk too full to take that
//!   file: tried again every [`SAVE_AGAIN`].
//! - **What is wrong now** ([`CantorProblem`], the status's `problems`), from the desk's
//!   `Console::problems` about twice a second: `state_not_saved`, `plugin_failed`,
//!   `recorder_failed` with level `warning` (the recording goes on), `disk_low` (told only
//!   while the desk records), `recorder_late` and what is wrong with the sound ([`SOUND`]).
//!   They end by themselves. IDN's `disk_low` keeps the free space of
//!   when it began, so Vesper reads what is free now.

use super::behind::now_ms;
use super::*;
use protocol::{CantorProblem, CantorRecordingStopped};

/// Where the warning of a stopped recording is kept, under the data folder.
pub const STOPPED_FILE: &str = "machine/cantor-recording-stopped.json";

/// The notice's key: a new one replaces the one before.
pub const NOTICE_KEY: &str = "cantorRecording";

/// How often the desk's problems are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How long after a failed write of [`STOPPED_FILE`] it is tried again.
const SAVE_AGAIN: Duration = Duration::from_secs(10);

/// The desk's problems with its sound that a person can do something about, told in the desk's
/// words. (Not `overloaded` and `clock_held`: being late is [`super::behind`]'s to tell.)
const SOUND: &[&str] = &[
    "sound_missing",
    "source_clock_wrong",
    "clock_here_wrong",
    "clock_restarted",
    "realtime_refused",
    "plugins_late",
];

/// The watcher's last look.
#[derive(Default)]
pub(super) struct Looked {
    at: Option<Instant>,
    /// Vesper's feed then: its samples missing so far, its room for late blocks and its
    /// whole delay (ms).
    feed: Option<(u64, [f64; 2])>,
}

impl Looked {
    /// What Vesper's feed lost since the last look (the desk's `state`): the samples, and its
    /// room and delay at the last look and now.
    fn feed_lost(&mut self, state: &Value) -> Option<(u64, [f64; 2], [f64; 2])> {
        let feed = (state["lanes"].as_array()?.iter()).find(|l| l["feed"] == VESPER_FEED)?;
        let ms = |key: &str| feed[key].as_f64();
        let now = (
            feed["missing_samples"].as_u64()?,
            [ms("net_ms")?, ms("delay_ms")?],
        );
        let (missing, before) = self.feed.replace(now)?;
        (now.0 > missing).then(|| (now.0 - missing, before, now.1))
    }
}

/// How [`STOPPED_FILE`] stands.
#[derive(Default)]
pub(super) struct StoppedFile {
    /// Its last write failed, then.
    failed: Option<Instant>,
}

/// The warning kept before the server started.
pub(super) fn read_stopped(root: &Path) -> Option<CantorRecordingStopped> {
    let path = root.join(STOPPED_FILE);
    let bytes = std::fs::read(&path).ok()?;
    serde_json::from_slice(&bytes)
        .map_err(|e| tracing::warn!("{} is not readable, ignored: {e}", path.display()))
        .ok()
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().trim().to_string()
}

/// Why, in the desk's words: `error`, else the whole line.
fn why(v: &Value) -> String {
    let e = text(v, "error");
    if e.is_empty() { text(v, "text") } else { e }
}

/// The desk's `problems` a person is told of, in the desk's order.
pub fn problems_of(list: &[Value]) -> Vec<CantorProblem> {
    list.iter()
        .filter_map(|p| match p["problem"].as_str()? {
            "state_not_saved" => Some(CantorProblem::NotSaved {
                file: text(p, "file"),
                error: why(p),
            }),
            "plugin_failed" => Some(CantorProblem::PluginFailed {
                strip: text(p, "strip"),
                plugin: Some(text(p, "name")).filter(|n| !n.is_empty()),
                error: why(p),
            }),
            // Level `error`: it stopped, which is the event's to tell.
            "recorder_failed" if p["level"] == "warning" => Some(CantorProblem::RecordingTrouble {
                recording: text(p, "folder"),
                error: why(p),
            }),
            "disk_low" => Some(CantorProblem::DiskLow {
                recording: text(p, "folder"),
                free_bytes: free_at(Path::new(&text(p, "path")))
                    .or_else(|| p["free_bytes"].as_u64())
                    .map(rounded_down),
            }),
            // (Its own figures can stand still while the disk hangs: the state's are right.)
            "recorder_late" => Some(CantorProblem::RecordingLate {
                recording: text(p, "folder"),
            }),
            name if SOUND.contains(&name) => Some(CantorProblem::Sound {
                problem: name.into(),
                error: why(p),
            }),
            _ => None,
        })
        .collect()
}

/// Free space as people are told it: down to 100 MB, under 1 GB to 10 MB.
fn rounded_down(bytes: u64) -> u64 {
    let step = if bytes >= 1_000_000_000 {
        100_000_000
    } else {
        10_000_000
    };
    bytes / step * step
}

/// Whether `v` (an event, or a problem of the state) says that a recording stopped by itself.
fn stopped_itself(v: &Value) -> bool {
    (v["event"] == "recorder_failed" || v["problem"] == "recorder_failed") && v["level"] == "error"
}

/// Whether the recording the desk has open (`record`, its state's) is the one `v` says stopped
/// by itself, so that Vesper may close it: IDN said it stopped (level `error`; one that goes on
/// after an error is a `warning`), it is the same one, and it has the error itself. Anything
/// else is left alone: it may still be written, and Stop is there for a person.
fn may_close(v: &Value, record: &Value) -> bool {
    stopped_itself(v)
        && !text(v, "folder").is_empty()
        && text(record, "folder") == text(v, "folder")
        && !text(record, "error").is_empty()
}

/// Free space where `dir` is, or is to be made.
fn free_at(dir: &Path) -> Option<u64> {
    [Some(dir), dir.parent()]
        .into_iter()
        .flatten()
        .find_map(|d| vesper_core::disk::space(d).ok())
        .map(|s| s.available)
}

impl Cantor {
    fn tell(&self, message: Option<String>) {
        self.host().notice(message);
    }

    /// Sets the warning (`f` changes it; whether it did) and keeps it in its file. The caller
    /// publishes.
    fn set_stopped(&self, f: impl FnOnce(&mut Option<CantorRecordingStopped>) -> bool) -> bool {
        {
            let mut inner = lock(&self.inner);
            if !f(&mut inner.stopped) {
                return false;
            }
            inner.config += 1;
        }
        self.save_stopped(&mut lock(&self.stopped_file));
        true
    }

    /// Writes the warning as it is now (no warning: no file).
    fn save_stopped(&self, file: &mut StoppedFile) {
        let now = lock(&self.inner).stopped.clone();
        let path = self.root.join(STOPPED_FILE);
        let r = match &now {
            Some(s) => serde_json::to_vec_pretty(s)
                .map_err(|e| e.to_string())
                .and_then(|b| vesper_core::fs::write_atomic(&path, &b).map_err(|e| e.to_string())),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            },
        };
        if let Err(e) = &r
            && file.failed.is_none()
        {
            tracing::warn!("Cantor: the recording's warning isn't kept yet: {e}");
        }
        file.failed = r.is_err().then(Instant::now);
    }

    /// Puts warning `id` aside (another one since stays).
    pub(super) fn dismiss_stopped(&self, id: i64) {
        if self.set_stopped(|s| s.take_if(|s| s.id == id).is_some()) {
            self.tell(None);
            self.publish();
        }
    }

    /// `record_start`: a recording that runs ends the last one's warning; one the desk can't
    /// start is a warning (unless one runs already, or no channel was asked for).
    pub(super) fn record_start(&self, desk: &Desk, body: &Value) -> Result<(), ApiError> {
        let _recording = lock(&self.recording);
        let Err(e) = desk.console.command("record_start", body) else {
            if self.set_stopped(|s| s.take().is_some()) {
                self.tell(None);
            }
            return Ok(());
        };
        let nothing_asked = body["channels"].as_array().is_some_and(Vec::is_empty);
        if !nothing_asked && !recordings::is_recording(&desk.console.state()) {
            tracing::warn!("Cantor: a recording didn't start: {e}");
            let at = now_ms();
            let free_bytes = free_at(&desk.console.recordings_dir());
            self.set_stopped(|s| {
                *s = Some(CantorRecordingStopped {
                    id: at,
                    recording: text(body, "name"),
                    started: false,
                    at_ms: at,
                    why: e.clone(),
                    free_bytes,
                    kept_seconds: None,
                });
                true
            });
        }
        Err(refused(e))
    }

    /// One of the desk's events: a recording that stopped by itself is told and closed.
    pub(super) fn recorder_event(&self, desk: &Desk, ev: &Value) {
        if stopped_itself(ev) {
            self.recording_failed(desk, ev);
        }
    }

    /// Events were missed: a recording that stopped and is still open is told now.
    pub(super) fn recorder_missed(&self, desk: &Desk) {
        let open = text(&desk.console.state()["record"], "folder");
        if let Some(p) = desk
            .console
            .problems()
            .iter()
            .find(|p| stopped_itself(p) && !open.is_empty() && text(p, "folder") == open)
        {
            self.recording_failed(desk, p);
        }
    }

    fn recording_failed(&self, desk: &Desk, ev: &Value) {
        let recording = lock(&self.recording);
        let name = text(ev, "folder");
        let record = desk.console.state()["record"].clone();
        let open = text(&record, "folder");
        if !open.is_empty() && open != name {
            // Another recording runs already: a person knew, and started it.
            return;
        }
        let id = now_ms();
        let error = why(ev);
        // Read before the locks: a disk that hangs holds up nothing but this.
        let free_bytes = free_at(Path::new(&text(ev, "path")));
        self.set_stopped(|s| {
            *s = Some(CantorRecordingStopped {
                id,
                recording: name.clone(),
                started: true,
                at_ms: id,
                why: error.clone(),
                free_bytes,
                kept_seconds: None,
            });
            true
        });
        self.publish();
        self.tell(Some(format!(
            "Cantor | Live stopped recording by itself at {}: “{name}” ({error}). Check the disk on this server, then press Record in Cantor | Live again.",
            chrono::Local::now().format("%H:%M"),
        )));
        // A plain `record_stop`: it finishes the files and drops nothing written.
        let close = may_close(ev, &record);
        if close && let Err(e) = desk.console.record_stop() {
            tracing::warn!("Cantor: the stopped recording couldn't be closed: {e}");
        }
        drop(recording);
        // What the desk lists once it is closed; the state's own count, which may hold a little
        // that never reached the files, only when it isn't listed.
        let kept = desk
            .console
            .recordings()
            .iter()
            .find(|r| r["name"].as_str() == Some(name.as_str()))
            .and_then(|r| r["seconds"].as_f64())
            .or_else(|| record["seconds"].as_f64().filter(|_| close));
        if self.set_stopped(|s| match s {
            Some(s) if s.id == id && kept.is_some() => {
                s.kept_seconds = kept;
                true
            }
            _ => false,
        }) {
            self.publish();
        }
    }

    /// Looks at what is wrong on the desk now, at most every [`LOOK_EVERY`] (`last`: the
    /// watcher's last look), and writes a warning that couldn't be kept again.
    pub(super) fn look_at_problems(&self, desk: &Desk, last: &mut Looked) {
        if last.at.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            return;
        }
        last.at = Some(Instant::now());
        self.problems_now(desk);
        if let Some((lost, before, after)) = last.feed_lost(&desk.console.state()) {
            tracing::info!(
                "Cantor: {lost} samples of Vesper's sound came too late for the desk (room for \
                 late ones, and whole delay: {before:.1?} ms before, {after:.1?} ms now)"
            );
        }
        let mut file = lock(&self.stopped_file);
        if file.failed.is_some_and(|t| t.elapsed() >= SAVE_AGAIN) {
            self.save_stopped(&mut file);
        }
    }

    /// Takes what is wrong on the desk now into the status.
    pub(super) fn problems_now(&self, desk: &Desk) {
        let mut now = problems_of(&desk.console.problems());
        if desk.console.waits_for_node() {
            now.insert(
                0,
                CantorProblem::WaitingForNode {
                    node_here: lock(&desk.node_failed).is_some(),
                },
            );
        }
        let mut inner = lock(&self.inner);
        if inner.problems != now {
            inner.problems = now;
            inner.config += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cantor(name: &str) -> (PathBuf, Cantor) {
        let root = std::env::temp_dir().join(format!("vesper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("machine")).unwrap();
        let c = Cantor::load(&root, 0);
        (root, c)
    }

    fn stopped(id: i64) -> CantorRecordingStopped {
        CantorRecordingStopped {
            id,
            recording: "Evening".into(),
            started: true,
            at_ms: id,
            why: "No space left on device (os error 28)".into(),
            free_bytes: Some(0),
            kept_seconds: Some(61.5),
        }
    }

    /// What Vesper's feed loses is told once, with its room before and after; another lane's
    /// isn't, and a desk started again (its count from zero) lost nothing.
    #[test]
    fn what_vespers_feed_loses_is_told_once() {
        let state = |missing: u64, room: f64| {
            serde_json::json!({"lanes": [
                {"source": "CAM (1)", "missing_samples": missing * 7, "net_ms": 3.0, "delay_ms": 9.0},
                {"feed": "Vesper", "missing_samples": missing, "net_ms": room, "delay_ms": room + 11.0},
            ]})
        };
        let mut l = Looked::default();
        assert_eq!(l.feed_lost(&serde_json::json!({})), None);
        assert_eq!(l.feed_lost(&state(0, 10.0)), None);
        assert_eq!(l.feed_lost(&state(0, 6.5)), None);
        assert_eq!(
            l.feed_lost(&state(49, 12.0)),
            Some((49, [6.5, 17.5], [12.0, 23.0]))
        );
        assert_eq!(l.feed_lost(&state(49, 12.0)), None);
        assert_eq!(l.feed_lost(&state(0, 10.0)), None);
    }

    /// Entries as Beta89's desk gave them (a black-box run), beside one that isn't told.
    #[test]
    fn the_desks_problems_are_told_in_vespers_words() {
        let list = [
            json!({"problem": "overloaded", "level": "warning", "text": "late"}),
            json!({"problem": "state_not_saved", "level": "error", "file": "desk.json",
                   "error": "Permission denied (os error 13)", "text": "desk.json couldn't be saved"}),
            json!({"problem": "plugin_failed", "level": "warning", "strip": "channel 3", "index": 0,
                   "key": "clap:/x#y", "name": "Compressor Mono", "error": "no plugin", "text": "t"}),
            json!({"problem": "plugin_failed", "level": "warning", "text": "the plugin host stopped"}),
            json!({"problem": "recorder_failed", "level": "warning", "folder": "Evening",
                   "path": "/x/Evening", "error": "slow", "text": "t"}),
            json!({"problem": "recorder_failed", "level": "error", "folder": "Evening",
                   "path": "/x/Evening", "error": "full", "text": "t"}),
            json!({"problem": "disk_low", "level": "warning", "folder": "Evening",
                   "path": "/no/such/folder/Evening", "free_bytes": 2_864_459_776_u64,
                   "free_gb": 2.9, "text": "the recording's disk is almost full (2.9 GB left)"}),
            json!({"problem": "recorder_late", "level": "warning", "folder": "Evening",
                   "path": "/x/Evening", "dropped_blocks": 0, "lag_s": 2.1, "text": "t"}),
            json!({"problem": "source_clock_wrong", "level": "warning",
                   "text": "the clock of STAGE is wrong by 40 ms"}),
        ];
        assert_eq!(
            problems_of(&list),
            [
                CantorProblem::NotSaved {
                    file: "desk.json".into(),
                    error: "Permission denied (os error 13)".into()
                },
                CantorProblem::PluginFailed {
                    strip: "channel 3".into(),
                    plugin: Some("Compressor Mono".into()),
                    error: "no plugin".into()
                },
                CantorProblem::PluginFailed {
                    strip: String::new(),
                    plugin: None,
                    error: "the plugin host stopped".into()
                },
                CantorProblem::RecordingTrouble {
                    recording: "Evening".into(),
                    error: "slow".into()
                },
                CantorProblem::DiskLow {
                    recording: "Evening".into(),
                    free_bytes: Some(2_800_000_000)
                },
                CantorProblem::RecordingLate {
                    recording: "Evening".into()
                },
                CantorProblem::Sound {
                    problem: "source_clock_wrong".into(),
                    error: "the clock of STAGE is wrong by 40 ms".into()
                },
            ]
        );
        assert!(stopped_itself(&list[5]) && !stopped_itself(&list[4]));
        assert!(stopped_itself(
            &json!({"type": "event", "event": "recorder_failed", "level": "error"})
        ));
    }

    #[test]
    fn free_space_changes_in_steps_people_read() {
        assert_eq!(rounded_down(4_999_999_999), 4_900_000_000);
        assert_eq!(rounded_down(1_000_000_000), 1_000_000_000);
        assert_eq!(rounded_down(999_999_999), 990_000_000);
        assert_eq!(rounded_down(4_000), 0);
    }

    #[test]
    fn only_a_recording_that_stopped_is_closed() {
        let ev = |level: &str| {
            json!({"event": "recorder_failed", "level": level,
                   "folder": "Evening", "error": "full"})
        };
        let open = |folder: &str, error: Value| json!({"folder": folder, "error": error});
        assert!(may_close(&ev("error"), &open("Evening", json!("full"))));
        // It goes on after an error; another one runs; a healthy one; none is open.
        assert!(!may_close(&ev("warning"), &open("Evening", json!("full"))));
        assert!(!may_close(&ev("error"), &open("Late", json!("full"))));
        assert!(!may_close(&ev("error"), &open("Evening", Value::Null)));
        assert!(!may_close(&ev("error"), &Value::Null));
        assert!(!may_close(
            &json!({"event": "recorder_failed", "level": "error"}),
            &json!({"error": "full"})
        ));
        // Late or overloaded is no recorder's failure.
        assert!(!may_close(
            &json!({"event": "overloaded", "level": "error", "folder": "Evening"}),
            &open("Evening", json!("full"))
        ));
    }

    #[test]
    fn a_warning_is_kept_across_a_restart_until_put_aside() {
        let (root, c) = cantor("alerts-kept");
        let before = c.status().config_version;
        c.set_stopped(|s| {
            *s = Some(stopped(7));
            true
        });
        assert!(c.status().config_version > before, "a read is newer");
        let again = Cantor::load(&root, 0);
        assert_eq!(again.status().recording_stopped, Some(stopped(7)));
        // Another warning's number leaves it; its own puts it aside for good, the desk not
        // running (Cantor is off here).
        let dismiss = |id: i64| CantorCommand {
            cmd: commands::RECORDING_STOPPED_DISMISS.into(),
            body: json!({"id": id}),
        };
        again.run(&[dismiss(6)]).unwrap();
        assert!(again.status().recording_stopped.is_some());
        again.run(&[dismiss(7)]).unwrap();
        assert_eq!(again.status().recording_stopped, None);
        assert!(!root.join(STOPPED_FILE).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A disk that doesn't take the file: the warning still stands, and is written later.
    #[test]
    fn a_warning_that_cant_be_written_stands_and_is_written_later() {
        let (root, c) = cantor("alerts-full");
        std::fs::remove_dir_all(root.join("machine")).unwrap();
        std::fs::write(root.join("machine"), b"in the way").unwrap();
        c.set_stopped(|s| {
            *s = Some(stopped(9));
            true
        });
        assert_eq!(c.status().recording_stopped, Some(stopped(9)));
        assert!(lock(&c.stopped_file).failed.is_some());
        std::fs::remove_file(root.join("machine")).unwrap();
        std::fs::create_dir_all(root.join("machine")).unwrap();
        c.save_stopped(&mut lock(&c.stopped_file));
        assert!(lock(&c.stopped_file).failed.is_none());
        assert_eq!(read_stopped(&root), Some(stopped(9)));
        let _ = std::fs::remove_dir_all(&root);
    }
}

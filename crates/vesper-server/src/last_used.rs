//! When this server last showed a presentation or a playlist live: the library lists' "Last
//! used" sort (`lastUsedAt` in `PresentationSummary` and `PlaylistTreeNode`).
//!
//! - A **presentation** is used when one of its slides goes live on the slide or announcements
//!   layer.
//! - A **playlist** is used when one of its items does: a slide triggered from it (the live
//!   slide's playlist), or its track on the audio layer (an audio playlist).
//!
//! The time kept is when it went live: the next slide of the same presentation, or a slide
//! staying live, isn't a new use. The show actor reports what is live at each state broadcast
//! ([`LastUsed::observe`]); only what wasn't live at the previous report is noted.
//!
//! Per server, never synced: `reports/last-used.jsonl` in the box's data folder, append-only,
//! one line (`{"id", "at"}`) per presentation or playlist that goes live, so clicking through
//! a song's slides writes nothing. It is read once, on first use; an ID's newest line wins.
//! When it holds many more lines than IDs it is written again compact (on that first read).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;
use vesper_core::lock;

/// One line of the log.
#[derive(Debug, Serialize, Deserialize)]
struct Line {
    id: Uuid,
    at: String,
}

#[derive(Default)]
struct State {
    /// The last use of each presentation and playlist (RFC 3339 UTC).
    times: HashMap<Uuid, String>,
    /// What was live at the last report.
    live: HashSet<Uuid>,
}

/// The "last used" record of a box.
pub struct LastUsed {
    path: PathBuf,
    state: Mutex<Option<State>>,
}

/// More lines than this beyond twice the IDs: the log is written again compact.
const SLACK: usize = 256;

impl LastUsed {
    /// The record in `data_dir`.
    pub fn new(data_dir: &Path) -> LastUsed {
        LastUsed {
            path: data_dir.join("reports").join("last-used.jsonl"),
            state: Mutex::new(None),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        let mut g = lock(&self.state);
        let s = g.get_or_insert_with(|| load(&self.path));
        f(s)
    }

    /// Notes what is live now (`live`: the presentations and playlists, at `at`, RFC 3339):
    /// each one that wasn't live at the previous call is used now. Blocking only for the
    /// append of those (none while the same song stays live); a failed write is logged.
    pub fn observe(&self, live: &[Uuid], at: &str) {
        let now: HashSet<Uuid> = live.iter().copied().collect();
        let new: Vec<Uuid> = self.with(|s| {
            let new: Vec<Uuid> = live
                .iter()
                .copied()
                .filter(|id| !s.live.contains(id))
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            for id in &new {
                s.times.insert(*id, at.to_string());
            }
            s.live = now;
            new
        });
        if new.is_empty() {
            return;
        }
        let mut text = String::new();
        for id in new {
            if let Ok(l) = serde_json::to_string(&Line {
                id,
                at: at.to_string(),
            }) {
                text.push_str(&l);
                text.push('\n');
            }
        }
        if let Err(e) = append(&self.path, &text) {
            tracing::warn!("the last-used record isn't kept: {e}");
        }
    }

    /// The last use of each presentation and playlist used on this server.
    pub fn times(&self) -> HashMap<Uuid, String> {
        self.with(|s| s.times.clone())
    }
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())
}

/// Reads the log (bad lines skipped; the later line of an ID wins) and compacts it when it
/// is mostly old lines.
fn load(path: &Path) -> State {
    let mut times: HashMap<Uuid, String> = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return State::default();
    };
    let mut lines = 0;
    for l in text.lines() {
        let Ok(line) = serde_json::from_str::<Line>(l) else {
            continue;
        };
        lines += 1;
        let e = times.entry(line.id).or_default();
        if line.at >= *e {
            *e = line.at;
        }
    }
    if lines > times.len() * 2 + SLACK {
        let mut ids: Vec<&Uuid> = times.keys().collect();
        ids.sort();
        let mut out = String::new();
        for id in ids {
            if let Ok(l) = serde_json::to_string(&Line {
                id: *id,
                at: times[id].clone(),
            }) {
                out.push_str(&l);
                out.push('\n');
            }
        }
        let tmp = path.with_extension("jsonl.tmp");
        if let Err(e) = std::fs::write(&tmp, out).and_then(|()| std::fs::rename(&tmp, path)) {
            tracing::warn!("the last-used record wasn't compacted: {e}");
        }
    }
    State {
        times,
        live: HashSet::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder of its own under the system's temp folder.
    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dir() -> Dir {
        Dir(std::env::temp_dir().join(format!("last-used-{}", Uuid::new_v4())))
    }

    #[test]
    fn a_use_is_when_it_goes_live_not_each_report() {
        let d = dir();
        let log = LastUsed::new(d.path());
        let (song, list) = (Uuid::new_v4(), Uuid::new_v4());
        log.observe(&[song, list], "2026-12-13T10:00:00Z");
        // The next slide of the same song, from the same playlist: not a new use.
        log.observe(&[song, list], "2026-12-13T10:01:00Z");
        let t = log.times();
        assert_eq!(t[&song], "2026-12-13T10:00:00Z");
        assert_eq!(t[&list], "2026-12-13T10:00:00Z");
        // One line each: clicking through a song writes nothing.
        let text = std::fs::read_to_string(d.path().join("reports/last-used.jsonl")).unwrap();
        assert_eq!(text.lines().count(), 2);
        // Cleared, then live again: a new use.
        log.observe(&[], "2026-12-13T10:05:00Z");
        log.observe(&[song], "2026-12-13T10:20:00Z");
        assert_eq!(log.times()[&song], "2026-12-13T10:20:00Z");
        assert_eq!(log.times()[&list], "2026-12-13T10:00:00Z");
    }

    #[test]
    fn is_read_back_after_a_restart_newest_line_winning() {
        let d = dir();
        let song = Uuid::new_v4();
        {
            let log = LastUsed::new(d.path());
            log.observe(&[song], "2026-12-06T09:30:00Z");
            log.observe(&[], "2026-12-06T09:40:00Z");
            log.observe(&[song], "2026-12-13T09:30:00Z");
        }
        let path = d.path().join("reports/last-used.jsonl");
        // A broken line is skipped.
        append(&path, "not json\n").unwrap();
        let log = LastUsed::new(d.path());
        assert_eq!(log.times().len(), 1);
        assert_eq!(log.times()[&song], "2026-12-13T09:30:00Z");
        // After a restart nothing counts as live yet: the song live now is a use.
        log.observe(&[song], "2026-12-14T08:00:00Z");
        assert_eq!(log.times()[&song], "2026-12-14T08:00:00Z");
    }

    #[test]
    fn a_long_log_is_compacted_on_read() {
        let d = dir();
        let path = d.path().join("reports/last-used.jsonl");
        let song = Uuid::new_v4();
        let mut text = String::new();
        for i in 0..(SLACK + 10) {
            text.push_str(&format!(
                "{{\"id\":\"{song}\",\"at\":\"2026-12-01T10:{:02}:{:02}Z\"}}\n",
                i / 60,
                i % 60
            ));
        }
        append(&path, &text).unwrap();
        let log = LastUsed::new(d.path());
        let last = format!(
            "2026-12-01T10:{:02}:{:02}Z",
            (SLACK + 9) / 60,
            (SLACK + 9) % 60
        );
        assert_eq!(log.times()[&song], last);
        let compact = std::fs::read_to_string(&path).unwrap();
        assert_eq!(compact.lines().count(), 1);
        assert!(compact.contains(&last));
    }
}

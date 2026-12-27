//! The days each playlist was used on this server: a server that keeps only some playlists'
//! media ([`model::CodexKeep::Upcoming`]) keeps those used lately
//! ([`crate::codex::keep`]), and they are copied before the rest.
//!
//! A playlist is used on a day when, on this server,
//! - something of it is live: a slide triggered from it, its track on the audio layer
//!   ([`crate::last_used`] notes these too), or any of its items triggered (a video, a picture, a
//!   camera), or
//! - it stays open on the Show page of a connected Oriel for [`OPEN_FOR`]: it is there to run a
//!   service from. (Looking through the playlists isn't a use; nor is editing one elsewhere.)
//!
//! It isn't the lists' "Last used", which stays "when it was last live".
//!
//! Per server, never synced: `reports/playlist-use.jsonl` in the box's data folder, one line
//! (`{"id", "day"}`) per playlist and day, read once and written again compact when most of it
//! is old.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use uuid::Uuid;
use vesper_core::lock;

/// Open on the Show page this long, a playlist is used.
pub const OPEN_FOR: Duration = Duration::from_secs(60);
/// More lines than this beyond twice the playlists: the file is written again compact.
const SLACK: usize = 256;

#[derive(Debug, Serialize, Deserialize)]
struct Line {
    id: Uuid,
    /// This server's calendar day (`YYYY-MM-DD`).
    day: String,
}

/// `{"id", "day"}`, with its line end.
fn line(id: Uuid, day: NaiveDate) -> String {
    let day = day.to_string();
    serde_json::to_string(&Line { id, day }).unwrap_or_default() + "\n"
}

#[derive(Default)]
struct State {
    /// The last day each was used (`None`: not read yet).
    days: Option<HashMap<Uuid, NaiveDate>>,
    /// Since when those open on the Show page are.
    open: HashMap<Uuid, Instant>,
}

/// The record of a box.
pub struct PlaylistUse {
    path: PathBuf,
    state: Mutex<State>,
}

impl PlaylistUse {
    /// The record in `data_dir`.
    pub fn new(data_dir: &Path) -> PlaylistUse {
        PlaylistUse {
            path: data_dir.join("reports").join("playlist-use.jsonl"),
            state: Mutex::default(),
        }
    }

    /// `ids` are used on `day`. Blocking only for the append on their first use that day; a
    /// failed write is logged.
    pub fn used(&self, ids: &[Uuid], day: NaiveDate) {
        if ids.is_empty() {
            return;
        }
        let mut s = lock(&self.state);
        let days = s.days.get_or_insert_with(|| load(&self.path));
        let mut text = String::new();
        for id in ids {
            if days.insert(*id, day) != Some(day) {
                text.push_str(&line(*id, day));
            }
        }
        if !text.is_empty()
            && let Err(e) = append(&self.path, &text)
        {
            tracing::warn!("the days playlists are used aren't kept: {e}");
        }
    }

    /// What is `live` and `open` on the Show page at `now` (looked at every few seconds).
    pub fn look(&self, live: &[Uuid], open: &[Uuid], now: Instant, day: NaiveDate) {
        let mut used = live.to_vec();
        {
            let mut s = lock(&self.state);
            s.open.retain(|id, _| open.contains(id));
            for id in open {
                if now.duration_since(*s.open.entry(*id).or_insert(now)) >= OPEN_FOR {
                    used.push(*id);
                }
            }
        }
        self.used(&used, day);
    }

    /// The last day each playlist was used.
    pub fn days(&self) -> HashMap<Uuid, NaiveDate> {
        lock(&self.state)
            .days
            .get_or_insert_with(|| load(&self.path))
            .clone()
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

/// Reads the file (bad lines skipped; an ID's later line wins).
fn load(path: &Path) -> HashMap<Uuid, NaiveDate> {
    let mut days = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return days;
    };
    let mut lines = 0;
    for l in text
        .lines()
        .filter_map(|l| serde_json::from_str::<Line>(l).ok())
    {
        let Ok(day) = l.day.parse() else { continue };
        lines += 1;
        days.insert(l.id, day);
    }
    if lines > days.len() * 2 + SLACK {
        let out: String = days.iter().map(|(id, day)| line(*id, *day)).collect();
        let tmp = path.with_extension("jsonl.tmp");
        if let Err(e) = std::fs::write(&tmp, out).and_then(|()| std::fs::rename(&tmp, path)) {
            tracing::warn!("the days playlists are used weren't compacted: {e}");
        }
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_or_open_for_a_minute_is_a_use_once_a_day() {
        let dir = std::env::temp_dir().join(format!("playlist-use-{}", Uuid::new_v4()));
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let (live, open, glanced) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let u = PlaylistUse::new(&dir);
        let t = Instant::now();
        let after = |s: u64| t + Duration::from_secs(s);
        u.look(&[live], &[glanced], t, day(20));
        u.look(&[live], &[open], after(5), day(20));
        u.look(&[live], &[open], after(60), day(20));
        assert_eq!(u.days(), HashMap::from([(live, day(20))]));
        u.look(&[], &[open], after(65), day(20));
        assert_eq!(u.days().get(&open), Some(&day(20)));
        // Closed and opened again: another minute. The next day: used then too.
        u.look(&[], &[], after(70), day(20));
        u.look(&[], &[open, glanced], after(75), day(21));
        assert_eq!(u.days().get(&open), Some(&day(20)));
        u.look(&[], &[open], after(140), day(21));
        assert_eq!(u.days().get(&open), Some(&day(21)));
        assert!(!u.days().contains_key(&glanced));
        // One line per playlist and day, read back after a restart.
        let text = std::fs::read_to_string(dir.join("reports/playlist-use.jsonl")).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        assert_eq!(PlaylistUse::new(&dir).days(), u.days());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

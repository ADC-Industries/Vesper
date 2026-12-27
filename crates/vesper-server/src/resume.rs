//! Experiment (lane P3, E1): the show comes back after a hard stop, as the display program's
//! design has it. With `VESPER_RESUME=<file>` the live state and the videos' places are
//! written there 4 times a second (after a change at the next look); a server started with the
//! same file goes on from it: the slide at once, the video where it would have been.

use crate::show::{Continue, ShowState};
use crate::{Shared, lock, mono};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize)]
struct Kept {
    /// When it was written, on the shared clock.
    at: u64,
    state: ShowState,
    /// Play, its position, its length when it loops, paused.
    plays: Vec<(u64, f64, Option<f64>, bool)>,
}

fn file() -> Option<std::path::PathBuf> {
    std::env::var_os("VESPER_RESUME").map(Into::into)
}

/// Writes the state down from now on.
pub fn keep(shared: &Arc<Shared>) {
    let Some(path) = file() else { return };
    let weak = Arc::downgrade(shared);
    std::thread::spawn(move || {
        while let Some(sh) = weak.upgrade() {
            let state = sh.state();
            let at = mono::clock_ns();
            let now = mono::from_ns(at);
            let plays = lock(&sh.videos)
                .iter()
                .map(|(id, v)| {
                    let paused = v.state_at(now) != protocol::PlaybackState::Playing;
                    let len = v.duration().filter(|_| v.looping());
                    (*id, v.position_at(now), len, paused)
                })
                .collect();
            let k = Kept { at, state, plays };
            let tmp = path.with_extension("tmp");
            if let Ok(b) = serde_json::to_vec(&k)
                && std::fs::write(&tmp, b).is_ok()
            {
                let _ = std::fs::rename(&tmp, &path);
            }
            drop(sh);
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

/// The state kept by the last run, its videos set to go on where they would be now.
pub fn load() -> Option<ShowState> {
    let k: Kept = serde_json::from_slice(&std::fs::read(file()?).ok()?).ok()?;
    let mut s = k.state;
    let gone = (Instant::now() - mono::from_ns(k.at)).as_secs_f64();
    for (id, pos, len, paused) in k.plays {
        let mut at = if paused { pos } else { pos + gone };
        if let Some(l) = len.filter(|l| *l > 0.0) {
            at %= l;
        }
        // (No play has this number: nothing to cross over from.)
        let from = u64::MAX;
        s.continues.insert(id, Continue { from, at, paused });
    }
    // Nothing starts over: every change is long done.
    s.changes.values_mut().for_each(|c| {
        c.transition = model::Transition::CUT;
    });
    crate::show::numbers_from(1 << 40);
    Some(s)
}

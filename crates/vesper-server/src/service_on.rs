//! Whether a service is on this server, for what waits until it is over (the site's transfers to
//! and from storage: [`crate::site::Site::service_on`]). Only what people do counts: loops,
//! announcements that advance by themselves and signage run all week.

use crate::Shared;
use protocol::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often the site is told.
pub const EVERY: Duration = Duration::from_secs(5);
/// A service goes on this long after the last cue: a sermon without slides.
const AFTER_CUE: Duration = Duration::from_secs(3600);
/// The same once nothing is live any more.
const AFTER_CLEAR: Duration = Duration::from_secs(600);

/// When a client last put something live.
#[derive(Default)]
pub struct Cues(Mutex<Option<Instant>>);

impl Cues {
    /// `c` came from a client.
    pub fn note(&self, c: &Command) {
        if puts_live(c) {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }

    fn age(&self) -> Option<Duration> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|t| t.elapsed())
    }
}

/// `c` puts something in front of people.
fn puts_live(c: &Command) -> bool {
    matches!(
        c,
        Command::TriggerSlide { .. }
            | Command::Next
            | Command::Prev
            | Command::TriggerPlaylistItem { .. }
            | Command::TriggerMedia { .. }
            | Command::TriggerLiveSource { .. }
            | Command::TriggerVideoInput { .. }
            | Command::TriggerMacro { .. }
            | Command::PropShow { .. }
            | Command::MessageShow { .. }
            | Command::MediaPlay { .. }
    )
}

/// The last cue `age` ago makes a service, `live`: something is still live.
fn by_cue(age: Option<Duration>, live: bool) -> bool {
    age.is_some_and(|a| a < if live { AFTER_CUE } else { AFTER_CLEAR })
}

/// A service is on now.
pub fn on(sh: &Shared) -> bool {
    sh.transept_streams.busy()
        || by_cue(
            sh.cues.age(),
            !crate::codex::server::live_items(sh).is_empty(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cue_makes_a_service_for_an_hour_or_until_shortly_after_the_clear() {
        let min = |m: u64| Some(Duration::from_secs(m * 60));
        assert!(!by_cue(None, true), "a loop nobody started here");
        assert!(by_cue(min(45), true));
        assert!(!by_cue(min(61), true));
        assert!(by_cue(min(5), false));
        assert!(!by_cue(min(11), false));
        assert!(puts_live(&Command::Next));
        assert!(!puts_live(&Command::ClearAll));
    }
}

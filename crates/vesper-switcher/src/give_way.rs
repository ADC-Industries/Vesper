//! The stream comes first: while the machine can't keep up with the program, its streams or its
//! recording, the files of cameras and inputs on their own take fewer pictures ([`Taking`]: every
//! second one, then none; their sound and timing go on), and more again once all is well.
//!
//! Looked at once a second by the streams' watcher ([`GiveWay::look`]), with what it already
//! knows of the program ([`Load`]). One step down for each [`AFTER`] of trouble, one back for each
//! [`BACK`] without. Trouble comes in bursts on a busy machine: what is back within [`SAME`] never
//! went, so a single hiccup changes nothing and the second one does. A slow upload is no trouble here: fewer pictures in a file wouldn't make it faster.

use idn_switcher::TapLevel;
use protocol::TranseptIsoPictures as Taking;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Trouble this long takes a step down.
pub const AFTER: Duration = Duration::from_secs(2);
/// All well for so long takes a step back.
pub const BACK: Duration = Duration::from_secs(20);
/// Trouble that comes back within this time never went.
const SAME: Duration = Duration::from_secs(10);
/// A recording that waits this long for its disk is in trouble (ms).
const DISK_LAG_MS: u32 = 1000;
/// So many of the program's pictures missing at a look (a second) are trouble. (One or two are
/// the look's own jitter.)
const MISSING: f64 = 3.0;

/// The tap's level for `t`.
pub fn level(t: Taking) -> TapLevel {
    match t {
        Taking::All => TapLevel::Full,
        Taking::Half => TapLevel::Half,
        Taking::None => TapLevel::Paused,
    }
}

/// One of the program's (or the vertical version's) streams or recordings at a look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sent {
    /// Pictures its encoder skipped so far.
    pub skipped: u64,
    /// A file: how long its oldest packet has waited for the disk (ms), and how often packets
    /// were left out for it so far.
    pub file: Option<(u32, u32)>,
}

/// What is known of the program at a look.
#[derive(Clone, Debug, Default)]
pub struct Load {
    /// Each destination by its key.
    pub sent: HashMap<u64, Sent>,
    /// The program's pictures so far, and how many there are in a second.
    pub pictures: Option<(u64, f64)>,
}

/// How many pictures the files on their own take, and since when all is well or not.
#[derive(Debug, Default)]
pub struct GiveWay {
    taking: Taking,
    last: Option<(Instant, Load)>,
    /// The trouble, or its last step, began; when it was last seen.
    trouble: Option<(Instant, Instant)>,
    /// All well, or the last step back, since.
    well: Option<Instant>,
}

impl GiveWay {
    pub fn taking(&self) -> Taking {
        self.taking
    }

    /// The next look has nothing to compare with.
    pub fn forget(&mut self) {
        self.last = None;
    }

    /// One look `now`: what they take from now on when that changes, and what is wrong.
    pub fn look(&mut self, now: Instant, load: Load) -> Option<(Taking, Option<&'static str>)> {
        let wrong = (self.last.as_ref()).and_then(|(at, l)| wrong(l, &load, now - *at));
        self.last = Some((now, load));
        self.step(now, wrong)
    }

    fn step(
        &mut self,
        now: Instant,
        wrong: Option<&'static str>,
    ) -> Option<(Taking, Option<&'static str>)> {
        if wrong.is_none() {
            if self.trouble.is_some_and(|(_, seen)| now - seen >= SAME) {
                self.trouble = None;
            }
            let well = *self.well.get_or_insert(now);
            if self.taking == Taking::All || now - well < BACK {
                return None;
            }
            self.well = Some(now);
            self.taking = match self.taking {
                Taking::None => Taking::Half,
                _ => Taking::All,
            };
            return Some((self.taking, None));
        }
        self.well = None;
        let (began, seen) = self.trouble.get_or_insert((now, now));
        *seen = now;
        if self.taking == Taking::None || now - *began < AFTER {
            return None;
        }
        *began = now;
        self.taking = match self.taking {
            Taking::All => Taking::Half,
            _ => Taking::None,
        };
        Some((self.taking, wrong))
    }
}

/// What shows, from look `a` to look `b`, that the machine can't keep up.
fn wrong(a: &Load, b: &Load, passed: Duration) -> Option<&'static str> {
    let before = |k: &u64| a.sent.get(k);
    if (b.sent.iter()).any(|(k, s)| before(k).is_some_and(|o| s.skipped > o.skipped)) {
        return Some("the encoder skips pictures");
    }
    let waits = |k: &u64, s: &Sent| {
        s.file.is_some_and(|(lag, cuts)| {
            let more = before(k).and_then(|o| o.file).is_some_and(|o| cuts > o.1);
            lag >= DISK_LAG_MS || more
        })
    };
    if b.sent.iter().any(|(k, s)| waits(k, s)) {
        return Some("the disk can't keep up");
    }
    if let (Some((was, _)), Some((is, rate))) = (a.pictures, b.pictures)
        && is >= was
        && passed.as_secs_f64() * rate - (is - was) as f64 >= MISSING
    {
        return Some("the program is late");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is taken after each second of `looks` (a trouble or not).
    fn after(looks: impl IntoIterator<Item = bool>) -> Vec<Taking> {
        let (t0, mut g) = (Instant::now(), GiveWay::default());
        let step = |(i, bad): (usize, bool)| {
            g.step(t0 + Duration::from_secs(i as u64), bad.then_some("x"));
            g.taking()
        };
        looks.into_iter().enumerate().map(step).collect()
    }

    #[test]
    fn a_step_down_for_two_seconds_of_trouble_and_back_after_twenty_without() {
        use Taking::{All, Half, None};
        let got = after(std::iter::repeat_n(true, 6).chain(std::iter::repeat_n(false, 50)));
        assert_eq!(got[..6], [All, All, Half, Half, None, None]);
        let back = |t: Taking| got.iter().rposition(|g| *g == t).unwrap() - 5;
        assert_eq!(back(None), 20);
        assert_eq!(back(Half) - back(None), 20);
        assert_eq!(*got.last().unwrap(), All);
    }

    #[test]
    fn a_hiccup_is_no_trouble_and_the_next_one_soon_after_is() {
        // One of a second, and one again long after.
        let once = |at: usize| (0..60).map(move |i| i % 20 == at);
        assert!(after(once(3)).iter().all(|t| *t == Taking::All));
        // Bursts a few seconds apart.
        let got = after((0..20).map(|i| i % 6 == 0));
        assert_eq!((got[5], got[6]), (Taking::All, Taking::Half));
        assert_eq!((got[11], got[12]), (Taking::Half, Taking::None));
    }

    #[test]
    fn what_counts_as_trouble() {
        let load = |skipped, file, pictures| Load {
            sent: HashMap::from([(1, Sent { skipped, file })]),
            pictures: Some((pictures, 30.0)),
        };
        let second = Duration::from_secs(1);
        let was = load(5, Some((0, 0)), 100);
        assert_eq!(wrong(&was, &load(5, Some((900, 0)), 129), second), None);
        assert!(wrong(&was, &load(6, Some((0, 0)), 130), second).is_some());
        assert!(wrong(&was, &load(5, Some((1500, 0)), 130), second).is_some());
        assert!(wrong(&was, &load(5, Some((0, 1)), 130), second).is_some());
        assert!(wrong(&was, &load(5, Some((0, 0)), 120), second).is_some());
        // A destination that is new, a program counted anew.
        assert_eq!(wrong(&Load::default(), &was, second), None);
        assert_eq!(wrong(&was, &load(5, Some((0, 0)), 3), second), None);
    }
}

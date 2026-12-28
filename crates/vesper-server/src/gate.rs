//! When the screens' renderer, in the display program, leaves room for a picture of the
//! drawer's ([`Gate`]). Both use the same GPU. While the drawer has work the display says at the
//! end of each pass when a moving screen needs the next one ([`crate::wire::FromDisplay::Pass`]).

use crate::lock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long a job waits for a gap between live passes before it is drawn anyway.
const PATIENCE: Duration = Duration::from_millis(300);

/// When the live render thread works, for the drawer to stay out of its way.
#[derive(Default)]
pub struct Gate {
    live: Mutex<Live>,
    done: Condvar,
    /// The display is to say when it is done with a pass.
    asked: AtomicBool,
}

#[derive(Clone, Copy, Default)]
struct Live {
    /// The next one a moving screen needs starts then (gone by: it is under way).
    next: Option<Instant>,
    /// Passes so far.
    passes: u64,
}

/// What the drawer does next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Go {
    Now,
    /// Look again at the end of a pass, or after this long.
    Later(Duration),
}

impl Live {
    /// Whether a job that takes `need` may start; it has waited since `since`, `ended` when
    /// passes ended while it did.
    fn go(&self, need: Duration, since: Instant, ended: bool, now: Instant) -> Go {
        let short = Duration::from_millis(50);
        let waited = now.saturating_duration_since(since);
        // Overdue: right after a pass is the best moment there is.
        if ended && waited >= PATIENCE {
            return Go::Now;
        }
        let Some(next) = self.next else {
            return Go::Now;
        };
        let room = next.saturating_duration_since(now);
        // The clock's next request is late: the screen stopped, or everything is.
        let stale = now.saturating_duration_since(next) > PATIENCE;
        if room >= need || stale {
            return Go::Now;
        }
        Go::Later(short)
    }
}

impl Gate {
    /// Whether the display is to say when its passes end.
    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::Acquire)
    }

    /// Asks for that, or no more (`true`: it wasn't so already).
    pub fn ask(&self, on: bool) -> bool {
        self.asked.swap(on, Ordering::AcqRel) != on
    }

    /// Waits for the first word after asking, for a while.
    pub fn answered(&self, since: u64) {
        let l = lock(&self.live);
        let _ = self
            .done
            .wait_timeout_while(l, Duration::from_millis(20), |l| l.passes == since);
    }

    /// Passes heard of so far.
    pub fn passes(&self) -> u64 {
        lock(&self.live).passes
    }

    /// The live render thread is done with a pass; `next`: when a moving screen needs the next one (`None`: nothing
    /// moves).
    pub fn ends(&self, next: Option<Instant>) {
        let mut l = lock(&self.live);
        *l = Live {
            next,
            passes: l.passes + 1,
        };
        drop(l);
        self.done.notify_all();
    }

    /// Waits for a moment when a job of `need` is not in the way (`false`: `stop` meanwhile).
    pub fn wait(&self, need: Duration, stop: impl Fn() -> bool) -> bool {
        let since = Instant::now();
        let mut l = lock(&self.live);
        loop {
            if stop() {
                return false;
            }
            let seen = l.passes;
            let Go::Later(d) = l.go(need, since, false, Instant::now()) else {
                return true;
            };
            l = self
                .done
                .wait_timeout(l, d)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            if l.passes != seen && l.go(need, since, true, Instant::now()) == Go::Now {
                return true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const MS: Duration = Duration::from_millis(1);

    fn live(next: Option<Instant>) -> Live {
        Live { next, passes: 1 }
    }

    #[test]
    fn a_job_starts_only_where_it_fits() {
        let now = Instant::now();
        let go = |l: Live, need, waited: Duration, ended| {
            l.go(need, now - waited, ended, now) == Go::Now
        };
        assert!(
            go(live(None), 50 * MS, Duration::ZERO, false),
            "nothing moves"
        );
        let l = live(Some(now + 10 * MS));
        assert!(go(l, 5 * MS, Duration::ZERO, false), "room enough");
        assert!(!go(l, 11 * MS, Duration::ZERO, false), "too little room");
        let under_way = live(Some(now - 5 * MS));
        assert!(!go(under_way, MS, Duration::ZERO, false), "a pass runs");
        assert!(!go(l, 11 * MS, PATIENCE, false), "overdue, but mid-way");
        assert!(go(l, 11 * MS, PATIENCE, true), "overdue, after a pass");
        assert!(
            go(under_way, MS, PATIENCE, true),
            "overdue, and the next pass began at once"
        );
        let gone = live(Some(now - 2 * PATIENCE));
        assert!(
            go(gone, 11 * MS, Duration::ZERO, false),
            "the screen's clock stopped"
        );
    }

    #[test]
    fn thumbnails_never_starve_beside_a_busy_screen() {
        let g = Arc::new(Gate::default());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (h, s) = (g.clone(), stop.clone());
        g.ends(Some(Instant::now() + 2 * MS));
        // A screen at 100 fps whose passes leave 2 ms free.
        let t = std::thread::spawn(move || {
            while !s.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(8 * MS);
                h.ends(Some(Instant::now() + 2 * MS));
                std::thread::sleep(2 * MS);
            }
        });
        let t0 = Instant::now();
        assert!(g.wait(20 * MS, || false));
        let waited = t0.elapsed();
        assert!(!g.wait(20 * MS, || true), "stopped");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        t.join().unwrap();
        assert!(waited >= PATIENCE, "{waited:?}");
        assert!(waited < 5 * PATIENCE, "{waited:?}");
    }
}

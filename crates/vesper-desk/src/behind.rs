//! The desk falling behind real time (IDN's desk clock, MEDIA-API §M.39): a block is behind
//! when its processing starts more than the desk's `behind_ms` after it was due. IDN says it
//! with its typed event `behind` (the desk's events, `Console::failure_events`): once when the
//! desk starts being behind (`now: true`) and once when it has stayed on time for a second
//! (`now: false`, with that time's `times`, `lasted_ms` and `episode_worst_ms`), nothing
//! between.
//!
//! A thread per desk ([`watch`]) waits on those events and keeps the figures in the desk
//! ([`super::Desk`]'s `behind`), which Cantor's status carries ([`CantorBehind`]); the status
//! changing sends `cantorChanged` once per event, so once per time behind and never per
//! block. Events the desk no longer keeps (missed: the push of events dropped while the
//! whole process was stopped, IDN's known limit) are made up for from the state's `behind`.
//! The thread hands the same events to [`super::alerts`] (a recording that stopped by itself).
//! Vesper leaves `behind_ms` at IDN's default (5 ms); there is no setting for it.

use super::{Cantor, Desk};
use crate::lock;
use idn_mixer::engine::BehindState;
use idn_web::problems::Events;
use protocol::{CantorBehind, CantorBehindEpisode};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How long one wait for the desk's events lasts (and how soon a stopped desk's thread ends).
const WAIT: Duration = Duration::from_millis(500);

/// Milliseconds since 1970, now.
pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn f(ev: &Value, key: &str) -> f64 {
    ev[key].as_f64().unwrap_or(0.0)
}

/// The figures after IDN's `behind` event `ev` (`{"event": "behind", now, count, last_ms,
/// worst_ms, total_ms, threshold_ms, …}`; ended: `times`, `lasted_ms`, `episode_worst_ms`
/// too), given what was known before (`prev`), at `at` (ms since 1970). `None`: not a `behind`
/// event.
pub fn from_event(prev: Option<&CantorBehind>, ev: &Value, at: i64) -> Option<CantorBehind> {
    if ev["event"].as_str() != Some("behind") {
        return None;
    }
    let now = ev["now"].as_bool().unwrap_or(false);
    let lasted_ms = f(ev, "lasted_ms");
    let since_ms = match (now, prev) {
        (true, _) => at,
        // The end of a time behind whose start was seen: when it started; else worked out.
        (false, Some(p)) if p.now => p.since_ms,
        (false, _) => at - lasted_ms.round() as i64,
    };
    let last = if now {
        prev.and_then(|p| p.last.clone())
    } else {
        Some(CantorBehindEpisode {
            times: ev["times"].as_u64().unwrap_or(1),
            lasted_ms,
            worst_ms: f(ev, "episode_worst_ms"),
            ended_ms: at,
        })
    };
    Some(CantorBehind {
        now,
        count: ev["count"].as_u64().unwrap_or(0),
        last_ms: f(ev, "last_ms"),
        worst_ms: f(ev, "worst_ms"),
        total_ms: f(ev, "total_ms"),
        threshold_ms: f(ev, "threshold_ms"),
        since_ms,
        last,
    })
}

/// The figures from the desk's state (its `behind`, IDN's [`BehindState`]) when events were
/// missed: `None` while the desk never fell behind. The state's `now` is its last block's, so
/// a time behind seen this way starts now and ends at the next event.
pub fn from_state(
    prev: Option<&CantorBehind>,
    state: &BehindState,
    at: i64,
) -> Option<CantorBehind> {
    if state.count == 0 {
        return None;
    }
    Some(CantorBehind {
        now: state.now,
        count: state.count,
        last_ms: state.last_ms,
        worst_ms: state.worst_ms,
        total_ms: state.total_ms,
        threshold_ms: state.threshold_ms,
        since_ms: match prev {
            Some(p) if p.now && state.now => p.since_ms,
            _ => at,
        },
        last: prev.and_then(|p| p.last.clone()),
    })
}

/// The desk's events, followed while the desk runs (a thread of its own): each `behind` sets
/// the desk's figures and Cantor's status is sent.
pub(super) fn watch(me: &Weak<Cantor>, desk: &Weak<Desk>, events: &Arc<Events>) {
    // From the desk's first event: a desk often starts behind (its threads warming up).
    let mut seq = 0;
    loop {
        match desk.upgrade() {
            Some(d) if !d.stop.load(Ordering::Relaxed) => {}
            _ => return,
        }
        let (list, next, lost) = events.wait(seq, WAIT);
        seq = next;
        let Some(d) = desk.upgrade() else { return };
        let mut changed = false;
        if lost {
            let state = d.console.state();
            if let Ok(s) = serde_json::from_value::<BehindState>(state["behind"].clone()) {
                let mut b = lock(&d.behind);
                let new = from_state(b.as_ref(), &s, now_ms());
                changed |= *b != new;
                *b = new;
            }
        }
        for (_, ev) in &list {
            let mut b = lock(&d.behind);
            if let Some(new) = from_event(b.as_ref(), ev, now_ms()) {
                if new.now {
                    tracing::warn!(
                        late_ms = new.last_ms,
                        threshold_ms = new.threshold_ms,
                        "Cantor: the desk is running behind"
                    );
                } else if let Some(e) = &new.last {
                    tracing::info!(
                        times = e.times,
                        lasted_ms = e.lasted_ms,
                        worst_ms = e.worst_ms,
                        "Cantor: the desk is on time again"
                    );
                }
                *b = Some(new);
                changed = true;
            }
        }
        // The same events say when a recording stopped by itself.
        if let Some(me) = me.upgrade() {
            for (_, ev) in &list {
                me.recorder_event(&d, ev);
            }
            if lost {
                me.recorder_missed(&d);
            }
        }
        drop(d);
        if changed {
            let Some(me) = me.upgrade() else { return };
            me.publish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn start() -> Value {
        json!({"type": "event", "event": "behind", "level": "warning", "text": "the desk is behind",
               "now": true, "count": 3, "last_ms": 7.5, "worst_ms": 21.0, "total_ms": 40.0,
               "threshold_ms": 5.0, "samples_run": 480000})
    }

    fn stop() -> Value {
        json!({"type": "event", "event": "behind", "level": "ok", "text": "on time again",
               "now": false, "count": 4, "times": 2, "lasted_ms": 1350.0,
               "episode_worst_ms": 12.25, "last_ms": 12.25, "worst_ms": 21.0, "total_ms": 61.0,
               "threshold_ms": 5.0, "samples_run": 576000})
    }

    #[test]
    fn a_time_behind_starts_and_ends() {
        let b = from_event(None, &start(), 1_000).expect("a behind event");
        assert!(b.now);
        assert_eq!((b.count, b.last_ms, b.worst_ms), (3, 7.5, 21.0));
        assert_eq!((b.total_ms, b.threshold_ms, b.since_ms), (40.0, 5.0, 1_000));
        assert_eq!(b.last, None, "none ended yet");

        let e = from_event(Some(&b), &stop(), 2_500).unwrap();
        assert!(!e.now);
        assert_eq!(e.count, 4);
        assert_eq!(e.since_ms, 1_000, "when it started");
        assert_eq!(
            e.last,
            Some(CantorBehindEpisode {
                times: 2,
                lasted_ms: 1350.0,
                worst_ms: 12.25,
                ended_ms: 2_500,
            })
        );

        // The next time behind keeps the last one's figures until it ends.
        let again = from_event(Some(&e), &start(), 9_000).unwrap();
        assert!(again.now);
        assert_eq!(again.since_ms, 9_000);
        assert_eq!(again.last, e.last);
    }

    #[test]
    fn an_end_without_its_start_and_other_events() {
        let e = from_event(None, &stop(), 5_000).unwrap();
        assert!(!e.now);
        assert_eq!(
            e.since_ms,
            5_000 - 1_350,
            "worked out from how long it lasted"
        );
        assert_eq!(e.last.unwrap().times, 2);
        let other = json!({"type": "event", "event": "clock_lost", "now": true});
        assert_eq!(from_event(None, &other, 0), None);
    }

    #[test]
    fn missed_events_are_made_up_for_from_the_state() {
        let never = BehindState::default();
        assert_eq!(from_state(None, &never, 0), None, "never behind");
        let s = BehindState {
            now: true,
            count: 2,
            worst_ms: 9.0,
            last_ms: 6.0,
            total_ms: 30.0,
            threshold_ms: 5.0,
        };
        let b = from_state(None, &s, 700).unwrap();
        assert!(b.now && b.count == 2 && b.since_ms == 700);
        let still = from_state(Some(&b), &s, 900).unwrap();
        assert_eq!(still.since_ms, 700, "the same time behind");
        // IDN's state reads as IDN's typed `BehindState`.
        let v: BehindState = serde_json::from_value(json!({"now": false, "count": 1,
            "worst_ms": 8.0, "last_ms": 8.0, "total_ms": 8.0, "threshold_ms": 5.0}))
        .unwrap();
        assert_eq!(v.count, 1);
    }
}

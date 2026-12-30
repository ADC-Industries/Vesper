//! Transfers to and from storage paused by themselves while a service is on (owner,
//! 2026-12-23): the server says every few seconds whether one is ([`Site::service_on`]), and
//! the Site Manager's `storage.live` holds the whole site's transfers.
//!
//! What a person does wins: transfers they paused, slowed or let go stay so until the service
//! is over. A pause of ours lifts by itself [`LIFT_S`] after the last word of a server that
//! stopped, and after [`LONGEST_S`] whatever is on, so a screen that never rests can't keep a
//! church without backups. It is kept in `site.json`: a server that starts again knows its own
//! pause and ends it, or a file someone needs couldn't come back until it lifts.

use super::*;
use crate::cloud::run_cloud;
use protocol::{SiteStorage, StorageHold, StorageHoldMode};

/// A pause lifts by itself after this.
const LIFT_S: u64 = 2 * 3600;
/// Said again once it lifts within this.
const AGAIN_S: u64 = 3600;
/// The longest pause for one service.
const LONGEST_S: u64 = 8 * 3600;

/// The pause made here, if any.
#[derive(Debug, Default)]
pub(super) struct AutoHold {
    /// Since when, and when it lifts (Unix seconds).
    ours: Option<(u64, u64)>,
    /// Not again until this service is over: a person let the transfers go, or it lasted too
    /// long.
    done: bool,
}

/// What to tell the Site Manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Say {
    Pause,
    Resume,
}

impl AutoHold {
    /// With the pause a server that stopped had made.
    pub(super) fn of(ours: Option<(u64, u64)>) -> AutoHold {
        AutoHold { ours, done: false }
    }

    /// Whether `hold` is the pause made here.
    pub(super) fn is(&self, hold: &StorageHold) -> bool {
        self.ours.is_some_and(|(_, at)| {
            hold.mode == StorageHoldMode::Paused && hold.lifts_at == Some(at)
        })
    }

    /// `want`: a service is on, and nothing speaks against a pause; `on`: a service is on.
    fn next(&mut self, on: bool, want: bool, hold: &StorageHold, now: u64) -> Option<Say> {
        if !on {
            self.done = false;
        }
        if let Some((since, lifts)) = self.ours {
            if !self.is(hold) {
                // Changed by a person (or lifted: the server slept): theirs from now on.
                self.ours = None;
                self.done = on && now < lifts;
                return None;
            }
            let long = now.saturating_sub(since) >= LONGEST_S;
            if !want || long {
                self.ours = None;
                self.done = on && long;
                return Some(Say::Resume);
            }
            return (lifts.saturating_sub(now) < AGAIN_S).then_some(Say::Pause);
        }
        (want && !self.done && hold.mode == StorageHoldMode::Normal).then_some(Say::Pause)
    }

    /// The pause was made (or made again); it lifts at `lifts`.
    fn paused(&mut self, lifts: Option<u64>, now: u64) {
        let since = self.ours.map_or(now, |(s, _)| s);
        self.ours = lifts.map(|at| (since, at));
    }
}

impl Site {
    /// Whether a service is `on` now, said every few seconds by the server; `restoring`: files
    /// a restore brings back are on their way (never paused: the service may need them).
    /// Nothing on a server without the site's Site Manager. Blocking.
    pub fn service_on(&self, on: bool, restoring: bool) {
        self.pause_for(on, restoring);
        let ours = lock(&self.auto_hold).ours;
        let mut st = lock(&self.state);
        if st.stored.auto_pause != ours {
            st.stored.auto_pause = ours;
            self.save(&st);
        }
    }

    fn pause_for(&self, on: bool, restoring: bool) {
        let mut auto = lock(&self.auto_hold);
        if !on && auto.ours.is_none() {
            auto.done = false;
            return;
        }
        let Ok(h) = self.cloud_handle() else { return };
        let st = self.storage_now();
        let set = !lock(&self.state).stored.auto_pause_off && !st.locations.is_empty();
        let now = crate::events::unix_now();
        let Some(say) = auto.next(on, on && set && !restoring, &st.hold, now) else {
            return;
        };
        let (mode, lift_after_s) = match say {
            Say::Pause => ("pause", Some(LIFT_S)),
            Say::Resume => ("resume", None),
        };
        let cmd = SiteCommand::StorageLive {
            mode: mode.into(),
            limit: None,
            lift_after_s,
            machine: None,
        };
        let actor = self.server_actor();
        let r = self
            .require(&actor, Role::Admin)
            .and_then(|who| run_cloud(&h, &who, &actor, &cmd));
        match r {
            Ok(_) if say == Say::Pause => {
                let first = auto.ours.is_none();
                auto.paused(self.storage_now().hold.lifts_at, now);
                if first {
                    tracing::info!("a service is on: transfers to and from storage are paused");
                }
            }
            Ok(_) => tracing::info!("transfers to and from storage go on"),
            Err(e) => {
                tracing::warn!("transfers to and from storage ({mode}): {}", e.message);
                return;
            }
        }
        drop(auto);
        self.changed([SitePart::Storage]);
    }

    /// `PUT /api/v1/site/storage/auto-pause` (admins).
    pub fn storage_auto_pause(&self, actor: &Actor, on: bool) -> Result<SiteStorage, ApiError> {
        self.storage_change(actor, "storageAutoPause", json!({"on": on}), |_, _| {
            let mut st = lock(&self.state);
            st.stored.auto_pause_off = !on;
            self.save(&st);
            Ok(())
        })?;
        Ok(self.storage_told())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold(lifts: Option<u64>) -> StorageHold {
        StorageHold {
            mode: lifts.map_or(StorageHoldMode::Normal, |_| StorageHoldMode::Paused),
            limit: None,
            lifts_at: lifts,
            auto: false,
        }
    }

    /// One look during which the Site Manager does as told.
    fn look(a: &mut AutoHold, on: bool, want: bool, h: &mut StorageHold, now: u64) -> Option<Say> {
        let say = a.next(on, want, h, now);
        match say {
            Some(Say::Pause) => {
                *h = hold(Some(now + LIFT_S));
                a.paused(h.lifts_at, now);
            }
            Some(Say::Resume) => *h = hold(None),
            None => {}
        }
        say
    }

    #[test]
    fn paused_for_the_service_and_let_go_after_it() {
        let (mut a, mut h) = (AutoHold::default(), hold(None));
        assert_eq!(look(&mut a, false, false, &mut h, 0), None);
        assert_eq!(look(&mut a, true, true, &mut h, 10), Some(Say::Pause));
        assert!(a.is(&h));
        assert_eq!(look(&mut a, true, true, &mut h, 20), None);
        // Said again before it lifts by itself.
        assert_eq!(look(&mut a, true, true, &mut h, 4000), Some(Say::Pause));
        // A restore needs its files: let go, and paused again after it.
        assert_eq!(look(&mut a, true, false, &mut h, 4010), Some(Say::Resume));
        assert_eq!(look(&mut a, true, true, &mut h, 4020), Some(Say::Pause));
        assert_eq!(look(&mut a, false, false, &mut h, 4030), Some(Say::Resume));
        assert_eq!(h, hold(None));
    }

    #[test]
    fn a_server_that_starts_again_ends_its_own_pause_only() {
        let (mut a, mut h) = (AutoHold::default(), hold(None));
        look(&mut a, true, true, &mut h, 10);
        let mut b = AutoHold::of(a.ours);
        assert!(b.is(&h));
        assert_eq!(look(&mut b, false, false, &mut h, 20), Some(Say::Resume));
        // A person's pause since: theirs.
        let mut c = AutoHold::of(a.ours);
        h = hold(Some(99_999));
        assert_eq!(look(&mut c, false, false, &mut h, 30), None);
        assert_eq!(c.ours, None);
    }

    #[test]
    fn what_a_person_does_wins() {
        // Let go by hand: not paused again in this service, but in the next.
        let (mut a, mut h) = (AutoHold::default(), hold(None));
        look(&mut a, true, true, &mut h, 0);
        h = hold(None);
        assert_eq!(look(&mut a, true, true, &mut h, 10), None);
        assert_eq!(look(&mut a, true, true, &mut h, 20), None);
        assert_eq!(look(&mut a, false, false, &mut h, 30), None);
        assert_eq!(look(&mut a, true, true, &mut h, 40), Some(Say::Pause));
        // Paused by hand for longer: not let go after the service.
        h = hold(Some(99_999));
        assert_eq!(look(&mut a, true, true, &mut h, 50), None);
        assert!(!a.is(&h));
        assert_eq!(look(&mut a, false, false, &mut h, 60), None);
        // Paused by hand before the service: left as it is.
        assert_eq!(look(&mut a, true, true, &mut h, 70), None);
    }

    #[test]
    fn never_longer_than_a_long_day() {
        let (mut a, mut h) = (AutoHold::default(), hold(None));
        let mut paused = 0;
        for now in (0..24 * 3600).step_by(60) {
            look(&mut a, true, true, &mut h, now);
            paused += u64::from(h.mode == StorageHoldMode::Paused) * 60;
        }
        assert_eq!(paused, LONGEST_S);
    }
}

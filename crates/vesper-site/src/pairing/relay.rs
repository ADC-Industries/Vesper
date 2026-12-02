//! Relayed pairings: a relay's pairing code (the site's), and the site's server approving
//! relayed pairings typed with the right one.

use super::*;
use protocol::{PairingCodeKind, SitePairingCode};

/// How long a relay waits for the site's pairing code.
const RELAY_CODE_WAIT: Duration = Duration::from_secs(5);
/// Asked again no sooner than this after the site's server gave no code.
const RELAY_CODE_RETRY: Duration = Duration::from_secs(2);
/// The site's codes last 5 minutes; a code is asked for again after at most this long…
const RELAY_CODE_MAX: Duration = Duration::from_secs(300);
/// …and at least this long.
const RELAY_CODE_MIN: Duration = Duration::from_secs(5);

/// The pairing code a relay shows (see the module docs): asked of the site's Site Manager when
/// there is none, when it ends, and after each pairing with a code typed (used up, or a try of
/// it burnt).
#[derive(Default)]
pub(crate) struct RelayCode {
    /// The code, when it ends (the site's Unix seconds), and when it is asked for again here.
    code: Option<(String, u64, Instant)>,
    /// No asking before this (after a failure).
    retry_at: Option<Instant>,
    /// The site's server said this machine isn't a pairing relay (logged once).
    not_marked: bool,
}

impl RelayCode {
    /// Time to ask for a code.
    pub(super) fn due(&self, now: Instant) -> bool {
        if self.retry_at.is_some_and(|t| now < t) {
            return false;
        }
        self.code.as_ref().is_none_or(|(_, _, ask)| *ask <= now)
    }

    /// The site's answer (the code, when it ends, and how long it has left as the site counts
    /// it, whatever this machine's clock says), asked at `now`. The code when it is a new one
    /// (to show in the log).
    pub(super) fn took(
        &mut self,
        answer: std::io::Result<(String, u64, Duration)>,
        now: Instant,
    ) -> std::io::Result<Option<String>> {
        match answer {
            Ok((code, until, left)) => {
                self.retry_at = None;
                self.not_marked = false;
                let left = left.clamp(RELAY_CODE_MIN, RELAY_CODE_MAX);
                let new = self.code.as_ref().is_none_or(|(c, _, _)| *c != code);
                self.code = Some((code.clone(), until, now + left));
                Ok(new.then_some(code))
            }
            Err(e) => {
                self.retry_at = Some(now + RELAY_CODE_RETRY);
                Err(e)
            }
        }
    }

    /// The code to show and its seconds left, while it lasts.
    pub(super) fn shown(&self, now: Instant) -> Option<SitePairingCode> {
        let (code, _, ask) = self.code.as_ref()?;
        let left = ask.checked_duration_since(now).filter(|l| !l.is_zero())?;
        Some(SitePairingCode {
            code: code.clone(),
            // The site's server decides (admin while it isn't set up): shown as operator.
            role: PcRole::Operator,
            kind: PairingCodeKind::Rolling,
            expires_in_seconds: left.as_secs_f64().ceil() as u64,
            id: None,
            made_by: None,
        })
    }

    /// Forgets the code (this server isn't a relay any more).
    pub(super) fn clear(&mut self) {
        *self = RelayCode::default();
    }
}

impl Site {
    /// This server relays pairings: it is a machine of another server's site (and doesn't run
    /// the Site Manager). Its pairing code is then the site's ([`Site::relay_code`]).
    pub fn relays_pairings(&self) -> bool {
        self.handle().is_none() && self.enrolled_elsewhere()
    }

    /// The pairing code a relay shows, made by the site's Site Manager (while it lasts; `None`
    /// before the site's server gave one, and at a server that isn't a relay).
    pub fn relay_code(&self) -> Option<SitePairingCode> {
        if !self.relays_pairings() {
            return None;
        }
        lock(&self.relay_code).shown(Instant::now())
    }

    /// Asks the site's Site Manager for the relay's pairing code when it is time (`force`: now,
    /// after a pairing with a code). A new code is logged. Called every tick; blocks up to
    /// [`RELAY_CODE_WAIT`]. Forgets the code at a server that isn't a relay.
    pub(crate) fn refresh_relay_code(&self, force: bool) {
        let _l = lock(&self.relay_fetch);
        let m = self
            .member()
            .filter(|m| self.handle().is_none() && m.enrollment.creds().is_some());
        let Some(m) = m else {
            lock(&self.relay_code).clear();
            return;
        };
        if !force && !lock(&self.relay_code).due(Instant::now()) {
            return;
        }
        let answer = m.enrollment.pairing_code_left(RELAY_CODE_WAIT);
        let took = lock(&self.relay_code).took(answer, Instant::now());
        match took {
            Ok(Some(code)) => {
                tracing::info!(
                    "pairing code: {code} (from the site's Site Manager; valid 5 minutes or until used)"
                );
                self.changed([SitePart::PairingCodes]);
            }
            Ok(None) => {}
            // Not marked a pairing relay (yet: the site's server marks a Vesper box as it
            // joins): asked again as after any failure, said once.
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                if !std::mem::replace(&mut lock(&self.relay_code).not_marked, true) {
                    tracing::info!(server = %m.server, "the site's server hasn't marked this server a pairing relay: no pairing code here, and pairings here wait for an admin's approval at the site's server ({e})");
                }
            }
            Err(e) => {
                tracing::debug!(server = %m.server, "no pairing code from the site's server yet: {e}")
            }
        }
    }

    /// At the site's server: the relayed pairings typed with the right code (`code_ok`, checked
    /// by the Site Manager) are approved at once, as a right code pairs here: a key for
    /// `app:vesper`, scope `control`, [`RELAYED_KEY_DAYS`], made as the site's administrator for
    /// the client (the Site Manager audits it, with the machine it came through), and its PC's
    /// row with the rolling code's role ([`Site::rolling_role`]). Called on their
    /// `key_requested` and every tick (for one whose event went by unseen).
    pub(crate) fn approve_coded_pairings(&self) {
        let Some(h) = self.handle() else { return };
        let _l = lock(&self.coded_approvals);
        let mut answered = false;
        for r in h.key_requests().into_iter().filter(|r| r.code_ok) {
            let caller = host::Caller {
                address: String::new(),
                client: r.client.clone(),
            };
            let made = h.approve_key_request(
                r.id,
                idn_users::ADMIN,
                &caller,
                &TokenAud {
                    engine: app_audience(),
                    machine: None,
                },
                "control",
                RELAYED_KEY_DAYS,
            );
            answered = true;
            match made {
                Ok(v) => {
                    if let Some(kid) = v["id"].as_str() {
                        self.add_relayed_pc(&r.client, &r.via, kid, self.rolling_role());
                    }
                    tracing::info!(client = %r.client, via = %r.via, key = %v["id"].as_str().unwrap_or(""), "a pairing with the site's code at {}: approved at once", r.via);
                }
                Err(e) => {
                    tracing::warn!(client = %r.client, via = %r.via, "approving a pairing with the site's code: {e}");
                }
            }
        }
        if answered {
            self.changed([SitePart::Pairings, SitePart::ApiKeys]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A relay's code: asked for when there is none, again once it ends (as the site says,
    /// within 5 s and 5 minutes here), and after a failure only after a pause.
    #[test]
    fn a_relay_asks_for_its_code_again_when_it_ends() {
        let mut c = RelayCode::default();
        let t0 = Instant::now();
        let unix: u64 = 1_800_000_000;
        // What the site says is left (its clock), for a code ending at `until`.
        let secs = |until: u64, site_now: u64| Duration::from_secs(until.saturating_sub(site_now));
        assert!(c.due(t0) && c.shown(t0).is_none());
        let r = c
            .took(
                Ok(("123456".into(), unix + 300, secs(unix + 300, unix))),
                t0,
            )
            .unwrap();
        assert_eq!(r.as_deref(), Some("123456"), "a new code is logged");
        assert!(!c.due(t0));
        let shown = c.shown(t0).unwrap();
        assert_eq!(
            (shown.code.as_str(), shown.expires_in_seconds),
            ("123456", 300)
        );
        // Still the same code while it lasts (not logged again).
        let later = t0 + Duration::from_secs(100);
        assert!(!c.due(later));
        assert_eq!(c.shown(later).unwrap().expires_in_seconds, 200);
        let r = c
            .took(
                Ok(("123456".into(), unix + 300, secs(unix + 300, unix + 100))),
                later,
            )
            .unwrap();
        assert_eq!(r, None);
        // Ended: not shown any more, asked for again; the site's next code is shown.
        let ended = t0 + Duration::from_secs(300);
        assert!(c.shown(ended).is_none());
        assert!(c.due(ended));
        let r = c
            .took(
                Ok(("654321".into(), unix + 600, secs(unix + 600, unix + 300))),
                ended,
            )
            .unwrap();
        assert_eq!(r.as_deref(), Some("654321"));
        assert_eq!(c.shown(ended).unwrap().code, "654321");
        // Whatever the site says is left, asked for again within the bounds.
        let mut skew = RelayCode::default();
        skew.took(Ok(("111111".into(), unix - 50, secs(unix - 50, unix))), t0)
            .unwrap();
        assert!(!skew.due(t0) && skew.due(t0 + RELAY_CODE_MIN));
        skew.took(
            Ok(("111111".into(), unix + 9_999, secs(unix + 9_999, unix))),
            t0,
        )
        .unwrap();
        assert!(!skew.due(t0 + Duration::from_secs(299)) && skew.due(t0 + RELAY_CODE_MAX));
        // No answer: asked again after a pause.
        let mut none = RelayCode::default();
        let e = none.took(
            Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "no")),
            t0,
        );
        assert!(e.is_err() && none.shown(t0).is_none());
        assert!(!none.due(t0 + Duration::from_secs(1)));
        assert!(none.due(t0 + RELAY_CODE_RETRY));
        c.clear();
        assert!(c.shown(ended).is_none() && c.due(ended));
    }
}

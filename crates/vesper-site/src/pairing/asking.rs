//! Machines asking off site to join (ids `j<n>`): a machine with an off-site join token
//! ([`crate::offsite`]) only asks. IDN's token of the kind that waits
//! (`SiteManager::mint_token_waiting`) gives it no certificate and sends it nothing until a
//! person answers here.
//!
//! - **Told by the site's events**, never polled: `JoinWaiting` (once, at its first asking)
//!   lists it in Vesper Site Manager ▸ Devices ([`Site::offsite_asked`]); `JoinWaitingEnded` takes it off
//!   ([`Site::offsite_ask_ended`]). IDN's list of requests (`SiteManager::waiting`) is read
//!   only when the Site Manager starts and when events were missed ([`Site::read_offsite_asks`]).
//! - **Approved** (`POST /api/v1/site/pairings/j<n>/approve`, admins): IDN admits it
//!   (`admit_waiting`) and it joins at its next asking, onto the link only (tagged
//!   [`protocol::LINK_OFFSITE_TAG`]: the pairing service alone). The approval is kept for its
//!   fingerprint ([`Admitted`]): its Vesper Launcher's pairing over the link is then paired at
//!   once with the role chosen, by the admin who chose it ([`Site::take_admitted`]); no second
//!   approval. Kept for [`SiteConfig::pairing_life`]; after that (or after a restart) the
//!   Launcher's pairing waits for an approval as any other. It waits too (the kept approval
//!   used up) when its Launcher gives the machine ID of a PC the site has (pairing it would
//!   revoke that PC: a person approves that very request) or when the admin who approved it
//!   is no longer one.
//! - **Refused** (`refuse_waiting`) when denied, when its token is taken back
//!   ([`Site::refuse_offsite_ask`]), and when nobody answered within
//!   [`SiteConfig::offsite_ask_life`] ([`OFFSITE_ASK_LIFE`], an hour: as long as its Launcher
//!   keeps asking). A refused machine stops asking.
//!
//! Nothing here lets a machine in by itself: only an admin's approval calls `admit_waiting`.

use super::*;
use protocol::{LINK_OFFSITE_TAG, PairingRequest};

/// How long a machine's off-site request to join waits for a person's answer: an hour, as
/// long as its Vesper Launcher keeps asking (its `GIVE_UP`). Then it is refused.
pub const OFFSITE_ASK_LIFE: Duration = Duration::from_secs(3600);

/// A machine asking off site to join, not answered yet.
#[derive(Clone, Debug)]
pub(super) struct Asking {
    pub n: u64,
    /// IDN's id of the token it asked with.
    pub token: String,
    /// The token's name, else its id (as Vesper Site Manager ▸ Devices marks it).
    pub label: String,
    pub fingerprint: String,
    /// Its name as IDN tells it (the token's, when the token gives one).
    pub name: String,
    /// When it asked (Unix seconds).
    pub asked_at: u64,
    /// The same, for its life here.
    pub since: Instant,
}

/// An off-site machine a person approved: its Vesper Launcher's pairing over the link (by its
/// fingerprint) is paired at once with this.
#[derive(Clone, Debug)]
pub(crate) struct Admitted {
    pub role: PcRole,
    /// The admin who approved it (the keys are made as that user).
    pub user: String,
    pub caller: host::Caller,
    /// The token's label.
    pub label: String,
    pub at: Instant,
}

/// The label of a token: its name, else its id.
fn label_of(name: Option<&str>, id: &str) -> String {
    name.map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(id)
        .to_string()
}

/// Whether a waiting token's tags are an off-site join's.
fn offsite_tags(tags: &BTreeMap<String, String>) -> bool {
    tags.contains_key(LINK_OFFSITE_TAG)
}

impl Site {
    /// IDN told that machine `fp` (named `name`) asks to join with waiting token `token`
    /// (tagged `tags`) at `asked_at`: listed in Vesper Site Manager ▸ Devices, once per token. Only Vesper's
    /// off-site joins (tagged [`LINK_OFFSITE_TAG`]). Its `j<n>` (`None`: not one of those).
    pub(crate) fn offsite_asked(
        &self,
        token: &str,
        fp: &str,
        name: &str,
        tags: &BTreeMap<String, String>,
        asked_at: u64,
    ) -> Option<u64> {
        if !offsite_tags(tags) || fp.is_empty() {
            return None;
        }
        // The token's name, from IDN's list (the event names the machine).
        let label = self
            .handle()
            .and_then(|h| {
                h.link()?
                    .tokens()
                    .ok()?
                    .into_iter()
                    .find(|t| t.id == token)
                    .map(|t| label_of(t.name.as_deref(), &t.id))
            })
            .unwrap_or_else(|| label_of(None, token));
        let mut p = lock(&self.pairings);
        if let Some(a) = p.asking.iter().find(|a| a.token == token) {
            return Some(a.n);
        }
        p.next += 1;
        let n = p.next;
        let ago = Duration::from_secs(unix_now().saturating_sub(asked_at));
        p.asking.push(Asking {
            n,
            token: token.to_string(),
            label,
            fingerprint: fp.to_string(),
            name: name.to_string(),
            asked_at,
            since: Instant::now().checked_sub(ago).unwrap_or_else(Instant::now),
        });
        tracing::info!(
            token,
            machine = fp,
            "a machine asks off site to join: waiting for a person's answer"
        );
        Some(n)
    }

    /// IDN told that the request on token `token` ended (admitted or refused, here or
    /// elsewhere): no longer listed.
    pub(crate) fn offsite_ask_ended(&self, token: &str) {
        lock(&self.pairings).asking.retain(|a| a.token != token);
    }

    /// The requests IDN holds undecided (`SiteManager::waiting`), read when the Site Manager
    /// starts and when events were missed: each off-site one listed (with the time it asked),
    /// and any listed here that IDN no longer holds taken off.
    pub(crate) fn read_offsite_asks(&self) {
        let Some(h) = self.handle() else { return };
        let Some(link) = h.link() else { return };
        let waiting = match link.waiting() {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("the site's requests to join, as they stand: {e}");
                return;
            }
        };
        let open: Vec<&idn_site_manager::link::server::TokenRecord> = waiting
            .iter()
            .filter(|t| {
                offsite_tags(&t.tags)
                    && t.asked.as_ref().is_some_and(|a| a.decision.is_none())
                    && t.used_by.is_some()
            })
            .collect();
        lock(&self.pairings)
            .asking
            .retain(|a| open.iter().any(|t| t.id == a.token));
        for t in open {
            let a = t.asked.as_ref().expect("checked");
            self.offsite_asked(
                &t.id,
                t.used_by.as_deref().unwrap_or(""),
                &a.name,
                &t.tags,
                (a.asked_ms.max(0) / 1000) as u64,
            );
        }
    }

    /// The listed requests, as Vesper Site Manager ▸ Devices shows them (with their `asked_at`).
    pub(super) fn offsite_ask_list(&self) -> Vec<(u64, PairingRequest)> {
        lock(&self.pairings)
            .asking
            .iter()
            .map(|a| {
                (
                    a.asked_at,
                    PairingRequest {
                        id: format!("j{}", a.n),
                        client: a.name.clone(),
                        via: self.name.clone(),
                        via_fingerprint: None,
                        address: None,
                        relayed: false,
                        asked_at: rfc3339(a.asked_at),
                        launcher: None,
                        app_keys: false,
                        check_code: None,
                        off_site_join: Some(a.label.clone()),
                        asking_to_join: true,
                        replaces_pc: None,
                    },
                )
            })
            .collect()
    }

    /// The request `j<n>`.
    fn offsite_ask(&self, n: u64) -> Result<Asking, ApiError> {
        self.expire_pairings();
        lock(&self.pairings)
            .asking
            .iter()
            .find(|a| a.n == n)
            .cloned()
            .ok_or_else(|| {
                api_err(
                    ErrorCode::NotFound,
                    format!("no machine j{n} is asking to join: it was answered already, or its request ran out"),
                )
            })
    }

    /// An admin approves request `j<n>` with `role` (for its Vesper Launcher): IDN admits the
    /// machine, and the approval is kept for its Launcher's pairing ([`Admitted`]).
    pub(super) fn approve_offsite_ask(
        &self,
        actor: &Actor,
        user: &str,
        n: u64,
        role: PcRole,
    ) -> Result<(), ApiError> {
        let a = self.offsite_ask(n)?;
        // Past its life it is refused, not approved, even while its refusal hasn't reached
        // IDN yet (the link down: it stays listed until it does).
        if a.since.elapsed() >= self.cfg.offsite_ask_life {
            return Err(api_err(
                ErrorCode::Conflict,
                "that machine's request to join ran out unanswered: it can't be approved now",
            ));
        }
        let h = self.running()?;
        let link = h.link().ok_or_else(not_running)?;
        let admitted = link
            .admit_waiting(&a.token)
            .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?;
        lock(&self.pairings).asking.retain(|x| x.n != n);
        if !admitted {
            return Err(api_err(
                ErrorCode::Conflict,
                "that machine's request to join was answered already, or ran out",
            ));
        }
        lock(&self.pairings).admitted.insert(
            a.fingerprint.clone(),
            Admitted {
                role,
                user: user.to_string(),
                caller: actor.caller(),
                label: a.label.clone(),
                at: Instant::now(),
            },
        );
        tracing::info!(token = %a.token, machine = %a.fingerprint, "an off-site machine was approved: it joins at its next asking");
        self.audit(
            actor,
            "pairing/approve",
            &json!({"id": format!("j{n}"), "client": a.name, "machine": a.fingerprint, "role": role, "offSiteJoin": a.label}),
            None,
        );
        Ok(())
    }

    /// An admin denies request `j<n>`: IDN refuses the machine (it stops asking). `409` when
    /// IDN held no undecided request any more (answered meanwhile, here or elsewhere).
    pub(super) fn deny_offsite_ask(&self, n: u64) -> Result<(), ApiError> {
        let a = self.offsite_ask(n)?;
        if !self.refuse_offsite_ask(&a.token)? {
            return Err(api_err(
                ErrorCode::Conflict,
                "that machine's request to join was answered meanwhile",
            ));
        }
        Ok(())
    }

    /// Refuses the machine asking with token `token` (`refuse_waiting`) and takes it off the
    /// list: denied, its token taken back, or its request ran out. Whether there was such an
    /// undecided request at IDN.
    pub(crate) fn refuse_offsite_ask(&self, token: &str) -> Result<bool, ApiError> {
        let h = self.running()?;
        let link = h.link().ok_or_else(not_running)?;
        let refused = link
            .refuse_waiting(token)
            .map_err(|e| api_err(ErrorCode::Internal, e.to_string()))?;
        lock(&self.pairings).asking.retain(|a| a.token != token);
        if refused {
            tracing::info!(token, "an off-site machine's request to join was refused");
        }
        Ok(refused)
    }

    /// The approval kept for off-site machine `fp` ([`Admitted`]), taken (it pairs once).
    pub(crate) fn take_admitted(&self, fp: &str) -> Option<Admitted> {
        let life = self.cfg.pairing_life;
        let mut p = lock(&self.pairings);
        p.admitted.retain(|_, a| a.at.elapsed() < life);
        p.admitted.remove(fp)
    }

    /// Requests no one answered within [`SiteConfig::offsite_ask_life`] are refused
    /// (`key_request_cancelled` for each); approvals kept past [`SiteConfig::pairing_life`]
    /// go. Part of [`Site::expire_pairings`].
    pub(super) fn expire_offsite_asks(&self) {
        let (life, kept) = (self.cfg.offsite_ask_life, self.cfg.pairing_life);
        let old: Vec<Asking> = {
            let mut p = lock(&self.pairings);
            p.admitted.retain(|_, a| a.at.elapsed() < kept);
            p.asking
                .iter()
                .filter(|a| a.since.elapsed() >= life)
                .cloned()
                .collect()
        };
        if old.is_empty() {
            return;
        }
        let mut events = Vec::new();
        for a in old {
            match self.refuse_offsite_ask(&a.token) {
                // Answered meanwhile (here or elsewhere): only taken off the list.
                Ok(false) => {
                    tracing::info!(token = %a.token, machine = %a.fingerprint, "an off-site request that ran out was answered already: no longer listed")
                }
                Ok(true) => {
                    tracing::warn!(token = %a.token, machine = %a.fingerprint, "an off-site machine's request to join ran out unanswered: refused");
                    let mut e = events::ours(
                        protocol::SiteEventName::KeyRequestCancelled,
                        format!(
                            "{} asked to join and was not answered in time: refused",
                            a.name
                        ),
                    );
                    e.fingerprint = Some(a.fingerprint.clone());
                    e.machine = Some(a.name.clone());
                    e.detail = json!({"pairing": format!("j{}", a.n), "token": a.token});
                    events.push(e);
                }
                // The link not running: asked again at the next look (it stays listed).
                Err(e) => {
                    tracing::warn!(token = %a.token, "refusing an off-site request that ran out: {}", e.message)
                }
            }
        }
        if !events.is_empty() {
            self.emit(events, [SitePart::Pairings, SitePart::JoinCodes]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_labelled_by_its_name_else_its_id_and_only_offsite_ones_count() {
        assert_eq!(label_of(Some(" Youth Room PC "), "t1"), "Youth Room PC");
        assert_eq!(label_of(Some("  "), "t1"), "t1");
        assert_eq!(label_of(None, "t1"), "t1");
        let t = |k: &str| BTreeMap::from([(k.to_string(), "admin".to_string())]);
        assert!(offsite_tags(&t(LINK_OFFSITE_TAG)));
        assert!(!offsite_tags(&t(protocol::LINK_PC_TAG)));
        assert!(!offsite_tags(&BTreeMap::new()));
        assert_eq!(
            OFFSITE_ASK_LIFE,
            Duration::from_secs(3600),
            "an hour, as the Launcher asks"
        );
    }

    #[test]
    fn a_request_past_its_life_is_never_approved_though_its_refusal_failed() {
        let data =
            std::env::temp_dir().join(format!("vesper-site-offsite-late-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let (tx, _) = broadcast::channel(4);
        let site = Site::load(&data, "Booth", SiteConfig::off(), tx).expect("loads");
        let admin = site.actor(&Access::Local, [127, 0, 0, 1].into());
        let life = site.cfg.offsite_ask_life;
        let asking = |n: u64, since: Instant| Asking {
            n,
            token: format!("t{n}"),
            label: "Visitor".into(),
            fingerprint: "ab".repeat(32),
            name: "Visitor".into(),
            asked_at: unix_now(),
            since,
        };
        let late = Instant::now()
            .checked_sub(life + Duration::from_secs(5))
            .expect("the clock goes back past the request's life");
        lock(&site.pairings).asking.push(asking(1, late));
        // Its refusal can't reach IDN (no Site Manager runs here): it stays listed, and still
        // isn't approved.
        let e = site
            .approve_offsite_ask(&admin, idn_users::ADMIN, 1, PcRole::Operator)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict, "{}", e.message);
        assert!(e.message.contains("ran out"), "{}", e.message);
        assert!(lock(&site.pairings).admitted.is_empty(), "no approval kept");
        // One within its life gets as far as IDN (not running here).
        lock(&site.pairings).asking.push(asking(2, Instant::now()));
        let e = site
            .approve_offsite_ask(&admin, idn_users::ADMIN, 2, PcRole::Operator)
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Unavailable, "{}", e.message);
        drop(site);
        let _ = std::fs::remove_dir_all(&data);
    }
}

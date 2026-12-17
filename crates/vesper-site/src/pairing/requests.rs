//! The client's side of a pairing: asking (`POST /api/v1/pair`), its answer
//! (`GET /api/v1/pair/{pairingId}`), taking it back (`DELETE …`), and pairings ending.

use super::*;
use idn_open_protocol::trust::KeyStatus;

impl Site {
    /// `POST /api/v1/pair` once the code (if any) was checked: `code` the role a right code
    /// typed here, at the site's server, gives. At a relay the code isn't checked here: `pin`
    /// is the code the client typed, passed on to the site's server, which checks it.
    pub fn pair(
        &self,
        ask: &PairAsk,
        ip: IpAddr,
        code: Option<PcRole>,
        pin: Option<&str>,
    ) -> Result<PairOutcome, ApiError> {
        let name = ask.key_name(ip);
        let name = name.as_str();
        if self.handle().is_some() {
            // A machine approved when it asked off site to join: paired at once, with the role
            // and as the admin of that approval (no second approval), unless that approval
            // can't stand for this request ([`admitted_hold`]): it then waits for a person's
            // approval as any other, the kept approval used up.
            if let Some(m) = ask.off_site.as_ref()
                && let Some(a) = self.take_admitted(&m.fingerprint)
            {
                let claimed = ask.launcher.as_deref().and_then(|id| self.pc_name(id));
                if let Some(why) = admitted_hold(self.users().role(&a.user), claimed.as_deref()) {
                    tracing::warn!(machine = %m.fingerprint, token = %a.label, "an off-site machine approved as it asked to join waits for an approval of this pairing: {why}");
                    return self.wait_here(ask, ip);
                }
                let r = self.issue_pairing(
                    &a.user,
                    &a.caller,
                    &ask.pc_name(ip),
                    ip,
                    a.role,
                    ask.browser,
                    ask.launcher.as_deref(),
                    ask.app_keys,
                    ask.off_site.as_ref(),
                )?;
                let r = self.hand_over_offsite(r, ask.off_site.as_ref())?;
                tracing::info!(client = name, token = %a.label, "an off-site machine approved as it asked to join: its Launcher is paired");
                return Ok(PairOutcome::Paired(r));
            }
            if let Some(role) = code {
                let caller = host::Caller {
                    address: ip.to_string(),
                    client: name.to_string(),
                };
                let r = self.issue_pairing(
                    idn_users::ADMIN,
                    &caller,
                    &ask.pc_name(ip),
                    ip,
                    role,
                    ask.browser,
                    ask.launcher.as_deref(),
                    ask.app_keys,
                    ask.off_site.as_ref(),
                )?;
                let r = self.hand_over_offsite(r, ask.off_site.as_ref())?;
                return Ok(PairOutcome::Paired(r));
            }
            return self.wait_here(ask, ip);
        }
        if let Some(m) = self.member().filter(|m| m.enrollment.creds().is_some()) {
            if ask.off_site.is_some() {
                return Err(no_site());
            }
            if ask.launcher.is_some() {
                // The update channel is the site's server's: a Launcher joins there.
                return Err(api_err(
                    ErrorCode::Conflict,
                    format!(
                        "a Vesper Launcher joins the site at the site's server ({}), not at this machine of the site",
                        m.server
                    ),
                ));
            }
            // The client's kind isn't carried: its key gets IDN's longest life
            // (`RELAYED_KEY_DAYS`).
            self.room_for(ip)?;
            let ticket = m.enrollment.request_key(name, pin).map_err(|e| {
                api_err(
                    ErrorCode::Unavailable,
                    format!("the site's server ({}) can't be asked now: {e}", m.server),
                )
            })?;
            if pin.is_some() {
                // The code was used up there, or one of its tries burnt: show the next.
                self.refresh_relay_code(true);
                // A right code is approved at once at the site's server: the key comes back
                // in a moment. A wrong one is said at once too (IDN's `code_wrong`): the
                // pairing still waits for an admin's approval there, and the client is told
                // (`codeWrong`), so it may type the code again.
                let end = Instant::now() + self.cfg.relayed_code_wait;
                while Instant::now() < end {
                    match m.enrollment.key_status(ticket) {
                        KeyStatus::Answered(g) if g.approved => {
                            tracing::info!(client = name, %ip, key = %g.id, "pairing with the site's code: approved at the site's server");
                            return Ok(PairOutcome::Paired(granted(g.key, g.id)));
                        }
                        KeyStatus::Answered(g) => return Err(refused(&g.error)),
                        KeyStatus::Waiting { code_wrong: true } => {
                            tracing::warn!(client = name, %ip, server = %m.server, "relayed pairing with a wrong code; waiting for approval there");
                            return self.waiting(
                                Wait::Relayed {
                                    ticket,
                                    code_wrong: true,
                                },
                                ip,
                            );
                        }
                        KeyStatus::Waiting { code_wrong: false } => {}
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            tracing::info!(client = name, %ip, server = %m.server, code = pin.is_some(), "pairing relayed to the site's server; waiting for approval there");
            return self.waiting(
                Wait::Relayed {
                    ticket,
                    code_wrong: false,
                },
                ip,
            );
        }
        Err(no_site())
    }

    /// Pairing needs a site: this server's Site Manager, or a membership of another site.
    pub fn can_pair(&self) -> Result<(), ApiError> {
        if self.handle().is_some() || self.enrolled_elsewhere() {
            Ok(())
        } else {
            Err(no_site())
        }
    }

    fn wait_here(&self, ask: &PairAsk, ip: IpAddr) -> Result<PairOutcome, ApiError> {
        let name = ask.key_name(ip);
        let name = name.as_str();
        let launcher = ask.launcher.as_deref();
        self.room_for(ip)?;
        let n = {
            let mut p = lock(&self.pairings);
            p.next += 1;
            p.next
        };
        let out = self.waiting(
            Wait::Local {
                n,
                client: name.to_string(),
                pc_name: ask.pc_name(ip),
                address: ip.to_string(),
                asked_at: unix_now(),
                browser: ask.browser,
                launcher: launcher.map(str::to_string),
                app_keys: launcher.is_some() && ask.app_keys,
                check_code: launcher.map(|_| check_code()),
                off_site: ask.off_site.clone(),
                answer: None,
            },
            ip,
        )?;
        let mut e = events::ours(
            protocol::SiteEventName::KeyRequested,
            format!("{name} asks to pair, at {}", self.name),
        );
        e.machine = Some(self.name.clone());
        e.address = Some(ip.to_string());
        e.detail = json!({"pairing": format!("p{n}"), "client": name, "relayed": false, "launcher": launcher, "offSiteJoin": ask.off_site.as_ref().map(|m| &m.token)});
        self.emit(vec![e], [SitePart::Pairings]);
        Ok(out)
    }

    /// A pairing from `ip` may wait: fewer than [`MAX_WAITING`] wait, fewer than
    /// [`MAX_WAITING_PER_ADDRESS`] from its address (`429` otherwise).
    fn room_for(&self, ip: IpAddr) -> Result<(), ApiError> {
        self.expire_pairings();
        let from = address_group(ip);
        let p = lock(&self.pairings);
        if p.by_secret.len() >= MAX_WAITING {
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many pairings waiting; try again later",
            ));
        }
        if p.by_secret.values().filter(|e| e.from == from).count() >= MAX_WAITING_PER_ADDRESS {
            tracing::warn!(%ip, "pairing refused: too many waiting from this address");
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many pairings are waiting from this address: wait for their answer, or try again later",
            ));
        }
        Ok(())
    }

    fn waiting(&self, wait: Wait, ip: IpAddr) -> Result<PairOutcome, ApiError> {
        self.expire_pairings();
        let mut p = lock(&self.pairings);
        if p.by_secret.len() >= MAX_WAITING {
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many pairings waiting; try again later",
            ));
        }
        let s = secret();
        let since = Instant::now();
        let code_wrong = matches!(
            wait,
            Wait::Relayed {
                code_wrong: true,
                ..
            }
        );
        let check = match &wait {
            Wait::Local { check_code, .. } => check_code.clone(),
            Wait::Relayed { .. } => None,
        };
        p.by_secret.insert(
            s.clone(),
            Pending {
                wait,
                since,
                from: address_group(ip),
                asked: since,
            },
        );
        Ok(PairOutcome::Waiting(pending(
            &s,
            since,
            self.cfg.pairing_life,
            code_wrong,
            check.as_deref(),
        )))
    }

    /// `GET /api/v1/pair/{pairingId}`: the pairing's answer once there is one (taken once).
    pub fn pairing_status(&self, secret: &str) -> Result<PairOutcome, ApiError> {
        self.expire_pairings();
        let ticket = {
            let mut p = lock(&self.pairings);
            let Some(e) = p.by_secret.get_mut(secret) else {
                return Err(ended());
            };
            e.asked = Instant::now();
            match &e.wait {
                Wait::Local {
                    answer: None,
                    check_code,
                    ..
                } => {
                    return Ok(PairOutcome::Waiting(pending(
                        secret,
                        e.since,
                        self.cfg.pairing_life,
                        false,
                        check_code.as_deref(),
                    )));
                }
                Wait::Local { .. } => {
                    let Some(Pending {
                        wait:
                            Wait::Local {
                                answer: Some(a),
                                off_site,
                                ..
                            },
                        ..
                    }) = p.by_secret.remove(secret)
                    else {
                        return Err(ended());
                    };
                    drop(p);
                    let r = a.map_err(|why| refused(&why))?;
                    return self
                        .hand_over_offsite(r, off_site.as_ref())
                        .map(PairOutcome::Paired);
                }
                Wait::Relayed { ticket, code_wrong } => (*ticket, e.since, *code_wrong),
            }
        };
        let (ticket, since, was_wrong) = ticket;
        let Some(m) = self.member() else {
            lock(&self.pairings).by_secret.remove(secret);
            return Err(api_err(
                ErrorCode::NotFound,
                "this server left the site meanwhile; pair again",
            ));
        };
        let g = match m.enrollment.key_status(ticket) {
            KeyStatus::Answered(g) => g,
            KeyStatus::Waiting { code_wrong } => {
                let code_wrong = code_wrong || was_wrong;
                if code_wrong
                    && !was_wrong
                    && let Some(Pending {
                        wait: Wait::Relayed { code_wrong: w, .. },
                        ..
                    }) = lock(&self.pairings).by_secret.get_mut(secret)
                {
                    *w = true;
                }
                return Ok(PairOutcome::Waiting(pending(
                    secret,
                    since,
                    self.cfg.pairing_life,
                    code_wrong,
                    None,
                )));
            }
        };
        lock(&self.pairings).by_secret.remove(secret);
        if g.approved {
            tracing::info!(key = %g.id, "relayed pairing approved; the key went to its client");
            Ok(PairOutcome::Paired(granted(g.key, g.id)))
        } else {
            Err(refused(&g.error))
        }
    }

    /// `DELETE /api/v1/pair/{pairingId}`: the client takes its waiting pairing back (it
    /// cancels, or types its code again after `codeWrong`). Waiting here: it ends, with
    /// `key_request_cancelled` as when it expires. Relayed: taken back at the site's server
    /// (`Enrollment::withdraw_key_request`: gone from its waiting list). `404` for a pairing
    /// unknown or already answered (an answer stays to be fetched).
    pub fn withdraw_pairing(&self, secret: &str) -> Result<(), ApiError> {
        let answered = || {
            api_err(
                ErrorCode::NotFound,
                "this pairing was answered already: ask for its answer",
            )
        };
        let ticket = {
            let mut p = lock(&self.pairings);
            let Some(e) = p.by_secret.get(secret) else {
                return Err(ended());
            };
            match &e.wait {
                Wait::Local {
                    answer: Some(_), ..
                } => return Err(answered()),
                Wait::Local { n, .. } => {
                    let n = *n;
                    p.by_secret.remove(secret);
                    drop(p);
                    let mut e = events::ours(
                        protocol::SiteEventName::KeyRequestCancelled,
                        format!("pairing p{n} taken back by its client"),
                    );
                    e.detail = json!({"pairing": format!("p{n}"), "withdrawn": true});
                    self.emit(vec![e], [SitePart::Pairings]);
                    return Ok(());
                }
                Wait::Relayed { ticket, .. } => *ticket,
            }
        };
        let Some(m) = self.member() else {
            lock(&self.pairings).by_secret.remove(secret);
            return Ok(());
        };
        if let KeyStatus::Answered(_) = m.enrollment.key_status(ticket) {
            return Err(answered());
        }
        // Kept until the site's server says: answered between the look above and the
        // withdrawal (`AlreadyExists`, IDN Beta8), the answer stays to be fetched.
        let r = m.enrollment.withdraw_key_request(ticket);
        if matches!(&r, Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists) {
            tracing::info!(
                ticket,
                "a relayed pairing was answered as its client took it back: the answer stays"
            );
            return Err(answered());
        }
        lock(&self.pairings).by_secret.remove(secret);
        if let Err(e) = r {
            tracing::warn!(ticket, "taking a relayed pairing back: {e}");
            return Err(api_err(
                ErrorCode::NotFound,
                format!("the site's server didn't take this pairing back: {e}"),
            ));
        }
        tracing::info!(ticket, "a relayed pairing was taken back by its client");
        Ok(())
    }

    /// Pairings past [`SiteConfig::pairing_life`] end (`key_request_cancelled` for the ones
    /// waiting here). A key approved here and not fetched by then is revoked: it reached no
    /// one. Machines asking off site to join past [`SiteConfig::offsite_ask_life`] are
    /// refused ([`Site::expire_offsite_asks`]).
    pub(crate) fn expire_pairings(&self) {
        self.expire_offsite_asks();
        let (gone, unfetched, idle_relayed) = {
            let mut p = lock(&self.pairings);
            let (mut gone, mut unfetched, mut idle_relayed) = (Vec::new(), Vec::new(), Vec::new());
            p.by_secret.retain(|_, e| {
                // Its time is up, or (still unanswered) its client stopped asking.
                let alive = e.since.elapsed() < self.cfg.pairing_life;
                let keep = alive && !(e.unanswered() && e.asked.elapsed() >= self.cfg.pairing_idle);
                if !keep {
                    match &e.wait {
                        Wait::Local {
                            n, client, answer, ..
                        } => match answer {
                            None => gone.push(*n),
                            Some(Ok(r)) => unfetched.push((client.clone(), r.clone())),
                            Some(Err(_)) => {}
                        },
                        // Its client went before IDN's own life for it ended: the site's
                        // server is told, so it doesn't stay listed there (and approved, mint
                        // a key no one fetches).
                        Wait::Relayed { ticket, .. } if alive => idle_relayed.push(*ticket),
                        Wait::Relayed { .. } => {}
                    }
                }
                keep
            });
            (gone, unfetched, idle_relayed)
        };
        if !idle_relayed.is_empty()
            && let Some(m) = self.member()
        {
            for ticket in idle_relayed {
                match m.enrollment.withdraw_key_request(ticket) {
                    Ok(()) => {
                        tracing::info!(ticket, "a relayed pairing whose client went was withdrawn")
                    }
                    Err(e) => tracing::warn!(
                        ticket,
                        "withdrawing a relayed pairing whose client went: {e}"
                    ),
                }
            }
        }
        for (client, r) in unfetched {
            tracing::warn!(%client, key = %r.client_id, "an approved pairing's key was never fetched: it is revoked");
            self.revoke_unreached(&r);
        }
        if gone.is_empty() {
            return;
        }
        let events = gone
            .into_iter()
            .map(|n| {
                let mut e = events::ours(
                    protocol::SiteEventName::KeyRequestCancelled,
                    format!("pairing p{n} ended unanswered"),
                );
                e.detail = json!({"pairing": format!("p{n}")});
                e
            })
            .collect();
        self.emit(events, [SitePart::Pairings]);
    }
}

/// Why the approval kept for an off-site machine ([`super::asking::Admitted`]) doesn't pair its
/// Launcher at once; `None`: it does. `approver`: the role the admin who approved it has now
/// (`None`: no such user any more). `claimed`: the name of the PC whose machine ID the
/// Launcher gives, if the site has one. Pairing that ID would revoke that PC's keys, sessions
/// and link machine, and an off-site machine is never that PC's own link machine (one tagged
/// as a PC's may not pair over the pairing service, [`crate::offsite`]): a person approves
/// that very request, seeing which PC it replaces.
fn admitted_hold(approver: Option<Role>, claimed: Option<&str>) -> Option<String> {
    if approver != Some(Role::Admin) {
        return Some("the admin who approved it is no longer one".to_string());
    }
    claimed.map(|pc| format!("its Launcher gives the machine ID of PC {pc:?}, which the site has"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_off_site_approval_pairs_at_once_only_for_a_new_pc_and_a_current_admin() {
        assert_eq!(admitted_hold(Some(Role::Admin), None), None);
        let claims = admitted_hold(Some(Role::Admin), Some("Lobby PC")).expect("held");
        assert!(claims.contains("Lobby PC"), "{claims}");
        for r in [None, Some(Role::Operator), Some(Role::Viewer)] {
            assert!(admitted_hold(r, None).is_some(), "{r:?}");
            assert!(admitted_hold(r, Some("Lobby PC")).is_some(), "{r:?}");
        }
    }
}

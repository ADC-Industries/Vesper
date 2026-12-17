//! The pairings waiting for approval (`GET /api/v1/site/pairings`) and an admin's answer.

use super::*;
use protocol::PairingRequest;

impl Site {
    /// `GET /api/v1/site/pairings`: the pairings waiting for approval, oldest first: here,
    /// relayed by the site's other servers (on the site's server), and machines asking off
    /// site to join ([`super::asking`]).
    pub fn pairing_requests(&self) -> Vec<PairingRequest> {
        self.expire_pairings();
        let mut out: Vec<(u64, PairingRequest)> = lock(&self.pairings)
            .by_secret
            .values()
            .filter_map(|e| match &e.wait {
                Wait::Local {
                    n,
                    client,
                    address,
                    asked_at,
                    launcher,
                    app_keys,
                    check_code,
                    off_site,
                    answer: None,
                    ..
                } => Some((
                    *asked_at,
                    PairingRequest {
                        id: format!("p{n}"),
                        client: client.clone(),
                        via: self.name.clone(),
                        via_fingerprint: None,
                        address: Some(address.clone()),
                        relayed: false,
                        asked_at: rfc3339(*asked_at),
                        launcher: launcher.clone(),
                        app_keys: *app_keys,
                        check_code: check_code.clone(),
                        off_site_join: off_site.as_ref().map(|m| m.token.clone()),
                        asking_to_join: false,
                        replaces_pc: None,
                    },
                )),
                _ => None,
            })
            .collect();
        // A Launcher giving the machine ID of a PC the site has: approving it replaces that
        // PC (`add_pc`), so the row says which. (Looked up once the pairings' lock is let go.)
        for (_, r) in &mut out {
            r.replaces_pc = r.launcher.as_deref().and_then(|id| self.pc_name(id));
        }
        out.extend(self.offsite_ask_list());
        if let Some(h) = self.handle() {
            out.extend(h.key_requests().into_iter().map(|r| {
                (
                    r.asked_at,
                    PairingRequest {
                        id: format!("k{}", r.id),
                        client: r.client,
                        via: r.via,
                        via_fingerprint: Some(r.via_fingerprint),
                        address: None,
                        relayed: true,
                        asked_at: rfc3339(r.asked_at),
                        launcher: None,
                        app_keys: false,
                        check_code: None,
                        off_site_join: None,
                        asking_to_join: false,
                        replaces_pc: None,
                    },
                )
            }));
        }
        out.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
        out.into_iter().map(|(_, r)| r).collect()
    }

    /// `POST /api/v1/site/pairings/{id}/approve` (admins): the PC's keys are made with `role`
    /// (default: the rolling code's), its row recorded, and its key goes to it (through its
    /// server, for a relayed one). A machine asking off site to join (`j<n>`) is admitted: it
    /// joins, and its Vesper Launcher is paired with `role` once it asks over the link.
    pub fn approve_pairing(
        &self,
        actor: &Actor,
        id: &str,
        role: Option<PcRole>,
    ) -> Result<(), ApiError> {
        let role = role.unwrap_or_else(|| self.rolling_role());
        let r = self.try_approve(actor, id, role);
        if let Err(e) = &r {
            self.audit(
                actor,
                "pairing/approve",
                &json!({"id": id}),
                Some(&e.message),
            );
        }
        self.changed([SitePart::Pairings, SitePart::ApiKeys]);
        r
    }

    fn try_approve(&self, actor: &Actor, id: &str, role: PcRole) -> Result<(), ApiError> {
        let user = self.require(actor, Role::Admin)?;
        let h = self.running()?;
        match pairing_id(id)? {
            ('k', n) => {
                let asked = h.key_requests().into_iter().find(|r| r.id == n);
                let v = h
                    .approve_key_request(
                        n,
                        &user,
                        &actor.caller(),
                        &TokenAud {
                            engine: app_audience(),
                            machine: None,
                        },
                        "control",
                        RELAYED_KEY_DAYS,
                    )
                    .map_err(from_idn)?;
                if let (Some(kid), Some(r)) = (v["id"].as_str(), asked) {
                    let pc = self.add_relayed_pc(&r.client, &r.via, kid, role);
                    self.audit(
                        actor,
                        "pairing/approve",
                        &json!({"id": id, "client": r.client, "key": kid, "pc": pc, "role": role}),
                        None,
                    );
                }
                Ok(())
            }
            ('j', n) => self.approve_offsite_ask(actor, &user, n, role),
            (_, n) => {
                let w = self.local_waiting(n)?;
                let ip: IpAddr = w
                    .address
                    .parse()
                    .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
                let answer = self.issue_pairing(
                    &user,
                    &actor.caller(),
                    &w.pc_name,
                    ip,
                    role,
                    w.browser,
                    w.launcher.as_deref(),
                    w.app_keys,
                    w.off_site.as_ref(),
                )?;
                let (kid, pc) = (answer.client_id.clone(), answer.pc_id.clone());
                if !self.answer_local(n, Ok(answer.clone())) {
                    // It ended meanwhile: the keys reached no one.
                    self.revoke_unreached(&answer);
                    return Err(ended());
                }
                self.audit(
                    actor,
                    "pairing/approve",
                    &json!({"id": id, "client": w.client, "key": kid, "launcher": w.launcher, "pc": pc, "role": role, "offSiteJoin": w.off_site.as_ref().map(|m| &m.token)}),
                    None,
                );
                Ok(())
            }
        }
    }

    /// A relayed pairing approved at the site's server (by an admin, or at once by its relay's
    /// code): its PC's row, named from its key (`Oriel – <name>`). The row's id.
    pub(crate) fn add_relayed_pc(
        &self,
        client: &str,
        via: &str,
        key: &str,
        role: PcRole,
    ) -> String {
        let name = client
            .strip_prefix(crate::auth::KEY_NAME_PREFIX)
            .unwrap_or(client);
        self.add_pc(
            None,
            name,
            role,
            None,
            &[(protocol::PcApp::Oriel, key.to_string())].into(),
            false,
            Some(via),
        )
    }

    /// `POST /api/v1/site/pairings/{id}/deny` (admins).
    pub fn deny_pairing(
        &self,
        actor: &Actor,
        id: &str,
        reason: Option<&str>,
    ) -> Result<(), ApiError> {
        let why = reason
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .unwrap_or("not approved")
            .chars()
            .take(200)
            .collect::<String>();
        let r = (|| {
            let user = self.require(actor, Role::Admin)?;
            let h = self.running()?;
            match pairing_id(id)? {
                ('k', n) => h
                    .deny_key_request(n, &user, &actor.caller(), &why)
                    .map_err(from_idn),
                // IDN tells the machine it was refused in its own words: `why` stays here.
                ('j', n) => self.deny_offsite_ask(n),
                (_, n) => {
                    self.local_waiting(n)?;
                    if self.answer_local(n, Err(why.clone())) {
                        Ok(())
                    } else {
                        Err(ended())
                    }
                }
            }
        })();
        // (IDN audits its own: the relayed ones.)
        if !id.starts_with('k') || r.is_err() {
            self.audit(
                actor,
                "pairing/deny",
                &json!({"id": id, "why": why}),
                r.as_ref().err().map(|e: &ApiError| e.message.as_str()),
            );
        }
        self.changed([SitePart::Pairings]);
        r
    }

    /// The pairing `p<n>` waiting here.
    fn local_waiting(&self, n: u64) -> Result<LocalAsk, ApiError> {
        self.expire_pairings();
        lock(&self.pairings)
            .by_secret
            .values()
            .find_map(|e| match &e.wait {
                Wait::Local {
                    n: m,
                    client,
                    pc_name,
                    address,
                    browser,
                    launcher,
                    app_keys,
                    off_site,
                    answer: None,
                    ..
                } if *m == n => Some(LocalAsk {
                    client: client.clone(),
                    pc_name: pc_name.clone(),
                    address: address.clone(),
                    browser: *browser,
                    launcher: launcher.clone(),
                    app_keys: *app_keys,
                    off_site: off_site.clone(),
                }),
                _ => None,
            })
            .ok_or_else(|| api_err(ErrorCode::NotFound, format!("no pairing p{n} is waiting")))
    }

    fn answer_local(&self, n: u64, a: Result<PairResponse, String>) -> bool {
        let mut p = lock(&self.pairings);
        for e in p.by_secret.values_mut() {
            if let Wait::Local {
                n: m,
                answer: answer @ None,
                ..
            } = &mut e.wait
                && *m == n
            {
                *answer = Some(a);
                return true;
            }
        }
        false
    }
}

/// A pairing waiting here, as approved.
struct LocalAsk {
    client: String,
    pc_name: String,
    address: String,
    browser: bool,
    launcher: Option<String>,
    app_keys: bool,
    off_site: Option<OffSiteMachine>,
}

/// `p<n>`, `k<n>` or `j<n>`.
fn pairing_id(id: &str) -> Result<(char, u64), ApiError> {
    let mut c = id.chars();
    match (c.next(), c.as_str().parse::<u64>()) {
        (Some(k @ ('p' | 'k' | 'j')), Ok(n)) => Ok((k, n)),
        _ => Err(api_err(
            ErrorCode::BadRequest,
            format!("{id:?} is not a pairing id (p<n>, k<n> or j<n>)"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_ids_and_lives() {
        assert_eq!(pairing_id("p7").unwrap(), ('p', 7));
        assert_eq!(pairing_id("k12").unwrap(), ('k', 12));
        assert_eq!(pairing_id("j3").unwrap(), ('j', 3));
        for bad in ["", "7", "x7", "p", "k-1", "pp1", "j", "jj1"] {
            assert!(pairing_id(bad).is_err(), "{bad}");
        }
        assert_eq!(key_days(true), Some(365));
        assert_eq!(key_days(false), None);
        assert_eq!(secret().len(), 32);
        assert_eq!(RELAYED_KEY_DAYS, None, "relayed keys: 10 years");
    }
}

//! Paired PCs' site API keys.

use super::*;

impl Site {
    /// Site keys can't be checked right now, though they should be soon: this server should
    /// run the site's Site Manager and it isn't running (starting, restarting, or waiting to
    /// start again), or it is a machine of another site whose membership isn't up. A key shown
    /// meanwhile is answered `503` ("try again"), never `401`, so no client drops a good key
    /// (a Launcher forgets the app keys it holds on a `401`). A server that can never check
    /// keys (`--no-site-manager` and in no other site) isn't counted: its `401` is final.
    pub fn keys_unchecked(&self) -> bool {
        if self.closing.load(Ordering::SeqCst) {
            return true;
        }
        let (enabled, member) = {
            let st = lock(&self.state);
            (st.stored.enabled, st.stored.member.is_some())
        };
        if member {
            return self.member().is_none() && self.handle().is_none();
        }
        enabled && self.cfg.available && self.handle().is_none()
    }

    /// A count of the changes of what checks site keys here (the Site Manager's handle put
    /// in or taken, another site's membership set or dropped). Read before checking a key,
    /// and again after [`Site::keys_unchecked`] when the key was refused: changed, the check
    /// may have run against what was there before (no Site Manager, just before a new one
    /// came up), so the key is answered "try again", never refused.
    pub fn key_checkers(&self) -> u64 {
        self.checkers.load(Ordering::SeqCst)
    }

    /// What checks keys changed: called while the lock of what changed is held, so whoever
    /// sees the change sees the count moved ([`Site::key_checkers`]).
    pub(super) fn checkers_changed(&self) {
        self.checkers.fetch_add(1, Ordering::SeqCst);
    }

    /// Checks a key or token a client shows, locally: on the Site Manager's box with its
    /// handle, on the site's other boxes with their membership (whose site pushes every
    /// withdrawal and key revocation to them, so they hold offline). Taken: a site-signed
    /// key or token for `app:vesper` with the scope `control`; at the site's server a named
    /// key only while it is a PC's ([`pcs`]: a key from before PCs, or one made in IDN's own
    /// panel, pairs again). The client it is.
    pub fn verify(&self, token: &str) -> Option<Client> {
        let mut why = Vec::new();
        let mut claims = None;
        if let Some(h) = self.handle() {
            // A named key's use is noted here by IDN itself (its "last used"); the other boxes
            // report theirs through `TokenCheck::check` (`Enrollment::report_key_use`).
            match h.verify_token(token, APP) {
                Ok(t) => claims = Some(t.claims),
                Err(e) => why.push(e.to_string()),
            }
        }
        if claims.is_none()
            && let Some(m) = self.member()
        {
            match m.check.check(token) {
                Ok(c) => claims = Some(c),
                Err(e) => why.push(e.to_string()),
            }
        }
        let Some(c) = claims else {
            tracing::debug!(why = ?why, "a key was refused");
            return None;
        };
        if c.scope != Scope::Control {
            tracing::debug!(sub = %c.sub, scope = %c.scope, "a key without the control scope was refused");
            return None;
        }
        let id = c.sub.strip_prefix("key:").unwrap_or(&c.sub).to_string();
        if c.key && self.handle().is_some() && self.pc_of_key(&id).is_none() {
            tracing::debug!(key = %id, "a key that is no PC's was refused: its client pairs again");
            return None;
        }
        Some(Client {
            id,
            name: if c.name.is_empty() {
                c.sub.clone()
            } else {
                c.name.clone()
            },
            session: None,
        })
    }

    /// A named site key made here at the site's server for `audience` (scope `control`,
    /// living `days`, `None`: as long as IDN allows), by the Site Manager as `user` for
    /// `caller` (in its audit). `(key, id)`. (At another server of the site a pairing is
    /// relayed and approved instead: [`pairing`].)
    pub(crate) fn make_key(
        &self,
        user: &str,
        caller: &host::Caller,
        name: &str,
        audience: String,
        days: Option<u32>,
    ) -> Result<(String, String), ApiError> {
        let Some(h) = self.handle() else {
            if let Some(m) = self.member().filter(|m| m.enrollment.creds().is_some()) {
                return Err(api_err(
                    ErrorCode::NotImplemented,
                    format!(
                        "keys are made at the site's server ({}); at this machine of the site a pairing is relayed there",
                        m.server
                    ),
                ));
            }
            return Err(api_err(
                ErrorCode::Unavailable,
                "this server's Site Manager isn't running, and it isn't in another site: pairing needs a site",
            ));
        };
        let v = h
            .run_from(
                user,
                caller,
                &SiteCommand::ApiKey {
                    name: name.to_string(),
                    aud: TokenAud {
                        engine: audience,
                        machine: None,
                    },
                    scope: "control".into(),
                    days,
                },
            )
            .map_err(from_idn)?;
        match (v["key"].as_str(), v["id"].as_str()) {
            (Some(k), Some(id)) => Ok((k.to_string(), id.to_string())),
            _ => Err(api_err(
                ErrorCode::Internal,
                format!("unexpected answer from the Site Manager: {}", v["ok"]),
            )),
        }
    }

    /// `DELETE /api/v1/site/api-keys/{id}`: revokes a named key; it stops at once on every
    /// machine of the site (admins).
    /// A PC's key comes off its row (a row left without keys goes).
    pub fn revoke_key(&self, actor: &Actor, id: &str) -> Result<(), ApiError> {
        self.run(actor, &SiteCommand::ApiKeyRevoke { id: id.into() })?;
        self.forget_keys(&[id]);
        Ok(())
    }

    /// Revokes a named key as the server machine (a key handed over that was never used).
    pub fn revoke_key_as_server(&self, id: &str) -> Result<(), ApiError> {
        let h = self.running()?;
        h.run_from(
            idn_users::ADMIN,
            &host::Caller {
                address: String::new(),
                client: SERVER_MACHINE.into(),
            },
            &SiteCommand::ApiKeyRevoke { id: id.into() },
        )
        .map(|_| ())
        .map_err(from_idn)
    }

    /// A service of this box itself joined its site (the Codex): its device isn't one of the
    /// site's other machines (this box may still join another site).
    pub fn note_own_service(&self, fingerprint: &str) {
        lock(&self.own_services).insert(fingerprint.to_string());
    }

    /// `fingerprint` is a service of this box itself.
    pub fn is_own_service(&self, fingerprint: &str) -> bool {
        lock(&self.own_services).contains(fingerprint)
    }
}

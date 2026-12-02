//! The keys pairing made: one that reached no one, the unused-key sweep, and the site's key
//! list.

use super::*;
use protocol::{PairResponse, SiteApiKey};

impl Site {
    /// Revokes a pairing's key that reached no one, once (the pairing is already gone, so it is
    /// never tried again). One revoked meanwhile (by an admin, or by the Site Manager itself: since
    /// IDN Beta8 it revokes a key approved as its client withdrew) is fine: a refusal for a key
    /// listed as revoked (or gone) is noted quietly, anything else logged once.
    pub(crate) fn revoke_unreached_key(&self, id: &str) {
        let revoked_already = |h: &host::Handle| {
            h.api_keys()
                .iter()
                .find(|k| k.id == id)
                .is_none_or(|k| k.revoked)
        };
        if self.handle().is_some_and(|h| revoked_already(&h)) {
            tracing::debug!(key = %id, "a pairing's key that reached no one was revoked already");
            return;
        }
        if let Err(e) = self.revoke_key_as_server(id) {
            if self.handle().is_some_and(|h| revoked_already(&h)) {
                tracing::debug!(key = %id, "a pairing's key that reached no one was revoked meanwhile: {}", e.message);
            } else {
                tracing::error!(key = %id, "revoking a pairing's key that reached no one: {}", e.message);
            }
        }
    }

    /// The keys of an approved pairing's answer that reached no one: revoked, and taken off
    /// their PC's row (which goes, left without keys).
    pub(crate) fn revoke_unreached(&self, r: &PairResponse) {
        let mut ids = vec![r.client_id.as_str()];
        if let Some(o) = &r.oriel {
            ids.push(o.key_id.as_str());
        }
        for id in &ids {
            self.revoke_unreached_key(id);
        }
        self.forget_keys(&ids);
    }

    /// At the site's server, every [`SiteConfig::unused_key_sweep`]: the PCs' keys
    /// ([`crate::pcs`]) still unused [`SiteConfig::unused_key_life`] after they were made are
    /// revoked as the server machine (each audited here, `api_key/revoke_unused`, and by the
    /// Site Manager), except an Oriel key its PC's Launcher holds (not used yet, while the
    /// Launcher key lives: Oriel isn't installed yet). Only PCs' keys (owner, 2026-11-23): a
    /// key an admin made in the Site Manager is never touched, whatever its name. Then the
    /// keys gone or revoked come off their rows.
    pub(crate) fn revoke_unused_keys(&self) {
        let Some(h) = self.handle() else { return };
        {
            let mut st = lock(&self.state);
            if st
                .key_sweep
                .is_some_and(|t| t.elapsed() < self.cfg.unused_key_sweep)
            {
                return;
            }
            st.key_sweep = Some(Instant::now());
        }
        // (Before the keys are listed: a PC paired after that keeps its keys.)
        let bound = self.pc_keys();
        let held: BTreeSet<String> = {
            let st = lock(&self.state);
            st.stored
                .pcs
                .values()
                .filter(|p| p.launcher_key.is_some())
                .filter_map(|p| p.oriel_key.clone())
                .collect()
        };
        let now = unix_now();
        let life = self.cfg.unused_key_life.as_secs();
        let keys = h.api_keys();
        let live = |id: &str| keys.iter().any(|k| k.id == id && !k.revoked);
        let launcher_of = |oriel: &str| {
            lock(&self.state)
                .stored
                .pcs
                .values()
                .find(|p| p.oriel_key.as_deref() == Some(oriel))
                .and_then(|p| p.launcher_key.clone())
        };
        let mut revoked = false;
        for k in &keys {
            if !bound.contains(&k.id)
                || k.revoked
                || k.last_used.is_some()
                || k.created + life > now
            {
                continue;
            }
            if held.contains(&k.id) && launcher_of(&k.id).is_some_and(|l| live(&l)) {
                continue;
            }
            let r = self.revoke_key_as_server(&k.id);
            let detail = json!({
                "id": k.id, "name": k.name, "createdAt": rfc3339(k.created), "by": k.by,
                "why": format!("unused {} hours after it was made", life / 3600),
            });
            self.audit(
                &self.server_actor(),
                "api_key/revoke_unused",
                &detail,
                r.as_ref().err().map(|e| e.message.as_str()),
            );
            match r {
                Ok(()) => {
                    tracing::info!(key = %k.id, name = %k.name, "a pairing key never used since it was made is revoked");
                    revoked = true;
                }
                Err(e) => {
                    tracing::warn!(key = %k.id, "revoking an unused pairing key: {}", e.message)
                }
            }
        }
        let keys = if revoked { h.api_keys() } else { keys };
        self.prune_pcs(&bound, &keys);
        if revoked {
            self.changed([SitePart::ApiKeys]);
        }
    }

    /// `GET /api/v1/site/api-keys`: the site's named keys as the Site Manager lists them
    /// (empty at a server that doesn't run it).
    pub fn api_keys(&self) -> Vec<SiteApiKey> {
        let Some(h) = self.handle() else {
            return Vec::new();
        };
        let mut out: Vec<SiteApiKey> = h
            .api_keys()
            .into_iter()
            .map(|k| SiteApiKey {
                id: k.id,
                name: k.name,
                engine: k.engine,
                machine: k.machine,
                scope: k.scope,
                created_at: rfc3339(k.created),
                by: k.by,
                expires_at: rfc3339(k.expires),
                revoked: k.revoked,
                revoked_at: k.revoked_at.map(rfc3339),
                last_used: k.last_used.map(rfc3339),
                last_machine: k.last_machine,
                pc: None,
            })
            .collect();
        for k in &mut out {
            k.pc = self.pc_id_of_key(&k.id);
        }
        out.sort_by(|a, b| {
            (a.revoked, a.name.to_lowercase(), &a.id).cmp(&(
                b.revoked,
                b.name.to_lowercase(),
                &b.id,
            ))
        });
        out
    }
}

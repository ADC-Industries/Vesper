//! Machines joining this site: join requests, approval, join codes.

use super::*;

/// How long the server opens the site's approval window for its own IDN Node.
pub const OWN_NODE_WINDOW: Duration = Duration::from_secs(120);
/// While its Node still isn't in, the server opens the window again at most this often.
pub const OWN_NODE_REOPEN: Duration = Duration::from_secs(300);
/// After this many windows without its Node getting in, the server stops opening them until
/// the Node's status changes.
pub const OWN_NODE_TRIES: u32 = 3;

impl Site {
    /// `GET /api/v1/site/join-requests`.
    pub fn join_requests(&self) -> Vec<JoinRequestInfo> {
        let Some(h) = self.handle() else {
            return Vec::new();
        };
        h.authority()
            .pending()
            .into_iter()
            .map(|r| JoinRequestInfo {
                id: r.id,
                name: r.name,
                kind: r.kind,
                fingerprint: r.fingerprint,
                code: (!r.code.is_empty()).then(|| idn_trust::show_code(&r.code)),
                address: r.address.map(|a| a.to_string()),
                by_code: r.by_code,
                asked_at: rfc3339(r.asked_at),
            })
            .collect()
    }

    fn pending_request(&self, id: u64) -> Result<idn_trust::JoinRequest, ApiError> {
        let h = self.running()?;
        h.authority()
            .pending()
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| {
                api_err(
                    ErrorCode::NotFound,
                    format!("no join request {id} is waiting"),
                )
            })
    }

    fn pending_exists(&self, id: u64) -> Result<(), ApiError> {
        self.pending_request(id).map(|_| ())
    }

    /// Approves a join request.
    /// A Vesper box approved is marked a pairing relay ([`relays`]), by the name it asked
    /// with (`name` may rename it).
    pub fn approve(&self, actor: &Actor, id: u64, name: Option<String>) -> Result<(), ApiError> {
        let asked = self.pending_request(id)?;
        let vesper = relays::is_vesper_box(&asked.kind, &asked.name);
        if vesper {
            self.approving_vesper_box(&asked.fingerprint);
        }
        self.run(actor, &SiteCommand::Approve { id, name })?;
        self.changed([SitePart::JoinRequests]);
        if vesper {
            // Enrolled already (else at its `device_joined`).
            self.mark_vesper_relays("it joined the site");
        }
        Ok(())
    }

    /// Approves, as the server, the join requests waiting from the IDN Nodes in `nodes` (their
    /// fingerprints): this server's own hosted Node, and the hosted Nodes of the site's Vesper
    /// servers as each reports its own (`docs/MOSAIC-DISPLAY-PLAN.md` §6a; the caller decides
    /// which fingerprints are trusted, never one a client claims). The names approved.
    pub fn approve_machine_nodes(&self, nodes: &[String]) -> Vec<String> {
        let Some(h) = self.handle() else {
            return Vec::new();
        };
        let waiting: Vec<idn_trust::JoinRequest> = h
            .authority()
            .pending()
            .into_iter()
            .filter(|r| nodes.iter().any(|n| n == &r.fingerprint))
            .collect();
        let actor = self.server_actor();
        let mut out = Vec::new();
        for r in waiting {
            match self.run(
                &actor,
                &SiteCommand::Approve {
                    id: r.id,
                    name: None,
                },
            ) {
                Ok(_) => {
                    tracing::info!(fingerprint = %r.fingerprint, "{}: a Vesper machine's IDN Node, approved", r.name);
                    out.push(r.name);
                }
                Err(e) => {
                    tracing::warn!(fingerprint = %r.fingerprint, "approving {}: {}", r.name, e.message)
                }
            }
        }
        if !out.is_empty() {
            self.changed([SitePart::JoinRequests]);
        }
        out
    }

    /// Lets this server's own IDN Node (the one it hosts, `fingerprint` from the Node itself,
    /// never one a client gives) into the site without an admin (blocking). While it isn't a
    /// member: its join request, if waiting, is approved as the server; else, with the
    /// approval window closed, the server opens it for [`SiteConfig::own_node_window`] (again
    /// at most every [`SiteConfig::own_node_reopen`]) so the Node can ask. After
    /// [`OWN_NODE_TRIES`] windows without the Node getting in, it stops opening them until
    /// the Node's fingerprint or site state or the join mode changes, and says why in
    /// `SiteStatus.idnNode.admissionProblem`. Only that fingerprint is approved: any other
    /// machine asking meanwhile waits for an admin. Once the Node is in, a window the server
    /// opened is closed, unless other requests wait in it (closing would cancel them): it then
    /// runs out. Each step is in the site's audit, done by the server.
    pub fn admit_own_node(&self, fingerprint: &str) {
        let Some(h) = self.handle() else { return };
        let member = self
            .devices()
            .iter()
            .any(|d| d.fingerprint == fingerprint && !matches!(d.health, DeviceHealth::Removed));
        if member
            || !self
                .approve_machine_nodes(&[fingerprint.to_string()])
                .is_empty()
        {
            let had_problem = {
                let mut st = lock(&self.state);
                st.own_window_tries = (0, String::new());
                st.own_node_problem.take().is_some()
            };
            if had_problem {
                self.changed([SitePart::Status]);
            }
            self.close_own_window(fingerprint);
            return;
        }
        if h.authority().pairing_open() {
            return;
        }
        // What the windows are for: a change (another Node, its site state, the join mode)
        // starts the count again. The Node's status before the state lock.
        let key = format!(
            "{fingerprint} {:?} {:?}",
            self.idn_node_status().site_state,
            our_mode(h.authority().join_mode())
        );
        let reopen = self.cfg.own_node_reopen;
        // IDN takes 10 s to an hour: the window's end as the Site Manager keeps it.
        let window = self
            .cfg
            .own_node_window
            .clamp(Duration::from_secs(10), Duration::from_secs(3600));
        let gave_up = {
            let mut st = lock(&self.state);
            if st.own_window_tries.1 != key {
                st.own_window_tries = (0, key);
                st.own_window_at = None;
                st.own_node_problem = None;
            }
            if st.own_window_at.is_some_and(|t| t.elapsed() < reopen) {
                return;
            }
            if st.own_window_tries.0 >= OWN_NODE_TRIES {
                if st.own_node_problem.is_some() {
                    return;
                }
                st.own_node_problem = Some(format!(
                    "it didn't ask to join this site in {OWN_NODE_TRIES} approval windows (it may \
                     belong to another site, or the join mode needs a code), so the server \
                     stopped opening the window for it: open the approval window, or approve its \
                     join request when it asks"
                ));
                true
            } else {
                st.own_window_tries.0 += 1;
                st.own_window_at = Some(Instant::now());
                false
            }
        };
        if gave_up {
            tracing::warn!(
                %fingerprint,
                "this server's IDN Node didn't ask to join the site in {OWN_NODE_TRIES} approval windows: no more windows for it until its status changes"
            );
            self.changed([SitePart::Status]);
            return;
        }
        let actor = self.server_actor();
        let detail = json!({"fingerprint": fingerprint, "seconds": window.as_secs()});
        match self.run(
            &actor,
            &SiteCommand::Pairing {
                seconds: Some(window.as_secs()),
            },
        ) {
            Ok(_) => {
                lock(&self.state).own_window = Some(Instant::now() + window);
                self.audit(&actor, "own_node/window_open", &detail, None);
                tracing::info!(
                    %fingerprint,
                    "approval window opened for this server's own IDN Node ({} s)",
                    window.as_secs()
                );
                self.tick();
            }
            Err(e) => {
                self.audit(&actor, "own_node/window_open", &detail, Some(&e.message));
                tracing::warn!(
                    "opening the approval window for this server's IDN Node: {}",
                    e.message
                );
            }
        }
    }

    /// Closes the approval window the server opened for its own Node (none, or no longer
    /// open or past its time, so maybe someone else's: nothing to do). Other machines' join
    /// requests waiting in it are never cancelled: the window then runs out by itself.
    fn close_own_window(&self, fingerprint: &str) {
        let Some(h) = self.handle() else { return };
        let a = h.authority();
        // The authority before the state lock.
        let open = a.pairing_open();
        let others = a.pending().iter().any(|r| r.fingerprint != fingerprint);
        {
            let mut st = lock(&self.state);
            let Some(until) = st.own_window else { return };
            if Instant::now() >= until || !open {
                st.own_window = None;
                return;
            }
            if others {
                return;
            }
            st.own_window = None;
        }
        let actor = self.server_actor();
        let detail = json!({"fingerprint": fingerprint});
        let r = self.run(&actor, &SiteCommand::Close {});
        self.audit(
            &actor,
            "own_node/window_close",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            tracing::info!(%fingerprint, "this server's IDN Node is in the site: approval window closed");
        }
        self.tick();
    }

    /// Why the server stopped opening the approval window for its own Node, if it did.
    pub fn own_node_problem(&self) -> Option<String> {
        lock(&self.state).own_node_problem.clone()
    }

    /// Denies a join request.
    pub fn deny(&self, actor: &Actor, id: u64) -> Result<(), ApiError> {
        self.pending_exists(id)?;
        self.run(actor, &SiteCommand::Deny { id })?;
        self.changed([SitePart::JoinRequests]);
        Ok(())
    }

    /// Opens (`Some(seconds)`) or closes (`None`) the approval window.
    pub fn pairing(&self, actor: &Actor, open: Option<Option<u64>>) -> Result<(), ApiError> {
        let cmd = match open {
            Some(seconds) => SiteCommand::Pairing { seconds },
            None => SiteCommand::Close {},
        };
        self.run(actor, &cmd)?;
        // An admin's window: the server doesn't close it for its own Node.
        lock(&self.state).own_window = None;
        self.tick();
        Ok(())
    }

    fn code_info(&self, c: &idn_trust::JoinCodeInfo, held: &BTreeMap<u64, String>) -> JoinCodeInfo {
        JoinCodeInfo {
            id: c.id,
            code: held.get(&c.id).map(|s| idn_trust::show_code(s)),
            expires_at: rfc3339(c.expires),
            expires_in_seconds: c.expires.saturating_sub(unix_now()),
            tries_left: c.tries_left,
            issuer: c.issuer.clone(),
        }
    }

    /// `GET /api/v1/site/join-codes`: the codes waiting, oldest first.
    pub fn join_codes(&self) -> Vec<JoinCodeInfo> {
        let Some(h) = self.handle() else {
            return Vec::new();
        };
        let codes = h.authority().join_codes();
        let held = lock(&self.state).held_codes.clone();
        codes.iter().map(|c| self.code_info(c, &held)).collect()
    }

    /// `GET /api/v1/site/join-code`: the site code, the newest code issued here and still
    /// waiting.
    pub fn current_code(&self) -> Option<JoinCodeInfo> {
        self.join_codes()
            .into_iter()
            .filter(|c| c.code.is_some())
            .max_by_key(|c| c.id)
    }

    /// `POST /api/v1/site/join-code`: a new site code. Earlier codes issued here are taken
    /// back, so one code is shown at a time.
    pub fn new_code(&self, actor: &Actor) -> Result<JoinCodeInfo, ApiError> {
        let v = self.run(actor, &SiteCommand::JoinCode { cancel: None })?;
        let (Some(id), Some(code)) = (
            v.get("id").and_then(Value::as_u64),
            v.get("code").and_then(Value::as_str),
        ) else {
            return Err(api_err(
                ErrorCode::Internal,
                format!("unexpected answer from the Site Manager: {v}"),
            ));
        };
        let older: Vec<u64> = {
            let mut st = lock(&self.state);
            let older = st.held_codes.keys().copied().collect();
            st.held_codes.insert(id, code.to_string());
            older
        };
        let mut issued = events::ours(
            protocol::SiteEventName::JoinCodeIssued,
            format!("join code {id} issued"),
        );
        issued.code_id = Some(id);
        issued.detail = json!({"issuer": actor.user, "expiresAt": rfc3339(v.get("expires").and_then(Value::as_u64).unwrap_or(0))});
        self.emit(vec![issued], [SitePart::JoinCodes]);
        let h = self.running()?;
        let waiting: Vec<u64> = h.authority().join_codes().iter().map(|c| c.id).collect();
        for old in older.into_iter().filter(|o| waiting.contains(o)) {
            // Best effort: it may be used or burned meanwhile.
            let _ = self.cancel_code(actor, old);
        }
        let held = lock(&self.state).held_codes.clone();
        let info = h
            .authority()
            .join_codes()
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| self.code_info(&c, &held))
            .unwrap_or_else(|| JoinCodeInfo {
                id,
                code: Some(idn_trust::show_code(code)),
                expires_at: rfc3339(v.get("expires").and_then(Value::as_u64).unwrap_or(0)),
                expires_in_seconds: v
                    .get("expires")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .saturating_sub(unix_now()),
                tries_left: 0,
                issuer: actor.user.clone().unwrap_or_default(),
            });
        Ok(info)
    }

    /// Takes the waiting join code `id` back.
    pub fn cancel_code(&self, actor: &Actor, id: u64) -> Result<(), ApiError> {
        self.run(actor, &SiteCommand::JoinCode { cancel: Some(id) })?;
        lock(&self.state).held_codes.remove(&id);
        let mut e = events::ours(
            protocol::SiteEventName::JoinCodeCancelled,
            format!("join code {id} taken back"),
        );
        e.code_id = Some(id);
        self.emit(vec![e], [SitePart::JoinCodes]);
        Ok(())
    }
}

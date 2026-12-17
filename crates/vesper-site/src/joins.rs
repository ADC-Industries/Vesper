//! Machines joining this site: join requests, approval, join codes.

use super::*;

/// How long the server opens the site's approval window for its own IDN Node.
pub const OWN_NODE_WINDOW: Duration = Duration::from_secs(120);
/// While its Node still isn't in, the server opens the window again at most this often.
pub const OWN_NODE_REOPEN: Duration = Duration::from_secs(300);
/// After this many windows without its Node getting in, the server stops opening them until
/// the Node's status changes.
pub const OWN_NODE_TRIES: u32 = 3;
/// The checks in a row its own Node must be a device after the server approved it before the
/// approval is forgotten (the Node may briefly not show as a device while it takes its
/// certificate or switches back to this site: no second code meanwhile).
pub const OWN_NODE_SETTLED: u32 = 5;
/// The join codes a site holds at once: issuing another burns the oldest (IDN's
/// `issue_join_code`), so the server issues none for its own Node with this many waiting.
pub const SITE_CODES_HELD: usize = 4;

/// The Node's site state as it counts for the server's tries ([`Site::admit_own_node`]): the
/// states a join on its way passes through (asking, a code taken, wrong or run out) are one,
/// so that the server's own windows and codes don't start the count again.
fn tries_state(state: Option<&str>) -> &str {
    match state {
        Some("pending" | "code_needed" | "code_accepted" | "wrong_code" | "code_expired") => {
            "asking"
        }
        Some(s) => s,
        None => "-",
    }
}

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

    fn pending_request(&self, id: u64) -> Result<idn_authority::JoinRequest, ApiError> {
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
        let waiting: Vec<idn_authority::JoinRequest> = h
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
    /// member: its join request, if waiting, is approved as the server; else
    ///
    /// - on a site whose join mode takes a code ([`JoinMode::CodeOrApproval`], the default, and
    ///   [`JoinMode::CodeAndApproval`]; the owner's choice: no window anyone else could use), the server
    ///   issues a join code (single use, as every join code) and hands it to its own Node
    ///   through `join` (the hosted Node's `join_with_code`), never to anyone else and never
    ///   shown; the Node's join request it then makes is approved as above. A code still
    ///   unused after [`SiteConfig::own_node_window`] is taken back, and so is one the Node
    ///   refused or one left waiting when the Node gets in or the join mode changes. With
    ///   [`SITE_CODES_HELD`] codes waiting already, none is issued (another would burn an
    ///   admin's oldest code). The join mode itself is never changed.
    /// - otherwise ([`JoinMode::Approval`]: no codes), with the approval window closed, the
    ///   server opens it for [`SiteConfig::own_node_window`] so the Node can ask.
    ///
    /// Again at most every [`SiteConfig::own_node_reopen`]. After [`OWN_NODE_TRIES`] windows
    /// or codes without the Node getting in, it stops until the Node's fingerprint or site
    /// state or the join mode changes, and says why in `SiteStatus.idnNode.admissionProblem`.
    /// Only that fingerprint is approved: any other machine asking meanwhile waits for an
    /// admin. Once the Node is in, a window the server opened is closed, unless other requests
    /// wait in it (closing would cancel them): it then runs out. Each step is in the site's
    /// audit, done by the server.
    pub fn admit_own_node(&self, fingerprint: &str, join: &dyn Fn(&str) -> Result<(), String>) {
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
                if member {
                    st.own_window_tries = (0, String::new());
                    st.own_approved_at = match st.own_approved_at {
                        Some((at, n)) if n + 1 < OWN_NODE_SETTLED => Some((at, n + 1)),
                        _ => None,
                    };
                } else {
                    // Approved now, a device of the site once it takes its certificate: no
                    // other window or code for it meanwhile.
                    st.own_approved_at = Some((Instant::now(), 0));
                }
                st.own_node_problem.take().is_some()
            };
            if had_problem {
                self.changed([SitePart::Status]);
            }
            self.close_own_window(fingerprint);
            self.take_own_code_back(fingerprint, "its Node is in the site");
            return;
        }
        // Approved already and taking its certificate: its site state changing meanwhile (or
        // the join mode) starts no new count, window or code (a second code given as it got in).
        if lock(&self.state)
            .own_approved_at
            .is_some_and(|(t, _)| t.elapsed() < self.cfg.own_node_reopen)
        {
            return;
        }
        let mode = our_mode(h.authority().join_mode());
        let by_code = mode != JoinMode::Approval;
        if by_code {
            // A window the server opened before the join mode needed a code: not needed.
            self.close_own_window(fingerprint);
            let ran_out = match lock(&self.state).own_code {
                None => false,
                Some((_, until)) if Instant::now() < until => return,
                Some(_) => true,
            };
            if ran_out {
                self.take_own_code_back(fingerprint, "its Node didn't join with it in time");
            }
        } else {
            self.take_own_code_back(fingerprint, "the join mode no longer needs a code");
            if h.authority().pairing_open() {
                return;
            }
        }
        // What the tries are for: a change (another Node, its site state, the join mode)
        // starts the count again. The Node's status before the state lock.
        let key = format!(
            "{fingerprint} {} {mode:?}",
            tries_state(self.idn_node_status().site_state.as_deref())
        );
        let reopen = self.cfg.own_node_reopen;
        // IDN takes 10 s to an hour for a window, and keeps a code 10 minutes: the window's
        // end as the Site Manager keeps it; a code is taken back sooner.
        let window = self.cfg.own_node_window.clamp(
            Duration::from_secs(10),
            Duration::from_secs(if by_code { 600 } else { 3600 }),
        );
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
                st.own_node_problem = Some(if by_code {
                    format!(
                        "it didn't join this site with the {OWN_NODE_TRIES} join codes the server \
                         gave it (it may belong to another site, or not be hosted by this \
                         server), so the server stopped giving it codes: give it a join code, or \
                         approve its join request when it asks"
                    )
                } else {
                    format!(
                        "it didn't ask to join this site in {OWN_NODE_TRIES} approval windows (it \
                         may belong to another site), so the server stopped opening the window \
                         for it: open the approval window, or approve its join request when it \
                         asks"
                    )
                });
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
                "this server's IDN Node didn't join the site in {OWN_NODE_TRIES} tries: no more for it until its status changes"
            );
            self.changed([SitePart::Status]);
            return;
        }
        if by_code {
            self.give_own_code(fingerprint, window, join);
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

    /// Issues a join code as the server and hands it to its own Node (`join`), for `life`
    /// ([`Site::admit_own_node`]). The code is never kept with the codes shown to admins.
    fn give_own_code(
        &self,
        fingerprint: &str,
        life: Duration,
        join: &dyn Fn(&str) -> Result<(), String>,
    ) {
        let Some(h) = self.handle() else { return };
        let actor = self.server_actor();
        let mut detail = json!({"fingerprint": fingerprint, "seconds": life.as_secs()});
        let waiting = h.authority().join_codes().len();
        if waiting >= SITE_CODES_HELD {
            let why = format!(
                "{waiting} join codes are waiting already: another would take the place of the \
                 oldest"
            );
            self.audit(&actor, "own_node/join_code", &detail, Some(&why));
            tracing::warn!("no join code for this server's IDN Node: {why}");
            return;
        }
        let issued = self
            .run(&actor, &SiteCommand::JoinCode { cancel: None })
            .and_then(|v| {
                match (
                    v.get("id").and_then(Value::as_u64),
                    v.get("code").and_then(Value::as_str),
                ) {
                    (Some(id), Some(code)) => Ok((id, code.to_string())),
                    _ => Err(api_err(
                        ErrorCode::Internal,
                        format!("unexpected answer from the Site Manager: {v}"),
                    )),
                }
            });
        let (id, code) = match issued {
            Ok(c) => c,
            Err(e) => {
                self.audit(&actor, "own_node/join_code", &detail, Some(&e.message));
                tracing::warn!("a join code for this server's IDN Node: {}", e.message);
                return;
            }
        };
        lock(&self.state).own_code = Some((id, Instant::now() + life));
        detail["codeId"] = json!(id);
        let mut e = events::ours(
            protocol::SiteEventName::JoinCodeIssued,
            format!("join code {id} issued for this server's own IDN Node"),
        );
        e.code_id = Some(id);
        e.detail = json!({"issuer": SERVER_MACHINE, "fingerprint": fingerprint});
        self.emit(vec![e], [SitePart::JoinCodes]);
        match join(&code) {
            Ok(()) => {
                self.audit(&actor, "own_node/join_code", &detail, None);
                tracing::info!(
                    %fingerprint,
                    "join code {id} given to this server's own IDN Node ({} s)",
                    life.as_secs()
                );
            }
            Err(why) => {
                let why = format!("its Node refused the code: {why}");
                self.audit(&actor, "own_node/join_code", &detail, Some(&why));
                tracing::warn!(%fingerprint, "this server's IDN Node: {why}");
                self.take_own_code_back(fingerprint, "its Node refused it");
            }
        }
    }

    /// Takes back the join code the server gave its own Node, if it is still waiting (used,
    /// burned or none: nothing to do but forget it), saying `why` in the audit.
    fn take_own_code_back(&self, fingerprint: &str, why: &str) {
        let Some((id, _)) = lock(&self.state).own_code.take() else {
            return;
        };
        let Some(h) = self.handle() else { return };
        if !h.authority().join_codes().iter().any(|c| c.id == id) {
            return;
        }
        let actor = self.server_actor();
        let detail = json!({"fingerprint": fingerprint, "codeId": id, "why": why});
        let r = self.run(&actor, &SiteCommand::JoinCode { cancel: Some(id) });
        self.audit(
            &actor,
            "own_node/join_code_cancel",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            let mut e = events::ours(
                protocol::SiteEventName::JoinCodeCancelled,
                format!("join code {id} taken back ({why})"),
            );
            e.code_id = Some(id);
            self.emit(vec![e], [SitePart::JoinCodes]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_on_its_way_counts_as_one_state() {
        for s in [
            "pending",
            "code_needed",
            "code_accepted",
            "wrong_code",
            "code_expired",
        ] {
            assert_eq!(tries_state(Some(s)), "asking", "{s}");
        }
        assert_eq!(tries_state(Some("denied")), "denied");
        assert_eq!(tries_state(Some("none")), "none");
        assert_eq!(tries_state(None), "-");
    }

    /// A running site on loopback ports in a temporary folder, in join mode `mode`.
    fn running_site(name: &str, cfg: SiteConfig, mode: JoinMode) -> (Arc<Site>, PathBuf) {
        let data =
            std::env::temp_dir().join(format!("vesper-site-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let (tx, _) = broadcast::channel(64);
        let site = Site::load(&data, "Booth", cfg, tx).expect("loads");
        site.start_up();
        assert!(site.handle().is_some(), "the Site Manager runs");
        let admin = site.actor(&Access::Local, [127, 0, 0, 1].into());
        let mut want = site.settings();
        want.join_mode = mode;
        site.put_settings(&admin, want, None)
            .map_err(|(e, _)| e.message)
            .expect("join mode set");
        assert_eq!(
            our_mode(site.handle().unwrap().authority().join_mode()),
            mode
        );
        (site, data)
    }

    /// A machine of the test (an IDN device membership) asking the site at `port`.
    fn node(data: &Path, port: u16, name: &str) -> Arc<Enrollment> {
        Enrollment::start(EnrollmentConfig {
            discovery_server: format!("127.0.0.1:{port}"),
            state_dir: data.join("machines").join(name),
            name: format!("{name} (Test)"),
            role: DeviceRole::App,
            passphrase: None,
        })
        .expect("enrollment starts")
    }

    fn ours<'a>(audit: &'a [SiteAuditEntry], action: &str) -> Vec<&'a SiteAuditEntry> {
        audit
            .iter()
            .filter(|e| e.action == action && e.client == SERVER_MACHINE)
            .collect()
    }

    /// On a site whose join mode needs a code (code and approval), the server gives its own
    /// Node a join code nobody else sees, approves the Node's request that follows, and never
    /// changes the join mode or opens the approval window; a stranger asking meanwhile waits.
    #[test]
    fn the_own_node_joins_a_code_site_with_a_code_the_server_gives_it() {
        own_node_joins_with_a_code("own-code", JoinMode::CodeAndApproval);
    }

    /// The default join mode (a code, or else approval) takes the same route: a code for the
    /// server's own Node, never a window a stranger could use.
    #[test]
    fn the_own_node_joins_a_default_site_with_a_code_too() {
        own_node_joins_with_a_code("own-code-default", JoinMode::CodeOrApproval);
    }

    fn own_node_joins_with_a_code(name: &str, mode: JoinMode) {
        let (site, data) = running_site(name, SiteConfig::loopback(), mode);
        let port = site.handle().unwrap().discovery_port();
        let own = node(&data, port, "SITE-NODE");
        let fp = own.fingerprint();
        let stranger = node(&data, port, "STRANGER");
        let given: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let join = |code: &str| {
            given.lock().unwrap().push(code.to_string());
            own.join_with_code(code).map_err(|e| e.to_string())
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !matches!(own.state(), TrustState::Enrolled { .. }) {
            assert!(Instant::now() < deadline, "stuck in {:?}", own.state());
            site.admit_own_node(&fp, &join);
            assert!(
                !site.handle().unwrap().authority().pairing_open(),
                "no window"
            );
            let _ = own.recv(Duration::from_millis(100));
        }
        site.admit_own_node(&fp, &join);
        assert_eq!(given.lock().unwrap().len(), 1, "one code");
        assert!(
            site.current_code().is_none(),
            "never shown as the site code"
        );
        assert!(site.join_codes().is_empty(), "used: gone");
        assert_eq!(
            our_mode(site.handle().unwrap().authority().join_mode()),
            mode
        );
        assert!(!matches!(stranger.state(), TrustState::Enrolled { .. }));
        assert!(site.devices().iter().any(|d| d.fingerprint == fp));
        let audit = site.audit_log(200);
        let issued = ours(&audit, "own_node/join_code");
        assert_eq!(issued.len(), 1, "{audit:?}");
        assert!(issued[0].ok && issued[0].detail["fingerprint"] == fp.as_str());
        assert!(
            !audit
                .iter()
                .filter(|e| e.action.starts_with("own_node/"))
                .any(|e| e.detail.to_string().contains(&given.lock().unwrap()[0])),
            "the code itself is never in the audit"
        );
        assert!(ours(&audit, "own_node/window_open").is_empty());
        drop((own, stranger));
        site.shutdown();
        std::fs::remove_dir_all(&data).ok();
    }

    /// The join mode changing while the Node's code waits, the Node then getting in with it:
    /// between the server approving its request and the Node taking its certificate (a device
    /// only then) the server gives it no second code, though the count's reason (the join
    /// mode, or the Node's site state) changed meanwhile.
    #[test]
    fn an_approved_own_node_gets_no_second_code_while_it_takes_its_certificate() {
        let (site, data) = running_site(
            "own-code-mode-change",
            SiteConfig::loopback(),
            JoinMode::CodeOrApproval,
        );
        let port = site.handle().unwrap().discovery_port();
        let own = node(&data, port, "SITE-NODE");
        let fp = own.fingerprint();
        let given: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let keep = |code: &str| {
            given.lock().unwrap().push(code.to_string());
            Ok(())
        };
        site.admit_own_node(&fp, &keep);
        let code = given.lock().unwrap().first().cloned().expect("a code");
        let admin = site.actor(&Access::Local, [127, 0, 0, 1].into());
        let mut want = site.settings();
        want.join_mode = JoinMode::CodeAndApproval;
        site.put_settings(&admin, want, None)
            .map_err(|(e, _)| e.message)
            .expect("join mode set");
        own.join_with_code(&code).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !site.devices().iter().any(|d| d.fingerprint == fp) {
            assert!(Instant::now() < deadline, "stuck in {:?}", own.state());
            // Twice at once: the second finds the Node approved but not a device yet.
            site.admit_own_node(&fp, &keep);
            site.admit_own_node(&fp, &keep);
            let _ = own.recv(Duration::from_millis(20));
        }
        site.admit_own_node(&fp, &keep);
        assert_eq!(given.lock().unwrap().len(), 1, "one code");
        let audit = site.audit_log(200);
        assert_eq!(ours(&audit, "own_node/join_code").len(), 1, "{audit:?}");
        drop(own);
        site.shutdown();
        std::fs::remove_dir_all(&data).ok();
    }

    /// A Node that refuses the codes (another program's, or set to another site): each code
    /// is taken back at once, and after the usual tries the server stops and says why.
    #[test]
    fn codes_the_own_node_refuses_are_taken_back_and_the_server_gives_up() {
        let cfg = SiteConfig {
            own_node_reopen: Duration::from_millis(50),
            ..SiteConfig::loopback()
        };
        let (site, data) = running_site("own-code-refused", cfg, JoinMode::CodeAndApproval);
        let calls = Mutex::new(0u32);
        let join = |_: &str| {
            *calls.lock().unwrap() += 1;
            Err("the machine's IDN Node runs in another program".to_string())
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while site.own_node_problem().is_none() {
            assert!(Instant::now() < deadline, "the server gives up");
            site.admit_own_node("fp-own-node", &join);
            assert!(site.join_codes().is_empty(), "taken back at once");
            std::thread::sleep(Duration::from_millis(60));
        }
        assert_eq!(*calls.lock().unwrap(), OWN_NODE_TRIES);
        let problem = site.own_node_problem().unwrap();
        assert!(problem.contains("join codes"), "{problem}");
        // No more codes.
        for _ in 0..5 {
            site.admit_own_node("fp-own-node", &join);
            std::thread::sleep(Duration::from_millis(60));
        }
        assert_eq!(*calls.lock().unwrap(), OWN_NODE_TRIES);
        let audit = site.audit_log(200);
        let issued = ours(&audit, "own_node/join_code");
        assert_eq!(issued.len(), OWN_NODE_TRIES as usize, "{audit:?}");
        assert!(issued.iter().all(|e| {
            !e.ok
                && e.error
                    .as_deref()
                    .is_some_and(|w| w.contains("refused the code"))
        }));
        assert_eq!(
            ours(&audit, "own_node/join_code_cancel").len(),
            OWN_NODE_TRIES as usize
        );
        assert_eq!(
            our_mode(site.handle().unwrap().authority().join_mode()),
            JoinMode::CodeAndApproval
        );
        site.shutdown();
        std::fs::remove_dir_all(&data).ok();
    }

    /// With the site's four codes waiting (an admin's), the server issues none for its Node:
    /// another would burn the admin's oldest.
    #[test]
    fn no_code_for_the_own_node_would_burn_an_admins() {
        let (site, data) = running_site(
            "own-code-full",
            SiteConfig::loopback(),
            JoinMode::CodeAndApproval,
        );
        let admin = site.actor(&Access::Local, [127, 0, 0, 1].into());
        let mut ids = Vec::new();
        for _ in 0..SITE_CODES_HELD {
            let v = site
                .run(&admin, &SiteCommand::JoinCode { cancel: None })
                .expect("code");
            ids.push(v["id"].as_u64().unwrap());
        }
        let calls = Mutex::new(0u32);
        site.admit_own_node("fp-own-node", &|_| {
            *calls.lock().unwrap() += 1;
            Ok(())
        });
        assert_eq!(*calls.lock().unwrap(), 0);
        let left: Vec<u64> = site.join_codes().iter().map(|c| c.id).collect();
        assert_eq!(left, ids, "the admin's codes stay");
        let audit = site.audit_log(50);
        let tried = ours(&audit, "own_node/join_code");
        assert!(tried.len() == 1 && !tried[0].ok, "{audit:?}");
        site.shutdown();
        std::fs::remove_dir_all(&data).ok();
    }
}

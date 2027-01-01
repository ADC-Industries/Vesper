//! Who acts (the effective role from the access setup, the PC and the session), sessions
//! (unlocks with the admin password, sign-ins), the admin password, the audit, running
//! changes, the site's status and settings.

use super::*;

/// A new session token: 32 hex digits.
pub(super) fn session_token() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the operating system's random source failed");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Makes room for one more session (the longest idle one goes), unless `token` is one already.
pub(super) fn make_room(st: &mut State, token: &str) {
    if st.sessions.len() >= SESSIONS_MAX
        && !st.sessions.contains_key(token)
        && let Some(oldest) = st
            .sessions
            .iter()
            .max_by_key(|(_, s)| s.last.elapsed())
            .map(|(t, _)| t.clone())
    {
        st.sessions.remove(&oldest);
    }
}

/// One more wrong admin password of `who`: `tries` in a row lock it out, for `base` and longer
/// each time.
pub(super) fn wrong_password(st: &mut State, who: &str, tries: u32, base: Duration) -> Wrong {
    let t = st.password_tries.entry(who.to_string()).or_default();
    t.wrong += 1;
    if t.wrong < tries {
        return Wrong::Left(tries - t.wrong);
    }
    let lockout = base
        .saturating_mul(1u32 << t.lockouts.min(16))
        .min(PASSWORD_LOCKOUT_MAX);
    t.wrong = 0;
    t.lockouts += 1;
    t.until = Some(Instant::now() + lockout);
    Wrong::LockedOut(lockout)
}

/// What a wrong admin password led to.
pub(super) enum Wrong {
    /// More tries before a lockout.
    Left(u32),
    LockedOut(Duration),
}

impl Wrong {
    /// The answer to it.
    pub(super) fn error(self) -> ApiError {
        api_err(
            ErrorCode::Unauthorized,
            match self {
                Wrong::Left(n) => format!("wrong admin password ({n} more tries before a lockout)"),
                Wrong::LockedOut(d) => format!(
                    "wrong admin password; too many wrong ones, try again in {} s",
                    d.as_secs_f64().ceil() as u64
                ),
            },
        )
    }
}

impl Site {
    pub(super) fn users(&self) -> Users {
        Users::new(&self.idn_dir, None)
    }

    /// Who makes a request (see [`Actor`]). A sign-in session named by the request is
    /// active again (its idle time starts again).
    pub fn actor(&self, access: &Access, peer: IpAddr) -> Actor {
        self.actor_of(access, peer, true)
    }

    /// Who an open connection acts as now, as [`Site::actor`] but leaving the session's idle
    /// time alone: a check made while a socket stays open is not activity.
    pub fn actor_now(&self, access: &Access, peer: IpAddr) -> Actor {
        self.actor_of(access, peer, false)
    }

    fn actor_of(&self, access: &Access, peer: IpAddr, touch: bool) -> Actor {
        let mut actor = Actor {
            access: AccessSetup::Open,
            user: None,
            role: None,
            user_role: None,
            signed_in: false,
            unlocked: None,
            client_id: None,
            pc: None,
            session: None,
            local: false,
            client: String::new(),
            peer: peer.to_string(),
        };
        let admin = || (Some(idn_users::ADMIN.to_string()), Some(Role::Admin));
        let c = match access {
            Access::Local => {
                actor.access = lock(&self.state).stored.access;
                actor.client = SERVER_MACHINE.to_string();
                actor.local = true;
                (actor.user, actor.role) = admin();
                return actor;
            }
            Access::Unpaired => {
                actor.access = lock(&self.state).stored.access;
                return actor;
            }
            Access::Paired(c) => c,
        };
        actor.client = c.name.clone();
        actor.client_id = Some(c.id.clone());
        let idle = self.cfg.unlock_idle;
        // Signed in with the admin password, from a computer that isn't paired ([`login`]): an
        // admin while its session lives, whatever the access setup.
        if let Some(token) = c
            .session
            .as_ref()
            .filter(|t| t.starts_with(vesper_login::TOKEN_PREFIX))
        {
            let st = lock(&self.state);
            actor.access = st.stored.access;
            if let Some(s) = st
                .sessions
                .get(token)
                .filter(|s| s.login.is_some() && s.pc == c.id && s.last.elapsed() < idle)
            {
                (actor.user, actor.role) = admin();
                actor.unlocked = Some(idle.saturating_sub(s.last.elapsed()));
                actor.session = Some(token.clone());
            }
            return actor;
        }
        let (level, pc, session) = {
            let mut st = lock(&self.state);
            let pc = pcs::pc_of(&st.stored, &c.id);
            let session = match (&c.session, &pc) {
                (Some(token), Some((pc_id, _))) => {
                    let live = st
                        .sessions
                        .get(token)
                        .filter(|s| s.pc == *pc_id && s.last.elapsed() < idle)
                        .cloned();
                    if touch
                        && let Some(s) = &live
                        && s.user.is_some()
                        && let Some(s) = st.sessions.get_mut(token)
                    {
                        s.last = Instant::now();
                    }
                    live.map(|s| (token.clone(), s))
                }
                _ => None,
            };
            (st.stored.access, pc, session)
        };
        actor.access = level;
        let pc_role = pc.as_ref().map(|(_, p)| pcs_role(p));
        actor.pc = pc.map(|(id, p)| SessionPc {
            id,
            name: p.name,
            role: p.role,
        });
        match level {
            AccessSetup::Open => (actor.user, actor.role) = admin(),
            AccessSetup::OperatorPcs => match session {
                Some((token, s)) if s.user.is_none() => {
                    (actor.user, actor.role) = admin();
                    actor.unlocked = Some(idle.saturating_sub(s.last.elapsed()));
                    actor.session = Some(token);
                }
                _ => {
                    actor.role = Some(pc_role.unwrap_or(Role::Operator));
                    if actor.role == Some(Role::Admin) {
                        actor.user = Some(idn_users::ADMIN.to_string());
                    }
                }
            },
            AccessSetup::Users => {
                let signed = session.and_then(|(token, s)| {
                    let u = s.user?;
                    self.users().role(&u).map(|r| (token, u, r))
                });
                match signed {
                    Some((token, u, r)) => {
                        actor.role = Some(r);
                        actor.user_role = Some(r);
                        actor.user = Some(u);
                        actor.signed_in = true;
                        actor.session = Some(token);
                    }
                    // Also with no admin user left (a damaged users' file, or removed on
                    // another tool): the server machine puts that right (`noAdminUser`).
                    None => actor.role = Some(Role::Viewer),
                }
            }
        }
        actor
    }

    /// The server machine itself, acting on its own (the site's administrator).
    pub(crate) fn server_actor(&self) -> Actor {
        Actor {
            access: lock(&self.state).stored.access,
            user: Some(idn_users::ADMIN.to_string()),
            role: Some(Role::Admin),
            user_role: None,
            signed_in: false,
            unlocked: None,
            client_id: None,
            pc: None,
            session: None,
            local: true,
            client: SERVER_MACHINE.to_string(),
            peer: String::new(),
        }
    }

    /// Opens a session on PC `pc` (`user`: signed in as them; `None`: unlocked). Its token.
    #[cfg(test)]
    pub(crate) fn open_session(&self, pc: &str, user: Option<&str>) -> String {
        self.open_session_as(pc, user, None)
    }

    fn open_session_as(&self, pc: &str, user: Option<&str>, reuse: Option<&str>) -> String {
        let mut st = lock(&self.state);
        let token = reuse
            .filter(|t| st.sessions.get(*t).is_some_and(|s| s.pc == pc))
            .map(str::to_string)
            .unwrap_or_else(session_token);
        make_room(&mut st, &token);
        st.sessions.insert(
            token.clone(),
            Session {
                pc: pc.to_string(),
                user: user.map(str::to_string),
                last: Instant::now(),
                login: None,
            },
        );
        token
    }

    /// Ends every session of PC `pc` (removed, or paired again).
    pub(crate) fn end_sessions_of(&self, pc: &str) {
        let ended = {
            let mut st = lock(&self.state);
            let n = st.sessions.len();
            st.sessions.retain(|_, s| s.pc != pc);
            st.password_tries.remove(pc);
            n != st.sessions.len()
        };
        if ended {
            self.changed([SitePart::Session]);
        }
    }

    /// Ends the sessions signed in as `user`, but `keep`. How many ended.
    pub(crate) fn end_sessions_of_user(&self, user: &str, keep: Option<&str>) -> usize {
        let mut st = lock(&self.state);
        let n = st.sessions.len();
        st.sessions
            .retain(|t, s| s.user.as_deref() != Some(user) || Some(t.as_str()) == keep);
        n - st.sessions.len()
    }

    /// `POST /api/v1/site/session`: signs a session of the caller's PC in as a site user
    /// (`users`). The answer carries the session's token.
    pub fn sign_in(
        &self,
        actor: &Actor,
        ip: IpAddr,
        user: &str,
        password: &str,
    ) -> Result<SiteSession, ApiError> {
        let Some(pc) = actor.pc.clone() else {
            return Err(api_err(
                ErrorCode::BadRequest,
                if actor.local {
                    "the server machine itself acts as admin; sign in from a paired PC"
                } else {
                    "sign in at the site's server, from a paired PC"
                },
            ));
        };
        if actor.access != AccessSetup::Users {
            return Err(api_err(
                ErrorCode::Conflict,
                format!(
                    "the site's access is \"{}\": signing in is for access \"users\"",
                    actor.access.as_str()
                ),
            ));
        }
        if !lock(&self.sign_ins).attempt(ip, SIGN_INS_PER_MINUTE) {
            return Err(api_err(
                ErrorCode::RateLimited,
                "too many sign-in attempts; wait a minute",
            ));
        }
        let detail = json!({"user": user});
        let verified = if user == idn_users::ADMIN {
            None
        } else {
            // The users can't be read just now: nothing is known about the password.
            self.users().verify(user, password, None).map_err(|e| {
                let why = format!("the users can't be read: {e}");
                self.audit(actor, "sign_in", &detail, Some(&why));
                tracing::warn!("a sign-in couldn't be checked: {why}");
                busy("The sign-in couldn't be checked just now")
            })?
        };
        let Some((name, role)) = verified else {
            self.audit(actor, "sign_in", &detail, Some("wrong user or password"));
            return Err(api_err(ErrorCode::Unauthorized, "wrong user or password"));
        };
        let token = self.open_session_as(&pc.id, Some(&name), actor.session.as_deref());
        let mut signed = actor.clone();
        signed.user = Some(name.clone());
        signed.user_role = Some(role);
        signed.role = Some(role);
        signed.signed_in = true;
        signed.unlocked = None;
        signed.session = Some(token.clone());
        self.audit(&signed, "sign_in", &detail, None);
        let mut s = signed.session();
        s.session = Some(token);
        Ok(s)
    }

    /// `DELETE /api/v1/site/session`: ends the caller's session (a sign-in or an unlock).
    pub fn sign_out(&self, actor: &Actor) {
        let Some(token) = &actor.session else { return };
        if lock(&self.state).sessions.remove(token).is_some() {
            let action = if actor.signed_in { "sign_out" } else { "lock" };
            self.audit(actor, action, &json!({}), None);
        }
    }

    /// `POST /api/v1/site/unlock`: unlocks a session of the caller's PC with the admin
    /// password (`operatorPcs`). The answer carries the session's token.
    pub fn unlock(&self, actor: &Actor, password: &str) -> Result<SiteSession, ApiError> {
        let r = self.try_unlock(actor, password);
        self.audit(
            actor,
            "unlock",
            &json!({}),
            r.as_ref().err().map(|e: &ApiError| e.message.as_str()),
        );
        let token = r?;
        let mut unlocked = actor.clone();
        (unlocked.user, unlocked.role) = (Some(idn_users::ADMIN.into()), Some(Role::Admin));
        unlocked.unlocked = Some(self.cfg.unlock_idle);
        unlocked.session = Some(token.clone());
        let mut s = unlocked.session();
        s.session = Some(token);
        Ok(s)
    }

    fn try_unlock(&self, actor: &Actor, password: &str) -> Result<String, ApiError> {
        let Some(pc) = actor.pc.clone() else {
            return Err(api_err(
                ErrorCode::BadRequest,
                if actor.local {
                    "the server machine itself acts as admin; unlock from a paired PC"
                } else {
                    "unlock at the site's server, from a paired PC"
                },
            ));
        };
        if actor.access != AccessSetup::OperatorPcs {
            return Err(api_err(
                ErrorCode::Conflict,
                format!(
                    "the site's access is \"{}\": unlocking is for access \"operatorPcs\"",
                    actor.access.as_str()
                ),
            ));
        }
        self.check_admin_password(&pc.id, password)?;
        Ok(self.open_session_as(&pc.id, None, actor.session.as_deref()))
    }

    /// Whether `password` is the site's admin password, asked for `who` (wrong ones are counted
    /// for it, as an unlock's): `403` when it isn't, `429` after too many wrong ones. A site
    /// without one needs none.
    pub fn admin_password_is(&self, who: &str, password: &str) -> Result<(), ApiError> {
        if lock(&self.state).stored.admin_password_hash.is_none() {
            return Ok(());
        }
        if password.is_empty() {
            return Err(api_err(
                ErrorCode::Forbidden,
                "This needs the site's admin password",
            ));
        }
        (self.check_admin_password(who, password)).map_err(|e| match e.code {
            ErrorCode::Unauthorized => ApiError {
                code: ErrorCode::Forbidden,
                ..e
            },
            _ => e,
        })
    }

    /// Checks the admin password for `who` (a PC's id, or a key's), counting wrong ones:
    /// [`PASSWORD_TRIES`] in a row lock `who` out, longer each time.
    fn check_admin_password(&self, who: &str, password: &str) -> Result<(), ApiError> {
        // One password at a time: a burst sent at once is counted (and locked out) as it goes,
        // not all checked against the count from before it.
        let _one = lock(&self.password_check);
        let hash = {
            let st = lock(&self.state);
            login::still_locked(&st, who)?;
            st.stored.admin_password_hash.clone()
        };
        let Some(hash) = hash else {
            return Err(api_err(
                ErrorCode::Conflict,
                "no admin password is set: an admin sets one first",
            ));
        };
        // Verified outside the lock (Argon2 takes a moment).
        let right = verify_secret(&hash, password);
        let mut st = lock(&self.state);
        if right {
            st.password_tries.remove(who);
            return Ok(());
        }
        Err(wrong_password(&mut st, who, PASSWORD_TRIES, self.cfg.password_lockout).error())
    }

    /// `DELETE /api/v1/site/unlock`: locks the caller's session again.
    pub fn lock_client(&self, actor: &Actor) {
        if actor.unlocked.is_none() {
            return;
        }
        let Some(token) = &actor.session else { return };
        if lock(&self.state).sessions.remove(token).is_some() {
            self.audit(actor, "lock", &json!({}), None);
        }
    }

    /// `PUT /api/v1/site/admin-password`: an admin chooses the admin password, giving the
    /// current one when one is set. The server machine (`actor.local`, or `machine`: a
    /// request from it the server doesn't trust) may set it without: the reset. A new
    /// password locks every other unlocked session.
    pub fn set_admin_password(
        &self,
        actor: &Actor,
        machine: bool,
        current: Option<&str>,
        password: &str,
    ) -> Result<(), ApiError> {
        let on_machine = actor.local || machine;
        let set = lock(&self.state).stored.admin_password_hash.is_some();
        let reset = on_machine && current.is_none() && set;
        let action = if reset {
            "admin_password/reset"
        } else {
            "admin_password/set"
        };
        let r = (|| {
            if !on_machine {
                self.require(actor, Role::Admin)?;
                self.may_set_up(actor)?;
                if set {
                    let Some(current) = current else {
                        return Err(api_err(
                            ErrorCode::Unauthorized,
                            "give the admin password now (current); only the server machine resets it without",
                        ));
                    };
                    let who = actor
                        .pc
                        .as_ref()
                        .map(|p| p.id.clone())
                        .or(actor.client_id.clone())
                        .unwrap_or_default();
                    self.check_admin_password(&who, current)?;
                }
            }
            valid_admin_password(password)?;
            let hash = hash_secret(password)?;
            let mut st = lock(&self.state);
            st.stored.admin_password_hash = Some(hash);
            let keep = actor.session.clone();
            st.sessions
                .retain(|t, s| s.user.is_some() || Some(t) == keep.as_ref());
            st.password_tries.clear();
            self.save(&st);
            Ok(())
        })();
        let mut who = actor.clone();
        if machine && !actor.local {
            who.client = SERVER_MACHINE.to_string();
        }
        self.audit(
            &who,
            action,
            &json!({}),
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            tracing::info!(
                "{}",
                if reset {
                    "the admin password was reset on the server machine"
                } else {
                    "the admin password was set"
                }
            );
            self.changed([SitePart::Status, SitePart::Session]);
        }
        r
    }

    /// Ends the sessions idle for too long (`siteChanged` `session`).
    pub(super) fn expire_sessions(&self) {
        let idle = self.cfg.unlock_idle;
        let ended = {
            let mut st = lock(&self.state);
            let before = st.sessions.len();
            st.sessions.retain(|_, s| s.last.elapsed() < idle);
            st.sessions.len() != before
        };
        if ended {
            self.changed([SitePart::Session]);
        }
    }

    /// Any site role (the audit, logs).
    pub fn require_viewer(&self, actor: &Actor) -> Result<(), ApiError> {
        if actor.role.is_some() {
            Ok(())
        } else {
            Err(api_err(
                ErrorCode::Forbidden,
                "sign in as a site user first",
            ))
        }
    }

    /// The user to run as, for an actor with at least the role `least`: the signed-in user
    /// when their own role is enough, else the site's administrator (the PC's role, or an
    /// unlock, gave it). An admin action in an unlocked session starts its idle time again.
    pub fn require(&self, actor: &Actor, least: Role) -> Result<String, ApiError> {
        match actor.role {
            Some(r) if r >= least => {
                if actor.unlocked.is_some()
                    && let Some(t) = &actor.session
                    && let Some(s) = lock(&self.state).sessions.get_mut(t)
                    // (A sign-in with the admin password counts its changes only: see
                    // `login_active`.)
                    && s.login.is_none()
                {
                    s.last = Instant::now();
                }
                Ok(match (&actor.user, actor.user_role) {
                    (Some(u), Some(ur)) if actor.signed_in && ur >= least => u.clone(),
                    _ => idn_users::ADMIN.to_string(),
                })
            }
            Some(_) if actor.access == AccessSetup::OperatorPcs => Err(api_err(
                ErrorCode::Forbidden,
                "this PC isn't an admin: unlock admin with the admin password first",
            )),
            Some(Role::Viewer) if actor.access == AccessSetup::Users && !actor.signed_in => Err(
                api_err(ErrorCode::Forbidden, "sign in as a site user first"),
            ),
            Some(r) => Err(api_err(
                ErrorCode::Forbidden,
                format!("a site {} may not do this", r.as_str()),
            )),
            None => Err(api_err(
                ErrorCode::Forbidden,
                "pair this client with the site first",
            )),
        }
    }

    // ---- the audit ------------------------------------------------------------------------

    /// Writes an entry in `site-audit.jsonl`.
    pub fn audit(&self, actor: &Actor, action: &str, detail: &Value, error: Option<&str>) {
        let line = json!({
            "at": unix_now(),
            "user": actor.user.clone().unwrap_or_default(),
            "peer": actor.peer,
            "client": actor.client,
            "action": action,
            "ok": error.is_none(),
            "error": error,
            "detail": idn_users::redact(detail),
        });
        let _l = lock(&self.audit_lock);
        let res = std::fs::create_dir_all(self.audit_file.parent().unwrap_or(Path::new(".")))
            .and_then(|_| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.audit_file)
            })
            .and_then(|mut f| writeln!(f, "{line}"));
        if let Err(e) = res {
            tracing::error!("writing {}: {e}", self.audit_file.display());
        }
    }

    /// The newest `n` audit entries, newest first: this server's own, and the Site Manager's
    /// (the changes run through it, with the client and its address; machines; its HTTPS API).
    pub fn audit_log(&self, n: usize) -> Vec<SiteAuditEntry> {
        let mut out: Vec<(u64, SiteAuditEntry)> = Vec::new();
        let ours = {
            let _l = lock(&self.audit_lock);
            std::fs::read_to_string(&self.audit_file).unwrap_or_default()
        };
        let lines: Vec<&str> = ours.lines().collect();
        for l in lines.iter().rev().take(n) {
            if let Ok(v) = serde_json::from_str::<Value>(l) {
                out.push(audit_entry(&v, SiteAuditSource::Vesper));
            }
        }
        // The Site Manager's: in `audit.jsonl` while its link component doesn't run, in its
        // store's `audit` table while it does (IDN: `users::AUDIT_FILE`), which it now always
        // does while the site runs here ([`crate::remote`]). Both: the file keeps what came
        // before the link.
        for v in self.users().audit_log(n) {
            out.push(audit_entry(&v, SiteAuditSource::SiteManager));
        }
        if let Some(h) = self.handle()
            && let Some(link) = h.link()
        {
            match link.audit_log(0, n) {
                Ok(rows) => {
                    for (_, v) in rows {
                        out.push(audit_entry(&v, SiteAuditSource::SiteManager));
                    }
                }
                Err(e) => tracing::warn!("the site's audit in the Site Manager's store: {e}"),
            }
        }
        out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        out.into_iter().take(n).map(|(_, e)| e).collect()
    }

    // ---- running changes ------------------------------------------------------------------

    /// Runs `cmd` as the actor through the Site Manager, for the actor's client and address
    /// (role checked there and here). The Site Manager audits what reaches it; this server
    /// audits what it refuses before.
    pub(super) fn run(&self, actor: &Actor, cmd: &SiteCommand) -> Result<Value, ApiError> {
        let action = cmd.path();
        let body = cmd.body();
        let checked = self
            .running()
            .and_then(|h| Ok((h, self.require(actor, idn_users::needs(&action, &body))?)));
        match checked {
            Ok((h, user)) => h.run_from(&user, &actor.caller(), cmd).map_err(from_idn),
            Err(e) => {
                self.audit(actor, &action, &body, Some(&e.message));
                Err(e)
            }
        }
    }

    // ---- status and settings --------------------------------------------------------------

    /// `GET /api/v1/site`.
    pub fn status(&self, actor: &Actor) -> SiteStatus {
        // Before the state lock: the Node's status must never hold up site operations.
        let mut idn_node = self.idn_node_status();
        idn_node.admission_problem = self.own_node_problem();
        let setup = self.setup_state(actor);
        let h = self.handle();
        let no_admin_user = actor.access == AccessSetup::Users
            && matches!(has_admin_user(&self.users()), Ok(false));
        let st = lock(&self.state);
        let settings = self.settings_of(&st);
        let api = h.as_ref().and_then(|h| h.api());
        let (name, name_set) = match &st.stored.site_name {
            Some(n) => (n.clone(), true),
            None => (self.name.clone(), false),
        };
        SiteStatus {
            name,
            name_set,
            enabled: st.stored.enabled,
            running: h.is_some(),
            error: if st.stored.enabled && h.is_none() {
                st.error.clone()
            } else {
                None
            },
            api_error: if h.is_some() && api.is_none() {
                st.api_error.clone()
            } else {
                None
            },
            settings_damaged: st.stored.damaged,
            no_admin_user,
            join_mode: st.stored.join_mode,
            pairing_open: h.as_ref().is_some_and(|h| h.authority().pairing_open()),
            site_id: h.as_ref().map(|h| h.authority().site_id()),
            ca_fingerprint: h.as_ref().map(|h| h.authority().ca_fingerprint()),
            discovery_port: h.as_ref().map(|h| h.discovery_port()),
            api_port: api.as_ref().map(|a| a.0),
            api_certificate_sha256: api.map(|a| a.1),
            you: actor.session(),
            revision: settings.revision.unwrap_or_default(),
            membership: self.membership(),
            idn_node,
            setup,
        }
    }

    /// Where `SiteStatus.idnNode` comes from (the server, once its Node is open).
    pub fn report_idn_node(&self, report: IdnNodeReport) {
        *self.idn_node.write().unwrap_or_else(|p| p.into_inner()) = Some(report);
    }

    /// The machine's IDN Node as the server reported it (none reported: unavailable).
    pub fn idn_node_status(&self) -> protocol::IdnNodeStatus {
        let report = self
            .idn_node
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        match report {
            Some(f) => f(),
            None => protocol::IdnNodeStatus {
                reason: Some("this server doesn't use the machine's IDN Node".into()),
                ..Default::default()
            },
        }
    }

    fn settings_of(&self, st: &State) -> SiteSettings {
        let mut s = SiteSettings {
            enabled: st.stored.enabled,
            join_mode: st.stored.join_mode,
            access: st.stored.access,
            admin_password_set: st.stored.admin_password_hash.is_some(),
            revision: None,
        };
        // A new admin password is a new revision too.
        s.revision = Some(vesper_core::change::revision(&(
            &s,
            &st.stored.admin_password_hash,
        )));
        s
    }

    /// `GET /api/v1/site/settings`.
    pub fn settings(&self) -> SiteSettings {
        self.settings_of(&lock(&self.state))
    }

    /// `PUT /api/v1/site/settings`: designate this server (start / stop the module), set the
    /// join mode and the access setup.
    pub fn put_settings(
        &self,
        actor: &Actor,
        want: SiteSettings,
        if_match: Option<String>,
    ) -> Result<SiteSettings, (ApiError, Option<SiteSettings>)> {
        let current = self.settings();
        let detail = json!({
            "enabled": want.enabled, "joinMode": want.join_mode.as_str(),
            "access": want.access.as_str(),
        });
        let fail = |e: ApiError, cur: Option<SiteSettings>| {
            self.audit(actor, "settings", &detail, Some(&e.message));
            Err((e, cur))
        };
        if let Err(e) = self.require(actor, Role::Admin) {
            return fail(e, None);
        }
        if let Some(m) = if_match.as_deref().filter(|m| *m != "*")
            && Some(m) != current.revision.as_deref()
        {
            return fail(
                api_err(
                    ErrorCode::Conflict,
                    "the site settings were changed by another operator; reload them or overwrite",
                ),
                Some(current),
            );
        }
        // The access setup, checked before anything changes.
        if want.access != current.access {
            if let Err(e) = self.may_set_up(actor) {
                return fail(e, None);
            }
            if want.access == AccessSetup::OperatorPcs && !current.admin_password_set {
                return fail(
                    api_err(
                        ErrorCode::Conflict,
                        "operator PCs need the admin password: set it first",
                    ),
                    None,
                );
            }
            if want.access == AccessSetup::Users
                && let Err(e) = needs_admin_user(
                    &self.users(),
                    "access \"users\" needs an admin user: add a user with the role admin first",
                )
            {
                return fail(e, None);
            }
        }
        if want.enabled != current.enabled {
            let enrolled = self.enrolled_elsewhere();
            if want.enabled && enrolled {
                return fail(
                    api_err(
                        ErrorCode::Conflict,
                        "this server is a machine of another server's site, which has the site's one Site Manager: leave that site first",
                    ),
                    None,
                );
            }
            if !want.enabled && !enrolled {
                return fail(
                    api_err(
                        ErrorCode::Conflict,
                        "every server is in a site: this one runs its own until it joins another server's site, which turns this one off",
                    ),
                    None,
                );
            }
            {
                let mut st = lock(&self.state);
                st.stored.enabled = want.enabled;
                self.save(&st);
            }
            if want.enabled {
                if let Err(e) = self.start() {
                    return fail(
                        api_err(
                            ErrorCode::Unavailable,
                            format!("the Site Manager did not start: {e}"),
                        ),
                        None,
                    );
                }
            } else {
                self.stop();
            }
        } else if want.enabled && self.handle().is_none() && !self.enrolled_elsewhere() {
            // On, but it didn't start (a port in use): saving the settings tries again. The
            // rest of the change doesn't wait on it; the status says why when it fails.
            if let Err(e) = self.start() {
                tracing::warn!("the site's Site Manager did not start: {e}");
            }
        }
        if want.join_mode != self.settings().join_mode {
            if self.handle().is_none() {
                return fail(not_running(), None);
            }
            self.run(
                actor,
                &SiteCommand::Option {
                    scope: "site".into(),
                    target: None,
                    key: idn_trust::JOIN_MODE_KEY.into(),
                    value: want.join_mode.as_str().into(),
                },
            )
            .map_err(|e| (e, None))?;
            let mut st = lock(&self.state);
            st.stored.join_mode = want.join_mode;
            self.save(&st);
        }
        let access_changed = want.access != current.access;
        // Set again after a damaged site.json (even to the same `users`): no longer read-only.
        let was_damaged = lock(&self.state).stored.damaged;
        if access_changed || was_damaged {
            let mut st = lock(&self.state);
            st.stored.damaged = false;
            st.stored.access = want.access;
            if access_changed {
                // Every unlock and sign-in ends with the setup they were made under.
                st.sessions.clear();
                st.password_tries.clear();
            }
            self.save(&st);
        }
        // Lifting the damaged-file lockdown is a change of access too (E05-2), even when the
        // setup stays the same.
        if want.enabled != current.enabled || access_changed || was_damaged {
            let mut detail = detail.clone();
            if was_damaged {
                detail["wasDamaged"] = json!(true);
            }
            self.audit(actor, "settings", &detail, None);
        }
        self.changed([SitePart::Status, SitePart::Session]);
        Ok(self.settings())
    }
}

/// IDN's role of a PC row.
fn pcs_role(p: &pcs::Pc) -> Role {
    pc_role(p.role)
}

//! Starting and stopping the Site Manager, and taking its events.

use super::*;

impl Site {
    /// At the server's start: the membership of another site (when joining or in one), and
    /// this server's own Site Manager unless it is in another site. A failure (a port in
    /// use) is logged and shown in the status; the server runs on without it.
    pub fn start_up(&self) {
        let (member, enabled) = {
            let st = lock(&self.state);
            (st.stored.member.clone(), st.stored.enabled)
        };
        if let Some(server) = member {
            match self.start_member(&server) {
                Ok(m) => {
                    let enrolled = m.enrollment.creds().is_some();
                    let mut held = self.member.write().unwrap_or_else(|e| e.into_inner());
                    *held = Some(m);
                    self.checkers_changed();
                    drop(held);
                    if enrolled {
                        tracing::info!(%server, "this server is a machine of the site at {server}");
                    }
                }
                Err(e) => tracing::warn!("rejoining the site at {server}: {e}"),
            }
        }
        if enabled && let Err(e) = self.start() {
            tracing::warn!("the site's Site Manager did not start: {e}");
        }
    }

    /// Where the Node this server hosts comes from for its Site Manager (the server, once the
    /// Node is open: before the site's first start, as `vesper` opens its Node first). Read at
    /// every start; a Node opened after a start counts from the next one.
    pub fn report_host_node(&self, report: HostNodeReport) {
        *self.host_node.write().unwrap_or_else(|p| p.into_inner()) = Some(report);
    }

    /// How the Node this server hosts is told the Site Manager beside it is its own (IDN's
    /// `set_own_site_manager`, docs/HOSTING.md "Backup and restore"): after each start of the
    /// Site Manager that named the Node as its host ([`Site::host_config`]), with the Site
    /// Manager's folder and `127.0.0.1:<discovery port>`, and with `None` at its stop. The Node
    /// is then in the site with no join code or approval, never counts against a restore, and
    /// after a restore it is in the restored site, with the same key.
    pub fn report_own_site_manager(&self, hook: OwnSiteManagerHook) {
        *self
            .own_site_manager
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(hook);
    }

    /// Whether the Node this server hosts was told that the running Site Manager is its own
    /// ([`Site::report_own_site_manager`]): it is in the site without the server's join steps
    /// ([`Site::admit_own_node`]).
    pub fn own_node_told(&self) -> bool {
        self.own_node_told.load(Ordering::SeqCst)
    }

    /// Tells the hosted Node the Site Manager beside it (`Some`: after a start), or that there
    /// is none (`None`: at a stop). Whether it took it.
    fn tell_own_node(&self, sm: Option<(&Path, &str)>) -> bool {
        let hook = self
            .own_site_manager
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let Some(hook) = hook else { return false };
        match hook(sm) {
            Ok(()) => sm.is_some(),
            Err(e) => {
                if sm.is_some() {
                    tracing::warn!(
                        "the hosted IDN Node wasn't told the site's Site Manager is its own: {e}"
                    );
                } else {
                    tracing::debug!(
                        "the hosted IDN Node wasn't told its Site Manager stopped: {e}"
                    );
                }
                false
            }
        }
    }

    /// `host::Config::host` for the next start: the hosted Node's key (SPKI, hex) and name (its
    /// own, else this server's); `None` when the server hosts no Node.
    pub(crate) fn host_config(&self) -> Option<(String, String)> {
        let report = self
            .host_node
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()?;
        let (spki, name) = report()?;
        let spki = spki.trim().to_string();
        if spki.is_empty() {
            return None;
        }
        let name = match name.trim() {
            "" => self.name.clone(),
            n => n.to_string(),
        };
        Some((spki, name))
    }

    pub(super) fn start(&self) -> Result<(), String> {
        let _l = lock(&self.lifecycle);
        if self.handle().is_some() {
            return Ok(());
        }
        if !self.cfg.available {
            let e = "turned off on the command line (--no-site-manager)".to_string();
            lock(&self.state).error = Some(e.clone());
            return Err(e);
        }
        // The Node this server hosts beside it, as the site's own machine.
        let host_node = self.host_config();
        let cfg = host::Config {
            // No passphrase: machines join by approval or a code.
            passphrase: None,
            discovery_port: self.cfg.discovery_port,
            api_port: Some(self.cfg.api_port),
            announce: self.cfg.announce,
            open_new_site: self.cfg.open_new_site,
            password: None,
            restored: false,
            // The Node this server hosts beside it: never counted against a restore, and its
            // certificate from the site's keys (the restored ones after a restore;
            // docs/HOSTING.md "Backup and restore").
            host: host_node.clone(),
            // As before: whether Vesper runs IDN Voice is the owner's decision still.
            voice: true,
            // The link component ([`super::remote`]): always; remote access adds the outside.
            link: self.link_component(),
            // Text messages stay as the site has them set.
            messaging: None,
            // Set for the whole process already (`vesper_idn_host::programs`).
            programs_dir: None,
            log_name: None,
            // The Node beside it is at its usual endpoint.
            node: None,
            ..host::Config::new(&self.idn_dir)
        };
        // Never over a Site Manager that hasn't ended yet (a request still held it when its
        // stop gave up waiting): it still owns the site's folder and ports.
        if self.stopping.load(Ordering::SeqCst) {
            let e = "the Site Manager that ran before is still stopping (a request still uses it): started again shortly".to_string();
            let mut st = lock(&self.state);
            st.error = Some(e.clone());
            st.start_failed = Some(Instant::now());
            return Err(e);
        }
        let handle = match host::start(
            cfg,
            |line| tracing::info!(target: "vesper_server::site", "{line}"),
        ) {
            Ok(h) => Arc::new(h),
            Err(e) => {
                let e = format!(
                    "{e} (discovery port {}, API port {})",
                    self.cfg.discovery_port, self.cfg.api_port
                );
                let mut st = lock(&self.state);
                st.error = Some(e.clone());
                st.start_failed = Some(Instant::now());
                return Err(e);
            }
        };
        let discovery_port = handle.discovery_port();
        let first = !lock(&self.state).stored.initialized;
        // Done once the join mode is set: that needs the API, so a first start without it
        // sets it at the next start.
        let mut initialized = !first;
        if first {
            // A new site joins by code or approval (the owner's default).
            let mode = JoinMode::default();
            let set = SiteCommand::Option {
                scope: "site".into(),
                target: None,
                key: idn_trust::JOIN_MODE_KEY.into(),
                value: mode.as_str().into(),
            };
            let me = host::Caller {
                address: String::new(),
                client: SERVER_MACHINE.into(),
            };
            match handle.run_from(idn_users::ADMIN, &me, &set) {
                Ok(_) => initialized = true,
                Err(e) => tracing::warn!("setting the new site's join mode: {e}"),
            }
        }
        let a = handle.authority();
        // It runs without its API when that port can't be bound; no other
        // port is tried. Shown in the status until a start with the API.
        let api_error = handle.api().is_none().then(|| match handle.api_error() {
            Some(why) => format!("{why} (API port {})", self.cfg.api_port),
            None => format!("the site service's port {} is in use", self.cfg.api_port),
        });
        {
            let mut st = lock(&self.state);
            st.stored.initialized = initialized;
            st.stored.join_mode = our_mode(a.join_mode());
            st.pairing_open = a.pairing_open();
            st.error = None;
            st.api_error = api_error.clone();
            st.start_failed = None;
            self.save(&st);
        }
        if let Some((port, sha)) = handle.api() {
            tracing::info!(
                discovery_port = handle.discovery_port(),
                api_port = port,
                certificate = %sha,
                site = %a.site_id(),
                "the site's Site Manager is running"
            );
        } else if let Some(why) = &api_error {
            tracing::warn!(
                discovery_port = handle.discovery_port(),
                site = %a.site_id(),
                "the site's Site Manager is running without its API: {why}"
            );
        }
        // The events from now on (what happened before is in the state clients fetch).
        let since = handle.events(0).next;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (me, h, stop, wait) = (
                self.me.clone(),
                handle.clone(),
                stop.clone(),
                self.cfg.event_wait,
            );
            std::thread::Builder::new()
                .name("site-events".into())
                .spawn(move || event_thread(me, h, stop, since, wait))
                .map_err(|e| e.to_string())?
        };
        *lock(&self.pump) = Some((stop, thread));
        // The Vesper API over the link, when it runs.
        self.serve_link_api(&handle);
        // The Site Manager's tunnel, noted for the Launcher (it installs cloudflared).
        self.link_started(&handle);
        if let Some(e) = handle.link_error() {
            tracing::warn!("remote access: the link doesn't run: {e}");
        }
        {
            let mut h = self.handle.write().unwrap_or_else(|e| e.into_inner());
            *h = Some(handle);
            self.checkers_changed();
        }
        // The link's hooks (the Codex's media library), now that the handle is stored.
        self.run_link_hooks();
        // Machines that asked off site to join before this start, still unanswered.
        self.read_offsite_asks();
        // The hosted Node named as this Site Manager's host is told it is its own: in the site
        // with no code or approval (IDN's `set_own_site_manager`, at every start).
        if host_node.is_some() {
            let server = format!("127.0.0.1:{discovery_port}");
            let told = self.tell_own_node(Some((&self.idn_dir, &server)));
            self.own_node_told.store(told, Ordering::SeqCst);
            if told {
                tracing::info!(%server, "the hosted IDN Node is this site's own machine");
            }
        }
        self.changed([
            SitePart::RemoteAccess,
            SitePart::Status,
            SitePart::Devices,
            SitePart::JoinRequests,
            SitePart::JoinCodes,
        ]);
        // An existing site (since IDN Beta11): its Vesper boxes not marked yet relay pairings.
        self.mark_vesper_relays("at the site server's start");
        // PC names owed before a restart (held in memory only) owed again.
        if let Some(h) = self.handle() {
            self.owe_unnamed_pcs(&h);
        }
        Ok(())
    }

    /// The server stops: the Site Manager, and the membership of another site (kept for the
    /// next start).
    pub fn shutdown(&self) {
        self.closing.store(true, Ordering::SeqCst);
        // The Vesper API's link handler holds the server's router, which holds the server
        // (and this site): dropped here, or the stopped server would stay alive.
        self.clear_link_api();
        let _l = lock(&self.membership_lock);
        self.stop();
        let m = self
            .member
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .inspect(|_| self.checkers_changed());
        drop(m);
    }

    /// Stops the Site Manager (when running) and writes the last-seen times.
    pub fn stop(&self) {
        let _l = lock(&self.lifecycle);
        // What waits on it (calls to machines over the link) ends now.
        self.stops.0.fetch_add(1, Ordering::SeqCst);
        self.stops.1.notify_waiters();
        let h = self
            .handle
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .inspect(|_| self.checkers_changed());
        if h.is_some() && self.own_node_told.swap(false, Ordering::SeqCst) {
            self.tell_own_node(None);
        }
        if let Some((stop, thread)) = lock(&self.pump).take() {
            // It notices within `event_wait`.
            stop.store(true, Ordering::Relaxed);
            let _ = thread.join();
        }
        if let Some(h) = &h {
            // Every device the Site Manager knows: online ones now, the others when their Node
            // last reported (a device that joined and left before this stop included), never
            // earlier than what is kept.
            let now = unix_now();
            let mut st = lock(&self.state);
            for d in h.device_health() {
                let t = if d.online { Some(now) } else { d.last_seen };
                if let Some(t) = t {
                    let kept = st
                        .stored
                        .last_seen
                        .entry(d.fingerprint.clone())
                        .or_insert(t);
                    *kept = (*kept).max(t);
                }
            }
            self.save(&st);
        }
        if let Some(h) = h {
            // A request may still hold it for a moment.
            let mut h = h;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match Arc::try_unwrap(h) {
                    Ok(h) => {
                        h.stop();
                        break;
                    }
                    Err(still) if Instant::now() < deadline => {
                        h = still;
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Err(still) => {
                        // Stopped in the background once the last request holding it lets
                        // go; until that stop has ended no new one is started
                        // ([`Site::start`]).
                        tracing::warn!(
                            "the site's Site Manager is still used by a request: it stops when that ends"
                        );
                        let busy = self.stopping.clone();
                        busy.store(true, Ordering::SeqCst);
                        std::thread::spawn(move || {
                            let mut h = still;
                            loop {
                                match Arc::try_unwrap(h) {
                                    Ok(h) => {
                                        h.stop();
                                        break;
                                    }
                                    Err(still) => {
                                        h = still;
                                        std::thread::sleep(Duration::from_millis(50));
                                    }
                                }
                            }
                            busy.store(false, Ordering::SeqCst);
                            tracing::info!("the site's Site Manager from before has stopped");
                        });
                        break;
                    }
                }
            }
            tracing::info!("the site's Site Manager stopped");
            self.changed([SitePart::Status, SitePart::RemoteAccess]);
        }
    }

    // ---- events ---------------------------------------------------------------------------

    /// Sends events of the site (kept for `GET /api/v1/site/events`, logged) and
    /// `siteChanged` for `parts`.
    pub(super) fn emit(&self, events: Vec<SiteEvent>, parts: impl IntoIterator<Item = SitePart>) {
        {
            let mut st = lock(&self.state);
            for e in &events {
                if st.recent.len() == RECENT_EVENTS {
                    st.recent.pop_front();
                }
                st.recent.push_back(e.clone());
            }
        }
        for e in events {
            tracing::info!(target: "vesper_server::site", event = %e.name, "{}", e.text);
            self.send(ServerMessage::SiteEvent { event: e });
        }
        self.changed(parts);
    }

    /// Takes in a batch of the Site Manager's events (from the event thread).
    pub(super) fn take_events(&self, batch: host::SiteEvents) {
        let mut parts = BTreeSet::new();
        if batch.missed {
            // Some went by unseen: clients read the whole state again.
            parts.extend([
                SitePart::Status,
                SitePart::JoinRequests,
                SitePart::JoinCodes,
                SitePart::Devices,
            ]);
        }
        let entries: Vec<events::Entry> = batch.events.into_iter().map(Into::into).collect();
        let now = unix_now();
        let mut out = Vec::new();
        let mut seen = false;
        let coded = entries
            .iter()
            .any(|e| events::coded_key_request(e).is_some());
        let joined = batch.missed || entries.iter().any(events::joined);
        {
            let mut st = lock(&self.state);
            for entry in &entries {
                let (e, p) = events::convert(entry);
                parts.extend(p);
                if let Some(id) = events::code_ended(entry) {
                    st.held_codes.remove(&id);
                }
                if let Some(fp) = events::seen(entry) {
                    st.stored.last_seen.insert(fp.to_string(), now);
                    seen = true;
                }
                if let Some((fp, on)) = events::online(entry)
                    && let Some((_, seen_off)) = st.restarting.get_mut(fp)
                {
                    if !on {
                        *seen_off = true;
                    } else if *seen_off {
                        st.restarting.remove(fp);
                    }
                }
                out.push(e);
            }
            if seen {
                self.save(&st);
            }
        }
        // Machines asking off site to join, and their requests ending: listed in (and taken
        // off) Vesper Site Manager ▸ Devices before clients are told to read it again.
        for (entry, e) in entries.iter().zip(out.iter_mut()) {
            if let Some((token, fp, name, tags)) = events::join_waiting(entry)
                && let Some(n) = self.offsite_asked(token, fp, name, tags, entry.at)
                && let Some(d) = e.detail.as_object_mut()
            {
                d.insert("pairing".into(), json!(format!("j{n}")));
            }
            if let Some(token) = events::join_waiting_ended(entry) {
                self.offsite_ask_ended(token);
            }
        }
        if batch.missed {
            self.read_offsite_asks();
        }
        self.emit(out, parts);
        if coded {
            self.approve_coded_pairings();
        }
        if joined {
            self.mark_vesper_relays("it joined the site");
        }
    }

    /// What isn't an event: the approval window opening or closing by itself, the join mode
    /// changed elsewhere, sessions idle for too long, minted codes ended, restarts not back in
    /// time. Called every [`SiteConfig::tick`].
    pub fn tick(&self) {
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        self.expire_sessions();
        self.expire_minted();
        self.expire_pairings();
        self.expire_phones();
        self.restore_drive_tick();
        self.follow_membership();
        self.start_again();
        self.refresh_relay_code(false);
        self.approve_coded_pairings();
        self.revoke_unused_keys();
        self.give_pc_names(None);
        let Some(h) = self.handle() else { return };
        let a = h.authority();
        let (open, mode) = (a.pairing_open(), our_mode(a.join_mode()));
        let changed = {
            let mut st = lock(&self.state);
            st.restarting
                .retain(|_, (since, _)| since.elapsed() < RESTART_GRACE);
            let changed = st.pairing_open != open || st.stored.join_mode != mode;
            if st.stored.join_mode != mode {
                st.stored.join_mode = mode;
                self.save(&st);
            }
            st.pairing_open = open;
            if !open {
                // The server's own window, if it was, ran out or was closed.
                st.own_window = None;
            }
            changed
        };
        if changed {
            self.changed([SitePart::Status]);
        }
    }

    /// A Site Manager that should run but didn't start (a port still in use at boot) is tried
    /// again every [`SiteConfig::start_retry`]: until it runs, no paired client's key can be
    /// checked and no client can pair.
    fn start_again(&self) {
        let due = {
            let st = lock(&self.state);
            st.stored.enabled
                && self.cfg.available
                && st
                    .start_failed
                    .is_some_and(|t| t.elapsed() >= self.cfg.start_retry)
        };
        if !due || self.handle().is_some() || self.enrolled_elsewhere() {
            return;
        }
        match self.start() {
            Ok(()) => tracing::info!("the site's Site Manager started on a later try"),
            Err(e) => {
                tracing::debug!("the site's Site Manager did not start (tried again later): {e}")
            }
        }
    }

    /// The newest `n` site events, newest first.
    pub fn recent_events(&self, n: usize) -> Vec<SiteEvent> {
        lock(&self.state)
            .recent
            .iter()
            .rev()
            .take(n)
            .cloned()
            .collect()
    }

    /// `GET /api/v1/site/events`: the newest `n` events as `actor` may see them (the cloud
    /// backup's error texts for admins only: [`events::for_non_admins`]).
    pub fn recent_events_for(&self, actor: &Actor, n: usize) -> Vec<SiteEvent> {
        let all = self.recent_events(n);
        if actor.is_admin() {
            return all;
        }
        all.iter().map(events::for_non_admins).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_backups_error_text_in_the_event_list_is_for_admins_only() {
        let data =
            std::env::temp_dir().join(format!("vesper-site-events-cloud-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let site = Site::load(&data, "Booth", SiteConfig::off(), tx).expect("loads");
        let mut failed = events::ours(
            protocol::SiteEventName::KeyRequested,
            "rclone copy: words from the remote".into(),
        );
        failed.name = "cloud_backup_failed".into();
        failed.detail = json!({"job": "library", "error": "rclone copy: words from the remote"});
        site.emit(vec![failed], [SitePart::CloudBackup]);

        let admin = site.actor(&Access::Local, [127, 0, 0, 1].into());
        assert!(admin.is_admin());
        let seen = site.recent_events_for(&admin, 10);
        assert_eq!(
            seen[0].detail["error"],
            "rclone copy: words from the remote"
        );

        for role in [None, Some(Role::Viewer), Some(Role::Operator)] {
            let other = Actor {
                role,
                ..admin.clone()
            };
            assert!(!other.is_admin(), "{role:?}");
            let seen = site.recent_events_for(&other, 10);
            assert_eq!(seen.len(), 1);
            assert!(
                !format!("{:?}", seen[0]).contains("words from the remote"),
                "{role:?}: {:?}",
                seen[0]
            );
            assert_eq!(
                seen[0].name, "cloud_backup_failed",
                "the failure itself stays"
            );
            assert_eq!(seen[0].detail["error"], events::CLOUD_ERROR_ADMINS_ONLY);
        }
        // What goes out on the channel is the whole event (each WebSocket client gets it as
        // its role allows: `vesper-server`'s `ws`).
        let sent = std::iter::from_fn(|| rx.try_recv().ok())
            .find_map(|m| match &*m {
                ServerMessage::SiteEvent { event } => Some(event.clone()),
                _ => None,
            })
            .expect("sent");
        assert_eq!(sent.detail["error"], "rclone copy: words from the remote");
        drop(site);
        let _ = std::fs::remove_dir_all(&data);
    }
}

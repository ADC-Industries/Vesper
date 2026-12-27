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
        let cfg = host::Config {
            dir: self.idn_dir.clone(),
            passphrase: None,
            discovery_port: self.cfg.discovery_port,
            api_port: Some(self.cfg.api_port),
            announce: self.cfg.announce,
            open_new_site: self.cfg.open_new_site,
            password: None,
            restored: false,
            // The Node this server hosts beside it: after a restore of the site, its
            // certificate comes from the restored keys (IDN Beta63, docs/HOSTING.md).
            host: self.host_config(),
            // As before: whether Vesper runs IDN Voice is the owner's decision still.
            voice: true,
            // The link component ([`super::remote`]): always; remote access adds the outside.
            link: self.link_component(),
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
        // It runs without its API (the admin panel) when that port can't be bound; no other
        // port is tried. Shown in the status until a start with the API.
        let api_error = handle.api().is_none().then(|| match handle.api_error() {
            Some(why) => format!("{why} (API port {})", self.cfg.api_port),
            None => format!("the admin panel port {} is in use", self.cfg.api_port),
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
        self.changed([
            SitePart::RemoteAccess,
            SitePart::Status,
            SitePart::Devices,
            SitePart::JoinRequests,
            SitePart::JoinCodes,
        ]);
        // An existing site (since IDN Beta11): its Vesper boxes not marked yet relay pairings.
        self.mark_vesper_relays("at the site server's start");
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
        let now = unix_now();
        let mut out = Vec::new();
        let mut seen = false;
        let coded = batch
            .events
            .iter()
            .any(|e| events::coded_key_request(e).is_some());
        let joined = batch.missed || batch.events.iter().any(events::joined);
        {
            let mut st = lock(&self.state);
            for entry in &batch.events {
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
}

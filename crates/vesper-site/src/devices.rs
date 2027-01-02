//! The site's devices: health, removal, identify, restart, logs; the link's speed and test.
//!
//! **Link speed** (IDN idn-link.md §L.4.9, docs/MEDIA-API.md "Link bandwidth"): a device
//! reached over the site's link carries its link record's `online` figures ([`device_link`]:
//! traffic each way, loss, round trip, "slow" and why, the last link test). A link test
//! (`SiteManager::link_test`, operators and admins) is a burst of at most 16 MiB or 5 s each
//! way, refused while the link carries more than 2 Mbit/s ([`link_test_refused`]); its end
//! comes as `site_link_tested`, and a link that turns slow or recovers as `site_link_slow`:
//! both refresh the devices ([`events::convert`]). What the site needs of a link
//! (`link_need`) is read from the link and set through IDN's typed `SiteCommand::LinkNeed`.

use super::*;
use idn_site_manager::link::server::{self as link_server, TestRefused};
use protocol::{
    DeviceLink, LinkTestLeg, LinkTestResult, LinkTestState, SiteLinkNeed, SiteLinkNeedPut,
};

/// Milliseconds since 1970 as RFC 3339 (none for 0 or before).
fn ms_time(ms: i64) -> Option<String> {
    (ms > 0).then(|| rfc3339((ms / 1000) as u64))
}

/// The link machine standing for device `fp` now: its own fingerprint's, else one its Node
/// linked as (tagged [`protocol::LINK_MACHINE_TAG`]`=<fp>`), connected now.
fn link_machine_of<'a>(
    ms: &'a [link_server::Machine],
    fp: &str,
) -> Option<&'a link_server::Machine> {
    ms.iter()
        .filter(|m| !m.revoked && !m.left && m.online.is_some())
        .filter(|m| {
            m.fingerprint == fp
                || m.tags
                    .get(protocol::LINK_MACHINE_TAG)
                    .is_some_and(|t| t == fp)
        })
        .max_by_key(|m| m.fingerprint == fp)
}

fn leg(l: &idn_link::bandwidth::Leg) -> LinkTestLeg {
    LinkTestLeg {
        kbps: l.kbps,
        bytes: l.bytes,
        ms: l.ms,
        limited_by: l.limited_by.clone(),
    }
}

/// A link test as IDN keeps it.
fn test_of(t: &link_server::LinkTest) -> LinkTestResult {
    LinkTestResult {
        state: match t.state.as_str() {
            "done" => LinkTestState::Done,
            "failed" => LinkTestState::Failed,
            _ => LinkTestState::Running,
        },
        started_at: ms_time(t.started_ms).unwrap_or_default(),
        ended_at: t.ended_ms.and_then(ms_time),
        max_bytes: t.max_bytes,
        max_ms: t.max_ms,
        need_up_kbps: t.need_up_kbps,
        need_down_kbps: t.need_down_kbps,
        up: t.up.as_ref().map(leg),
        down: t.down.as_ref().map(leg),
        enough: t.enough,
        error: t.error.clone().filter(|e| !e.trim().is_empty()),
    }
}

/// The PC device `fp` is: the one its link machine was enrolled for (connected now or not).
fn pc_of(ms: &[link_server::Machine], fp: &str) -> Option<String> {
    ms.iter()
        .find(|m| !m.revoked && !m.left && m.fingerprint == fp)
        .and_then(|m| m.tags.get(protocol::LINK_PC_TAG).cloned())
        .filter(|pc| !pc.is_empty())
}

/// A link machine's figures, while it is connected.
fn device_link(m: &link_server::Machine) -> Option<DeviceLink> {
    let on = m.online.as_ref()?;
    let b = &on.bandwidth;
    Some(DeviceLink {
        machine: m.fingerprint.clone(),
        transport: on.transport.clone(),
        rtt_ms: on.rtt_ms,
        up_kbps: b.up_kbps,
        down_kbps: b.down_kbps,
        up_loss_pct: b.up_loss_pct,
        down_loss_pct: b.down_loss_pct,
        sampled_at: ms_time(b.at_ms),
        slow: b.slow.clone(),
        slow_since: b.slow_since_ms.and_then(ms_time),
        test: b.test.as_ref().map(test_of),
    })
}

/// A refused link test in plain words (`name`: the machine's).
fn link_test_refused(name: &str, r: TestRefused) -> ApiError {
    match r {
        TestRefused::NoSuchMachine | TestRefused::NotLinked => api_err(
            ErrorCode::Conflict,
            format!("{name} isn't connected over the site's link now: the test measures that link"),
        ),
        TestRefused::Busy(why) => api_err(
            ErrorCode::Conflict,
            format!("Busy: try when it is idle ({why})"),
        ),
        TestRefused::Bad(why) => api_err(ErrorCode::BadRequest, why),
    }
}

fn need_of(n: link_server::LinkNeed) -> SiteLinkNeed {
    SiteLinkNeed {
        up_kbps: n.up_kbps,
        down_kbps: n.down_kbps,
        rtt_ms: n.rtt_ms,
        loss_pct: n.loss_pct,
    }
}

/// A machine's details (G9) as its Node reported them at `reported` (seconds since 1970):
/// what its system doesn't say is left out.
fn machine(m: &host::DeviceMachine, reported: Option<u64>) -> protocol::SiteDeviceMachine {
    let text = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    protocol::SiteDeviceMachine {
        cpu: text(&m.cpu),
        cpus: m.cpus.filter(|n| *n > 0),
        gpus: m.gpus.iter().filter_map(|g| text(g)).collect(),
        os: text(&m.os),
        os_version: text(&m.os_version),
        kernel: text(&m.kernel),
        booted_at: m.boot_time.filter(|t| *t > 0).map(rfc3339),
        memory_total: m.memory_total.filter(|n| *n > 0),
        memory_free: m.memory_free,
        reported_at: reported.map(rfc3339),
    }
}

/// When a machine was last seen (seconds since 1970) for `lastSeen`: now while it is `online`
/// (connected to the Site Manager, as the Site Manager judges it), else the newer of this
/// server's own record (`ours`, kept across restarts) and its Node's last report (`reported`).
/// Never judged from how old the Node's last report is: since IDN Beta21 a Node's live figures
/// (uptime, CPU, clock, `last_seen`) refresh only about every 10 s, so a report up to a few
/// pushes old is normal for a machine online.
fn seen_at(online: bool, ours: Option<u64>, reported: Option<u64>, now: u64) -> Option<u64> {
    if online {
        Some(now)
    } else {
        ours.max(reported)
    }
}

/// How a machine is connected, from IDN's `connections` (`trust`, `link`; others left out),
/// each once, in IDN's order.
fn connections(of: &[String]) -> Vec<protocol::DeviceConnection> {
    let mut out: Vec<protocol::DeviceConnection> = Vec::new();
    for c in of {
        let c = match c.as_str() {
            "trust" => protocol::DeviceConnection::Lan,
            "link" => protocol::DeviceConnection::Link,
            _ => continue,
        };
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The IDN versions the site's Site Manager works with, by IDN's rule: from its own release's
/// `major.minor.0` to `major.minor.x` (0.4.0 to 0.4.x for IDN 0.4, as its machine list judges).
fn idn_range() -> Option<idn_common::compat::Range> {
    let (major, minor, _) = idn_common::compat::parse(idn_open_protocol::VERSION)?;
    Some(idn_common::compat::Range {
        min: (major, minor, 0),
        newest_series: (major, minor),
    })
}

/// Machine version `v` (its Node's build, `0.4.0-Beta39 …`) against the Site Manager's; `None`
/// without one.
fn idn_compat(v: Option<&str>) -> Option<protocol::IdnCompat> {
    use idn_common::compat::Status;
    // The build text may carry more after the version (`0.4.0-Beta39 dev`).
    let v = v?.split_whitespace().next()?;
    Some(match idn_range()?.status(v) {
        Status::Ok => protocol::IdnCompat::Ok,
        Status::TooOld => protocol::IdnCompat::TooOld,
        Status::TooNew => protocol::IdnCompat::TooNew,
        Status::Unknown => protocol::IdnCompat::Unknown,
    })
}

impl Site {
    /// `GET /api/v1/site/devices`: every machine of the site (removed ones last), with its
    /// health as the Site Manager sees it. IDN 0.4's machine list in process: the authority's
    /// devices (removed ones, `admin`) joined by fingerprint with `device_health()` (each
    /// machine once, however it is connected: online, `connections`, version, attention).
    /// The list's `compat` and `down_waiting` come from IDN's link alone, which a Vesper site
    /// doesn't run: `idnCompat` is judged here by IDN's own rule instead.
    pub fn devices(&self) -> Vec<SiteDevice> {
        let Some(h) = self.handle() else {
            return Vec::new();
        };
        let a = h.authority();
        let devices = a.devices();
        let health = h.device_health();
        let linked = h
            .link()
            .and_then(|l| {
                l.machines()
                    .map_err(|e| tracing::debug!("the link's machines: {e}"))
                    .ok()
            })
            .unwrap_or_default();
        let now = unix_now();
        let own = lock(&self.own_services).clone();
        let st = lock(&self.state);
        let mut out: Vec<SiteDevice> = devices
            .iter()
            .map(|d| {
                let hh = health.iter().find(|x| x.fingerprint == d.fingerprint);
                let online = !d.revoked && hh.map_or(d.online, |x| x.online);
                let mut problems: Vec<DeviceProblem> = hh
                    .map(|x| {
                        x.attention
                            .iter()
                            .map(|p| DeviceProblem {
                                key: String::new(),
                                problem: p.problem.clone(),
                                level: events::level(&p.level),
                                text: p.text.clone(),
                                fields: p.fields.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                protocol::name_problems(&mut problems);
                let restarting: Vec<String> = hh.map(|x| x.restarting.clone()).unwrap_or_default();
                let asked = st
                    .restarting
                    .get(&d.fingerprint)
                    .is_some_and(|(since, _)| since.elapsed() < RESTART_GRACE);
                let updating = hh.and_then(|x| x.updating.clone());
                let health = if d.revoked {
                    DeviceHealth::Removed
                } else if asked || !restarting.is_empty() {
                    DeviceHealth::Restarting
                } else if updating.is_some() {
                    DeviceHealth::Updating
                } else if !online {
                    DeviceHealth::Offline
                } else if !problems.is_empty() {
                    DeviceHealth::NeedsAttention
                } else {
                    DeviceHealth::Online
                };
                let seen = seen_at(
                    online,
                    st.stored.last_seen.get(&d.fingerprint).copied(),
                    hh.and_then(|x| x.last_seen),
                    now,
                );
                let version = hh.and_then(|x| x.version.clone());
                let connections = if d.revoked {
                    Vec::new()
                } else {
                    hh.map(|x| connections(&x.connections)).unwrap_or_default()
                };
                SiteDevice {
                    fingerprint: d.fingerprint.clone(),
                    name: hh
                        .map(|x| x.name.clone())
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| d.name.clone()),
                    kind: d.kind.clone(),
                    health,
                    reason: (health == DeviceHealth::NeedsAttention)
                        .then(|| problems.first().map(|p| p.text.clone()))
                        .flatten(),
                    problems,
                    faults: None,
                    last_seen: seen.map(rfc3339),
                    node: version.is_some() || hh.is_some_and(|x| x.last_seen.is_some()),
                    restarting,
                    services: hh
                        .map(|x| {
                            x.services
                                .iter()
                                .map(|s| protocol::DeviceService {
                                    id: s.id.clone(),
                                    name: s.name.clone(),
                                    state: s.state.clone(),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                    updating,
                    update_managed_by: hh.and_then(|x| x.update_managed_by.clone()),
                    node_started_at: hh.and_then(|x| x.node_started).map(rfc3339),
                    machine: hh.and_then(|x| x.machine.as_ref().map(|m| machine(m, x.last_seen))),
                    built_in: own.contains(&d.fingerprint),
                    relay: d.relay && !d.revoked,
                    connections,
                    pc: pc_of(&linked, &d.fingerprint),
                    idn_compat: idn_compat(version.as_deref()),
                    version,
                    link: if d.revoked {
                        None
                    } else {
                        link_machine_of(&linked, &d.fingerprint).and_then(device_link)
                    },
                }
            })
            .collect();
        out.sort_by_key(|d| (d.health == DeviceHealth::Removed, d.name.to_lowercase()));
        out
    }

    /// Where [`SiteDevice::faults`] comes from (the server).
    pub fn report_faults(&self, report: crate::FaultsReport) {
        *self.faults.write().unwrap_or_else(|p| p.into_inner()) = Some(report);
    }

    /// Notes how much is wrong on each of `devices`, which an app reads.
    pub fn fill_faults(&self, devices: &mut [SiteDevice]) {
        let report = self
            .faults
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(fill) = report {
            fill(devices);
        }
    }

    /// One machine.
    pub fn device(&self, fingerprint: &str) -> Result<SiteDevice, ApiError> {
        self.running()?;
        self.devices()
            .into_iter()
            .find(|d| d.fingerprint == fingerprint)
            .ok_or_else(|| {
                api_err(
                    ErrorCode::NotFound,
                    format!("no device {fingerprint} in the site"),
                )
            })
    }

    /// Removes a machine from the site (revoke), and its link machines (those this server
    /// enrolled for it, [`Site::revoke_machine_link`]). Never a built-in one (the Codex's own
    /// membership, owner 2026-11-23): it would only join again at the next start.
    pub fn remove(&self, actor: &Actor, fingerprint: &str) -> Result<(), ApiError> {
        let d = self.device(fingerprint)?;
        if d.built_in {
            return Err(api_err(
                ErrorCode::Conflict,
                format!(
                    "{} is built into Vesper (a service of this server): it can't be removed, it would join again at the next start",
                    d.name
                ),
            ));
        }
        if d.health == DeviceHealth::Removed {
            return Err(api_err(
                ErrorCode::Conflict,
                format!("{} was already removed", d.name),
            ));
        }
        self.run(
            actor,
            &SiteCommand::Revoke {
                fingerprint: fingerprint.into(),
            },
        )?;
        self.revoke_machine_link(fingerprint);
        self.forget_alerts_of(fingerprint);
        self.changed([SitePart::Devices]);
        Ok(())
    }

    /// Lets a removed or denied machine ask to join again.
    pub fn allow(&self, actor: &Actor, fingerprint: &str) -> Result<(), ApiError> {
        if fingerprint.len() != 64 || !fingerprint.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(api_err(
                ErrorCode::BadRequest,
                "a fingerprint is 64 hex digits",
            ));
        }
        self.run(
            actor,
            &SiteCommand::Clear {
                fingerprint: fingerprint.into(),
            },
        )?;
        self.changed([SitePart::Devices, SitePart::JoinRequests]);
        Ok(())
    }

    /// Shows a machine's name on its screens.
    pub fn identify(
        &self,
        actor: &Actor,
        fingerprint: &str,
        seconds: Option<u64>,
    ) -> Result<(), ApiError> {
        self.device(fingerprint)?;
        self.run(
            actor,
            &SiteCommand::Identify {
                fingerprint: fingerprint.into(),
                seconds,
            },
        )
        .map(|_| ())
    }

    /// Changes machine `fingerprint`'s IDN Node settings as the server machine
    /// (`SiteCommand::Apply`, audited by the Site Manager): Mosaic's routers on the site's
    /// server's own Node. Fails when it isn't online or isn't a Node.
    pub fn apply_node_settings(
        &self,
        fingerprint: &str,
        settings: serde_json::Map<String, Value>,
    ) -> Result<Value, ApiError> {
        let h = self.running()?;
        h.run_from(
            idn_users::ADMIN,
            &host::Caller {
                address: String::new(),
                client: SERVER_MACHINE.into(),
            },
            &SiteCommand::Apply {
                to: vec![fingerprint.to_string()],
                settings: idn_site_manager::typed::Settings(settings),
            },
        )
        .map_err(from_idn)
    }

    /// The addresses the Site Manager sees the machines' IDN Nodes at (their trust
    /// connections; online Nodes only), by fingerprint.
    pub fn node_addresses(&self) -> HashMap<String, IpAddr> {
        self.handle()
            .map(|h| {
                h.authority()
                    .node_reports()
                    .into_iter()
                    .filter_map(|r| r.address.map(|a| (r.fingerprint, a)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Machine `fingerprint`'s IDN Node's latest report (`idn_node_report`: its `<routers
    /// list>` …), while it is online.
    pub fn node_report(&self, fingerprint: &str) -> Option<idn_open_protocol::xml::Element> {
        self.handle()?
            .authority()
            .node_reports()
            .into_iter()
            .find(|r| r.fingerprint == fingerprint)
            .map(|r| std::sync::Arc::unwrap_or_clone(r.report))
    }

    /// Restarts a service on a machine.
    pub fn restart(&self, actor: &Actor, fingerprint: &str, service: &str) -> Result<(), ApiError> {
        self.device(fingerprint)?;
        self.run(
            actor,
            &SiteCommand::Restart {
                fingerprint: fingerprint.into(),
                service: service.into(),
            },
        )?;
        lock(&self.state)
            .restarting
            .insert(fingerprint.to_string(), (Instant::now(), false));
        self.changed([SitePart::Devices]);
        Ok(())
    }

    /// `POST /api/v1/site/devices/{fp}/link-test` (operators and admins): a link test of the
    /// machine's link (IDN's `link_test`, judged on the site's `link_need`); answers at once
    /// with the machine, its `link.test` running. Refused plainly while the link is busy.
    pub fn link_test(&self, actor: &Actor, fingerprint: &str) -> Result<SiteDevice, ApiError> {
        let detail = json!({"fingerprint": fingerprint});
        let r = (|| -> Result<SiteDevice, ApiError> {
            self.require(actor, Role::Operator)?;
            let h = self.running()?;
            let d = self.device(fingerprint)?;
            let Some(link) = d.link.as_ref() else {
                return Err(api_err(
                    ErrorCode::Conflict,
                    format!(
                        "{} isn't connected over the site's link now: the test measures that link",
                        d.name
                    ),
                ));
            };
            let site_link = h.link().ok_or_else(|| {
                api_err(
                    ErrorCode::Unavailable,
                    "the site's link isn't running on this server",
                )
            })?;
            site_link
                .link_test(&link.machine, &json!({}))
                .map_err(|r| link_test_refused(&d.name, r))?;
            self.device(fingerprint)
        })();
        self.audit(
            actor,
            "linkTest",
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::Devices]);
        }
        r
    }

    /// `GET /api/v1/site/link-need`: what the site needs of a machine's link.
    pub fn link_need(&self) -> Result<SiteLinkNeed, ApiError> {
        let h = self.running()?;
        let link = h.link().ok_or_else(|| {
            api_err(
                ErrorCode::Unavailable,
                "the site's link isn't running on this server",
            )
        })?;
        Ok(need_of(link.link_need()))
    }

    /// `PUT /api/v1/site/link-need` (admins): those given change (IDN's `link_need`, audited
    /// by the Site Manager as the person's).
    pub fn set_link_need(
        &self,
        actor: &Actor,
        want: SiteLinkNeedPut,
    ) -> Result<SiteLinkNeed, ApiError> {
        self.require(actor, Role::Admin)?;
        if want.loss_pct.is_some_and(|l| !l.is_finite()) {
            return Err(ApiError::invalid("lossPct", "loss is 0 to 100 %"));
        }
        self.run(
            actor,
            &SiteCommand::LinkNeed {
                up_kbps: want.up_kbps,
                down_kbps: want.down_kbps,
                rtt_ms: want.rtt_ms,
                loss_pct: want.loss_pct,
            },
        )?;
        self.changed([SitePart::Devices]);
        self.link_need()
    }

    /// Fetches a machine's logs now; returns the snapshot's name.
    pub fn collect_logs(&self, actor: &Actor, fingerprint: &str) -> Result<String, ApiError> {
        self.device(fingerprint)?;
        let v = self.run(
            actor,
            &SiteCommand::Logs {
                fingerprint: fingerprint.into(),
            },
        )?;
        Ok(v.get("snapshot")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default())
    }

    /// The log snapshots kept for a machine, newest first.
    pub fn log_snapshots(&self, fingerprint: &str) -> Result<Vec<protocol::LogSnapshot>, ApiError> {
        let h = self.running()?;
        Ok(h.authority()
            .log_snapshots()
            .into_iter()
            .filter(|(d, _, _)| d == fingerprint)
            .map(|(_, snapshot, files)| protocol::LogSnapshot {
                snapshot,
                files: files
                    .into_iter()
                    .map(|(name, size)| protocol::LogFile { name, size })
                    .collect(),
            })
            .collect())
    }

    /// One file of a log snapshot.
    pub fn log_file(
        &self,
        fingerprint: &str,
        snapshot: &str,
        file: &str,
    ) -> Result<String, ApiError> {
        let h = self.running()?;
        h.authority()
            .log_file(fingerprint, snapshot, file)
            .map_err(|e| api_err(ErrorCode::NotFound, e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_details_leave_out_what_the_system_doesnt_say() {
        let mut m = host::DeviceMachine::default();
        m.cpu = "Example CPU 8-Core ".into();
        m.cpus = Some(16);
        m.gpus = vec!["Example GPU".into(), " ".into()];
        m.os = "Ubuntu".into();
        m.os_version = "24.04".into();
        m.boot_time = Some(1_700_000_000);
        m.memory_total = Some(32 << 30);
        m.memory_free = Some(0);
        let d = machine(&m, Some(1_700_000_100));
        assert_eq!(d.cpu.as_deref(), Some("Example CPU 8-Core"));
        assert_eq!(d.gpus, ["Example GPU"]);
        assert_eq!(d.kernel, None, "not said: left out");
        assert_eq!(d.booted_at.as_deref(), Some("2023-11-14T22:13:20Z"));
        assert_eq!(d.memory_free, Some(0), "none free is a fact");
        assert_eq!(d.reported_at.as_deref(), Some("2023-11-14T22:15:00Z"));
        // An empty report: nothing but the time it came.
        let none = machine(&host::DeviceMachine::default(), None);
        assert_eq!(none, protocol::SiteDeviceMachine::default());
    }

    /// IDN's connection names in Vesper's words; one it doesn't know is left out.
    #[test]
    fn connections_in_our_words() {
        use protocol::DeviceConnection::*;
        let c = |v: &[&str]| connections(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(c(&["trust"]), [Lan]);
        assert_eq!(c(&["trust", "link"]), [Lan, Link]);
        assert_eq!(c(&["link", "carrier-pigeon"]), [Link]);
        assert!(c(&[]).is_empty(), "offline");
        // Each once, also when IDN repeats one further on.
        assert_eq!(c(&["trust", "link", "trust"]), [Lan, Link]);
        assert_eq!(c(&["link", "trust", "link", "link"]), [Link, Lan]);
    }

    /// A machine's IDN against the Site Manager's own series (IDN 0.4: 0.4.0 to 0.4.x).
    #[test]
    fn idn_versions_are_judged_against_the_site_managers_series() {
        use protocol::IdnCompat;
        let (major, minor, _) = idn_common::compat::parse(idn_open_protocol::VERSION).unwrap();
        let ours = format!("{major}.{minor}.0-Beta39 dev");
        assert_eq!(idn_compat(Some(&ours)), Some(IdnCompat::Ok));
        let patch = format!("v{major}.{minor}.7");
        assert_eq!(
            idn_compat(Some(&patch)),
            Some(IdnCompat::Ok),
            "a newer patch"
        );
        let newer = format!("{major}.{}.0", minor + 1);
        assert_eq!(idn_compat(Some(&newer)), Some(IdnCompat::TooNew));
        if minor > 0 {
            let older = format!("{major}.{}.12-Beta32", minor - 1);
            assert_eq!(idn_compat(Some(&older)), Some(IdnCompat::TooOld));
        }
        assert_eq!(idn_compat(Some("dev build")), Some(IdnCompat::Unknown));
        assert_eq!(idn_compat(Some("  ")), None);
        assert_eq!(idn_compat(None), None);
    }

    // IDN's `Bandwidth` has private fields: built field by field.
    #[allow(clippy::field_reassign_with_default)]
    fn link_record(fp: &str, tag: Option<&str>, online: bool) -> link_server::Machine {
        link_server::Machine {
            fingerprint: fp.into(),
            name: "M".into(),
            topic: String::new(),
            tags: tag
                .map(|t| [(protocol::LINK_MACHINE_TAG.to_string(), t.to_string())].into())
                .unwrap_or_default(),
            enrolled_ms: 1,
            last_seen_ms: 1,
            version: String::new(),
            carrier: String::new(),
            revoked: false,
            left: false,
            online: online.then(|| link_server::Online {
                transport: "quic".into(),
                address: "203.0.113.7:4433".into(),
                since_ms: 1,
                clock_offset_ms: 0,
                quic_via: None,
                quic_error: None,
                rtt_ms: Some(42.5),
                bandwidth: {
                    let mut b = link_server::Bandwidth::default();
                    b.up_kbps = Some(1200);
                    b.down_kbps = Some(300);
                    b.up_loss_pct = Some(0.5);
                    b.sample_ms = 10_000;
                    b.at_ms = 1_700_000_000_000;
                    b.slow = vec!["rtt".into()];
                    b.slow_since_ms = Some(1_700_000_000_000);
                    b
                },
            }),
        }
    }

    /// A device's link: its own record first, else the one its Node linked as; offline,
    /// revoked or left ones count for nothing.
    #[test]
    fn a_devices_link_is_its_own_record_or_the_one_tagged_for_it() {
        let own = link_record("fp-a", None, true);
        let tagged = link_record("fp-n", Some("fp-a"), true);
        let other = link_record("fp-b", None, true);
        let ms = vec![tagged.clone(), own.clone(), other];
        assert_eq!(link_machine_of(&ms, "fp-a").unwrap().fingerprint, "fp-a");
        assert_eq!(
            link_machine_of(std::slice::from_ref(&tagged), "fp-a")
                .unwrap()
                .fingerprint,
            "fp-n"
        );
        assert!(link_machine_of(&[link_record("fp-a", None, false)], "fp-a").is_none());
        let mut gone = own.clone();
        gone.revoked = true;
        assert!(link_machine_of(&[gone], "fp-a").is_none());
        assert!(link_machine_of(&ms, "fp-z").is_none());
        let l = device_link(&own).unwrap();
        assert_eq!(l.machine, "fp-a");
        assert_eq!(l.transport, "quic");
        assert_eq!((l.up_kbps, l.down_kbps), (Some(1200), Some(300)));
        assert_eq!(l.up_loss_pct, Some(0.5));
        assert_eq!(l.down_loss_pct, None);
        assert_eq!(l.slow, ["rtt"]);
        assert_eq!(l.sampled_at.as_deref(), Some("2023-11-14T22:13:20Z"));
        assert!(l.test.is_none());
    }

    /// A device is the PC its link machine was enrolled for, connected now or not.
    #[test]
    fn a_device_names_the_pc_it_is() {
        let mut m = link_record("fp-a", None, false);
        m.tags
            .insert(protocol::LINK_PC_TAG.to_string(), "pc-1".into());
        let ms = vec![link_record("fp-b", None, true), m.clone()];
        assert_eq!(pc_of(&ms, "fp-a").as_deref(), Some("pc-1"));
        assert_eq!(pc_of(&ms, "fp-b"), None);
        assert_eq!(pc_of(&ms, "fp-z"), None);
        m.revoked = true;
        assert_eq!(pc_of(&[m], "fp-a"), None);
    }

    /// A busy link's refusal says so plainly.
    #[test]
    fn a_busy_link_is_refused_plainly() {
        let e = link_test_refused(
            "Stage PC",
            TestRefused::Busy("the link carries 3500 kbit/s".into()),
        );
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(
            e.message.starts_with("Busy: try when it is idle"),
            "{}",
            e.message
        );
        let e = link_test_refused("Stage PC", TestRefused::NotLinked);
        assert!(
            e.message
                .contains("Stage PC isn't connected over the site's link")
        );
        let e = link_test_refused("Stage PC", TestRefused::Bad("need too big".into()));
        assert_eq!(e.code, ErrorCode::BadRequest);
    }

    /// A machine online is seen now, however old its Node's last report (IDN Beta21: the live
    /// figures refresh about every 10 s; three pushes, 30 s, is still nothing unusual); offline,
    /// the newer of ours and the Node's report.
    #[test]
    fn last_seen_follows_the_connection_not_the_reports_age() {
        let now = 1_800_000_000;
        for age in [0, 10, 25, 30, 45] {
            assert_eq!(super::seen_at(true, None, Some(now - age), now), Some(now));
        }
        assert_eq!(super::seen_at(true, None, None, now), Some(now));
        assert_eq!(
            super::seen_at(false, Some(now - 600), Some(now - 40), now),
            Some(now - 40)
        );
        assert_eq!(
            super::seen_at(false, Some(now - 5), Some(now - 40), now),
            Some(now - 5)
        );
        assert_eq!(super::seen_at(false, None, None, now), None);
    }
}

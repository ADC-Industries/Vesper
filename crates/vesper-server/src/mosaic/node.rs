//! The IDN Nodes Mosaic works with (`docs/MOSAIC-PLAN.md`), behind one trait so tests can stand
//! in for them:
//!
//! - **This machine's own Node** ([`Nodes::own`]): the one the server hosts in its own process,
//!   or the one already running on the machine it is a client of ([`vesper_idn_host`],
//!   `docs/MOSAIC-DISPLAY-PLAN.md` §6a). Its fingerprint says which Node is this Vesper's (the
//!   hosted Node's enrollment, else the connection's `enrollment().fingerprint()`, as the IDN
//!   maintainers advised), so that machine is never offered as a display box; on the site's
//!   server its routers carry Mosaic's channels ([`Nodes::source_name`]; the Node's
//!   `routers.list` setting, which the Node runs in its own process, so in the server's when
//!   hosted).
//! - **Node settings and reports by fingerprint** ([`Nodes::apply`], [`Nodes::report`]) through
//!   the Site Manager this server hosts (`SiteCommand::Apply`, run as the server): the
//!   channels' routers on this server's own Node.
//!
//! Blocking: call from `spawn_blocking` or a thread of its own.

use crate::lock;
use crate::site::Site;
use idn_open_protocol::node::Node;
use idn_open_protocol::xml::Element;
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_idn_host::{Hosting, MachineNode, Mode};

/// The name this server connects to its Node with (the Node's panel shows it).
pub const APP_NAME: &str = "Vesper";
/// A Node not there is looked for again after this.
const RETRY: Duration = Duration::from_secs(30);

/// What Mosaic asks of IDN Nodes.
pub trait Nodes: Send + Sync + std::fmt::Debug {
    /// This machine's IDN Node's fingerprint (`None`: no Node here, or not reached yet).
    fn own(&self) -> Option<String>;
    /// The full name (`HOST (name)`) of a source `name` this machine publishes: a router.
    fn source_name(&self, name: &str) -> String;
    /// Changes machine `machine`'s Node settings through the Site Manager (as the server).
    fn apply(&self, site: &Site, machine: &str, settings: Map<String, Value>)
    -> Result<(), String>;
    /// Machine `machine`'s IDN Node's latest report through the Site Manager (`None`: offline,
    /// not a Node, or not reported yet).
    fn report(&self, site: &Site, machine: &str) -> Option<Element>;
    /// The connection to this machine's Node, for IDN's doctor to ask instead of opening its
    /// own (`doctor::Options::node`; `None`: no Node here, or not reached).
    fn doctor_node(&self) -> Option<Arc<Node>> {
        None
    }
    /// Why this server has no Node though it should host one (starting it failed, or the Node
    /// it used went away; `None`: one is in use, or none is wanted). Doesn't connect.
    fn hosting_failed(&self) -> Option<String> {
        None
    }
    /// Hands the join code `code`, which the site's server issued for it, to this machine's
    /// own Node, the one this server hosts, so it joins this server's site (`site`), on a site
    /// whose join mode needs a code ([`Site::admit_own_node`]). Refused (with why) when the
    /// Node isn't hosted here, or is set to another site.
    fn join_own_site(&self, site: &Site, code: &str) -> Result<(), String> {
        let _ = (site, code);
        Err("this server doesn't host the machine's IDN Node".into())
    }
    /// The machine's IDN Node as this server has it (`SiteStatus.idnNode`; doesn't connect).
    fn status(&self) -> protocol::IdnNodeStatus {
        protocol::IdnNodeStatus {
            reason: Some("this server doesn't use the machine's IDN Node".into()),
            ..Default::default()
        }
    }
}

/// Where this machine's hosted Node should look for this server's own site before it joins
/// with a code ([`Nodes::join_own_site`]): `Ok(None)` when its site address already is this
/// site's (`server`: the Node's, `HOST[:PORT]`); with none set, `Ok(Some(address))`: this
/// site as site search found it (its CA `ca`), else this machine at the site's discovery
/// port. A Node set to another site's address is left alone (`Err`, with why).
pub fn own_site_address(
    server: Option<&str>,
    found: &[vesper_idn_host::SiteInfo],
    ca: &str,
    port: u16,
) -> Result<Option<String>, String> {
    let ours = found.iter().find(|f| f.ca == ca);
    let Some(server) = server.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Some(
            ours.map(|f| f.server())
                .unwrap_or_else(|| format!("127.0.0.1:{port}")),
        ));
    };
    if ours.is_some_and(|f| f.server() == server) {
        return Ok(None);
    }
    // `HOST`, `HOST:PORT`, `[V6]:PORT`; without a port, IDN's standard one.
    let (host, at) = match server.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') || h.ends_with(']') => (h, p.parse::<u16>().ok()),
        _ => (server, None),
    };
    let at = at.unwrap_or(idn_open_protocol::discovery::ds::DEFAULT_PORT);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let local = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    if local && at == port {
        return Ok(None);
    }
    Err(format!(
        "its IDN Node is set to the site at {server}, not this server's site"
    ))
}

/// The real ones: the Site Manager, and this machine's IDN Node (when the server uses it).
#[derive(Debug)]
pub struct IdnNodes {
    machine: Option<Arc<MachineNode>>,
    node: Mutex<Option<Arc<Node>>>,
    tried: Mutex<Option<Instant>>,
    fingerprint: Mutex<Option<String>>,
}

impl IdnNodes {
    /// Without this machine's IDN Node (`local: false`: a server that must not touch the
    /// machine's Node, such as a test's). `local: true` connects to a Node already running
    /// (never hosts one): [`IdnNodes::hosting`] is the server's.
    pub fn new(local: bool) -> Self {
        let machine = local.then(|| {
            Arc::new(MachineNode::open(vesper_idn_host::Options {
                data_dir: PathBuf::new(),
                hosting: Hosting::ClientOnly,
                product: Some(APP_NAME.into()),
            }))
        });
        Self::with_machine(machine)
    }

    /// With the machine's Node as the server opened it (hosted here, or a client of one
    /// running).
    pub fn hosting(machine: Arc<MachineNode>) -> Self {
        Self::with_machine(Some(machine))
    }

    fn with_machine(machine: Option<Arc<MachineNode>>) -> Self {
        IdnNodes {
            machine,
            node: Mutex::new(None),
            tried: Mutex::new(None),
            fingerprint: Mutex::new(None),
        }
    }

    /// Runs `f` with the Node, connecting first when it isn't (at most every [`RETRY`]); a
    /// failed request drops the connection (it is made again next time).
    fn with<T>(&self, f: impl FnOnce(&Node) -> std::io::Result<T>) -> Result<T, String> {
        let Some(machine) = &self.machine else {
            return Err("no IDN Node is used on this server".into());
        };
        let mut node = lock(&self.node);
        if node.is_none() {
            let mut tried = lock(&self.tried);
            if tried.is_some_and(|t| t.elapsed() < RETRY) {
                return Err("no IDN Node on this machine".into());
            }
            *tried = Some(Instant::now());
            match machine.connect(APP_NAME) {
                Ok(n) => {
                    // The hosted Node's own membership when it has one (the same machine).
                    let fp = machine
                        .enrollment()
                        .map(|e| e.fingerprint())
                        .unwrap_or_else(|| n.enrollment().fingerprint());
                    *lock(&self.fingerprint) = Some(fp);
                    *node = Some(Arc::new(n));
                }
                Err(e) => return Err(format!("no IDN Node on this machine ({e})")),
            }
        }
        let r = f(node.as_deref().expect("connected"));
        if r.is_err() {
            *node = None;
            *lock(&self.tried) = None;
        }
        r.map_err(|e| format!("this machine's IDN Node: {e}"))
    }
}

impl Nodes for IdnNodes {
    fn own(&self) -> Option<String> {
        if let Some(fp) = lock(&self.fingerprint).clone() {
            return Some(fp);
        }
        if let Some(fp) = self
            .machine
            .as_ref()
            .and_then(|m| m.enrollment())
            .map(|e| e.fingerprint())
        {
            *lock(&self.fingerprint) = Some(fp.clone());
            return Some(fp);
        }
        self.with(|_| Ok(())).ok()?;
        lock(&self.fingerprint).clone()
    }

    fn source_name(&self, name: &str) -> String {
        format!("{} ({name})", idn_open_protocol::discovery::hostname())
    }

    fn apply(
        &self,
        site: &Site,
        machine: &str,
        settings: Map<String, Value>,
    ) -> Result<(), String> {
        site.apply_node_settings(machine, settings)
            .map(|_| ())
            .map_err(|e| e.message)
    }

    fn report(&self, site: &Site, machine: &str) -> Option<Element> {
        site.node_report(machine)
    }

    fn status(&self) -> protocol::IdnNodeStatus {
        let Some(m) = &self.machine else {
            return protocol::IdnNodeStatus {
                reason: Some("no IDN Node is used on this server".into()),
                ..Default::default()
            };
        };
        let mode = match m.mode() {
            Mode::Hosted => protocol::IdnNodeMode::Hosted,
            Mode::Client => protocol::IdnNodeMode::Client,
            Mode::Unavailable => protocol::IdnNodeMode::Unavailable,
        };
        // Not held across the Node's calls below.
        let fingerprint = lock(&self.fingerprint).clone();
        protocol::IdnNodeStatus {
            mode,
            reason: m.reason(),
            client_only: m.hosting() == Hosting::ClientOnly,
            fingerprint: fingerprint.or_else(|| m.enrollment().map(|e| e.fingerprint())),
            site_address: m.site_address().map(|a| a.to_string()),
            site_state: m.site_status().map(|s| s.state),
            clock_locked: m.clock().map(|c| c.usable()),
            admission_problem: None,
        }
    }

    fn hosting_failed(&self) -> Option<String> {
        self.machine.as_ref()?.hosting_failed()
    }

    fn join_own_site(&self, site: &Site, code: &str) -> Result<(), String> {
        let Some(m) = &self.machine else {
            return Err("no IDN Node is used on this server".into());
        };
        let Some(h) = site.handle() else {
            return Err("the site's Site Manager isn't running".into());
        };
        let Some(st) = m.site_status() else {
            // Says why: a client of another program's Node, or none.
            return m.join_with_code(code);
        };
        let ca = h.authority().ca_fingerprint();
        if let Some(server) = own_site_address(
            st.server.as_deref(),
            &m.sites_found(),
            &ca,
            h.discovery_port(),
        )? {
            m.set_site(Some(&server))?;
        }
        m.join_with_code(code)
    }

    fn doctor_node(&self) -> Option<Arc<Node>> {
        self.with(|_| Ok(())).ok()?;
        lock(&self.node).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesper_idn_host::SiteInfo;

    fn found(addr: [u8; 4], port: u16, ca: &str) -> SiteInfo {
        SiteInfo {
            name: "SITE".into(),
            addr: addr.into(),
            port,
            ca: ca.into(),
        }
    }

    /// The hosted Node is pointed at this server's site only when it has no site address;
    /// one already set to this site is kept, and one set to another site is left alone.
    #[test]
    fn the_own_node_joins_only_this_servers_site() {
        let ours = found([192, 0, 2, 10], 5959, "ca-ours");
        let other = found([192, 0, 2, 20], 5959, "ca-other");
        let both = [other.clone(), ours.clone()];
        // None set: this site as found, else this machine at the site's port.
        assert_eq!(
            own_site_address(None, &both, "ca-ours", 5959),
            Ok(Some("192.0.2.10:5959".into()))
        );
        assert_eq!(
            own_site_address(Some(" "), std::slice::from_ref(&other), "ca-ours", 5959),
            Ok(Some("127.0.0.1:5959".into()))
        );
        // Set to this site: kept.
        for s in [
            "192.0.2.10:5959",
            "127.0.0.1:5959",
            "localhost",
            "[::1]:5959",
            "127.0.0.1",
            "::1",
        ] {
            assert_eq!(
                own_site_address(Some(s), &both, "ca-ours", 5959),
                Ok(None),
                "{s}"
            );
        }
        // Set elsewhere: refused, never moved.
        for s in [
            "192.0.2.20:5959",
            "192.0.2.20",
            "127.0.0.1:6000",
            "site.example",
        ] {
            let e = own_site_address(Some(s), &both, "ca-ours", 5959).unwrap_err();
            assert!(
                e.contains(s) && e.contains("not this server's site"),
                "{s}: {e}"
            );
        }
    }
}

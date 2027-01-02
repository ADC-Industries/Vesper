//! The IDN Nodes Mosaic works with (`docs/MOSAIC-PLAN.md`), behind one trait so tests can stand
//! in for them:
//!
//! - **This machine's own Node** ([`Nodes::own`]): the one the server hosts, in its node
//!   program ([`crate::programs`]) or in this process, or the one already running on the
//!   machine it is a client of ([`vesper_idn_host`], `docs/MOSAIC-DISPLAY-PLAN.md` §6a). Its fingerprint says which Node is this Vesper's (the
//!   hosted Node's enrollment, else the connection's `enrollment().fingerprint()`, as the IDN
//!   maintainers advised), so that machine is never offered as a display box; on the site's
//!   server its routers carry Mosaic's channels ([`Nodes::source_name`]; the Node's
//!   `routers.list` setting, which the Node runs in its own process).
//! - **Node settings and reports by fingerprint** ([`Nodes::apply`], [`Nodes::report`]) through
//!   the Site Manager this server hosts (`SiteCommand::Apply`, run as the server): the
//!   channels' routers on this server's own Node.
//! - **The site's displays without a Launcher** ([`Nodes::ask_display`]): Android displays, asked
//!   and told what to show over their own link.
//!
//! Blocking: call from `spawn_blocking` or a thread of its own.

use crate::lock;
use crate::programs::{NodeState, OwnNode};
use crate::site::Site;
use crate::site::remote::{DisplayAsk, MachineAskError};
use idn_open_protocol::node::Node;
use idn_open_protocol::node::folders::OwnFolder;
use idn_open_protocol::xml::Element;
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_idn_host::{Hosting, MachineNode};

/// The name this server connects to its Node with (the Node's panel shows it).
pub const APP_NAME: &str = "Vesper";
/// A Node not there is looked for again after this.
const RETRY: Duration = Duration::from_secs(30);

/// A stream the site opened to a link service of this machine's Node, wherever that is hosted.
pub struct LinkIncoming {
    /// The machine that opened it (fingerprint, name), for one relayed by the site's server.
    pub from: Option<(String, String)>,
    /// The bytes both ways.
    pub stream: Box<dyn vesper_codex::link_stream::LinkDuplex>,
}

impl From<vesper_idn_host::LinkIncoming> for LinkIncoming {
    fn from(i: vesper_idn_host::LinkIncoming) -> LinkIncoming {
        LinkIncoming {
            from: i.from_machine(),
            stream: Box::new(i.stream),
        }
    }
}

/// What takes the streams the site opens to a link service of this machine's Node
/// ([`Nodes::serve_link`]): called once per stream, on a runtime (spawn anything long).
pub type LinkService = Arc<dyn Fn(LinkIncoming) + Send + Sync>;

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
    /// One request to the display API of `machine`, a display of the site with IDN's display
    /// library (an Android display), through the Site Manager ([`Site::ask_display`]): its
    /// answer's status and body. Blocking.
    fn ask_display(
        &self,
        site: &Site,
        machine: &str,
        ask: DisplayAsk<'_>,
    ) -> Result<(u16, Vec<u8>), MachineAskError> {
        site.ask_display(machine, ask)
    }
    /// The connection to this machine's Node, for IDN's doctor to ask instead of opening its
    /// own (`doctor::Options::node`; `None`: no Node here, or not reached).
    fn doctor_node(&self) -> Option<Arc<Node>> {
        None
    }
    /// Whether this machine is to have a Node, running now or not (`false`: none is used here,
    /// `IDN_NODE=off`): what is sent with its encryption waits for it, never goes out without.
    fn awaited(&self) -> bool {
        false
    }
    /// What is wrong on this machine now, by the Node this server hosts ([`OwnNode::faults`]).
    /// Blocking.
    fn faults(&self) -> Vec<vesper_idn_host::Fault> {
        Vec::new()
    }
    /// The Node this server hosts, for the site's Site Manager beside it
    /// (`host::Config::host`): its device key (SPKI, hex) and its own name (empty when it
    /// can't be read now). `None`: no Node hosted here (none, or a client of another
    /// program's).
    fn host_identity(&self) -> Option<(String, String)> {
        None
    }
    /// Tells this machine's own Node, the one this server hosts, which Site Manager this
    /// server runs beside it (`sm`: its folder and its Discovery Server's address; `None`: it
    /// stopped), after each start of that Site Manager with the Node as its host
    /// ([`Nodes::host_identity`]; IDN's `set_own_site_manager`): the Node is then in the site
    /// with no join code or approval. `Err`: no Node hosted here.
    fn own_site_manager(&self, _sm: Option<(&std::path::Path, &str)>) -> Result<(), String> {
        Err("no IDN Node of this server's own".into())
    }
    /// This machine's own Node, the one this server hosts, joins its site's link with
    /// enrolment token `token` (`docs/REMOTE-ACCESS-PLAN.md`, L3b: the site's server hands it
    /// over while the Node isn't on the link). Blocks until the site answered.
    fn enrol_link(&self, _token: &str) -> Result<(), String> {
        Err("no IDN Node of this server's own to link".into())
    }
    /// Offers link service `name` from this machine's own Node (the one this server hosts) to
    /// the site, its side sent in `class` (L3b: `vesper.codex` on a show box). `Err`: no Node
    /// hosted here, or its link not started yet.
    fn serve_link(
        &self,
        _name: &'static str,
        _class: vesper_idn_host::StreamClass,
        _handler: LinkService,
    ) -> Result<(), String> {
        Err("no IDN Node of this server's own".into())
    }
    /// The site's media library over this machine's own Node's link (the one this server
    /// hosts; `LinkHandle::library`): a show box off site. Blocking.
    fn link_library(&self, _timeout: Duration) -> std::io::Result<idn_library::Library> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no IDN Node of this server's own",
        ))
    }
    /// Serves `library` to the site over this machine's own Node's link
    /// (`LinkHandle::serve_library`): a box showing its own Codex whose library the site
    /// offers over its link. Blocking.
    fn serve_library_on_link(
        &self,
        _library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no IDN Node of this server's own",
        ))
    }
    /// Opens a stream to the site's Codex ([`protocol::LINK_CODEX_SERVICE`]) over this
    /// machine's own Node's link, in bulk or as a normal call (a show box off site).
    fn open_codex_stream(&self, _bulk: bool) -> vesper_codex::link_stream::LinkOpening {
        Box::pin(async { Err(no_own_link()) })
    }
    /// Tells this machine's Node the folder of the Codex's encrypted exports, for the site's
    /// cloud backup (job [`vesper_codex::export::schedule::CLOUD_JOB`]). The Node keeps it.
    /// Blocking.
    fn tell_exports(&self, _folder: &std::path::Path) -> Result<(), String> {
        Err("no IDN Node is used on this server".into())
    }
    /// Why this server has no Node though it should host one (starting it failed, or the Node
    /// it used went away; `None`: one is in use, or none is wanted). Doesn't connect.
    fn hosting_failed(&self) -> Option<String> {
        None
    }
    /// Hands the join code `code`, which the site's server issued for it, to this machine's
    /// own Node, the one this server hosts, so it joins this server's site (`site`), on a site
    /// whose join mode needs a code ([`Site::admit_own_node`], which only asks while the site
    /// doesn't count the Node as a device, or lists it as removed). A Node in another site
    /// joins this one and keeps that one remembered. One that still remembers this site as
    /// joined isn't switched: the site removed it, so that membership is revoked
    /// ([`OwnSiteStep::Revoked`]); the server forgets it and joins with the code
    /// ([`forget_revoked`]). Refused (with why) when the Node isn't hosted here.
    fn join_own_site(&self, site: &Site, code: &str) -> Result<(), String> {
        let _ = (site, code);
        Err("this server doesn't host the machine's IDN Node".into())
    }
    /// Switches this machine's own hosted Node back to this server's site (`site`) when it is
    /// still a device there but another site it remembers is active ([`switch_back_slot`]);
    /// asked each round only while the site lists the Node as a device, not removed. Nothing
    /// to do otherwise (or when the Node isn't hosted here).
    fn own_site_back(&self, site: &Site) {
        let _ = site;
    }
    /// The machine's IDN Node as this server has it (`SiteStatus.idnNode`; doesn't connect).
    fn status(&self) -> protocol::IdnNodeStatus {
        protocol::IdnNodeStatus {
            reason: Some("this server doesn't use the machine's IDN Node".into()),
            ..Default::default()
        }
    }
}

/// How the Vesper server opens the machine's IDN Node (`data_dir`: its data folder; `hosting`:
/// its setting): a Node hosted here is carried by Vesper (`vesper_idn_host::Carrier`: the
/// release product `vesper`, this version, Vesper's release key; a release the Site Manager
/// offers is refused, Vesper's own updater installs updates), and never switches sites by
/// itself: a server's outputs and screens mustn't move to another remembered site
/// mid-service when its own is out of reach for a while. A Node another program runs has its
/// auto-switch held back while the server is connected (`vesper_idn_host::HOLD_REASON`).
pub fn host_options(data_dir: PathBuf, hosting: Hosting) -> vesper_idn_host::Options {
    vesper_idn_host::Options {
        data_dir,
        hosting,
        product: Some(APP_NAME.into()),
        carrier: Some(vesper_idn_host::Carrier::vesper(
            protocol::PRODUCT_ID,
            crate::VERSION,
        )),
        auto_switch: None,
        // The machine's one link, offered to the machine's other programs (the Launcher).
        link_api: Some(vesper_idn_host::LINK_API),
        endpoint: None,
    }
    .never_auto_switch()
}

/// Where this machine's hosted Node should look for this server's own site before it joins
/// with a code ([`Nodes::join_own_site`]): `None` when its site address already is this
/// site's (`server`: the Node's, `HOST[:PORT]`); else `Some(address)`: this site as site
/// search found it (its CA `ca`), else this machine at the site's discovery port. A Node set
/// to another site joins this one and keeps the other remembered (IDN's remembered sites, since
/// v0.3.8-Beta27): nothing is forgotten.
pub fn own_site_address(
    server: Option<&str>,
    found: &[vesper_idn_host::SiteInfo],
    ca: &str,
    port: u16,
) -> Option<String> {
    let ours = found.iter().find(|f| f.ca == ca);
    let address = || {
        ours.map(|f| f.server())
            .unwrap_or_else(|| format!("127.0.0.1:{port}"))
    };
    let Some(server) = server.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(address());
    };
    if ours.is_some_and(|f| f.server() == server) {
        return None;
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
        return None;
    }
    Some(address())
}

/// What the hosted Node does to be in this server's own site (id `site_id`), given the sites
/// it remembers, when the site doesn't count it as a device ([`Nodes::join_own_site`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnSiteStep {
    /// In it and active already: nothing to do (the code isn't sent).
    InIt,
    /// It remembers this site as joined (not revoked as far as it knows) though the site
    /// doesn't list it (removed in Vesper Site Manager ▸ Devices): that membership is revoked, and the Node
    /// only learns so for its active site. Never switched to (a switch would leave the site
    /// it is in for one that refuses its certificate); the server forgets it (`slot`, never
    /// the active one: [`forget_revoked`]) and joins with a code.
    Revoked(String),
    /// A join with the code.
    Join,
}

/// [`OwnSiteStep`] for the remembered `sites` (`enrolled`: the membership now is `enrolled`).
pub fn own_site_step(
    sites: &[vesper_idn_host::RememberedSite],
    site_id: &str,
    enrolled: bool,
) -> OwnSiteStep {
    let Some(r) = sites
        .iter()
        .find(|r| !site_id.is_empty() && r.id == site_id && r.joined && !r.revoked)
    else {
        return OwnSiteStep::Join;
    };
    if r.active {
        if enrolled {
            OwnSiteStep::InIt
        } else {
            // Active but not enrolled now (a join still waiting): the code is still needed.
            OwnSiteStep::Join
        }
    } else {
        OwnSiteStep::Revoked(r.slot.clone())
    }
}

/// Forgets the hosted Node's revoked membership of this server's own site (`slot`, never the
/// active one: [`OwnSiteStep::Revoked`]) through `forget` (`MachineNode::forget_site`), so
/// the join with a code that follows gets the Node in again (the site removed the server's
/// own machine; nobody else would forget it for the server). `Err`: why it couldn't, the
/// join not tried.
pub fn forget_revoked(
    slot: &str,
    forget: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    match forget(slot) {
        Ok(()) => {
            tracing::info!(
                slot = %slot,
                "site: the hosted IDN Node forgot its revoked membership of this server's site \
                 (removed in Vesper Site Manager ▸ Devices); it joins again with a code"
            );
            Ok(())
        }
        Err(e) => Err(format!(
            "it remembers this site ({slot}) as joined, but the site no longer lists it \
             (removed in Vesper Site Manager ▸ Devices), so that membership is revoked; the server couldn't \
             forget it to join again: {e}"
        )),
    }
}

/// The slot of this server's site (id `site_id`) to switch the hosted Node back to, while the
/// site still lists the Node as a device ([`Nodes::own_site_back`]): remembered, joined, not
/// revoked and not active (another site is). `None`: nothing to switch.
pub fn switch_back_slot(
    sites: &[vesper_idn_host::RememberedSite],
    site_id: &str,
) -> Option<String> {
    sites
        .iter()
        .find(|r| !site_id.is_empty() && r.id == site_id && r.joined && !r.revoked && !r.active)
        .map(|r| r.slot.clone())
}

/// The real ones: the Site Manager, and this machine's IDN Node (when the server uses it).
#[derive(Debug)]
pub struct IdnNodes {
    machine: Option<Arc<dyn OwnNode>>,
    node: Mutex<Option<Arc<Node>>>,
    /// When it was last tried, and at which of the Node's starts ([`OwnNode::starts`]).
    tried: Mutex<Option<(Instant, u64)>>,
    fingerprint: Mutex<Option<String>>,
    /// When the hosted Node was last switched back to this server's site (one try per
    /// [`RETRY`]: a switch the Node refuses, such as away from a site that locked it, isn't
    /// asked again each round).
    switched_back: Mutex<Option<Instant>>,
}

/// This server's own Node runs no link here.
pub(crate) fn no_own_link() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "this server's IDN Node runs no link here (it isn't hosted by this server)",
    )
}

impl IdnNodes {
    /// Without this machine's IDN Node (`local: false`: a server that must not touch the
    /// machine's Node, such as a test's). `local: true` connects to a Node already running
    /// (never hosts one): [`IdnNodes::hosting`] is the server's.
    pub fn new(local: bool) -> Self {
        let machine = local.then(|| {
            let m = Arc::new(MachineNode::open(host_options(
                PathBuf::new(),
                Hosting::ClientOnly,
            )));
            // Its auto-switch held while connected, again after the Node restarts.
            MachineNode::keep_every(&m, std::time::Duration::from_secs(1));
            m as Arc<dyn OwnNode>
        });
        Self::with_machine(machine)
    }

    /// With the machine's Node as the server opened it (hosted here, in the node program, or a
    /// client of one running).
    pub fn hosting(machine: Arc<dyn OwnNode>) -> Self {
        Self::with_machine(Some(machine))
    }

    fn with_machine(machine: Option<Arc<dyn OwnNode>>) -> Self {
        IdnNodes {
            machine,
            node: Mutex::new(None),
            tried: Mutex::new(None),
            fingerprint: Mutex::new(None),
            switched_back: Mutex::new(None),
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
            let starts = machine.starts();
            if tried.is_some_and(|(t, n)| t.elapsed() < RETRY && n == starts) {
                return Err("no IDN Node on this machine".into());
            }
            *tried = Some((Instant::now(), starts));
            match machine.connect() {
                Ok(n) => {
                    // The hosted Node's own membership when it has one (the same machine).
                    let fp =
                        (machine.now().fingerprint).unwrap_or_else(|| n.enrollment().fingerprint());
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
        if let Some(fp) = self.machine.as_ref().and_then(|m| m.now().fingerprint) {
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
        let NodeState {
            mode,
            reason,
            client_only,
            fingerprint: hosted,
            site_address,
            site,
            clock_locked,
            sites,
            site_notice,
            ..
        } = m.now();
        // Not held across the Node's calls.
        let fingerprint = lock(&self.fingerprint).clone();
        protocol::IdnNodeStatus {
            mode,
            reason,
            client_only,
            fingerprint: fingerprint.or(hosted),
            site_address,
            site_state: site.map(|s| s.state),
            clock_locked,
            admission_problem: None,
            sites: sites.iter().map(vesper_idn_host::site_to_wire).collect(),
            site_notice,
        }
    }

    fn tell_exports(&self, folder: &std::path::Path) -> Result<(), String> {
        let told = OwnFolder {
            name: vesper_codex::export::schedule::CLOUD_JOB.into(),
            path: folder.to_path_buf(),
            leave_out: Vec::new(),
        };
        // A refusal (not allowed yet) is no broken connection: the others keep theirs.
        self.with(|n| Ok(n.tell_folders(std::slice::from_ref(&told))))?
            .map_err(|e| e.to_string())
    }

    fn hosting_failed(&self) -> Option<String> {
        self.machine.as_ref()?.now().hosting_failed
    }

    fn link_library(&self, timeout: Duration) -> std::io::Result<idn_library::Library> {
        self.machine
            .as_ref()
            .ok_or_else(no_own_link)?
            .library(timeout)
    }

    fn open_codex_stream(&self, bulk: bool) -> vesper_codex::link_stream::LinkOpening {
        let Some(m) = &self.machine else {
            return Box::pin(async { Err(no_own_link()) });
        };
        let class = if bulk {
            vesper_idn_host::StreamClass::Bulk
        } else {
            vesper_idn_host::StreamClass::Normal
        };
        m.open_stream(protocol::LINK_CODEX_SERVICE, class)
    }

    fn serve_library_on_link(
        &self,
        library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        self.machine
            .as_ref()
            .ok_or_else(no_own_link)?
            .serve_library(library)
    }

    fn serve_link(
        &self,
        name: &'static str,
        class: vesper_idn_host::StreamClass,
        handler: LinkService,
    ) -> Result<(), String> {
        self.machine
            .as_ref()
            .ok_or("no IDN Node is used on this server")?
            .serve(name, class, handler)
            .map_err(|e| e.to_string())
    }

    fn enrol_link(&self, token: &str) -> Result<(), String> {
        self.machine
            .as_ref()
            .ok_or_else(|| no_own_link().to_string())?
            .enrol(token)
    }

    fn own_site_manager(&self, sm: Option<(&std::path::Path, &str)>) -> Result<(), String> {
        self.machine
            .as_ref()
            .ok_or("no IDN Node is used on this server")?
            .set_own_site_manager(sm)
    }

    fn join_own_site(&self, site: &Site, code: &str) -> Result<(), String> {
        let Some(m) = &self.machine else {
            return Err("no IDN Node is used on this server".into());
        };
        let Some(h) = site.handle() else {
            return Err("the site's Site Manager isn't running".into());
        };
        let now = m.fresh();
        let Some(st) = now.site else {
            // Says why: a client of another program's Node, or none.
            return m.join_with_code(code);
        };
        let site_id = h.authority().site_id();
        match own_site_step(&now.sites, &site_id, st.state == "enrolled") {
            OwnSiteStep::InIt => return Ok(()),
            OwnSiteStep::Revoked(slot) => forget_revoked(&slot, |s| m.forget_site(s))?,
            OwnSiteStep::Join => {}
        }
        let ca = h.authority().ca_fingerprint();
        if let Some(server) = own_site_address(
            st.server.as_deref(),
            &now.sites_found,
            &ca,
            h.discovery_port(),
        ) {
            // Set to another site: this one is joined, that one stays remembered.
            m.set_site(Some(&server))?;
        }
        m.join_with_code(code)
    }

    fn own_site_back(&self, site: &Site) {
        let Some(m) = &self.machine else { return };
        let Some(h) = site.handle() else { return };
        let now = m.now();
        if now.site.is_none() {
            // Not hosted here: another program's Node is switched there.
            return;
        }
        let Some(slot) = switch_back_slot(&now.sites, &h.authority().site_id()) else {
            return;
        };
        {
            let mut at = lock(&self.switched_back);
            if at.is_some_and(|t| t.elapsed() < RETRY) {
                return;
            }
            *at = Some(Instant::now());
        }
        match m.switch_site(&slot) {
            Ok(()) => tracing::info!(
                slot = %slot,
                "site: the hosted IDN Node switches back to this server's site (another site it remembers was active)"
            ),
            Err(e) => tracing::warn!(
                slot = %slot,
                "site: the hosted IDN Node didn't switch back to this server's site: {e}"
            ),
        }
    }

    fn doctor_node(&self) -> Option<Arc<Node>> {
        self.with(|_| Ok(())).ok()?;
        lock(&self.node).clone()
    }

    fn awaited(&self) -> bool {
        self.machine.as_ref().is_some_and(|m| m.awaited())
    }

    fn faults(&self) -> Vec<vesper_idn_host::Fault> {
        self.machine
            .as_ref()
            .map(|m| m.faults())
            .unwrap_or_default()
    }

    fn host_identity(&self) -> Option<(String, String)> {
        let spki = self.machine.as_ref()?.now().host_spki?;
        let name = self
            .with(|n| Ok(n.device_name().to_string()))
            .unwrap_or_default();
        Some((spki, name))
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

    /// The hosted Node is pointed at this server's site unless it is set to it already; one set
    /// to another site joins this one (that one stays remembered by the Node).
    #[test]
    fn the_own_node_joins_this_servers_site() {
        let ours = found([192, 0, 2, 10], 5959, "ca-ours");
        let other = found([192, 0, 2, 20], 5959, "ca-other");
        let both = [other.clone(), ours.clone()];
        // None set: this site as found, else this machine at the site's port.
        assert_eq!(
            own_site_address(None, &both, "ca-ours", 5959),
            Some("192.0.2.10:5959".into())
        );
        assert_eq!(
            own_site_address(Some(" "), std::slice::from_ref(&other), "ca-ours", 5959),
            Some("127.0.0.1:5959".into())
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
                None,
                "{s}"
            );
        }
        // Set elsewhere: this site is joined (the other stays remembered).
        for s in [
            "192.0.2.20:5959",
            "192.0.2.20",
            "127.0.0.1:6000",
            "site.example",
        ] {
            assert_eq!(
                own_site_address(Some(s), &both, "ca-ours", 5959),
                Some("192.0.2.10:5959".into()),
                "{s}"
            );
        }
        assert_eq!(
            own_site_address(Some("site.example"), &[other], "ca-ours", 5959),
            Some("127.0.0.1:5959".into())
        );
    }

    fn remembered(slot: &str, id: &str, active: bool) -> vesper_idn_host::RememberedSite {
        vesper_idn_host::RememberedSite {
            slot: slot.into(),
            id: id.into(),
            name: format!("Site {slot}"),
            server: "192.0.2.10:5959".into(),
            last_address: None,
            active,
            found: true,
            locked: false,
            revoked: false,
            damaged: false,
            joined: true,
            last_active: 0,
            via: vesper_idn_host::SiteVia::Lan,
            link: None,
        }
    }

    /// While the site doesn't list the Node: one that remembers this site as joined isn't
    /// switched to (the site removed it: that membership is revoked, R12 B1-1); one in it
    /// already does nothing; otherwise the code is used.
    #[test]
    fn the_own_node_never_switches_into_a_site_that_removed_it() {
        let ours = "00112233aabbccdd";
        let other = remembered("site-1", "ffeeddccbbaa9988", true);
        let back = [other.clone(), remembered("site-2", ours, false)];
        assert_eq!(
            own_site_step(&back, ours, true),
            OwnSiteStep::Revoked("site-2".into())
        );
        let here = [remembered("site-2", ours, true)];
        assert_eq!(own_site_step(&here, ours, true), OwnSiteStep::InIt);
        assert_eq!(own_site_step(&here, ours, false), OwnSiteStep::Join);
        let mut revoked = remembered("site-2", ours, false);
        revoked.revoked = true;
        assert_eq!(
            own_site_step(&[other.clone(), revoked], ours, true),
            OwnSiteStep::Join
        );
        assert_eq!(own_site_step(&[other], ours, true), OwnSiteStep::Join);
        assert_eq!(own_site_step(&[], "", false), OwnSiteStep::Join);
    }

    /// A revoked membership of the server's own site is forgotten by its slot, then joined
    /// with the code; when the Node refuses to forget it, the error says why (and no IDN
    /// command: the Node is hosted here).
    #[test]
    fn the_own_nodes_revoked_membership_is_forgotten_before_the_join() {
        let mut asked = Vec::new();
        forget_revoked("site-2", |s| {
            asked.push(s.to_string());
            Ok(())
        })
        .unwrap();
        assert_eq!(asked, ["site-2"]);
        let e = forget_revoked("site-2", |_| Err("site-2 is the active site".into())).unwrap_err();
        assert!(
            e.contains("site-2") && e.contains("couldn't forget") && e.ends_with("active site"),
            "{e}"
        );
        assert!(!e.contains("idn-node"), "{e}");
    }

    /// While the site lists the Node as a device: switched back to this site when another one
    /// it remembers is active; not when it is active here, waits to join, or knows it revoked.
    #[test]
    fn the_own_node_still_in_this_site_is_switched_back() {
        let ours = "00112233aabbccdd";
        let other = remembered("site-1", "ffeeddccbbaa9988", true);
        assert_eq!(
            switch_back_slot(&[other.clone(), remembered("site-2", ours, false)], ours),
            Some("site-2".into())
        );
        assert_eq!(
            switch_back_slot(&[remembered("site-2", ours, true)], ours),
            None
        );
        let mut revoked = remembered("site-2", ours, false);
        revoked.revoked = true;
        assert_eq!(switch_back_slot(&[other.clone(), revoked], ours), None);
        let mut waiting = remembered("site-2", ours, false);
        waiting.joined = false;
        assert_eq!(switch_back_slot(&[other.clone(), waiting], ours), None);
        assert_eq!(switch_back_slot(&[other], ours), None);
        assert_eq!(
            switch_back_slot(&[remembered("site-2", "", false)], ""),
            None
        );
    }
}

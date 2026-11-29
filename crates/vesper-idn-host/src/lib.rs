//! The machine's IDN Node for a Vesper program (`docs/MOSAIC-DISPLAY-PLAN.md` §6a).
//!
//! No machine installs the IDN Node as a separate program: the Vesper server (and later Vesper
//! Mosaic Display) hosts it in its own process through IDN's hosting API (`idn_node::host`,
//! [`Config::hosted`]). One machine has one Node, so [`MachineNode::open`] decides:
//!
//! 1. `IDN_NODE=off`: none ([`Mode::Unavailable`]); IDN programs here run without a Node.
//! 2. A Node already answers ([`host::running_node`]: one installed by hand, an earlier
//!    Launcher's, another Vesper program's): this program is its client ([`Mode::Client`]). A
//!    Vesper program never stops an installed `idn-node` service.
//! 3. Hosting turned off ([`Hosting::ClientOnly`], for machines whose admin keeps an installed
//!    Node): none until one runs ([`Mode::Unavailable`]; [`MachineNode::connect`] looks again).
//! 4. Otherwise it starts the Node here ([`Mode::Hosted`]), with its state in the program's
//!    data folder (`<data>/idn-node`): on the machine's endpoint first (the service's place,
//!    so every IDN program on the machine finds it; on Linux `/run/idn-node`, which the
//!    packages' tmpfiles.d makes for group `idn`), else a user's (a program run by hand). A refusal
//!    [`host::already_running`] recognises (another Node took the endpoint meanwhile) makes it
//!    that Node's client.
//!
//! A hosted Node is shown in the Site Manager as managed by [`Options::product`]. Only a hosted
//! Node's membership is this program's to change: [`MachineNode::set_site`],
//! [`MachineNode::join_with_code`], [`MachineNode::leave_site`]; its site tokens are checked
//! with [`MachineNode::token_check`], which follows the membership. A client says why not
//! ([`NOT_HOSTED`]).
//!
//! The decision runs over [`Backend`], so tests stand in for IDN ([`decide`]).
//!
//! Blocking: call from `spawn_blocking` or a thread of its own.

/// The membership and site types a [`HostedNode`] speaks (re-exported, so programs need no
/// `idn-node` of their own).
pub use idn_node::host::SiteStatus;
use idn_node::host::{self, Config, Handle, Place};
pub use idn_open_protocol::discovery::site::SiteInfo;
use idn_open_protocol::node::Node;
use idn_open_protocol::node::clock::ClockInfo;
use idn_open_protocol::trust::Enrollment;
use idn_open_protocol::web::TokenCheck;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The Node's state folder inside a program's data folder.
pub const STATE_DIR: &str = "idn-node";

/// Whether a Vesper program may host the machine's Node (a setting; default [`Hosting::Host`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hosting {
    /// Hosts the Node when none runs on the machine.
    #[default]
    Host,
    /// Never hosts: a client of a Node already running (an installed one the admin keeps).
    ClientOnly,
}

impl Hosting {
    /// As on the command line (`host`, `client-only`).
    pub fn as_str(self) -> &'static str {
        match self {
            Hosting::Host => "host",
            Hosting::ClientOnly => "client-only",
        }
    }
}

impl std::str::FromStr for Hosting {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "host" => Ok(Hosting::Host),
            "client-only" | "client" => Ok(Hosting::ClientOnly),
            _ => Err(format!("`{s}`: expected `host` or `client-only`")),
        }
    }
}

/// How this program has the machine's Node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Running in this process.
    Hosted,
    /// Another one runs on the machine: this program is its client.
    Client,
    /// None (the reason says why).
    Unavailable,
}

impl Mode {
    /// `hosted`, `client`, `unavailable`.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Hosted => "hosted",
            Mode::Client => "client",
            Mode::Unavailable => "unavailable",
        }
    }
}

/// Which place [`Backend::start`] tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceKind {
    /// The machine's endpoint (the service's, group-shared on Unix).
    Machine,
    /// The user's endpoint (a program run by hand).
    User,
}

/// What [`decide`] needs of IDN (the real one: [`Idn`]).
pub trait Backend {
    /// A Node running in this process.
    type Handle: HostedNode;
    /// `IDN_NODE=off`: programs here keep standalone.
    fn node_off(&self) -> bool;
    /// The endpoint of a Node answering on this machine now.
    fn running_node(&self) -> Option<String>;
    /// Starts the Node in this process at `place`, its state in `state`.
    fn start(&self, place: PlaceKind, state: &Path) -> io::Result<Self::Handle>;
    /// Whether `e` from [`Backend::start`] means another Node already answers there.
    fn already_running(&self, e: &io::Error) -> bool;
}

/// What [`decide`] came to.
#[derive(Debug)]
pub enum Outcome<H> {
    /// Started here.
    Hosted(H),
    /// A client of the Node at this endpoint.
    Client(String),
    /// None, and why.
    Unavailable(String),
}

/// Why there is no Node with `IDN_NODE=off`.
const OFF: &str = "IDN_NODE=off: IDN programs on this machine run without an IDN Node";
/// Why a client can't change the machine's membership.
pub const NOT_HOSTED: &str = "the machine's IDN Node runs in another program: its site \
    membership is changed there (or with `idn-node`), not through this program";
/// Why there is no Node with hosting off.
const CLIENT_ONLY: &str =
    "hosting the IDN Node is off on this machine (client only) and no IDN Node runs here";

/// The decision ([module docs](crate)): with `hosting`, the Node's state in `state`.
pub fn decide<B: Backend>(b: &B, hosting: Hosting, state: &Path) -> Outcome<B::Handle> {
    if b.node_off() {
        return Outcome::Unavailable(OFF.into());
    }
    if let Some(ep) = b.running_node() {
        return Outcome::Client(ep);
    }
    if hosting == Hosting::ClientOnly {
        return Outcome::Unavailable(CLIENT_ONLY.into());
    }
    let mut first: Option<io::Error> = None;
    for place in [PlaceKind::Machine, PlaceKind::User] {
        match b.start(place, state) {
            Ok(h) => return Outcome::Hosted(h),
            Err(e) if b.already_running(&e) => {
                // Another Node took the endpoint since we looked: use it, never a second.
                return match b.running_node() {
                    Some(ep) => Outcome::Client(ep),
                    None => Outcome::Unavailable(format!(
                        "another IDN Node holds this machine's endpoint but doesn't answer ({e})"
                    )),
                };
            }
            Err(e) => {
                tracing::debug!("idn-node: not hosted at the {place:?} place: {e}");
                first.get_or_insert(e);
            }
        }
    }
    Outcome::Unavailable(format!(
        "the IDN Node couldn't start in this program ({})",
        first.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// The real [`Backend`]: `idn_node::host`, the host product's name given to the Node
/// ([`Config::product`]: the Site Manager shows the Node as managed by it).
#[derive(Clone, Debug, Default)]
pub struct Idn {
    /// The host product's name (`None`: "the program hosting this Node").
    pub product: Option<String>,
}

impl Backend for Idn {
    type Handle = Handle;

    fn node_off(&self) -> bool {
        std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off"))
    }

    fn running_node(&self) -> Option<String> {
        host::running_node()
    }

    fn start(&self, place: PlaceKind, state: &Path) -> io::Result<Handle> {
        std::fs::create_dir_all(state)?;
        let place = match place {
            PlaceKind::Machine => Place {
                state: state.to_path_buf(),
                ..Place::system()
            },
            PlaceKind::User => Place::user(Some(state.to_path_buf()), None)?,
        };
        let mut cfg = Config::hosted(place);
        cfg.product = self.product.clone();
        host::start(cfg)
    }

    fn already_running(&self, e: &io::Error) -> bool {
        host::already_running(e)
    }
}

/// How a program opens the machine's Node.
#[derive(Clone, Debug)]
pub struct Options {
    /// The program's data folder: the Node's state goes to `<data>/idn-node` when hosted.
    pub data_dir: PathBuf,
    /// The hosting setting.
    pub hosting: Hosting,
    /// The product's name the Site Manager shows as who updates a Node hosted here
    /// (`Vesper`, `Vesper Mosaic Display`; `None`: IDN's words for "the host program").
    pub product: Option<String>,
}

impl Options {
    /// Hosting allowed, the state under `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Options {
            data_dir: data_dir.into(),
            hosting: Hosting::Host,
            product: None,
        }
    }

    /// As this, the Node hosted here shown as managed by `product`.
    pub fn product(mut self, product: &str) -> Self {
        self.product = Some(product.to_owned());
        self
    }

    fn state(&self) -> PathBuf {
        self.data_dir.join(STATE_DIR)
    }
}

enum Inner<H> {
    Hosted(H),
    Client(String),
    Unavailable(String),
    Stopped,
}

/// The machine's Node as this program has it ([`MachineNode::open`]). Stop it with
/// [`MachineNode::stop`] at shutdown (dropping it stops a hosted Node too).
pub struct MachineNode<B: Backend = Idn> {
    backend: B,
    opts: Options,
    inner: Mutex<Inner<B::Handle>>,
    /// Held while one caller decides again ([`MachineNode::connect`] with none): one decision
    /// at a time, without holding `inner` (whose readers, such as the site status, never wait
    /// for a Node to start).
    deciding: Mutex<()>,
}

impl<B: Backend> std::fmt::Debug for MachineNode<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachineNode")
            .field("mode", &self.mode())
            .field("reason", &self.reason())
            .finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl MachineNode<Idn> {
    /// Opens the machine's Node with IDN (blocking: a hosted Node is up when it returns).
    pub fn open(opts: Options) -> Self {
        let backend = Idn {
            product: opts.product.clone(),
        };
        Self::open_with(backend, opts)
    }
}

/// What a hosted Node tells and does ([`Handle`]'s methods; a fake in tests).
pub trait HostedNode {
    fn endpoint(&self) -> &str;
    fn clock(&self) -> ClockInfo;
    fn site_address(&self) -> Option<IpAddr>;
    fn site_status(&self) -> SiteStatus;
    fn enrollment(&self) -> Option<Arc<Enrollment>>;
    /// A token check for `engine` following the Node's membership ([`Handle::token_check`]).
    fn token_check(&self, engine: &str) -> Arc<TokenCheck>;
    /// [`Handle::set_site`].
    fn set_site(&self, server: Option<&str>) -> io::Result<()>;
    /// [`Handle::join_with_code`].
    fn join_with_code(&self, code: &str) -> Result<(), String>;
    /// [`Handle::leave_site`].
    fn leave_site(&self) -> Result<(), String>;
    /// [`Handle::sites_found`].
    fn sites_found(&self) -> Vec<SiteInfo>;
    /// [`Handle::search_sites`].
    fn search_sites(&self);
    fn stop(self) -> io::Result<()>;
}

impl HostedNode for Handle {
    fn endpoint(&self) -> &str {
        Handle::endpoint(self)
    }
    fn clock(&self) -> ClockInfo {
        Handle::clock(self)
    }
    fn site_address(&self) -> Option<IpAddr> {
        Handle::site_address(self)
    }
    fn site_status(&self) -> SiteStatus {
        Handle::site_status(self)
    }
    fn enrollment(&self) -> Option<Arc<Enrollment>> {
        Handle::enrollment(self)
    }
    fn token_check(&self, engine: &str) -> Arc<TokenCheck> {
        Handle::token_check(self, engine)
    }
    fn set_site(&self, server: Option<&str>) -> io::Result<()> {
        Handle::set_site(self, server)
    }
    fn join_with_code(&self, code: &str) -> Result<(), String> {
        Handle::join_with_code(self, code)
    }
    fn leave_site(&self) -> Result<(), String> {
        Handle::leave_site(self)
    }
    fn sites_found(&self) -> Vec<SiteInfo> {
        Handle::sites_found(self)
    }
    fn search_sites(&self) {
        Handle::search_sites(self)
    }
    fn stop(self) -> io::Result<()> {
        Handle::stop(self)
    }
}

impl<B: Backend> MachineNode<B> {
    /// Opens the machine's Node with `backend` ([`decide`]).
    pub fn open_with(backend: B, opts: Options) -> Self {
        let inner = match decide(&backend, opts.hosting, &opts.state()) {
            Outcome::Hosted(h) => {
                tracing::info!(
                    "idn-node: hosted in this program at {} (state {})",
                    h.endpoint(),
                    opts.state().display()
                );
                Inner::Hosted(h)
            }
            Outcome::Client(ep) => {
                tracing::info!("idn-node: an IDN Node already runs here ({ep}): using it");
                Inner::Client(ep)
            }
            Outcome::Unavailable(why) => {
                tracing::warn!("idn-node: none: {why}");
                Inner::Unavailable(why)
            }
        };
        MachineNode {
            backend,
            opts,
            inner: Mutex::new(inner),
            deciding: Mutex::new(()),
        }
    }

    /// Hosted, a client, or none.
    pub fn mode(&self) -> Mode {
        match &*lock(&self.inner) {
            Inner::Hosted(_) => Mode::Hosted,
            Inner::Client(_) => Mode::Client,
            Inner::Unavailable(_) | Inner::Stopped => Mode::Unavailable,
        }
    }

    /// Why there is none ([`Mode::Unavailable`]).
    pub fn reason(&self) -> Option<String> {
        match &*lock(&self.inner) {
            Inner::Unavailable(why) => Some(why.clone()),
            Inner::Stopped => Some("stopped".into()),
            _ => None,
        }
    }

    /// The hosting setting it was opened with.
    pub fn hosting(&self) -> Hosting {
        self.opts.hosting
    }

    /// The endpoint of the Node in use (hosted or the one it is a client of).
    pub fn endpoint(&self) -> Option<String> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => Some(h.endpoint().to_owned()),
            Inner::Client(ep) => Some(ep.clone()),
            _ => None,
        }
    }

    /// Why the machine has no Node though this program should have one: `Some(reason)` when
    /// none is in use while hosting is allowed ([`Hosting::Host`]) and not `IDN_NODE=off`
    /// (starting it failed, or the Node this program was a client of went away); `None` when a
    /// Node is in use, none is wanted (`IDN_NODE=off`, [`Hosting::ClientOnly`]) or it was
    /// stopped.
    pub fn hosting_failed(&self) -> Option<String> {
        if self.opts.hosting != Hosting::Host || self.backend.node_off() {
            return None;
        }
        match &*lock(&self.inner) {
            Inner::Unavailable(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// The endpoint in use (`Some(Ok)`), `Some(Err)` once stopped, `None` with none yet.
    fn in_use(&self) -> Option<Result<String, String>> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => Some(Ok(h.endpoint().to_owned())),
            Inner::Client(ep) => Some(Ok(ep.clone())),
            Inner::Stopped => Some(Err("the IDN Node was stopped".into())),
            Inner::Unavailable(_) => None,
        }
    }

    /// The endpoint to connect to now: the Node in use, else (none) a Node that runs by now,
    /// else (a client whose Node went, hosting allowed) the Node started here after all.
    ///
    /// The decision (a probe, then perhaps starting the Node) runs without holding `inner`,
    /// so [`MachineNode::mode`] and the other readers don't wait for it; one caller decides
    /// at a time, and a Node started after this one was stopped is stopped again.
    fn endpoint_now(&self) -> Result<String, String> {
        if let Some(r) = self.in_use() {
            return r;
        }
        let _deciding = lock(&self.deciding);
        // Another caller may have decided while this one waited.
        if let Some(r) = self.in_use() {
            return r;
        }
        let outcome = decide(&self.backend, self.opts.hosting, &self.opts.state());
        let mut inner = lock(&self.inner);
        if !matches!(&*inner, Inner::Unavailable(_)) {
            // Stopped meanwhile: never keep a Node started after that.
            drop(inner);
            if let Outcome::Hosted(h) = outcome {
                tracing::info!("idn-node: stopped meanwhile: stopping the Node just started");
                let _ = h.stop();
            }
            return self
                .in_use()
                .unwrap_or_else(|| Err("the IDN Node was stopped".into()));
        }
        *inner = match outcome {
            Outcome::Hosted(h) => {
                tracing::info!("idn-node: hosted in this program at {}", h.endpoint());
                Inner::Hosted(h)
            }
            Outcome::Client(ep) => {
                tracing::info!("idn-node: an IDN Node runs here now ({ep}): using it");
                Inner::Client(ep)
            }
            Outcome::Unavailable(why) => Inner::Unavailable(why),
        };
        match &*inner {
            Inner::Hosted(h) => Ok(h.endpoint().to_owned()),
            Inner::Client(ep) => Ok(ep.clone()),
            Inner::Unavailable(why) => Err(why.clone()),
            Inner::Stopped => unreachable!(),
        }
    }

    /// Marks a client's Node as gone (a connection to it failed and no Node answers on the
    /// machine any more): the next [`MachineNode::connect`] decides again (hosting it here when
    /// allowed). A hosted Node is never dropped this way.
    pub fn client_lost(&self) {
        let mut inner = lock(&self.inner);
        if matches!(&*inner, Inner::Client(_)) && self.backend.running_node().is_none() {
            tracing::warn!("idn-node: the IDN Node this program used is gone");
            *inner = Inner::Unavailable("the IDN Node this program used is gone".into());
        }
    }

    /// Looks again when this program has no Node of its own: a client whose Node went away
    /// ([`MachineNode::client_lost`]) or none in use decides again (hosting the Node here
    /// when allowed and free, or a client of one that runs by now). For a program that never
    /// connects to the Node itself, so that [`MachineNode::connect`] never looks again for it
    /// (a Mosaic display box): call it now and then. A hosted Node is left as it is, and so is
    /// a stopped one. The mode after.
    pub fn recheck(&self) -> Mode {
        self.client_lost();
        if matches!(&*lock(&self.inner), Inner::Unavailable(_)) {
            let _ = self.endpoint_now();
        }
        self.mode()
    }

    /// The site clock (hosted: the Node's; a client: as last heard over this process's
    /// connection to its Node; `None` without).
    pub fn clock(&self) -> Option<ClockInfo> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => Some(h.clock()),
            Inner::Client(_) => idn_open_protocol::node::clock::status(),
            _ => None,
        }
    }

    /// This machine's address as its site sees it (hosted only).
    pub fn site_address(&self) -> Option<IpAddr> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.site_address(),
            _ => None,
        }
    }

    /// The machine's site membership, typed (hosted only).
    pub fn site_status(&self) -> Option<SiteStatus> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => Some(h.site_status()),
            _ => None,
        }
    }

    /// The machine's site membership itself (hosted, once it has one).
    pub fn enrollment(&self) -> Option<Arc<Enrollment>> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.enrollment(),
            _ => None,
        }
    }

    /// Runs `f` on the hosted Node, else says why this program can't (a client of another
    /// Node, or none).
    fn hosted<T>(&self, f: impl FnOnce(&B::Handle) -> Result<T, String>) -> Result<T, String> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => f(h),
            Inner::Client(ep) => Err(format!("{NOT_HOSTED} ({ep})")),
            Inner::Unavailable(why) => Err(format!("no IDN Node in this program: {why}")),
            Inner::Stopped => Err("the IDN Node was stopped".into()),
        }
    }

    /// A token check for `engine` that follows the hosted Node's membership (joined, left,
    /// changed; [`Handle::token_check`]); `.pinned()` on it for tokens for this machine alone.
    /// `None` unless hosted: a client's process has no membership of its own to check with.
    pub fn token_check(&self, engine: &str) -> Option<Arc<TokenCheck>> {
        self.hosted(|h| Ok(h.token_check(engine))).ok()
    }

    /// Sets the site's address (`HOST[:PORT]`; `None`: none, sites found by site search) on
    /// the hosted Node ([`Handle::set_site`]).
    pub fn set_site(&self, server: Option<&str>) -> Result<(), String> {
        self.hosted(|h| h.set_site(server).map_err(|e| e.to_string()))
    }

    /// Joins the site with its join code ([`Handle::join_with_code`]); the answer comes in
    /// [`MachineNode::site_status`].
    pub fn join_with_code(&self, code: &str) -> Result<(), String> {
        self.hosted(|h| h.join_with_code(code))
    }

    /// Leaves the site, or cancels a join still waiting ([`Handle::leave_site`]).
    pub fn leave_site(&self) -> Result<(), String> {
        self.hosted(|h| h.leave_site())
    }

    /// The sites site search found ([`Handle::sites_found`]; empty unless hosted).
    pub fn sites_found(&self) -> Vec<SiteInfo> {
        self.hosted(|h| Ok(h.sites_found())).unwrap_or_default()
    }

    /// Searches for sites now ([`Handle::search_sites`]; hosted only).
    pub fn search_sites(&self) {
        let _ = self.hosted(|h| {
            h.search_sites();
            Ok(())
        });
    }

    /// Stops a hosted Node (returns once its services have); a client's is left running.
    pub fn stop(&self) -> io::Result<()> {
        let was = std::mem::replace(&mut *lock(&self.inner), Inner::Stopped);
        match was {
            Inner::Hosted(h) => {
                tracing::info!("idn-node: stopping the hosted IDN Node");
                h.stop()
            }
            _ => Ok(()),
        }
    }
}

impl MachineNode<Idn> {
    /// A connection to the Node in use as `app` (the name its panel shows), for its settings,
    /// status, routes and media ([`Node::connect_to`]). With none, it looks again first (a
    /// Node started since, or hosting it here once allowed and free).
    pub fn connect(&self, app: &str) -> Result<Node, String> {
        let ep = self.endpoint_now()?;
        match Node::connect_to(&ep, app) {
            Ok(n) => Ok(n),
            Err(e) => {
                self.client_lost();
                Err(format!("the IDN Node at {ep}: {e}"))
            }
        }
    }
}

#[cfg(test)]
mod tests;

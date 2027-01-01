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
//! Remembered sites: the Node keeps its membership of several sites, one active
//! ([`MachineNode::sites`], [`MachineNode::switch_site`], [`MachineNode::forget_site`]). Joining
//! another site while in one adds it (the active one stays remembered); nothing here forgets a
//! site unless asked. The Node may switch by itself to the one other remembered site found when
//! the active one is out of reach: [`Options::auto_switch`] `Some(false)` never lets a Node
//! hosted here (a Vesper server, whose screens mustn't move mid-service). A Node another
//! program runs keeps its own setting (`sites.auto_switch`, on by default), so a client with
//! `Some(false)` holds its auto-switch back while connected (IDN's `Node::hold_site`, as
//! [`HOLD_REASON`]): taken right after connecting and again after a reconnect, let go at
//! [`MachineNode::stop`] (and by the Node when the connection ends); switching by hand still
//! works. Only a hold the Node refuses is logged ([`AUTO_SWITCH_NOT_HELD`]). A client keeps a
//! connection of its own for this ([`MachineNode::keep`], every second with
//! [`MachineNode::keep_every`]). The remembered sites and the latest switch, revocation or
//! "too many sites" are read from the Node either way: a hosted one's directly, a client's over
//! that connection ([`MachineNode::sites`], [`MachineNode::site_notice`]).
//!
//! A hosted Node is carried by the program ([`Options::carrier`]): the Site Manager shows it as
//! the Node's carrier; a release it offers is refused ([`refuse_host_release`]), since Vesper
//! installs its own updates. Only a hosted
//! Node's membership is this program's to change: [`MachineNode::set_site`],
//! [`MachineNode::join_with_code`], [`MachineNode::leave_site`]; its site tokens are checked
//! with [`MachineNode::token_check`], which follows the membership. A client says why not
//! ([`NOT_HOSTED`]).
//!
//! **The machine's link** (`docs/REMOTE-ACCESS-PLAN.md`, owner: all machine traffic goes
//! through IDN's link, the LAN included; one Node per machine): a Node hosted here runs IDN's
//! link to the Site Manager ([`MachineNode::link`], in-process) and the Node's local API on
//! [`LINK_API`] (loopback only, its bearer token in the Node's state folder,
//! [`api_token_path`]), so the machine's other programs use this one Node's link instead of
//! starting their own: the Vesper Launcher on a machine with a Vesper server or Mosaic Display
//! joins the site with its pairing's enrolment token there (`POST /join`) and carries its
//! apps over that link (`GET /streams/{service}`). One Node, one site clock, one listener.
//!
//! **IDN's programs folder** ([`programs`]): where IDN looks for the helper programs it runs
//! (`idn-codec`, rclone); a program sets it with [`programs::init`] before
//! anything of IDN starts, and a Node hosted here is given the same folder.
//!
//! **IDN's helpers as calls** ([`helpers`]): the helpers IDN starts by name (the desk's plugin
//! host) are the Vesper program itself, `PROGRAM --idn-helper NAME …`, served first thing in
//! its `main` ([`helpers::run_if_asked`]); `idn-codec` stays a program of its own.
//!
//! The decision runs over [`Backend`], so tests stand in for IDN ([`decide`]).
//!
//! Blocking: call from `spawn_blocking` or a thread of its own.

/// The class a link stream is sent in (realtime before normal before bulk), for
/// [`MachineNode::serve_link`].
pub use idn_link::stream::Class as StreamClass;
use idn_node::host::{self, Config, Handle, Place};
/// A stream the site opened to a service the machine's Node offers ([`MachineNode::serve_link`]):
/// its bytes, and for one relayed from another machine who opened it (`from_machine`).
pub use idn_node::link::streams::Incoming as LinkIncoming;
/// One thing that is wrong on the machine now ([`MachineNode::faults`]).
pub use idn_node::panel_state::Fault;
/// The sites the Node remembers (IDN's remembered sites, one active).
pub use idn_node::server::{LinkConn, RememberedSite, SiteVia};
pub use idn_open_protocol::discovery::site::SiteInfo;
use idn_open_protocol::node::Node;
use idn_open_protocol::node::clock::ClockInfo;
use idn_open_protocol::node::sites as client_sites;
use idn_open_protocol::trust::Enrollment;
use idn_web::TokenCheck;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub mod helpers;
pub mod programs;

/// The machine's site membership as a [`HostedNode`] tells it (IDN's `host::SiteStatus`, which
/// only IDN builds: a program's own test Nodes and a box's `GET join` build this one).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SiteStatus {
    /// `none` (no site), `pending` (waiting for approval, `code` shown), `enrolled`,
    /// `code_needed`, `code_accepted`, `wrong_code`, `code_expired`, `denied`, `revoked`,
    /// `no_authority`, `error`, …
    pub state: String,
    /// In the site and connected to its authority now.
    pub connected: bool,
    /// The site's address, when set.
    pub server: Option<String>,
    /// The code shown while waiting for approval.
    pub code: Option<String>,
    /// A typed code's tries left (`wrong_code`).
    pub code_left: Option<u32>,
    /// How the site takes machines: `approval`, `code_or_approval`, `code_and_approval`.
    pub join_mode: Option<String>,
    /// The site's device count.
    pub site_devices: Option<u32>,
    /// Why, for `error`.
    pub error: Option<String>,
}

impl From<host::SiteStatus> for SiteStatus {
    fn from(s: host::SiteStatus) -> SiteStatus {
        SiteStatus {
            state: s.state,
            connected: s.connected,
            server: s.server,
            code: s.code,
            code_left: s.code_left,
            join_mode: s.join_mode,
            site_devices: s.site_devices,
            error: s.error,
        }
    }
}

/// One of the Node's typed events (IDN's `host::Notice`, which only IDN builds; a client's
/// come over its connection as their parts).
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    /// Its name (`site_switched`, `site_revoked`, …).
    pub event: String,
    /// Words for people.
    pub text: String,
    /// When (seconds since 1970).
    pub at: u64,
    /// Everything it carries.
    pub fields: serde_json::Value,
}

impl From<host::Notice> for Notice {
    fn from(n: host::Notice) -> Notice {
        Notice {
            event: n.event,
            text: n.text,
            at: n.at,
            fields: n.fields,
        }
    }
}

/// The Node's state folder inside a program's data folder.
pub const STATE_DIR: &str = "idn-node";

/// Where a Node a Vesper program hosts offers its local API to the machine's programs (IDN's
/// default, `127.0.0.1:29208`, `idn_common::ports::NODE_API`, idn-node.md §N.46): the link's
/// enrolment, status and streams.
pub const LINK_API: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), idn_common::ports::NODE_API);

/// The local API's bearer token of the Node a Vesper program with data folder `data_dir`
/// hosts (`<data>/idn-node/api.token`; IDN makes it at the Node's start, readable by the
/// machine's administrators and the service only).
pub fn api_token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(STATE_DIR).join("api.token")
}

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
    /// A connection of this program's own to the Node at `endpoint` as `app` (a client's:
    /// [`MachineNode::keep`]). By default none: a backend without one reads no sites or notices
    /// as a client and holds nothing.
    fn connect_client(&self, endpoint: &str, app: &str) -> io::Result<Box<dyn ClientNode + Send>> {
        let _ = (endpoint, app);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no client connections with this backend",
        ))
    }
}

/// What a client of a Node another program runs asks it ([`Node`]'s methods since IDN
/// v0.3.8-Beta28; a fake in tests).
pub trait ClientNode {
    /// Holds the Node's auto-switch back while this connection lasts ([`Node::hold_site`]).
    fn hold_site(&self, reason: &str) -> io::Result<()>;
    /// Lets go of the hold ([`Node::release_site`]).
    fn release_site(&self) -> io::Result<()>;
    /// The sites the Node remembers, one active ([`Node::sites`]).
    fn sites(&self) -> io::Result<Vec<RememberedSite>>;
    /// The Node's notices after place `after`, the place to ask from next, and whether some
    /// after `after` are no longer kept ([`Node::notices_since`]).
    fn notices_since(&self, after: u64) -> io::Result<(Vec<Notice>, u64, bool)>;
}

impl ClientNode for Node {
    fn hold_site(&self, reason: &str) -> io::Result<()> {
        Node::hold_site(self, reason)
    }
    fn release_site(&self) -> io::Result<()> {
        Node::release_site(self)
    }
    fn sites(&self) -> io::Result<Vec<RememberedSite>> {
        Ok(Node::sites(self)?.sites.iter().map(remembered_of).collect())
    }
    fn notices_since(&self, after: u64) -> io::Result<(Vec<Notice>, u64, bool)> {
        let (notices, now, lost) = Node::notices_since(self, after)?;
        let notices = notices
            .into_iter()
            .map(|n| Notice {
                event: n.event,
                text: n.text,
                at: n.at,
                fields: n.fields,
            })
            .collect();
        Ok((notices, now, lost))
    }
}

/// A remembered site as a client reads it, as a hosted Node lists it.
pub fn remembered_of(r: &client_sites::RememberedSite) -> RememberedSite {
    RememberedSite {
        slot: r.slot.clone(),
        id: r.id.clone(),
        name: r.name.clone(),
        server: r.server.clone(),
        last_address: r.last_address.clone(),
        active: r.active,
        found: r.found,
        locked: r.locked,
        revoked: r.revoked,
        // (Not told to a client.)
        damaged: false,
        joined: r.joined,
        last_active: r.last_active,
        via: match r.via.as_str() {
            "link" => SiteVia::Link,
            "both" => SiteVia::Both,
            _ => SiteVia::Lan,
        },
        link: r.link_connected.map(|up| {
            if up {
                LinkConn::Connected
            } else {
                LinkConn::Connecting
            }
        }),
    }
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
/// Why a client holds the Node's auto-switch back (shown on the Node's panel and by
/// `idn-node sites`): [`Options::auto_switch`] `Some(false)`, the Vesper server's.
pub const HOLD_REASON: &str = "presentation server";
/// Logged when this program wants the Node never to switch sites by itself
/// ([`Options::auto_switch`] `Some(false)`), is a client of a Node another program runs, and
/// that Node refused the hold ([`HOLD_REASON`]; an IDN Node older than v0.3.8-Beta28 has none).
pub const AUTO_SWITCH_NOT_HELD: &str = "the machine's IDN Node runs in another program and \
    refused to hold its auto-switch, so it follows its own setting (on by default) and may move \
    to another site it remembers when its site is out of reach for a while; it is turned off \
    with the Node's setting sites.auto_switch (its panel)";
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

/// The program as the carrier of a Node hosted here (IDN's `host::Config::product`,
/// `release_key`, `product_version`): the Site Manager shows the Node as carried by it and
/// would offer it only this product's releases, signed with its key. Vesper installs its own
/// updates (the Launcher, the server's updater), so an offered release is refused
/// ([`refuse_host_release`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carrier {
    /// Its release product, as Vesper's releases name it (`vesper`, `vesper-mosaic-display`:
    /// 1 to 40 of a-z, 0-9 and -, or IDN refuses to start the Node).
    pub product: String,
    /// The program's own version.
    pub version: String,
    /// The Ed25519 public key its releases are signed with.
    pub release_key: [u8; 32],
}

impl Carrier {
    /// A Vesper program: `product` at `version`, its releases signed with Vesper's automation
    /// key (`packaging/keys/vesper-automation.pub`, the key that signs every release).
    pub fn vesper(product: &str, version: &str) -> Carrier {
        let key = vesper_releases::sign::PublicKey::parse(vesper_releases::sign::AUTOMATION_KEY)
            .expect("the compiled-in release key parses");
        Carrier {
            product: product.to_owned(),
            version: version.to_owned(),
            release_key: key.ed25519(),
        }
    }
}

/// Why a hosted Node refuses a release the Site Manager offered.
pub const HOST_RELEASE_REFUSED: &str = "Vesper installs its own updates (the Vesper Launcher, \
    or Updates in Vesper Site Manager), not releases offered through the IDN Site Manager";

/// What a hosted Node does with a release of its carrier the Site Manager offered and it
/// downloaded and checked (`idn_node::host::on_host_release`): logs it and refuses it, so the
/// Site Manager records the install as failed, with why, rather than done. Nothing is
/// installed and the package is left where IDN put it.
pub fn refuse_host_release(
    m: &idn_open_protocol::release::Manifest,
    package: &Path,
) -> io::Result<()> {
    tracing::warn!(
        product = %m.product,
        version = %m.version,
        track = %m.track,
        package = %package.display(),
        "the site's IDN Site Manager offered {} {} to this machine; not installed: {HOST_RELEASE_REFUSED}",
        m.product,
        m.version,
    );
    Err(io::Error::other(HOST_RELEASE_REFUSED))
}

/// The real [`Backend`]: `idn_node::host`, with the program as the Node's carrier
/// ([`Carrier`]).
#[derive(Clone, Debug, Default)]
pub struct Idn {
    /// The program as the hosted Node's carrier (`None`: none; IDN refuses every offer).
    pub carrier: Option<Carrier>,
    /// The remembered sites' auto-switch while hosted here ([`Options::auto_switch`]).
    pub auto_switch: Option<bool>,
    /// The local API's address while hosted here ([`Options::link_api`]).
    pub link_api: Option<SocketAddr>,
    /// The only endpoint looked at and hosted on ([`Options::endpoint`]).
    pub endpoint: Option<String>,
}

impl From<&Options> for Idn {
    /// The real backend for `opts`: its carrier, auto-switch, local API and endpoint.
    fn from(opts: &Options) -> Idn {
        Idn {
            carrier: opts.carrier.clone(),
            auto_switch: opts.auto_switch,
            link_api: opts.link_api,
            endpoint: opts.endpoint.clone(),
        }
    }
}

impl Idn {
    /// The hosting configuration at `place`: [`Config::hosted`], the carrier and the
    /// auto-switch given, with the link (`Config::link`: the machine's one link to its site,
    /// [`MachineNode::link`]) and the local API on [`Idn::link_api`] (`Config::local_api`),
    /// so the machine's other programs (the Launcher) use this Node's link rather than
    /// hosting a second Node. The IDN modules run only as turned on (none by Vesper). IDN's
    /// programs folder is the process's ([`programs::dir`]).
    pub fn config(&self, place: Place) -> Config {
        let mut cfg = Config::hosted(place);
        // The process's programs folder (set by `programs::init`, else the program's own):
        // IDN refuses one that differs from the folder already set.
        cfg.programs_dir = programs::dir();
        cfg.link = true;
        cfg.local_api = self.link_api;
        if let Some(c) = &self.carrier {
            cfg.product = Some(c.product.clone());
            cfg.product_version = Some(c.version.clone());
            cfg.release_key = Some(c.release_key);
        }
        cfg.auto_switch = self.auto_switch;
        cfg
    }

    /// Starts a Node as [`Idn::config`] has it, its state in `state` and its endpoint
    /// `endpoint` (a place of the caller's own, not the machine's or a user's: tests that
    /// run beside a machine's real Node). Blocks until it runs.
    pub fn start_at(&self, state: &Path, endpoint: &str) -> io::Result<Handle> {
        std::fs::create_dir_all(state)?;
        host::start(self.config(Place {
            state: state.to_path_buf(),
            endpoint: endpoint.to_owned(),
            system: false,
        }))
    }
}

impl Backend for Idn {
    type Handle = Handle;

    fn node_off(&self) -> bool {
        std::env::var("IDN_NODE").is_ok_and(|v| v.eq_ignore_ascii_case("off"))
    }

    fn running_node(&self) -> Option<String> {
        match &self.endpoint {
            Some(ep) => Node::connect_to(ep, "Vesper").ok().map(|_| ep.clone()),
            None => host::running_node(),
        }
    }

    fn start(&self, place: PlaceKind, state: &Path) -> io::Result<Handle> {
        if let Some(ep) = &self.endpoint {
            return self.start_at(state, ep);
        }
        std::fs::create_dir_all(state)?;
        let place = match place {
            PlaceKind::Machine => Place {
                state: state.to_path_buf(),
                ..Place::system()
            },
            PlaceKind::User => Place::user(Some(state.to_path_buf()), None)?,
        };
        if self.carrier.is_some() {
            // Process-wide, once (IDN ignores later calls).
            host::on_host_release(refuse_host_release);
        }
        host::start(self.config(place))
    }

    fn already_running(&self, e: &io::Error) -> bool {
        host::already_running(e)
    }

    fn connect_client(&self, endpoint: &str, app: &str) -> io::Result<Box<dyn ClientNode + Send>> {
        Ok(Box::new(Node::connect_to(endpoint, app)?))
    }
}

/// How a program opens the machine's Node.
#[derive(Clone, Debug)]
pub struct Options {
    /// The program's data folder: the Node's state goes to `<data>/idn-node` when hosted.
    pub data_dir: PathBuf,
    /// The hosting setting.
    pub hosting: Hosting,
    /// The program's name for people (`Vesper`, `Vesper Mosaic Display`): what a client's own
    /// connection to a Node another program runs calls itself (`None`: `Vesper`).
    pub product: Option<String>,
    /// The program as the carrier of a Node hosted here ([`Carrier`]; `None`: none).
    pub carrier: Option<Carrier>,
    /// The remembered sites' auto-switch while the Node is hosted here: `Some(false)` never
    /// switches by itself (a Vesper server), `None` the Node's own setting (on by default: a
    /// display box or a Launcher PC moved between churches follows the site it finds). A Node
    /// this program is only a client of keeps its own setting, its auto-switch held back while
    /// this program is connected when `Some(false)` ([`HOLD_REASON`]).
    pub auto_switch: Option<bool>,
    /// The local API of a Node hosted here, for the machine's other programs' use of its
    /// link ([`LINK_API`] by default; a loopback address only, IDN refuses any other; `None`:
    /// none, only this program uses the link).
    pub link_api: Option<SocketAddr>,
    /// The Node's endpoint instead of the machine's or the user's, which aren't looked at then
    /// (tests that run beside a machine's real Node).
    pub endpoint: Option<String>,
}

impl Options {
    /// Hosting allowed, the state under `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Options {
            data_dir: data_dir.into(),
            hosting: Hosting::Host,
            product: None,
            carrier: None,
            auto_switch: None,
            link_api: Some(LINK_API),
            endpoint: None,
        }
    }

    /// As this, the hosted Node never switching sites by itself (a Vesper server).
    pub fn never_auto_switch(mut self) -> Self {
        self.auto_switch = Some(false);
        self
    }

    /// As this, named `product` for people.
    pub fn product(mut self, product: &str) -> Self {
        self.product = Some(product.to_owned());
        self
    }

    /// As this, the program the carrier of a Node hosted here.
    pub fn carrier(mut self, carrier: Carrier) -> Self {
        self.carrier = Some(carrier);
        self
    }

    fn state(&self) -> PathBuf {
        self.data_dir.join(STATE_DIR)
    }

    /// Whether a client holds its Node's auto-switch back ([`HOLD_REASON`]).
    fn holds(&self) -> bool {
        self.auto_switch == Some(false)
    }

    /// The name a client's own connection gives the Node (its panel shows it).
    fn app(&self) -> &str {
        self.product.as_deref().unwrap_or("Vesper")
    }
}

/// A client's own connection to its Node ([`MachineNode::keep`]).
struct ClientConn {
    /// The Node's endpoint it is connected to.
    endpoint: String,
    node: Box<dyn ClientNode + Send>,
    /// It holds the Node's auto-switch back.
    held: bool,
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
    /// The Node's notices read so far: where to ask from next, and the latest site notice.
    notices: Mutex<(u64, Option<SiteNotice>)>,
    /// A client's own connection to its Node (none while hosted or without a Node). Locked
    /// before `inner` is read, never while `inner` is held.
    client: Mutex<Option<ClientConn>>,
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
        Self::open_with(Idn::from(&opts), opts)
    }
}

/// What a hosted Node tells and does ([`Handle`]'s methods; a fake in tests).
pub trait HostedNode {
    fn endpoint(&self) -> &str;
    fn clock(&self) -> ClockInfo;
    fn site_address(&self) -> Option<IpAddr>;
    fn site_status(&self) -> SiteStatus;
    fn enrollment(&self) -> Option<Arc<Enrollment>>;
    /// This machine's device key (its SPKI, hex), for the Site Manager the program runs beside
    /// the Node (`idn_site_manager::host::Config::host`); `None`: not known.
    fn device_spki_hex(&self) -> Option<String> {
        None
    }
    /// Why the Node's own work ended though nobody stopped it ([`Handle::ended`]; `None`: it
    /// runs).
    fn ended(&self) -> Option<String> {
        None
    }
    /// The Node's link in-process ([`Handle::link`]; `None`: none).
    fn link(&self) -> Option<idn_node::link::handle::LinkHandle> {
        None
    }
    /// What is wrong on this machine now ([`Handle::faults`]).
    fn faults(&self) -> Vec<Fault> {
        Vec::new()
    }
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
    /// [`Handle::sites`].
    fn sites(&self) -> Vec<RememberedSite>;
    /// [`Handle::switch_site`].
    fn switch_site(&self, which: &str) -> Result<(), String>;
    /// [`Handle::forget_site`].
    fn forget_site(&self, which: &str) -> Result<(), String>;
    /// [`Handle::set_own_site_manager`]: the Site Manager this program runs beside the Node
    /// (its folder and its Discovery Server's address; `None`: none).
    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>);
    /// The Node's notices after place `seq`, and the place to ask from next
    /// ([`Handle::notices_since`]).
    fn notices_since(&self, seq: u64) -> (Vec<Notice>, u64);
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
        Handle::site_status(self).into()
    }
    fn enrollment(&self) -> Option<Arc<Enrollment>> {
        Handle::enrollment(self)
    }
    fn device_spki_hex(&self) -> Option<String> {
        Some(self.core().device_spki_hex())
    }
    fn ended(&self) -> Option<String> {
        Handle::ended(self)
    }
    fn link(&self) -> Option<idn_node::link::handle::LinkHandle> {
        Handle::link(self).cloned()
    }
    fn faults(&self) -> Vec<Fault> {
        Handle::faults(self).list
    }
    fn token_check(&self, engine: &str) -> Arc<TokenCheck> {
        Handle::token_check(self, engine)
    }
    fn set_site(&self, server: Option<&str>) -> io::Result<()> {
        Handle::set_site(self, server)
    }
    fn join_with_code(&self, code: &str) -> Result<(), String> {
        Handle::join_with_code(self, code).map_err(|e| e.to_string())
    }
    fn leave_site(&self) -> Result<(), String> {
        Handle::leave_site(self).map_err(|e| e.to_string())
    }
    fn sites_found(&self) -> Vec<SiteInfo> {
        Handle::sites_found(self)
    }
    fn search_sites(&self) {
        Handle::search_sites(self)
    }
    fn sites(&self) -> Vec<RememberedSite> {
        Handle::sites(self)
    }
    fn switch_site(&self, which: &str) -> Result<(), String> {
        Handle::switch_site(self, which).map_err(|e| e.to_string())
    }
    fn forget_site(&self, which: &str) -> Result<(), String> {
        Handle::forget_site(self, which).map_err(|e| e.to_string())
    }
    fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) {
        Handle::set_own_site_manager(self, sm)
    }
    fn notices_since(&self, seq: u64) -> (Vec<Notice>, u64) {
        let (notices, next) = Handle::notices_since(self, seq);
        (notices.into_iter().map(Notice::from).collect(), next)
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
        let client = matches!(inner, Inner::Client(_));
        let n = MachineNode {
            backend,
            opts,
            inner: Mutex::new(inner),
            notices: Mutex::new((0, None)),
            client: Mutex::new(None),
            deciding: Mutex::new(()),
        };
        if client {
            // Its own connection now: the hold taken right away.
            n.keep();
        }
        n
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

    /// Whether this machine is to have an IDN Node, running now or not: everywhere but with
    /// `IDN_NODE=off` (and once this one was stopped). A program that sends with the Node's
    /// encryption sends nothing while such a Node isn't there, rather than unencrypted.
    pub fn awaited(&self) -> bool {
        !self.backend.node_off() && !matches!(&*lock(&self.inner), Inner::Stopped)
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
        let r = match &*inner {
            Inner::Hosted(h) => Ok(h.endpoint().to_owned()),
            Inner::Client(ep) => Ok(ep.clone()),
            Inner::Unavailable(why) => Err(why.clone()),
            Inner::Stopped => unreachable!(),
        };
        let client = matches!(&*inner, Inner::Client(_));
        drop(inner);
        if r.is_ok() {
            // Another Node than before: its notices are asked from its start.
            lock(&self.notices).0 = 0;
        }
        if client {
            self.keep();
        }
        r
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

    /// Starts the Node hosted here again when it ended by itself ([`MachineNode::ended`]):
    /// `true` when it had. The membership is kept (it is in the Node's folder), and the site
    /// clock last heard goes on meanwhile (IDN's). For a program that gives the Node nothing
    /// it would have to give again (a Mosaic display box); a Vesper server's node program
    /// starts again as a whole instead.
    pub fn revive(&self) -> bool {
        let Some(why) = self.ended() else {
            return false;
        };
        let gone = {
            let mut inner = lock(&self.inner);
            match &*inner {
                Inner::Hosted(h) if h.ended().is_some() => {
                    std::mem::replace(&mut *inner, Inner::Unavailable(why.clone()))
                }
                _ => return false,
            }
        };
        tracing::warn!("idn-node: the IDN Node in this program ended ({why}): starting it again");
        if let Inner::Hosted(h) = gone
            && let Err(e) = h.stop()
        {
            tracing::debug!("idn-node: stopping the one that ended: {e}");
        }
        let _ = self.endpoint_now();
        true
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

    /// The device key (SPKI, hex) of the Node hosted here, for the Site Manager this program
    /// runs beside it (`idn_site_manager::host::Config::host`: after a restore of that site the
    /// Node gets its certificate from the restored keys). `None` unless the Node is hosted here.
    pub fn host_spki(&self) -> Option<String> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.device_spki_hex(),
            _ => None,
        }
    }

    /// Why the Node hosted here ended though nobody stopped it ([`Handle::ended`]): it answers
    /// from what it last knew then, and only a new start helps. `None` while it runs, or
    /// without one hosted here.
    pub fn ended(&self) -> Option<String> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.ended(),
            _ => None,
        }
    }

    /// What is wrong on this machine now, by the Node hosted here ([`Handle::faults`]): its own
    /// problems, and those the machine's IDN programs hand it (the sound desk and the
    /// switcher among them). Empty without one hosted here: IDN tells only its host.
    pub fn faults(&self) -> Vec<Fault> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.faults(),
            _ => Vec::new(),
        }
    }

    /// Tells the Node hosted here which Site Manager this program runs beside it
    /// ([`Handle::set_own_site_manager`]): its folder `dir` and its Discovery Server's address
    /// `server` (`HOST[:PORT]`), after each start of that Site Manager, which names this Node
    /// as its host (`idn_site_manager::host::Config::host`, [`MachineNode::host_spki`]). The
    /// Node is then that site's own: in it with no join code or approval, never counted
    /// against a restore, and in the restored site after one. `None`: no Site Manager beside
    /// it (stopped). `Err` unless the Node is hosted here.
    pub fn set_own_site_manager(&self, sm: Option<(&Path, &str)>) -> Result<(), String> {
        self.hosted(|h| {
            h.set_own_site_manager(sm);
            Ok(())
        })
    }

    /// The machine's link, in-process (hosted here; `None` otherwise: a client of another
    /// program's Node reaches that Node's link through its local API, [`LINK_API`]).
    pub fn link(&self) -> Option<idn_node::link::handle::LinkHandle> {
        match &*lock(&self.inner) {
            Inner::Hosted(h) => h.link(),
            _ => None,
        }
    }

    /// Offers link service `name` from the machine's Node (hosted here) to the site
    /// (`docs/REMOTE-ACCESS-PLAN.md`, L3b): each stream the site opens to it (the site's server
    /// itself, or another machine through a relayed site service) goes to `handler`, on the
    /// link's runtime (spawn anything long), its side sent in `class`. Kept while the Node's
    /// link runs; `NotConnected` until the link has started, `Unsupported` without a Node
    /// hosted here (a client of another program's Node offers nothing).
    pub fn serve_link(
        &self,
        name: &str,
        class: StreamClass,
        handler: impl Fn(LinkIncoming) + Send + Sync + 'static,
    ) -> io::Result<()> {
        let link = self.link().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "the machine's IDN Node isn't hosted by this program",
            )
        })?;
        link.serve_streams(name, class, handler)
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
    /// changed; [`Handle::token_check`]).
    /// `None` unless hosted: a client's process has no membership of its own to check with.
    pub fn token_check(&self, engine: &str) -> Option<Arc<TokenCheck>> {
        self.hosted(|h| Ok(h.token_check(engine))).ok()
    }

    /// A token check for `engine` that takes only tokens for this machine alone
    /// (`TokenCheckBuilder::pinned`), reading the hosted Node's membership at every check
    /// ([`MachineNode::enrollment`]), so it follows the site joined, left or changed.
    /// `None` unless hosted.
    pub fn token_check_pinned(self: &Arc<Self>, engine: &str) -> Option<Arc<TokenCheck>>
    where
        B: Send + Sync + 'static,
        B::Handle: Send,
    {
        self.hosted(|_| Ok(())).ok()?;
        let node = Arc::downgrade(self);
        Some(
            TokenCheck::builder(engine)
                .membership(move || node.upgrade()?.enrollment())
                .pinned()
                .build(),
        )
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

    /// The sites the Node remembers, one active: a hosted one's ([`Handle::sites`]), a
    /// client's read over its own connection ([`Node::sites`]); empty without a Node or when
    /// the client's can't be read.
    pub fn sites(&self) -> Vec<RememberedSite> {
        if self.mode() == Mode::Client {
            return self.with_client(|c| c.sites()).unwrap_or_default();
        }
        self.hosted(|h| Ok(h.sites())).unwrap_or_default()
    }

    /// Runs `f` on a client's own connection to its Node, connecting first when it has none
    /// (and then holding the Node's auto-switch back when [`Options::auto_switch`] is
    /// `Some(false)`). A failed call drops the connection: the next one connects and holds
    /// again. `None`: not a client, no connection, or `f` failed.
    fn with_client<T>(&self, f: impl FnOnce(&dyn ClientNode) -> io::Result<T>) -> Option<T> {
        let mut client = lock(&self.client);
        let ep = match &*lock(&self.inner) {
            Inner::Client(ep) => Some(ep.clone()),
            _ => None,
        };
        let Some(ep) = ep else {
            // Hosted, none or stopped now: no client connection kept.
            *client = None;
            return None;
        };
        if client.as_ref().is_some_and(|c| c.endpoint != ep) {
            *client = None;
        }
        if client.is_none() {
            let node = match self.backend.connect_client(&ep, self.opts.app()) {
                Ok(n) => n,
                Err(e) => {
                    tracing::debug!("idn-node: no connection of its own to the Node at {ep}: {e}");
                    return None;
                }
            };
            let held = self.opts.holds()
                && match node.hold_site(HOLD_REASON) {
                    Ok(()) => {
                        tracing::info!(
                            "idn-node: the IDN Node's auto-switch is held while this program is \
                             connected ({HOLD_REASON})"
                        );
                        true
                    }
                    Err(e) => {
                        tracing::warn!("idn-node: {AUTO_SWITCH_NOT_HELD} ({e})");
                        false
                    }
                };
            *client = Some(ClientConn {
                endpoint: ep,
                node,
                held,
            });
        }
        let c = client.as_ref().expect("connected");
        match f(c.node.as_ref()) {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::debug!(
                    "idn-node: the connection to the Node at {} failed: {e}",
                    c.endpoint
                );
                *client = None;
                None
            }
        }
    }

    /// Keeps a client's own connection to its Node: connects when it has none (holding the
    /// auto-switch back when [`Options::auto_switch`] is `Some(false)`) and reads the Node's
    /// notices ([`MachineNode::site_notice`]). A hosted Node's notices are read too.
    pub fn keep(&self) {
        let _ = self.site_notice();
    }

    /// Makes a remembered site the active one (`which`: its slot, id or name;
    /// [`Handle::switch_site`]); refused with why.
    pub fn switch_site(&self, which: &str) -> Result<(), String> {
        self.hosted(|h| h.switch_site(which))
    }

    /// Forgets a remembered site that isn't active ([`Handle::forget_site`]; `which`: its
    /// slot, id or name). Only on someone's word: `vesper-mosaic-display forget NAME`, and the
    /// Vesper server for its own site's membership that site revoked (removed in Vesper Site Manager ▸
    /// Devices); nothing else in Vesper forgets a site.
    pub fn forget_site(&self, which: &str) -> Result<(), String> {
        self.hosted(|h| h.forget_site(which))
    }

    /// The latest site notice of the Node (a switch, a revocation, too many sites), read from
    /// its notices now (a client's over its own connection), its sites named as the Node
    /// remembers them ([`SiteNotice::of`]); kept until a newer one (`None`: none read yet, or
    /// no Node). A hosted Node's notices are those since this program started it; a client's
    /// first read gets those its Node kept.
    pub fn site_notice(&self) -> Option<SiteNotice> {
        let read = if self.mode() == Mode::Client {
            self.with_client(|c| {
                let seq = lock(&self.notices).0;
                let (notices, next, lost) = c.notices_since(seq)?;
                if lost {
                    tracing::debug!(
                        "idn-node: some of the Node's notices were missed: sites read again"
                    );
                }
                // The sites' names for the ids the notices give; read again after a gap too.
                let sites = if notices.is_empty() && !lost {
                    Vec::new()
                } else {
                    c.sites()?
                };
                Ok((notices, next, sites))
            })
            .ok_or(())
        } else {
            self.hosted(|h| {
                let seq = lock(&self.notices).0;
                let (notices, next) = h.notices_since(seq);
                // The sites' names for the ids the notices give, read while they are remembered.
                let sites = if notices.is_empty() {
                    Vec::new()
                } else {
                    h.sites()
                };
                Ok((notices, next, sites))
            })
            .map_err(|_| ())
        };
        let mut kept = lock(&self.notices);
        if let Ok((notices, next, sites)) = read {
            kept.0 = next;
            for n in &notices {
                SiteNotice::told(&mut kept.1, n, &sites);
            }
        }
        kept.1.clone()
    }

    /// Stops a hosted Node (returns once its services have); a client's is left running, its
    /// auto-switch let go and this program's own connection to it closed.
    pub fn stop(&self) -> io::Result<()> {
        let was = std::mem::replace(&mut *lock(&self.inner), Inner::Stopped);
        if let Some(c) = lock(&self.client).take()
            && c.held
        {
            match c.node.release_site() {
                Ok(()) => tracing::info!("idn-node: the IDN Node's auto-switch let go"),
                // Closing the connection ends it too.
                Err(e) => tracing::debug!("idn-node: letting go of the auto-switch: {e}"),
            }
        }
        match was {
            Inner::Hosted(h) => {
                tracing::info!("idn-node: stopping the hosted IDN Node");
                h.stop()
            }
            _ => Ok(()),
        }
    }
}

/// What a site notice says happened ([`SiteNotice`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteNoticeKind {
    /// The Node switched its active site (`site_switched`).
    Switched,
    /// A remembered site refused this machine's certificate (`site_revoked`).
    Revoked,
    /// A site joined beyond the most the Node remembers (`too_many_sites`).
    TooMany,
}

/// One of the Node's site notices, as Vesper shows it: the latest is kept
/// ([`MachineNode::site_notice`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteNotice {
    /// What happened.
    pub kind: SiteNoticeKind,
    /// The site it is about: switched to, or the one that revoked this machine (its name as
    /// the Node remembers it, else its id; a revocation without an id: its server).
    pub site: Option<String>,
    /// Switched from (its name, else its id; `None` when no site was active).
    pub from: Option<String>,
    /// Switched by the Node itself (`why` is `auto`), not by hand (`hand`).
    pub auto: bool,
    /// Why, as the Node said it (`site_switched`'s `why`: `hand` or `auto`).
    pub why: Option<String>,
    /// The most sites remembered (`too_many_sites`).
    pub max: Option<u32>,
    /// The Node's words.
    pub text: String,
    /// When (Unix seconds).
    pub at: u64,
}

impl SiteNotice {
    /// Takes the Node's notice `n` into `kept`, the latest one shown. A `site_revoked` with
    /// `over` (the site lets this machine in again) isn't one to show: it ends the revocation
    /// kept for that site.
    fn told(kept: &mut Option<SiteNotice>, n: &Notice, sites: &[RememberedSite]) {
        let Some(new) = SiteNotice::of(n, sites) else {
            return;
        };
        if n.fields.get("over").and_then(|v| v.as_bool()) != Some(true) {
            *kept = Some(new);
        } else if kept
            .as_ref()
            .is_some_and(|k| k.kind == new.kind && k.site == new.site)
        {
            *kept = None;
        }
    }

    /// The site notice `n` is (`None`: another kind of notice), its sites named from `sites`
    /// (the Node's remembered sites, [`Handle::sites`]).
    ///
    /// The Node's fields: `site_switched` has `from` and `to` (site ids; `from` null when no
    /// site was active), `from_name` and `to_name`, and `why` (exactly `hand` or `auto`);
    /// `site_revoked` has `site` (the site's id, never its name) and `server`;
    /// `too_many_sites` has `max`. An id is shown as its site's name when a remembered site
    /// has that id, else as the id itself.
    pub fn of(n: &Notice, sites: &[RememberedSite]) -> Option<SiteNotice> {
        let kind = match n.event.as_str() {
            "site_switched" => SiteNoticeKind::Switched,
            "site_revoked" => SiteNoticeKind::Revoked,
            "too_many_sites" => SiteNoticeKind::TooMany,
            _ => return None,
        };
        let field = |k: &str| {
            n.fields
                .get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        // A site id as its remembered site's name, else the id.
        let named = |id: String| {
            sites
                .iter()
                .find(|r| !r.id.is_empty() && r.id.eq_ignore_ascii_case(&id))
                .map(|r| r.name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .unwrap_or(id)
        };
        let why = field("why");
        let (site, from) = match kind {
            SiteNoticeKind::Switched => (
                field("to_name").or_else(|| field("to").map(named)),
                field("from_name").or_else(|| field("from").map(named)),
            ),
            SiteNoticeKind::Revoked => (field("site").map(named).or_else(|| field("server")), None),
            SiteNoticeKind::TooMany => (None, None),
        };
        Some(SiteNotice {
            kind,
            site,
            from,
            auto: kind == SiteNoticeKind::Switched && why.as_deref() == Some("auto"),
            why,
            max: n
                .fields
                .get("max")
                .and_then(|v| v.as_u64())
                .and_then(|m| u32::try_from(m).ok()),
            text: n.text.clone(),
            at: n.at,
        })
    }
}

impl SiteNotice {
    /// As Vesper's wire types carry it (`GET state` of a box, the server's `idnNode`).
    pub fn to_wire(&self) -> protocol::IdnSiteNotice {
        protocol::IdnSiteNotice {
            kind: match self.kind {
                SiteNoticeKind::Switched => protocol::IdnSiteNoticeKind::Switched,
                SiteNoticeKind::Revoked => protocol::IdnSiteNoticeKind::Revoked,
                SiteNoticeKind::TooMany => protocol::IdnSiteNoticeKind::TooMany,
            },
            site: self.site.clone(),
            from: self.from.clone(),
            auto: self.auto,
            max: self.max,
            text: self.text.clone(),
            at: self.at,
        }
    }
}

/// A remembered site as Vesper's wire types carry it.
pub fn site_to_wire(r: &RememberedSite) -> protocol::IdnSite {
    protocol::IdnSite {
        name: r.name.clone(),
        id: (!r.id.is_empty()).then(|| r.id.clone()),
        server: r.server.clone(),
        active: r.active,
        found: r.found,
        joined: r.joined,
        revoked: r.revoked,
        locked: r.locked,
    }
}

impl<B> MachineNode<B>
where
    B: Backend + Send + Sync + 'static,
    B::Handle: Send,
{
    /// Keeps a client's connection to its Node every `every` ([`MachineNode::keep`]: the hold
    /// taken again soon after the Node restarts, its notices read) on a thread of its own,
    /// until `node` is stopped or dropped. Nothing is done while the Node is hosted here.
    pub fn keep_every(node: &Arc<Self>, every: std::time::Duration) {
        let weak = Arc::downgrade(node);
        let spawned = std::thread::Builder::new()
            .name("idn-node-keep".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(every);
                    let Some(n) = weak.upgrade() else { break };
                    match &*lock(&n.inner) {
                        Inner::Stopped => break,
                        Inner::Client(_) => {}
                        _ => continue,
                    }
                    n.keep();
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("idn-node: can't keep the client connection: {e}");
        }
    }
}

impl<B: Backend> MachineNode<B> {
    /// The remembered sites and the latest site notice, as the wire types carry them (empty
    /// and `None` without a Node).
    pub fn sites_wire(&self) -> (Vec<protocol::IdnSite>, Option<protocol::IdnSiteNotice>) {
        (
            self.sites().iter().map(site_to_wire).collect(),
            self.site_notice().map(|n| n.to_wire()),
        )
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

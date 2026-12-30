//! The PC's link: an IDN Node hosted in this process with the link and no local API (IDN's
//! `idn_node::host::Config::hosted`, idn-link.md §L.9.1), so nothing else on the machine can
//! enrol it or use it through a port. Its state (its key, its site, the site's addresses)
//! is in a folder of the host's own; it joins only by the token given (`auto_site = false`:
//! it never asks a site it finds on the network). IDN keeps the link up and reconnects by
//! itself; the site's newest addresses come with every connection.
//!
//! One Node per machine: where another Vesper program (a Vesper server, Vesper Mosaic
//! Display) hosts the machine's Node, the PC's link is that Node's
//! ([`LinkNode::machine`], through the Node's local API, [`crate::local`]); no second Node
//! (with its own site clock and listener) is started.
//!
//! Blocking: [`LinkNode::start`], [`LinkNode::enrol`], [`LinkNode::leave`],
//! [`LinkNode::state`] and [`LinkNode::stop`] wait; call them from `spawn_blocking` or a
//! thread of their own.

use crate::here::Here;
use crate::local::LocalApi;
use crate::proxy::{Classed, Duplex, Opener};
use idn_node::host::{self, Config, Handle, Place};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The link as the Launcher reports it (`GET /launcher/v1/link`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkState {
    /// The PC has joined a site over the link.
    pub enrolled: bool,
    /// The link is up now.
    pub connected: bool,
    /// `quic` or `websocket`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    /// Where it is linked to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Its last error.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Joined with a token that waits (IDN's `Status::waiting`): the site has this machine's
    /// request and nobody admitted it yet (the site's name, when it gave one). It asks again by
    /// itself; `None` once joined, refused or given up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    /// Why a join with a token that waits ended without joining (refused, or its request ran
    /// out: IDN's `Status::waiting_error`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_error: Option<String>,
}

/// The PC's link: a Node hosted here with its link, or the machine's Node another program
/// hosts.
pub struct LinkNode {
    via: Via,
    state: PathBuf,
}

enum Via {
    /// A Node of this process's own.
    Hosted {
        node: Option<Handle>,
        link: idn_node::link::handle::LinkHandle,
        /// Its IPC endpoint, where the PC's apps connect to it ([`LinkNode::node_endpoint`]).
        endpoint: String,
    },
    /// The machine's Node, through its local API.
    Machine(LocalApi),
    /// No Node: the site's server runs on this PC ([`crate::here`]).
    Here(Here),
}

impl std::fmt::Debug for LinkNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkNode")
            .field("state", &self.state)
            .field("machine", &self.machine_api().map(LocalApi::addr))
            .finish()
    }
}

/// A distinct endpoint per Node this process starts.
static STARTED: AtomicU64 = AtomicU64::new(0);

/// The Node's endpoint: a short path (a socket's is limited), in the runtime folder.
fn endpoint() -> String {
    let n = STARTED.fetch_add(1, Ordering::Relaxed);
    #[cfg(unix)]
    {
        let dir = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        dir.join(format!("vesper-link-{}-{n}.sock", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\vesper-link-{}-{n}", std::process::id())
    }
}

impl LinkNode {
    /// Starts the Node with its state in `state` (made if missing; a new one joins only by
    /// token). Blocks until it runs.
    pub fn start(state: &Path) -> io::Result<LinkNode> {
        std::fs::create_dir_all(state)?;
        let settings = state.join("node.toml");
        if !settings.exists() {
            // Joined by the pairing's token only, never by finding a site on the network.
            std::fs::write(&settings, "auto_site = false\n")?;
        }
        let endpoint = endpoint();
        let mut cfg = Config::hosted(Place {
            state: state.to_path_buf(),
            endpoint: endpoint.clone(),
            system: false,
        });
        cfg.link = true;
        cfg.local_api = None;
        cfg.panel = false;
        let node = host::start(cfg)?;
        let link = node
            .link()
            .ok_or_else(|| io::Error::other("the hosted Node runs no link"))?
            .clone();
        Ok(LinkNode {
            via: Via::Hosted {
                node: Some(node),
                link,
                endpoint,
            },
            state: state.to_path_buf(),
        })
    }

    /// The machine's Node another program hosts, through its local API `api`: nothing is
    /// started. `state` is the caller's folder for what it keeps of the link (not the
    /// Node's).
    pub fn machine(api: LocalApi, state: &Path) -> LinkNode {
        LinkNode {
            via: Via::Machine(api),
            state: state.to_path_buf(),
        }
    }

    /// The site's server is on this PC: straight to it, no Node ([`crate::here`]). `state`: as
    /// for [`LinkNode::machine`].
    pub fn here(server: Here, state: &Path) -> LinkNode {
        LinkNode {
            via: Via::Here(server),
            state: state.to_path_buf(),
        }
    }

    /// The link is the way to the server on this PC ([`LinkNode::here`]).
    pub fn is_here(&self) -> bool {
        matches!(self.via, Via::Here(_))
    }

    /// The machine's Node's local API when the link is that Node's ([`LinkNode::machine`]).
    pub fn machine_api(&self) -> Option<&LocalApi> {
        match &self.via {
            Via::Machine(api) => Some(api),
            Via::Hosted { .. } | Via::Here(_) => None,
        }
    }

    /// The IPC endpoint of the Node hosted here, where the PC's apps connect to it as IDN
    /// programs (IDN's `node::Node::connect_to`: Transept receives its previews as IDN media
    /// through it). `None` for the machine's Node another program hosts: that one is on the
    /// machine's own endpoint, which IDN's `Node::connect` finds by itself.
    pub fn node_endpoint(&self) -> Option<&str> {
        match &self.via {
            Via::Hosted { endpoint, .. } => Some(endpoint),
            Via::Machine(_) | Via::Here(_) => None,
        }
    }

    /// Its state folder.
    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// Joins the site with enrolment token `token` (`IDNJ1-…`; [`crate::lan_first`] puts the
    /// server's LAN address first). Blocks until the site answered, waiting up to `wait` for
    /// the link to have started. With a token that waits (an off-site join's) the answer is
    /// only that the site has the request: the state's [`LinkState::waiting`] is set, nothing
    /// is enrolled, and IDN asks again by itself until an administrator admits or refuses it.
    pub fn enrol(&self, token: &str, wait: std::time::Duration) -> io::Result<LinkState> {
        let until = std::time::Instant::now() + wait;
        loop {
            let tried = match &self.via {
                Via::Hosted { link, .. } => link.enrol(token).map(|_| ()),
                Via::Machine(api) => api.enrol(token),
                Via::Here(_) => Ok(()),
            };
            match tried {
                Ok(()) => return Ok(self.state()),
                Err(e)
                    if e.kind() == io::ErrorKind::NotConnected
                        && std::time::Instant::now() < until =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Leaves the site (the PC unpaired). The machine's Node another program hosts isn't
    /// taken out of its site: its membership is that program's.
    pub fn leave(&self) -> io::Result<()> {
        match &self.via {
            Via::Hosted { link, .. } => link.leave(),
            Via::Machine(_) | Via::Here(_) => Ok(()),
        }
    }

    /// The link now.
    pub fn state(&self) -> LinkState {
        let got = match &self.via {
            Via::Hosted { link, .. } => link.status().map(|s| LinkState {
                enrolled: s.enrolled,
                connected: s.connected,
                transport: s.transport.map(str::to_owned),
                address: s.address,
                error: s.last_error,
                waiting: s.waiting,
                waiting_error: s.waiting_error,
            }),
            Via::Machine(api) => api.status(),
            Via::Here(server) => Ok(server.state()),
        };
        got.unwrap_or_else(|e| LinkState {
            error: Some(e.to_string()),
            ..LinkState::default()
        })
    }

    /// Opens streams to the server's Vesper API ([`protocol::LINK_API_SERVICE`]) for the
    /// proxy ([`crate::proxy::Proxy::start`]), each opened in the class the proxy asks and
    /// moved to each later request's ([`crate::class`]); the server sends its side in the
    /// same class (IDN's `serve_streams`: "unless the opener asked for another"; then per
    /// request, `vesper_server::link_api`). Through the machine's Node another program hosts,
    /// the same: its local API's `GET /streams/{service}?class=` and a `{"class"}` message for
    /// each change ([`LocalApi::open`]).
    pub fn opener(&self) -> Opener {
        self.opener_for(protocol::LINK_API_SERVICE)
    }

    /// As [`LinkNode::opener`], to site service `service`: [`protocol::LINK_PAIRING_SERVICE`]
    /// for a PC that joined with an off-site join token and isn't paired yet (the site lets
    /// it open nothing else).
    pub fn opener_for(&self, service: &'static str) -> Opener {
        match &self.via {
            Via::Hosted { link, .. } => {
                let link = link.clone();
                Arc::new(move |class| -> crate::proxy::Opening {
                    let link = link.clone();
                    Box::pin(async move {
                        let s = link.open_stream(service, class).await?;
                        Ok(Box::new(Classed::new(s, |s, c| s.set_class(c))) as Box<dyn Duplex>)
                    })
                })
            }
            Via::Machine(api) => {
                let api = api.clone();
                Arc::new(move |class| -> crate::proxy::Opening {
                    let api = api.clone();
                    Box::pin(async move { api.open(service, class).await })
                })
            }
            Via::Here(server) => {
                let server = *server;
                Arc::new(move |_class| -> crate::proxy::Opening {
                    Box::pin(async move { Ok(Box::new(server.open().await?) as Box<dyn Duplex>) })
                })
            }
        }
    }

    /// The site's media library over the link (`LinkHandle::library`: the one the site's
    /// Site Manager serves, for machines it lets open it). Only a Node of this process's own
    /// (`Unsupported` otherwise). Blocking.
    pub fn library(&self, timeout: std::time::Duration) -> io::Result<idn_library::Library> {
        match &self.via {
            Via::Hosted { link, .. } => link.library(timeout),
            Via::Machine(_) | Via::Here(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the machine's Node is another program's",
            )),
        }
    }

    /// Opens a stream to site service `service` (as [`LinkNode::opener`] does for the Vesper
    /// API), sent in bulk.
    pub async fn open(&self, service: &str) -> io::Result<Box<dyn Duplex>> {
        match &self.via {
            Via::Hosted { link, .. } => {
                let s = link
                    .open_stream(service, idn_link::stream::Class::Bulk)
                    .await?;
                Ok(Box::new(Classed::new(s, |s, c| s.set_class(c))) as Box<dyn Duplex>)
            }
            Via::Machine(api) => api.open(service, idn_link::stream::Class::Bulk).await,
            Via::Here(server) => Ok(Box::new(server.open().await?) as Box<dyn Duplex>),
        }
    }

    /// Offers link service `service` from this Node to the site (each stream the site opens to
    /// it goes to `handler`, on the link's runtime: spawn anything long), its side sent in
    /// `class`. Only a Node of this process's own (`Unsupported` for the machine's Node another
    /// program hosts: that program offers its own services); `NotConnected` until its link has
    /// started.
    pub fn serve(
        &self,
        service: &str,
        class: idn_link::stream::Class,
        handler: impl Fn(idn_node::link::streams::Incoming) + Send + Sync + 'static,
    ) -> io::Result<()> {
        match &self.via {
            Via::Hosted { link, .. } => link.serve_streams(service, class, handler),
            Via::Machine(_) | Via::Here(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the machine's Node is another program's: it offers its own services",
            )),
        }
    }

    /// Stops the Node (its link ends) when it is this process's own; the machine's Node
    /// another program hosts runs on. Blocks until it has.
    pub fn stop(mut self) -> io::Result<()> {
        match &mut self.via {
            Via::Hosted { node, .. } => match node.take() {
                Some(n) => n.stop(),
                None => Ok(()),
            },
            Via::Machine(_) | Via::Here(_) => Ok(()),
        }
    }
}

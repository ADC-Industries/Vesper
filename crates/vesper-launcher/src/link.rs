//! The PC's link to its site (`docs/REMOTE-ACCESS-PLAN.md`, R3): owner's decision, all app
//! traffic goes through IDN's link, the LAN included. The Launcher keeps ONE link per PC:
//!
//! - **Joined at pairing:** the site's answer to this Launcher's pairing carries an enrolment
//!   token (`PairResponse.linkToken`); the Launcher starts an IDN Node of its own with the
//!   link and no local API (`vesper_link_client::node::LinkNode`, state in
//!   `<state>/link-node/`) and joins with it, the server's LAN address (the one it paired
//!   with, IDN's link ports) put first, then the site's public addresses. IDN keeps the link
//!   up, reconnects by itself and remembers the site's newest addresses.
//! - **The local proxy** on `127.0.0.1:<any port>` carries each connection an app opens to
//!   the server's Vesper API over the link (HTTP and WebSocket alike); the apps learn its
//!   address from `GET /launcher/v1/link` ([`protocol::LauncherLink`]).
//! - **One Node per machine:** on a machine with a Vesper server or Vesper Mosaic Display
//!   installed, that program hosts the machine's IDN Node, with the link and its local API
//!   (`vesper_idn_host`, "The machine's link"). The Launcher then starts no Node of its own
//!   (a second one would run a second site clock and listener): it joins with the token
//!   through that Node's local API and its proxy opens streams there
//!   (`vesper_link_client::node::LinkNode::machine`). While that program is stopped (an
//!   update) the link waits for it (the token stays in the keys' file). A product installed
//!   or removed later moves the link to the right Node at the next look; the Node it moves
//!   to joins only with a new pairing's token (pair again).
//! - **On the server's own PC** (the Vesper server installed here runs the site this PC is in)
//!   there is no link: the machine's Node is the site's own, in it without one. The proxy goes
//!   straight to that server on loopback ([`vesper_link_client::here`]), so neither the
//!   machine's network nor its address matters. Which it is, is asked of the server here
//!   (its site's ID) before anything else is started.
//! - **Started again** with the Launcher while the machine is in its site and the Node's
//!   folder (or, on the machine's Node, the mark that it joined) is there; **left and
//!   removed** when the machine leaves its site (the machine's Node another program hosts
//!   stays in its site: its membership is that program's). The pairing's
//!   token is kept in the keys' file (`site.json`, [`vesper_client::SiteKeys::link_token`],
//!   owner only) until the PC has joined with it, so a Launcher restarted in between still
//!   joins; a new pairing's token replaces a running link.
//! - **Pair again:** a PC in a site with app keys but no link and no token (paired before the
//!   link existed) has nothing to reach its server through: `GET /launcher/v1/link` says
//!   `pairAgain`, and the apps and the Launcher's window ask to pair this PC again (no
//!   migration).
//! - **The proxy's port** is [`protocol::LINK_PROXY_PORT`] when free (any free one
//!   otherwise), so an app's connection through it comes back after a Launcher restart.
//!
//! - **Joined off site first** ([`crate::offsite`]): a PC asking to join with an off-site join
//!   token holds a Node that is on no site yet ([`LinkSlot::asking`]); admitted, it runs a
//!   link whose proxy opens only the site's pairing
//!   service ([`protocol::LINK_PAIRING_SERVICE`]; [`PcLink::pairing_only`]) and is not offered
//!   to the apps; once paired, the same Node's proxy opens the Vesper API, and the keys' file
//!   names the proxy as the site's server ([`vesper_client::SiteKeys::via_link`]).
//!
//! [`run`] does all of it, looking every [`LOOK_EVERY`].

use crate::launcher::Launcher;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vesper_link_client::local::LocalApi;
use vesper_link_client::node::LinkNode;
use vesper_link_client::proxy::{self, Proxy};

/// How often [`run`] looks whether the link should run.
pub const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long a join waits for the Node's link to start.
const ENROL_WAIT: Duration = Duration::from_secs(30);
/// A link that didn't start is tried again this long after (a new token: at once).
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The running link: the Node and its proxy.
pub struct PcLink {
    pub(crate) node: Arc<LinkNode>,
    pub(crate) proxy: Proxy,
    /// Joined off site and not paired yet: the proxy opens the site's pairing service only
    /// ([`crate::offsite`]), and the apps aren't given it.
    pub(crate) pairing_only: bool,
}

/// In the link's folder: the PC joined through the machine's Node (no Node of its own).
const ON_MACHINE_NODE: &str = "machine-node";
/// In the link's folder: the site's server is on this PC, reached straight (no Node, no link).
const HERE: &str = "own-server";
/// In the link's folder: the PC joins the site with an off-site join token and isn't paired
/// yet ([`crate::offsite`]; never the token): `asking <unix seconds>` while it asks to join
/// (since when), empty once admitted. Removed once it is paired.
pub(crate) const OFF_SITE: &str = "off-site-join";

/// What the Launcher keeps of the link (the pairing's token is in the keys' file).
#[derive(Default)]
pub struct LinkSlot {
    /// The link while it runs.
    pub(crate) running: Mutex<Option<PcLink>>,
    /// An off-site join asking to join ([`crate::offsite`]): its Node, on no site yet (no
    /// proxy, nothing of the site reachable) until an administrator there admits it.
    pub(crate) asking: Mutex<Option<Arc<LinkNode>>>,
    /// Why it couldn't start, last.
    pub(crate) error: Mutex<Option<String>>,
    /// The Vesper server on this PC hasn't said yet whether this PC's site is its own (it is
    /// starting, updating or stopped): what the link goes through waits for that.
    pub(crate) unsure: std::sync::atomic::AtomicBool,
    /// When it last failed to start, and the pairing's token it tried (`None`: none; another
    /// token is tried at once).
    pub(crate) failed: Mutex<Option<(std::time::Instant, Option<String>)>>,
    /// The off-site join's pairing loop now ([`crate::offsite`]): a loop whose number this no
    /// longer is stops (cancelled, left, joined again).
    pub(crate) off_site_gen: std::sync::atomic::AtomicU64,
    /// An off-site join is getting onto the link now: nothing else starts a Node meanwhile.
    pub(crate) off_site_busy: std::sync::atomic::AtomicBool,
    /// Leaves of the link under way ([`Leaving`]): no Node starts in the link's folder until
    /// they are done (each removes that folder when it ends).
    pub(crate) leaving: Arc<AtomicUsize>,
}

impl LinkSlot {
    /// A leave of the link is under way ([`Leaving`]).
    pub(crate) fn leaving(&self) -> bool {
        self.leaving.load(Ordering::SeqCst) > 0
    }

    /// A leave of the link starts: counted until the returned mark is dropped. Made while the
    /// running link is taken (under its lock), so whoever sees no link sees the leave.
    pub(crate) fn leave_starts(&self) -> Leaving {
        self.leaving.fetch_add(1, Ordering::SeqCst);
        Leaving(self.leaving.clone())
    }
}

/// One leave of the site's link under way (its Node leaving and stopping, the link's folder
/// being removed, on a thread): counted in [`LinkSlot::leaving`] until dropped. A Node started
/// in that folder meanwhile would have its state removed under it.
pub(crate) struct Leaving(Arc<AtomicUsize>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Waits (blocking) until no leave of the link is under way (`leaving`), at most `within`:
/// `false` if one still is.
pub(crate) fn wait_left(leaving: &AtomicUsize, within: Duration) -> bool {
    let until = std::time::Instant::now() + within;
    while leaving.load(Ordering::SeqCst) > 0 {
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Launcher {
    /// The link Node's state folder.
    pub fn link_dir(&self) -> PathBuf {
        self.config().state_dir.join("link-node")
    }

    /// The machine's Node another Vesper program installed here hosts (a Vesper server, else
    /// Vesper Mosaic Display): that program's name and the Node's local API, the token read
    /// from that program's Node folder. `None`: none here, the Launcher hosts the link's Node
    /// itself.
    pub(crate) fn machine_node_api(&self) -> Option<(&'static str, std::io::Result<LocalApi>)> {
        let sys = &self.config().system;
        let (name, data) = if self.product_installed(protocol::PRODUCT_ID) {
            ("the Vesper server", sys.server_data_dir.clone())
        } else if self.product_installed(crate::mosaic_display::PRODUCT_ID) {
            ("Vesper Mosaic Display", sys.mosaic_display_state.clone())
        } else {
            return None;
        };
        Some((
            name,
            LocalApi::from_token_file(
                vesper_idn_host::LINK_API,
                &vesper_idn_host::api_token_path(&data),
            ),
        ))
    }

    /// `GET /launcher/v1/link`.
    pub fn link_view(&self) -> protocol::LauncherLink {
        let error = lock(&self.link.error).clone();
        let site = self.site();
        let (name, server_id) = site
            .as_ref()
            .map(|s| {
                let name = if s.site_name.is_empty() {
                    s.server_name.clone()
                } else {
                    s.site_name.clone()
                };
                (
                    Some(name),
                    Some(s.server_id.clone()).filter(|i| !i.is_empty()),
                )
            })
            .unwrap_or_default();
        let view = match lock(&self.link.running).as_ref() {
            // Joined off site, not paired: nothing of the server's for the apps yet.
            Some(l) if l.pairing_only => {
                let s = l.node.state();
                protocol::LauncherLink {
                    enrolled: s.enrolled,
                    connected: s.connected,
                    transport: s.transport,
                    address: s.address,
                    error: s.error.or(error),
                    ..Default::default()
                }
            }
            Some(l) => {
                let s = l.node.state();
                protocol::LauncherLink {
                    proxy: Some(l.proxy.url()),
                    enrolled: s.enrolled,
                    connected: s.connected,
                    transport: s.transport,
                    address: s.address,
                    error: s.error.or(error),
                    node_endpoint: l.node.node_endpoint().map(str::to_owned),
                    ..Default::default()
                }
            }
            None => protocol::LauncherLink {
                error,
                pair_again: !self.link.unsure.load(Ordering::SeqCst)
                    && site
                        .as_ref()
                        .is_some_and(|s| needs_pairing_again(s, &self.link_dir())),
                ..Default::default()
            },
        };
        protocol::LauncherLink {
            site: name,
            server_id,
            ..view
        }
    }

    /// Whether the Vesper server on this PC is the one of `site`, the site this PC is in: it was
    /// paired with it at this PC's own address (whatever that server says of itself since: its
    /// site restored, renamed or not up yet), or it runs that site. `None` while it doesn't say
    /// (it is starting, updating or stopped). Blocking.
    fn own_server(&self, site: &vesper_client::SiteKeys) -> Option<bool> {
        if paired_here(site) {
            return Some(true);
        }
        let base = self.local_server().ok()?;
        let who = vesper_client::Client::new(&base)
            .with_timeout(Duration::from_secs(3))
            .server()
            .ok()?;
        Some(is_own(site, &who.id.to_string(), who.site_id.as_deref()))
    }

    /// Where the server on this PC answers, for a PC in its site: the address it was paired at
    /// when that is this PC's own, else the server's usual one.
    fn own_server_at(&self) -> std::io::Result<vesper_link_client::here::Here> {
        let base = match self.site().filter(paired_here) {
            Some(s) => s.server,
            None => self.local_server().map_err(std::io::Error::other)?,
        };
        vesper_link_client::here::Here::new(&base)
    }

    /// The site's server is on this PC: the apps' proxy goes straight to it.
    async fn link_here(self: &Arc<Self>) {
        // (A Node of the Launcher's own from before leaves the site's machines.)
        self.link_drop(true).await;
        let dir = self.link_dir();
        let started = async {
            let server = self.own_server_at()?;
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(HERE), b"")?;
            let node = LinkNode::here(server, &dir);
            let proxy = start_proxy(&node).await?;
            Ok::<_, std::io::Error>(PcLink {
                node: Arc::new(node),
                proxy,
                pairing_only: false,
            })
        }
        .await;
        match started {
            Ok(l) => {
                tracing::info!("the site's server is on this PC: its apps reach it straight");
                // The pairing's token is for a link: none is needed.
                self.link_token_used();
                *lock(&self.link.error) = None;
                *lock(&self.link.failed) = None;
                *lock(&self.link.running) = Some(l);
            }
            Err(e) => {
                tracing::warn!("the way to the server on this PC didn't start: {e}");
                *lock(&self.link.error) = Some(e.to_string());
            }
        }
    }

    /// One look: starts the link (joining with a pairing's token) while the machine is in its
    /// site; leaves and removes it once the machine isn't.
    pub async fn link_look(self: &Arc<Self>) {
        let site = self.site();
        let (host, machine) = match self.machine_node_api() {
            Some((name, api)) => (Some(name), Some(api)),
            None => (None, None),
        };
        // A product installed or removed since: the link moves to the machine's one Node.
        // (Not an off-site join waiting to be paired: its pairing loop owns it.)
        let server_here =
            self.product_installed(protocol::PRODUCT_ID) || site.as_ref().is_some_and(paired_here);
        let wrong = lock(&self.link.running).as_ref().is_some_and(|l| {
            !l.pairing_only
                && if l.node.is_here() {
                    !server_here
                } else {
                    l.node.machine_api().is_some() != machine.is_some()
                }
        });
        if wrong {
            self.link_drop(false).await;
            tracing::warn!(
                "the PC's link moves to the machine's IDN Node (a Vesper program installed or removed here): it joins there with the next pairing"
            );
        }
        let running = lock(&self.link.running).is_some();
        let pairing_only = lock(&self.link.running)
            .as_ref()
            .is_some_and(|l| l.pairing_only);
        // A leave of the link under way (read after the link: one taken meanwhile is seen):
        // no Node starts in its folder until it is done; the next look goes on.
        if self.link.leaving() {
            return;
        }
        let asking = lock(&self.link.asking).is_some();
        // The site's server may be on this PC: straight to it then, whatever ran before.
        let here = lock(&self.link.running)
            .as_ref()
            .is_some_and(|l| l.node.is_here());
        let mut unsure = false;
        if let Some(s) = site.clone()
            && server_here
            && !here
            && !pairing_only
            && !asking
        {
            let me = self.clone();
            let own = tokio::task::spawn_blocking(move || me.own_server(&s))
                .await
                .unwrap_or(None);
            if own == Some(true) {
                self.link.unsure.store(false, Ordering::SeqCst);
                return self.link_here().await;
            }
            unsure = own.is_none();
        }
        self.link.unsure.store(unsure, Ordering::SeqCst);
        if unsure && !running {
            *lock(&self.link.error) =
                Some("the Vesper server on this PC isn't running (yet)".to_string());
            return;
        }
        match site {
            // An off-site join waiting to be paired: its pairing loop owns the link.
            None if pairing_only => {}
            // An off-site join asking to join: its own loop owns the Node.
            None if asking => {}
            None if running => {
                self.link_drop(true).await;
                tracing::info!("the PC's link: left with the site");
            }
            // Joined off site before a restart, not paired yet: on the link again, asking.
            None if !self
                .link
                .off_site_busy
                .load(std::sync::atomic::Ordering::SeqCst)
                && crate::offsite::waiting_to_pair(&self.link_dir()) =>
            {
                self.off_site_resume().await;
            }
            // Paired after joining off site: the same link, now to the Vesper API.
            Some(_) if pairing_only => {
                self.off_site_paired().await;
            }
            // A new pairing's token while a link runs: that link is the old pairing's.
            Some(site) if running && site.link_token.is_some() => {
                self.link_drop(false).await;
                tracing::info!("the PC's link: a new pairing, joining again");
            }
            Some(site) if !running => {
                // A token the site no longer takes (it lives an hour): pair again.
                if site.link_token.is_some() && token_expired(&site.joined_at, chrono::Utc::now()) {
                    tracing::warn!(
                        "the PC's link: the pairing's token expired before it was used; pair this PC again"
                    );
                    self.link_token_used();
                    return;
                }
                let token = site.link_token.clone();
                let had_token = token.is_some();
                if token.is_none() && !joined_before(&self.link_dir()) {
                    return; // Never joined: a site that gives no token, or paired before.
                }
                if let Some(Err(e)) = &machine {
                    // The machine's Node isn't up yet (its program starting, updating or
                    // stopped): the token waits in the keys' file for the next look.
                    tracing::debug!("the PC's link waits for the machine's IDN Node: {e}");
                    *lock(&self.link.error) = Some(machine_node_down(host, e));
                    return;
                }
                // A failed start is tried again after a while, a new pairing's token at once.
                if lock(&self.link.failed)
                    .as_ref()
                    .is_some_and(|(t, with)| t.elapsed() < RETRY_AFTER && *with == token)
                {
                    return;
                }
                let dir = self.link_dir();
                let server = site.server.clone();
                let tried = token.clone();
                let started = tokio::task::spawn_blocking(move || {
                    let node = match machine {
                        // The machine's one Node, another program's: none started here.
                        Some(api) => {
                            std::fs::create_dir_all(&dir)?;
                            LinkNode::machine(api?, &dir)
                        }
                        None => LinkNode::start(&dir)?,
                    };
                    let dir = node.state_dir().to_path_buf();
                    if let Some(t) = token {
                        let first = vesper_link_client::server_host(&server)
                            .map(|h| {
                                vesper_link_client::lan_urls(
                                    &h,
                                    protocol::LINK_HTTP_PORT,
                                    protocol::LINK_QUIC_PORT,
                                )
                            })
                            .unwrap_or_default();
                        let joined = vesper_link_client::lan_first(&t, &first)
                            .and_then(|t| node.enrol(&t, ENROL_WAIT));
                        if let Err(e) = joined {
                            // Nothing half-joined is kept: the next pairing's token starts over.
                            let _ = node.stop();
                            let _ = std::fs::remove_dir_all(&dir);
                            return Err(if token_refused(e.kind()) { refused(e) } else { e });
                        }
                        if node.machine_api().is_some() {
                            std::fs::write(dir.join(ON_MACHINE_NODE), b"")?;
                        }
                        tracing::info!(server = %server, on_machine_node = node.machine_api().is_some(), "the PC joined its site over the link");
                    }
                    Ok::<_, std::io::Error>(node)
                })
                .await;
                // Single use: once joined, it goes from the keys' file.
                if had_token && matches!(&started, Ok(Ok(_))) {
                    self.link_token_used();
                }
                let node = match started {
                    Ok(Ok(n)) => Arc::new(n),
                    Ok(Err(e)) if is_refused(&e) => {
                        // The site won't take it (used, revoked, not its own): trying again
                        // can't help. It goes; the PC is paired again.
                        tracing::warn!(
                            "the PC's link: the site refused the pairing's token ({e}); pair this PC again"
                        );
                        self.link_token_used();
                        *lock(&self.link.error) = Some(format!(
                            "the site refused this PC's link ({e}): pair this PC again"
                        ));
                        *lock(&self.link.failed) = None;
                        return;
                    }
                    Ok(Err(e)) => {
                        tracing::warn!("the PC's link didn't start: {e}");
                        let why = if host.is_some() && e.kind() == std::io::ErrorKind::NotConnected
                        {
                            machine_node_down(host, &e)
                        } else {
                            e.to_string()
                        };
                        *lock(&self.link.error) = Some(why);
                        *lock(&self.link.failed) = Some((std::time::Instant::now(), tried));
                        return;
                    }
                    Err(e) => {
                        *lock(&self.link.error) = Some(e.to_string());
                        *lock(&self.link.failed) = Some((std::time::Instant::now(), tried));
                        return;
                    }
                };
                match start_proxy(&node).await {
                    Ok(p) => {
                        *lock(&self.link.error) = None;
                        if site.via_link {
                            self.via_link_server(&p.url());
                        }
                        *lock(&self.link.running) = Some(PcLink {
                            node,
                            proxy: p,
                            pairing_only: false,
                        });
                    }
                    Err(e) => {
                        tracing::warn!("the PC's link: its proxy didn't start: {e}");
                        *lock(&self.link.error) = Some(format!("the proxy: {e}"));
                        *lock(&self.link.failed) = Some((std::time::Instant::now(), None));
                        // (The Node stops as it drops here.)
                    }
                }
            }
            _ => {}
        }
    }
}

impl Launcher {
    /// A PC joined off site ([`vesper_client::SiteKeys::via_link`]) reaches its server through
    /// the proxy at `url`: the keys' file says so when the proxy's port changed (taken).
    pub(crate) fn via_link_server(&self, url: &str) {
        let mut g = lock(&self.site);
        let Some(s) = g.as_mut().filter(|s| s.via_link && s.server != url) else {
            return;
        };
        let mut next = s.clone();
        next.server = url.to_string();
        match next.write(&crate::setup::site_path(&self.config().state_dir)) {
            Ok(()) => {
                tracing::info!(proxy = %url, "the PC's link: the site's server is reached through the proxy here");
                *s = next;
            }
            Err(e) => {
                tracing::warn!("the PC's link: noting the proxy's address in the keys' file: {e}")
            }
        }
    }

    /// Stops the running link and removes its Node's state; `leave`: leaves the site first
    /// (the machine left it; a new pairing's link replaces an old one without).
    pub(crate) async fn link_drop(&self, leave: bool) {
        let (l, leaving) = {
            let mut running = lock(&self.link.running);
            let leaving = running.is_some().then(|| self.link.leave_starts());
            (running.take(), leaving)
        };
        let dir = self.link_dir();
        let Some(l) = l else { return };
        drop(l.proxy);
        let node = l.node;
        let _ = tokio::task::spawn_blocking(move || {
            if leave && let Err(e) = node.leave() {
                tracing::warn!("the PC's link: leaving the site: {e}");
            }
            if let Ok(n) = Arc::try_unwrap(node) {
                let _ = n.stop();
            }
            let _ = std::fs::remove_dir_all(&dir);
            drop(leaving);
        })
        .await;
    }
}

/// The apps' proxy onto `node`, on its usual port when that is free, else on any.
async fn start_proxy(node: &LinkNode) -> std::io::Result<Proxy> {
    let at = |port: u16| std::net::SocketAddr::from(([127, 0, 0, 1], port));
    match Proxy::start(at(protocol::LINK_PROXY_PORT), node.opener(), proxy::WAIT).await {
        Ok(p) => Ok(p),
        // Taken (another program, or another user's Launcher).
        Err(_) => Proxy::start(at(0), node.opener(), proxy::WAIT).await,
    }
}

/// The server with ID `server_id`, in the site `site_id`, runs the site of `s`: it is the one
/// this PC joined through, or that site's (paired by another of its servers' addresses).
fn is_own(s: &vesper_client::SiteKeys, server_id: &str, site_id: Option<&str>) -> bool {
    match site_id {
        Some(id) if !s.site_id.is_empty() => id == s.site_id,
        Some(_) => s.server_id == server_id,
        None => false,
    }
}

/// This PC was paired with its own server (its loopback address). A PC joined off site has the
/// proxy's address there instead.
fn paired_here(s: &vesper_client::SiteKeys) -> bool {
    !s.via_link && vesper_link_client::here::Here::new(&s.server).is_ok()
}

/// The site refused a pairing's token with this answer: trying it again can't help (refused,
/// unknown, or not a token at all). Anything else (the network, the link not up yet, a
/// timeout) is tried again after [`RETRY_AFTER`].
pub fn token_refused(kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind as K;
    matches!(kind, K::PermissionDenied | K::NotFound | K::InvalidInput)
}

/// The site's refusal of the pairing's token (the join itself, not starting the Node).
#[derive(Debug)]
struct Refused(std::io::Error);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Refused {}

fn refused(e: std::io::Error) -> std::io::Error {
    std::io::Error::new(e.kind(), Refused(e))
}

/// The join's error is the site refusing the token ([`refused`]).
fn is_refused(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|i| i.is::<Refused>())
}

/// Why the link waits for the machine's Node: `host`, the program hosting it, isn't running.
fn machine_node_down(host: Option<&str>, e: &std::io::Error) -> String {
    match host {
        Some(h) => format!(
            "{h} on this PC isn't running, and this PC's link goes through its IDN Node: start it ({e})"
        ),
        None => e.to_string(),
    }
}

/// A PC in site `s` that holds app keys but has no link (no Node state in `dir`) and no
/// token to make one: paired before the link existed. Display boxes (no app keys) don't use
/// the link through the Launcher.
pub fn needs_pairing_again(s: &vesper_client::SiteKeys, dir: &std::path::Path) -> bool {
    !s.app_keys.is_empty() && s.link_token.is_none() && !joined_before(dir)
}

/// The PC joined its site over the link before (`dir`, the link's folder): its own Node's
/// state, or the mark that it joined through the machine's Node.
fn joined_before(dir: &std::path::Path) -> bool {
    ["node.toml", ON_MACHINE_NODE, HERE]
        .iter()
        .any(|f| dir.join(f).exists())
}

/// The pairing's link token, given at `joined_at` (RFC 3339), is past its life at `now` (the
/// site mints it for an hour, `PC_LINK_TOKEN_LIFE` on the server). An unreadable time: not
/// expired.
pub fn token_expired(joined_at: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    chrono::DateTime::parse_from_rfc3339(joined_at)
        .is_ok_and(|t| now.signed_duration_since(t) > chrono::TimeDelta::seconds(3600))
}

/// Keeps the PC's link while the Launcher runs.
pub async fn run(l: Arc<Launcher>) {
    loop {
        l.link_look().await;
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{PairedKey, PcApp};

    #[test]
    fn a_leave_under_way_holds_new_nodes_back_until_it_ends() {
        let slot = LinkSlot::default();
        assert!(!slot.leaving());
        assert!(wait_left(&slot.leaving, Duration::ZERO));
        let a = slot.leave_starts();
        let b = slot.leave_starts();
        assert!(slot.leaving());
        assert!(
            !wait_left(&slot.leaving, Duration::from_millis(100)),
            "not while one is under way"
        );
        drop(a);
        assert!(slot.leaving(), "the other still is");
        // Ended on another thread (as a cancelled join's leave is): the wait sees it.
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(b);
        });
        assert!(wait_left(&slot.leaving, Duration::from_secs(10)));
        assert!(!slot.leaving());
        t.join().unwrap();
    }

    fn keys() -> vesper_client::SiteKeys {
        vesper_client::SiteKeys {
            server: "http://192.0.2.10:5555".into(),
            server_name: "Main Server".into(),
            server_id: "srv-1".into(),
            site_id: "0123456789abcdef".into(),
            site_name: "Example Church".into(),
            pc_id: Some("m-1".into()),
            role: None,
            token: "idn1.launcher".into(),
            key_id: "k-launcher".into(),
            joined_at: "2026-12-01T10:00:00Z".into(),
            app_keys: [(
                PcApp::Oriel,
                PairedKey {
                    token: "idn1.oriel".into(),
                    key_id: "k-oriel".into(),
                },
            )]
            .into(),
            link_token: None,
            via_link: false,
        }
    }

    #[test]
    fn a_pc_paired_before_the_link_pairs_again() {
        let dir = tempfile::tempdir().unwrap();
        let node = dir.path().join("link-node");
        let mut k = keys();
        assert!(
            needs_pairing_again(&k, &node),
            "app keys, no link, no token"
        );
        k.link_token = Some("IDNJ1-example".into());
        assert!(!needs_pairing_again(&k, &node), "a token to join with");
        k.link_token = None;
        std::fs::create_dir_all(&node).unwrap();
        std::fs::write(node.join("node.toml"), "auto_site = false\n").unwrap();
        assert!(!needs_pairing_again(&k, &node), "joined before");
        std::fs::remove_file(node.join("node.toml")).unwrap();
        std::fs::write(node.join(ON_MACHINE_NODE), b"").unwrap();
        assert!(
            !needs_pairing_again(&k, &node),
            "joined before through the machine's Node"
        );
        let mut display = keys();
        display.app_keys.clear();
        assert!(
            !needs_pairing_again(&display, &dir.path().join("none")),
            "a display box has no apps to carry"
        );
    }

    #[test]
    fn the_server_on_this_pc_is_told_from_another_sites() {
        let mut k = keys();
        assert!(is_own(&k, "srv-2", Some("0123456789abcdef")), "its site");
        assert!(!is_own(&k, "srv-1", Some("fedcba9876543210")), "another's");
        assert!(!is_own(&k, "srv-1", None), "in no site of its own");
        assert!(!paired_here(&k), "paired at a network address");
        k.server = "http://127.0.0.1:5555".into();
        assert!(paired_here(&k));
        k.via_link = true;
        assert!(!paired_here(&k), "the proxy of a PC joined off site");
        k.site_id.clear();
        assert!(is_own(&k, "srv-1", Some("fedcba9876543210")));
        assert!(!is_own(&k, "srv-2", Some("fedcba9876543210")));
    }

    /// The PC paired at its own address, then the server's site changed its ID (restored, set up
    /// again) or isn't up yet, and the Launcher doesn't know the server as a product: still
    /// straight to that server, never "Connecting…" for good.
    #[tokio::test(flavor = "multi_thread")]
    async fn paired_at_its_own_address_it_goes_straight_to_that_server() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let answers = Arc::new(Mutex::new("HTTP/1.1 101 Switching Protocols"));
        let says = answers.clone();
        std::thread::spawn(move || {
            use std::io::{Read as _, Write as _};
            for c in server.incoming() {
                let mut c = c.unwrap();
                let mut head = [0u8; 1024];
                let _ = c.read(&mut head);
                let _ = c.write_all(format!("{}\r\n\r\n", *lock(&says)).as_bytes());
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let cfg = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join("state"),
            "keyDir": null,
            "products": [],
            "github": {"enabled": false},
        }))
        .unwrap();
        let l = Launcher::open(cfg).unwrap();
        let mut k = keys();
        k.server = format!("http://{at}");
        k.site_id = "fedcba9876543210".into();
        k.site_name.clear();
        k.link_token = Some("IDNJ1-example".into());
        *lock(&l.site) = Some(k);
        l.link_look().await;
        let view = {
            let l = l.clone();
            move || {
                let l = l.clone();
                async move {
                    tokio::task::spawn_blocking(move || l.link_view())
                        .await
                        .unwrap()
                }
            }
        };
        let v = view().await;
        assert!(v.connected && v.proxy.is_some(), "{v:?}");
        assert_eq!(v.address, Some(at.to_string()));
        // The next looks keep it.
        l.link_look().await;
        assert_eq!(view().await.proxy, v.proxy);
        // A server that doesn't let the apps in: the reason is said.
        *lock(&answers) = "HTTP/1.1 404 Not Found";
        let v = view().await;
        assert!(!v.connected);
        assert!(v.error.unwrap().contains("404 Not Found"));
    }

    #[test]
    fn a_refused_token_is_dropped_other_failures_are_tried_again() {
        use std::io::ErrorKind as K;
        for k in [K::PermissionDenied, K::NotFound, K::InvalidInput] {
            assert!(token_refused(k), "{k:?}: pair again");
        }
        for k in [K::NotConnected, K::TimedOut, K::ConnectionRefused, K::Other] {
            assert!(!token_refused(k), "{k:?}: tried again later");
        }
        assert!(is_refused(&refused(std::io::Error::from(
            K::PermissionDenied
        ))));
        assert!(
            !is_refused(&std::io::Error::from(K::NotFound)),
            "starting the Node failed: not the site's refusal"
        );
        let e = std::io::Error::from(K::NotConnected);
        assert!(
            machine_node_down(Some("the Vesper server"), &e)
                .starts_with("the Vesper server on this PC isn't running")
        );
    }

    #[test]
    fn the_token_lives_an_hour() {
        let at = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        let joined = "2026-12-01T10:00:00Z";
        assert!(!token_expired(joined, at("2026-12-01T10:59:00Z")));
        assert!(token_expired(joined, at("2026-12-01T11:00:01Z")));
        assert!(!token_expired("not a time", at("2030-01-01T00:00:00Z")));
    }
}

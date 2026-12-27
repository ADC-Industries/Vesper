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
//! [`run`] does all of it, looking every [`LOOK_EVERY`].

use crate::launcher::Launcher;
use std::path::PathBuf;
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
    node: Arc<LinkNode>,
    proxy: Proxy,
}

/// In the link's folder: the PC joined through the machine's Node (no Node of its own).
const ON_MACHINE_NODE: &str = "machine-node";

/// What the Launcher keeps of the link (the pairing's token is in the keys' file).
#[derive(Default)]
pub struct LinkSlot {
    /// The link while it runs.
    pub(crate) running: Mutex<Option<PcLink>>,
    /// Why it couldn't start, last.
    pub(crate) error: Mutex<Option<String>>,
    /// When it last failed to start, and the pairing's token it tried (`None`: none; another
    /// token is tried at once).
    pub(crate) failed: Mutex<Option<(std::time::Instant, Option<String>)>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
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
                pair_again: site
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

    /// One look: starts the link (joining with a pairing's token) while the machine is in its
    /// site; leaves and removes it once the machine isn't.
    pub async fn link_look(self: &Arc<Self>) {
        let site = self.site();
        let (host, machine) = match self.machine_node_api() {
            Some((name, api)) => (Some(name), Some(api)),
            None => (None, None),
        };
        // A product installed or removed since: the link moves to the machine's one Node.
        let wrong = lock(&self.link.running)
            .as_ref()
            .is_some_and(|l| l.node.machine_api().is_some() != machine.is_some());
        if wrong {
            self.link_drop(false).await;
            tracing::warn!(
                "the PC's link moves to the machine's IDN Node (a Vesper program installed or removed here): it joins there with the next pairing"
            );
        }
        let running = lock(&self.link.running).is_some();
        match site {
            None if running => {
                self.link_drop(true).await;
                tracing::info!("the PC's link: left with the site");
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
                let at = |port: u16| std::net::SocketAddr::from(([127, 0, 0, 1], port));
                let p =
                    match Proxy::start(at(protocol::LINK_PROXY_PORT), node.opener(), proxy::WAIT)
                        .await
                    {
                        Ok(p) => Ok(p),
                        // Taken (another program, or another user's Launcher): any free port.
                        Err(_) => Proxy::start(at(0), node.opener(), proxy::WAIT).await,
                    };
                match p {
                    Ok(p) => {
                        *lock(&self.link.error) = None;
                        *lock(&self.link.running) = Some(PcLink { node, proxy: p });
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
    /// Stops the running link and removes its Node's state; `leave`: leaves the site first
    /// (the machine left it; a new pairing's link replaces an old one without).
    async fn link_drop(&self, leave: bool) {
        let l = lock(&self.link.running).take();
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
        })
        .await;
    }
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
    dir.join("node.toml").exists() || dir.join(ON_MACHINE_NODE).exists()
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

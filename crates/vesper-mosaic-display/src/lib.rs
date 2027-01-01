//! **Vesper Mosaic**: the program on a Mosaic display box
//! (`docs/MOSAIC-DISPLAY-PLAN.md`). It hosts the machine's IDN Node (its site membership),
//! receives IDN sources (compatible with NDI®) and shows them full screen on the box's
//! displays (KMS without a desktop on Linux; windows where a desktop holds the card), and
//! serves the box API the site's server manages it with (`protocol::mosaic_box`).
//!
//! - [`state`]: the state folder and `screens.json` (feeds and settings by connector), so the
//!   box shows its feeds at boot without asking anyone;
//! - [`screens`]: screens, hot-plug, feeds and settings over an [`screens::Engine`];
//! - [`player`]: the real engine (one receiver per source, a render thread per screen), with
//!   the [`fallback`] timeline (hold, logo, black), identify and test patterns, and a screen's
//!   [`sound`] on a sound card; [`media_store`]: the files the site's server puts (the logo);
//! - [`wall`]: a video wall's tiles (the tile's part of the picture, flip pairs, `sync/1`
//!   pacing and figures);
//! - [`api`]: the HTTPS and loopback routers, served with limits ([`serve`]); [`node`]: site
//!   tokens and `join`;
//! - [`diag`]: the box's diagnostics (`GET diagnostics`) with IDN's network checks;
//! - [`power`]: displays off and on (DPMS, HDMI-CEC);
//! - [`slideshow`]: the screens' fallback slideshows the site's server puts on the box, with
//!   the [`offline_mark`] over their stills;
//! - [`win`]: the box on Windows (a logon task in the display account's automatic sign-in,
//!   screens as borderless windows, the PC kept awake).

pub mod api;
pub mod cli;
pub mod diag;
pub mod fallback;
pub mod loopback;
pub mod media_store;
pub mod node;
pub mod offline_mark;
pub mod player;
pub mod power;
pub mod privileges;
pub mod screens;
pub mod serve;
pub mod slideshow;
pub mod sound;
pub mod state;
pub mod wall;
pub mod win;

use anyhow::Context;
use protocol::ApiError;
use protocol::mosaic_box::{
    self as mb, BoxFeed, BoxIdentify, BoxInfo, BoxMediaList, BoxPower, BoxSettings, BoxSlideshow,
    BoxSlideshows, BoxState, BoxTestPattern,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use vesper_idn_host::{Hosting, MachineNode};

/// How often the box's API is offered on its link again ([`offer_on_link`]).
pub const LINK_OFFER_EVERY: Duration = Duration::from_secs(60);
/// How soon it is tried again while it hasn't been offered yet (the box's link not started:
/// just joined), so a new box is reachable within seconds of its join.
pub const LINK_OFFER_RETRY: Duration = Duration::from_secs(2);

/// Offers the box's API (`router`, the network one: site tokens) as the link service
/// [`protocol::LINK_MOSAIC_SERVICE`] of the Node this program hosts, every
/// [`LINK_OFFER_EVERY`] ([`LINK_OFFER_RETRY`] until the first time it is taken) until `stop`
/// (`docs/REMOTE-ACCESS-PLAN.md`, L3b): each stream the
/// site's server opens there is one HTTP/1.1 connection ([`serve::serve_link_stream`]).
async fn offer_on_link(
    node: Arc<MachineNode>,
    router: axum::Router,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let rt = tokio::runtime::Handle::current();
    let mut said = false;
    loop {
        let n = node.clone();
        let r = router.clone();
        let on = rt.clone();
        let offered = tokio::task::spawn_blocking(move || {
            n.serve_link(
                protocol::LINK_MOSAIC_SERVICE,
                vesper_idn_host::StreamClass::Normal,
                move |inc| {
                    on.spawn(serve::serve_link_stream(Box::pin(inc.stream), r.clone()));
                },
            )
        })
        .await;
        match offered {
            Ok(Ok(())) if !said => {
                said = true;
                tracing::info!("box API offered on the site's link");
            }
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::debug!("box API not offered on the link: {e}"),
            Err(e) => tracing::debug!("box API not offered on the link: {e}"),
        }
        let again = if said {
            LINK_OFFER_EVERY
        } else {
            LINK_OFFER_RETRY
        };
        tokio::select! {
            _ = tokio::time::sleep(again) => {}
            _ = stop.changed() => return,
        }
    }
}

/// The product's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How often the service looks again for the machine's Node while it has none of its own
/// ([`MachineNode::recheck`]).
pub const NODE_RECHECK: Duration = Duration::from_secs(5);

/// The copy of the Launcher's machine ID the Launcher's display box role writes into the box's
/// state folder on Windows, in [`LAUNCHER_DIR`] (the Launcher's own state folder is for SYSTEM
/// and administrators alone, and the box runs as the display account).
pub const LAUNCHER_MACHINE_ID_COPY: &str = "launcher-machine-id";

/// The state folder's subfolder the Launcher writes in (Windows): the installer's task script
/// makes it for SYSTEM and Administrators alone; the display account may only read it.
pub const LAUNCHER_DIR: &str = "launcher";

/// The Launcher's machine ID file (the box's ID in the site's `mosaic.json`): on Windows its
/// copy in the box's state folder ([`LAUNCHER_DIR`]/[`LAUNCHER_MACHINE_ID_COPY`]; an older
/// Launcher's copy, straight in the state folder, while there is no new one).
pub fn launcher_machine_id_file() -> PathBuf {
    #[cfg(windows)]
    {
        let state = state::default_state_dir();
        let copy = state.join(LAUNCHER_DIR).join(LAUNCHER_MACHINE_ID_COPY);
        if copy.is_file() {
            copy
        } else {
            state.join(LAUNCHER_MACHINE_ID_COPY)
        }
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper-launcher/machine-id")
    }
}

/// The machine ID: `given`, else the Launcher's, else one of the box's own (made once, kept
/// in the state folder).
pub fn machine_id(given: Option<&str>, launcher_file: &Path, state_dir: &Path) -> String {
    if let Some(id) = given.map(str::trim).filter(|s| !s.is_empty()) {
        return id.to_string();
    }
    let read = |p: &Path| {
        std::fs::read_to_string(p)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    if let Some(id) = read(launcher_file) {
        return id;
    }
    let own = state_dir.join("machine-id");
    if let Some(id) = read(&own) {
        return id;
    }
    let id = uuid::Uuid::new_v4().to_string();
    if let Err(e) = state::write_atomic(&own, id.as_bytes()) {
        tracing::warn!("{}: {e}", own.display());
    }
    id
}

/// What the box is beyond its screens (for `GET box` and `GET state`).
pub trait Identity: Send + Sync + 'static {
    /// The box's fingerprint in its site (none: not enrolled).
    fn fingerprint(&self) -> Option<String>;
    /// Its address as the site sees it.
    fn site_address(&self) -> Option<String>;
    /// Why the box can't be managed (no Node, not in a site), if so.
    fn warning(&self) -> Option<String>;
    /// Hands the site's join code to the Node this program hosts ([`node::service_join`]);
    /// `Some(name)`: a site the box remembers was switched back to instead and took it.
    fn join(&self, _code: &str, _site: Option<&str>) -> Result<Option<String>, node::Failure> {
        Err(node::Failure::new(
            node::exit::NOT_HERE,
            "this box's service has no IDN Node of its own to join with",
        ))
    }
    /// The hosted Node's membership (`None`: it hosts none).
    fn join_state(&self) -> Option<vesper_idn_host::SiteStatus> {
        None
    }
    /// The hosted Node joins the site's link with enrolment token `token` (blocking: until
    /// the site answered); its link just after.
    fn enrol_link(&self, _token: &str) -> Result<mb::BoxLinkState, String> {
        Err("this box's service has no IDN Node of its own to link with".into())
    }
    /// The hosted Node's link now (`None`: none hosted here, or not readable).
    fn link_state(&self) -> Option<mb::BoxLinkState> {
        None
    }
    /// The sites the hosted Node remembers (one active) and its latest site notice (a switch,
    /// a revocation); empty and `None` when it hosts none.
    fn sites(&self) -> (Vec<protocol::IdnSite>, Option<protocol::IdnSiteNotice>) {
        (Vec::new(), None)
    }
    /// When the site LAN certificate for the HTTPS port runs out, Unix seconds (`None`: none
    /// issued, the port shows a self-signed one).
    fn lan_cert_until(&self) -> Option<i64> {
        None
    }
}

impl Identity for MachineNode {
    fn fingerprint(&self) -> Option<String> {
        self.enrollment().map(|e| e.fingerprint())
    }
    fn site_address(&self) -> Option<String> {
        MachineNode::site_address(self).map(|a| a.to_string())
    }
    fn join(&self, code: &str, site: Option<&str>) -> Result<Option<String>, node::Failure> {
        node::service_join(self, code, site, &node::Timing::new(Duration::ZERO))
            .map(|s| s.switched_to)
    }
    fn join_state(&self) -> Option<vesper_idn_host::SiteStatus> {
        self.site_status()
    }
    fn enrol_link(&self, token: &str) -> Result<mb::BoxLinkState, String> {
        let link = self
            .link()
            .ok_or("this box's IDN Node runs no link (it isn't hosted here)")?;
        let st = link.enrol(token).map_err(|e| e.to_string())?;
        Ok(mb::BoxLinkState {
            enrolled: st.enrolled,
            connected: st.connected,
            joining: false,
            error: st.last_error,
        })
    }
    fn link_state(&self) -> Option<mb::BoxLinkState> {
        let st = self.link()?.status().ok()?;
        Some(mb::BoxLinkState {
            enrolled: st.enrolled,
            connected: st.connected,
            joining: false,
            error: st.last_error,
        })
    }
    fn sites(&self) -> (Vec<protocol::IdnSite>, Option<protocol::IdnSiteNotice>) {
        self.sites_wire()
    }
    fn lan_cert_until(&self) -> Option<i64> {
        self.enrollment()
            .and_then(|e| e.lan_cert())
            .map(|c| c.not_after)
    }
    fn warning(&self) -> Option<String> {
        match self.mode() {
            vesper_idn_host::Mode::Hosted if self.enrollment().is_none() => Some(
                "not in a site yet: join with the site's code (vesper-mosaic-display join CODE)"
                    .into(),
            ),
            vesper_idn_host::Mode::Hosted => None,
            vesper_idn_host::Mode::Client => Some(
                "another IDN Node runs on this machine: the box can't check site tokens \
                 (remove that Node, or let the Launcher do it)"
                    .into(),
            ),
            vesper_idn_host::Mode::Unavailable => {
                self.reason().map(|r| format!("no IDN Node: {r}"))
            }
        }
    }
}

/// The box: its screens and identity, as the API sees it.
pub struct App {
    /// The screens.
    pub screens: Arc<screens::Screens>,
    /// The site membership.
    pub identity: Arc<dyn Identity>,
    /// The Launcher machine ID.
    pub machine: String,
    /// A box-wide problem besides the identity's (no GPU).
    pub problem: Option<String>,
    /// The media folder (the site's logo).
    pub media: Arc<media_store::MediaStore>,
    /// The diagnostics' contact log and IDN's checks.
    pub diag: Arc<diag::Diag>,
    /// The displays' power.
    pub power: Arc<power::Power>,
    /// The screens' fallback slideshows (none: this box keeps none; capability `slideshow`).
    pub slideshows: Option<Arc<slideshow::Slideshows>>,
    /// The site link's join (`POST link`), in the background.
    pub link_join: Arc<LinkJoin>,
}

/// The box's join of the site's link with a token the site's server handed over (`POST link`):
/// one at a time, on a thread of its own (the join waits up to half a minute for the site's
/// answer; the site's server doesn't wait for it).
#[derive(Debug, Default)]
pub struct LinkJoin {
    now: std::sync::Mutex<JoinNow>,
}

#[derive(Debug, Default)]
struct JoinNow {
    running: bool,
    /// Why the last join failed (cleared when the next one starts).
    failed: Option<String>,
}

impl LinkJoin {
    fn now(&self) -> std::sync::MutexGuard<'_, JoinNow> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl App {
    /// Every screen's connector and number.
    fn numbers(&self, st: &BoxState) -> Vec<(String, u32)> {
        st.screens
            .iter()
            .map(|s| (s.connector.clone(), s.number))
            .collect()
    }
}

/// What this version can do beyond one source per screen: video wall tiles, in step across
/// boxes; keep the site's logo (and other media); play a screen's sound on a sound card;
/// switch displays off ([`mb::BoxCapability::Cec`] too while the box has a CEC device); ask
/// its screens' TVs over HDMI-CEC, their power and their volume and mute keys (refused with
/// why where the box has none: Windows, no adapter).
pub const CAPABILITIES: &[mb::BoxCapability] = &[
    mb::BoxCapability::Walls,
    mb::BoxCapability::Sync,
    mb::BoxCapability::Media,
    mb::BoxCapability::Audio,
    mb::BoxCapability::Power,
    mb::BoxCapability::Tv,
    mb::BoxCapability::TvVolume,
];

/// The box's name for people (the identify label): the machine's host name.
pub fn box_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(windows))]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok());
    name.map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_default()
}

impl api::Backend for App {
    fn info(&self) -> BoxInfo {
        BoxInfo {
            product: mb::PRODUCT.into(),
            version: VERSION.into(),
            api: mb::API_VERSION,
            capabilities: CAPABILITIES
                .iter()
                .copied()
                .chain(
                    self.slideshows
                        .is_some()
                        .then_some(mb::BoxCapability::Slideshow),
                )
                .chain((!self.power.cec_devices().is_empty()).then_some(mb::BoxCapability::Cec))
                .collect(),
            fingerprint: self.identity.fingerprint(),
            machine: self.machine.clone(),
        }
    }

    fn state(&self) -> BoxState {
        let mut s = self.screens.state();
        self.power.fill(&mut s);
        if let Some(ss) = &self.slideshows {
            s.slideshows = ss.list(&self.numbers(&s));
        }
        s.site_address = self.identity.site_address();
        (s.sites, s.site_notice) = self.identity.sites();
        s.displays = Some(self.screens.backend().to_string());
        let desktop =
            (cfg!(target_os = "linux") && self.screens.backend() == "window").then(|| {
                "a desktop runs on the display card: screens are shown as windows (stop the \
             desktop for KMS)"
                    .to_string()
            });
        let windows = win::warnings();
        // The window backend's word for session 0 is the server's: the box says its own.
        let screens = self.screens.problem().filter(|p| {
            windows.is_empty() || Some(p) != displays::session_problem(Some(0)).as_ref()
        });
        let warnings: Vec<String> = [
            self.problem.clone(),
            screens,
            desktop,
            self.identity.warning(),
        ]
        .into_iter()
        .flatten()
        .chain(windows)
        .collect();
        s.warning = (!warnings.is_empty()).then(|| warnings.join("; "));
        s
    }

    fn set_feed(&self, f: &BoxFeed) -> Result<(), ApiError> {
        self.screens.set_feed(f)
    }

    fn set_settings(&self, s: &BoxSettings) -> Result<(), ApiError> {
        self.screens.set_settings(s)
    }

    fn thumbnail(&self, screen: u32, width: u32) -> Result<Vec<u8>, ApiError> {
        self.screens.thumbnail(screen, width)
    }

    fn power(&self, p: &BoxPower) -> Result<(), ApiError> {
        self.power.set(&self.screens, p)
    }

    fn tv(&self, t: &mb::BoxTv) -> Result<(), ApiError> {
        self.power.tv(&self.screens, t)
    }

    fn identify(&self, i: &BoxIdentify) -> Result<(), ApiError> {
        self.screens
            .identify(i.screen, i.identify.seconds, &box_name())
    }

    fn test_pattern(&self, t: &BoxTestPattern) -> Result<(), ApiError> {
        self.screens
            .test_pattern(t.screen, t.pattern.on, t.pattern.seconds)
    }

    fn media(&self) -> Result<BoxMediaList, ApiError> {
        Ok(self.media.list())
    }

    fn put_media(&self, name: &str, bytes: &[u8]) -> Result<(), ApiError> {
        self.media.put(name, bytes)
    }

    fn delete_media(&self, name: &str) -> Result<(), ApiError> {
        self.media.delete(name)
    }

    fn diagnostics(&self) -> Result<protocol::DiagReport, ApiError> {
        Ok(self.diag.report(diag::BoxFacts {
            fingerprint: self.identity.fingerprint(),
            lan_cert_until: self.identity.lan_cert_until(),
            identity_warning: self.identity.warning(),
            problem: self.problem.clone(),
            displays_problem: self.screens.problem(),
            displays: self.screens.backend().to_string(),
            state: {
                let mut st = self.screens.state();
                if let Some(ss) = &self.slideshows {
                    st.slideshows = ss.list(&self.numbers(&st));
                }
                self.power.fill(&mut st);
                st
            },
            cec: Some(self.power.cec_devices()),
            // The site's logo in the media folder (a file that can't be shown counts as none).
            logo: Some(self.media.logo().is_some()),
            ..Default::default()
        }))
    }

    fn sound_devices(&self) -> Result<protocol::MosaicSoundDevices, ApiError> {
        Ok(sound::devices())
    }

    fn slideshows(&self) -> Result<BoxSlideshows, ApiError> {
        let ss = self
            .slideshows
            .as_ref()
            .ok_or_else(|| screens::not_yet("fallback slideshows"))?;
        Ok(ss.report(&self.numbers(&self.screens.state())))
    }

    fn put_still(&self, sha256: &str, png: &[u8]) -> Result<(), ApiError> {
        self.slideshows
            .as_ref()
            .ok_or_else(|| screens::not_yet("fallback slideshows"))?
            .put_still(sha256, png)
    }

    fn set_slideshow(&self, show: &BoxSlideshow) -> Result<(), ApiError> {
        let ss = self
            .slideshows
            .as_ref()
            .ok_or_else(|| screens::not_yet("fallback slideshows"))?;
        let st = self.screens.state();
        let connector = st
            .screens
            .iter()
            .find(|s| s.number == show.screen)
            .map(|s| s.connector.clone())
            .ok_or_else(|| {
                ApiError::new(
                    protocol::ErrorCode::NotFound,
                    format!("no screen {} on this box", show.screen),
                )
            })?;
        ss.set(&connector, show)
    }

    fn link(&self, req: &mb::BoxLink) -> Result<mb::BoxLinkState, ApiError> {
        let start = {
            let mut j = self.link_join.now();
            let start = !j.running;
            if start {
                j.running = true;
                j.failed = None;
            }
            start
        };
        if !start {
            tracing::info!("a link token came while the box's join runs: not used");
            return self.link_state();
        }
        let identity = self.identity.clone();
        let join = self.link_join.clone();
        let token = req.token.clone();
        let spawned = std::thread::Builder::new()
            .name("box-link-join".into())
            .spawn(move || {
                let failed = match identity.enrol_link(&token) {
                    Ok(st) if st.enrolled => {
                        tracing::info!(connected = st.connected, "the box joined the site's link");
                        None
                    }
                    Ok(st) => Some(st.error.unwrap_or_else(|| "no reason given".into())),
                    Err(e) => Some(e),
                };
                if let Some(e) = &failed {
                    tracing::warn!("the box didn't join the site's link: {e}");
                }
                let mut j = join.now();
                j.running = false;
                j.failed = failed;
            });
        if let Err(e) = spawned {
            let mut j = self.link_join.now();
            j.running = false;
            j.failed = Some(format!("the join didn't start: {e}"));
        }
        self.link_state()
    }

    fn link_state(&self) -> Result<mb::BoxLinkState, ApiError> {
        let (joining, failed) = {
            let j = self.link_join.now();
            (j.running, j.failed.clone())
        };
        let mut st = self.identity.link_state().unwrap_or_default();
        st.joining = joining;
        if !st.enrolled
            && !joining
            && let Some(f) = failed
        {
            st.error = Some(f);
        }
        Ok(st)
    }

    fn join(&self, req: &api::JoinRequest) -> Result<api::JoinState, ApiError> {
        let switched_to = self
            .identity
            .join(&req.code, req.site.as_deref())
            .map_err(|f| f.to_api())?;
        Ok(api::JoinState {
            switched_to,
            ..self.join_state()?
        })
    }

    fn join_state(&self) -> Result<api::JoinState, ApiError> {
        self.identity
            .join_state()
            .map(api::JoinState::from)
            .ok_or_else(|| {
                ApiError::new(
                    protocol::ErrorCode::Unavailable,
                    format!(
                        "this box's service doesn't host the machine's IDN Node ({})",
                        self.identity
                            .warning()
                            .unwrap_or_else(|| "no reason known".into())
                    ),
                )
            })
    }
}

/// How `run` starts.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// The state folder.
    pub state_dir: PathBuf,
    /// The display source.
    pub displays: displays::Choice,
    /// Whether the box may host the machine's Node.
    pub hosting: Hosting,
    /// The machine ID (none: the Launcher's).
    pub machine_id: Option<String>,
    /// The HTTPS port on the network.
    pub https_port: u16,
    /// The loopback port.
    pub loopback_port: u16,
}

/// Serves `router` over TLS on `listener` until `stop` fires, with the network port's
/// [`serve::Limits`].
pub async fn serve_https(
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    router: axum::Router,
    stop: tokio::sync::watch::Receiver<bool>,
) {
    let acceptor = tokio_rustls::TlsAcceptor::from(tls);
    serve::serve(
        listener,
        move |tcp| acceptor.accept(tcp),
        router,
        serve::Limits::NETWORK,
        stop,
    )
    .await
}

/// A new secret for the loopback `POST join`, written to the state folder for root and the
/// service's user alone ([`state::LOOPBACK_SECRET_FILE`], [`api::local_only`]).
pub fn loopback_secret(state_dir: &Path) -> anyhow::Result<Arc<str>> {
    let secret = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let path = state_dir.join(state::LOOPBACK_SECRET_FILE);
    state::write_private(&path, secret.as_bytes())
        .with_context(|| format!("the loopback join secret {}", path.display()))?;
    Ok(secret.into())
}

/// Opens `--log-file` for a new run: the last run's log becomes `<file>.old`.
pub fn open_log_file(path: &Path) -> anyhow::Result<std::fs::File> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    if path.exists() {
        let mut old = path.as_os_str().to_owned();
        old.push(".old");
        let _ = std::fs::rename(path, old);
    }
    std::fs::File::create(path).with_context(|| format!("opening the log file {}", path.display()))
}

/// The site the box is in (its name, maybe empty; `None`: in none, or not known) and whether it
/// answers now, over its link or on the network.
fn site_now(id: &dyn Identity) -> (Option<String>, bool) {
    let link = id.link_state().unwrap_or_default();
    let site = id.join_state();
    let active = id.sites().0.into_iter().find(|s| s.active && !s.revoked);
    let answers = link.connected || site.is_some_and(|s| s.connected);
    let name = active
        .filter(|s| s.joined || link.enrolled)
        .map(|s| s.name)
        .or_else(|| link.enrolled.then(String::new));
    (name, answers)
}

/// Runs the box until SIGTERM / Ctrl+C.
pub fn run(opts: RunOptions) -> anyhow::Result<()> {
    std::fs::create_dir_all(&opts.state_dir)
        .with_context(|| format!("state folder {}", opts.state_dir.display()))?;
    tracing::info!(
        "Vesper Mosaic {VERSION}, state in {}",
        opts.state_dir.display()
    );
    // Windows: no sleep while the box runs; no display power-off and no screen saver while a
    // screen is meant to be on (the display power's hold, below).
    let awake = win::KeepAwake::start();
    for w in win::warnings() {
        tracing::warn!("{w}");
    }
    let node = Arc::new(MachineNode::open(vesper_idn_host::Options {
        data_dir: opts.state_dir.clone(),
        hosting: opts.hosting,
        product: Some(node::APP_NAME.into()),
        // The Site Manager shows the Node hosted here as carried by this program.
        carrier: Some(node::carrier()),
        // The Node's own setting (on by default): a box moved between churches follows the
        // site it finds.
        auto_switch: None,
        // The machine's one link, offered to the machine's other programs (the Launcher).
        link_api: Some(vesper_idn_host::LINK_API),
        endpoint: None,
    }));
    // The site's identity on the sources the screens play, as long as the box runs.
    let n = node.clone();
    std::thread::Builder::new()
        .name("site-identity".into())
        .spawn(move || {
            loop {
                if !output::idn::node_is_up()
                    && let Ok(node) = n.connect("Vesper Mosaic screens")
                {
                    output::idn::use_node(&Arc::new(node));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })?;
    // Whether the site answers: the screens say so when it doesn't (the IDN Node looks for it).
    let site = offline_mark::SiteWatch::default();
    let (n, watch) = (node.clone(), site.clone());
    std::thread::Builder::new()
        .name("site-watch".into())
        .spawn(move || {
            loop {
                let (name, answers) = site_now(n.as_ref());
                watch.look(std::time::Instant::now(), name.as_deref(), answers);
                std::thread::sleep(Duration::from_secs(2));
            }
        })?;
    // Temporary files a crash or power cut left during a save (older than a minute).
    state::clean_temp_all(&opts.state_dir, Duration::from_secs(60));
    let machine = machine_id(
        opts.machine_id.as_deref(),
        &launcher_machine_id_file(),
        &opts.state_dir,
    );

    let source = displays::source(opts.displays);
    tracing::info!("displays: {}", source.backend());
    let renderer = render::Renderer::new(render::RendererOptions {
        // The identify label and test pattern captions need a font: the system's.
        system_fonts: true,
        ..Default::default()
    })
    .map(|r| {
        tracing::info!("rendering on {}", r.adapter());
        Arc::new(std::sync::Mutex::new(r))
    })
    .map_err(|e| format!("no GPU renderer: {e:#}"));
    let problem = renderer.as_ref().err().cloned();
    if let Some(p) = &problem {
        tracing::error!("{p}");
    }
    let slideshows = slideshow::Slideshows::open(&opts.state_dir);
    let media = media_store::MediaStore::new(&opts.state_dir);
    let engine = Arc::new(
        player::GpuEngine::new(
            source.clone(),
            renderer,
            player::Sources::with_sync(player::idn_opener(), player::idn_synced_opener()),
        )
        .with_media(media.clone())
        .with_sound(sound::SoundOut::new())
        .with_slideshows(slideshows.clone())
        .with_site(site),
    );
    let power = power::Power::with_hold(source.clone(), power::platform_cec(), awake.clone());
    let screens = screens::Screens::new(source, engine, &opts.state_dir);
    let n = node.clone();
    let diag = Arc::new(diag::Diag::new(Arc::new(move || {
        let failed = n.hosting_failed();
        let used = n.mode() != vesper_idn_host::Mode::Unavailable
            || failed.is_some()
            || protocol::idn_doctor::node_installed(None);
        let node_use = if used {
            protocol::idn_doctor::NodeUse::Installed
        } else {
            protocol::idn_doctor::NodeUse::NotUsedYet
        };
        diag::run_idn_checks(node_use, failed)
    })));
    let app: Arc<dyn api::Backend> = Arc::new(App {
        screens: screens.clone(),
        identity: node.clone(),
        machine,
        problem,
        media,
        diag: diag.clone(),
        power: power.clone(),
        slideshows: Some(slideshows),
        link_join: Default::default(),
    });

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        // Hot-plug: list the displays again every couple of seconds.
        let s = screens.clone();
        let mut hp_stop = stop_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(displays::POLL) => {}
                    _ = hp_stop.changed() => return,
                }
                let (s, p) = (s.clone(), power.clone());
                let _ = tokio::task::spawn_blocking(move || {
                    s.refresh();
                    // The TVs' power over HDMI-CEC, now and then.
                    p.ask_tvs(&s, false);
                })
                .await;
            }
        });

        // Without a Node of its own (a client of another program's Node, or none), look
        // again now and then: once the Node it used goes (a `join` run by hand hosted it for
        // a while), the box hosts it itself and takes site tokens again. Its own that ended by
        // itself is started again.
        let n = node.clone();
        let mut nd_stop = stop_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(NODE_RECHECK) => {}
                    _ = nd_stop.changed() => return,
                }
                let n = n.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    // (One that couldn't start again is looked for as any that isn't there.)
                    if !n.revive() {
                        n.recheck();
                    }
                })
                .await;
            }
        });

        let lo = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), opts.loopback_port);
        let lo_listener = TcpListener::bind(lo)
            .await
            .with_context(|| format!("loopback port {lo}"))?;
        tracing::info!("loopback API on http://{lo}{}", mb::API_BASE);
        let lo_router = api::loopback_router(app.clone(), loopback_secret(&opts.state_dir)?);
        tokio::spawn(serve::serve(
            lo_listener,
            |tcp| std::future::ready(Ok(tcp)),
            lo_router,
            serve::Limits::LOOPBACK,
            stop_rx.clone(),
        ));

        let n = node.clone();
        let (tls, fingerprint) = idn_web::lan::server_config(
            &opts.state_dir,
            mb::PRODUCT,
            Arc::new(move || n.enrollment()),
        )
        .context("the HTTPS port's certificate")?;
        tracing::info!("self-signed certificate (until the box is in a site): {fingerprint}");
        let n = node.clone();
        let tokens: Arc<dyn api::Tokens> = Arc::new(diag::Recorded {
            inner: Arc::new(node::SiteTokens::new(Arc::new(move || {
                n.token_check_pinned(protocol::mosaic_box::AUDIENCE)
            }))),
            contact: diag.contact.clone(),
        });
        let net = SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), opts.https_port);
        let net_listener = match TcpListener::bind(net).await {
            Ok(l) => l,
            Err(_) => TcpListener::bind(SocketAddr::new(
                IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                opts.https_port,
            ))
            .await
            .with_context(|| format!("HTTPS port {}", opts.https_port))?,
        };
        tracing::info!("box API on https://*:{}{}", opts.https_port, mb::API_BASE);
        let net_router = api::network_router(app.clone(), tokens);
        tokio::spawn(serve_https(
            net_listener,
            tls,
            net_router.clone(),
            stop_rx.clone(),
        ));
        // The same API to the site's server over the box's link (L3b), offered again now and
        // then: the Node's link starts after the Node, and a Node hosted anew forgets it.
        tokio::spawn(offer_on_link(node.clone(), net_router, stop_rx.clone()));

        shutdown_signal().await;
        tracing::info!("stopping");
        let _ = stop_tx.send(true);
        anyhow::Ok(())
    })?;
    screens.stop();
    if let Err(e) = node.stop() {
        tracing::warn!("stopping the IDN Node: {e}");
    }
    Ok(())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
        // A box started by its logon task has no console: should Windows refuse the console
        // handlers, the box keeps running (Task Scheduler ends it) rather than stopping at once.
        let ctrl_c = async {
            if let Err(e) = tokio::signal::ctrl_c().await {
                tracing::debug!("no Ctrl+C handler: {e}");
                std::future::pending::<()>().await;
            }
        };
        let close = async {
            match ctrl_close() {
                Ok(mut s) => {
                    s.recv().await;
                }
                Err(_) => std::future::pending().await,
            }
        };
        let shutdown = async {
            match ctrl_shutdown() {
                Ok(mut s) => {
                    s.recv().await;
                }
                Err(_) => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = ctrl_c => {}
            _ = close => {}
            _ = shutdown => {}
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;

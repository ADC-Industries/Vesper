//! **Vesper Mosaic Display**: the program on a Mosaic display box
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
/// switch displays off ([`mb::BoxCapability::Cec`] too while the box has a CEC device).
pub const CAPABILITIES: &[mb::BoxCapability] = &[
    mb::BoxCapability::Walls,
    mb::BoxCapability::Sync,
    mb::BoxCapability::Media,
    mb::BoxCapability::Audio,
    mb::BoxCapability::Power,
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

/// Runs the box until SIGTERM / Ctrl+C.
pub fn run(opts: RunOptions) -> anyhow::Result<()> {
    std::fs::create_dir_all(&opts.state_dir)
        .with_context(|| format!("state folder {}", opts.state_dir.display()))?;
    tracing::info!(
        "Vesper Mosaic Display {VERSION}, state in {}",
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
    }));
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
        .with_slideshows(slideshows.clone()),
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
        // a while), the box hosts it itself and takes site tokens again.
        let n = node.clone();
        let mut nd_stop = stop_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(NODE_RECHECK) => {}
                    _ = nd_stop.changed() => return,
                }
                if n.mode() != vesper_idn_host::Mode::Hosted {
                    let n = n.clone();
                    let _ = tokio::task::spawn_blocking(move || n.recheck()).await;
                }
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
        let (tls, fingerprint) = idn_open_protocol::web::lan::server_config(
            &opts.state_dir,
            mb::PRODUCT,
            Arc::new(move || n.enrollment()),
        )
        .context("the HTTPS port's certificate")?;
        tracing::info!("self-signed certificate (until the box is in a site): {fingerprint}");
        let n = node.clone();
        let tokens: Arc<dyn api::Tokens> = Arc::new(diag::Recorded {
            inner: Arc::new(node::SiteTokens::new(Arc::new(move || {
                n.token_check(protocol::mosaic_box::AUDIENCE)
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
        tokio::spawn(serve_https(
            net_listener,
            tls,
            api::network_router(app.clone(), tokens),
            stop_rx.clone(),
        ));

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

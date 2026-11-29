//! **Vesper Mosaic Display**: the program on a Mosaic display box
//! (`docs/MOSAIC-DISPLAY-PLAN.md`). It hosts the machine's IDN Node (its site membership),
//! receives IDN sources (compatible with NDI®) and shows them full screen on the box's
//! displays (KMS without a desktop on Linux; windows where a desktop holds the card), and
//! serves the box API the site's server manages it with (`protocol::mosaic_box`).
//!
//! - [`state`]: the state folder and `screens.json` (feeds and settings by connector), so the
//!   box shows its feeds at boot without asking anyone;
//! - [`screens`]: screens, hot-plug, feeds and settings over an [`screens::Engine`];
//! - [`player`]: the real engine (one receiver per source, a render thread per screen);
//! - [`api`]: the HTTPS and loopback routers, served with limits ([`serve`]); [`node`]: site
//!   tokens and `join`.

pub mod api;
pub mod cli;
pub mod loopback;
pub mod node;
pub mod player;
pub mod privileges;
pub mod screens;
pub mod serve;
pub mod state;

use anyhow::Context;
use protocol::ApiError;
use protocol::mosaic_box::{self as mb, BoxFeed, BoxInfo, BoxSettings, BoxState};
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

/// The Launcher's machine ID file (the box's ID in the site's `mosaic.json`).
pub fn launcher_machine_id_file() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join("Vesper Launcher")
            .join("machine-id")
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
    /// Hands the site's join code to the Node this program hosts ([`node::service_join`]).
    fn join(&self, _code: &str, _site: Option<&str>) -> Result<(), node::Failure> {
        Err(node::Failure::new(
            node::exit::NOT_HERE,
            "this box's service has no IDN Node of its own to join with",
        ))
    }
    /// The hosted Node's membership (`None`: it hosts none).
    fn join_state(&self) -> Option<vesper_idn_host::SiteStatus> {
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
    fn join(&self, code: &str, site: Option<&str>) -> Result<(), node::Failure> {
        node::service_join(self, code, site, &node::Timing::new(Duration::ZERO)).map(|_| ())
    }
    fn join_state(&self) -> Option<vesper_idn_host::SiteStatus> {
        self.site_status()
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
}

/// What this version can do beyond one source per screen (nothing yet).
pub const CAPABILITIES: &[mb::BoxCapability] = &[];

impl api::Backend for App {
    fn info(&self) -> BoxInfo {
        BoxInfo {
            product: mb::PRODUCT.into(),
            version: VERSION.into(),
            api: mb::API_VERSION,
            capabilities: CAPABILITIES.to_vec(),
            fingerprint: self.identity.fingerprint(),
            machine: self.machine.clone(),
        }
    }

    fn state(&self) -> BoxState {
        let mut s = self.screens.state();
        s.site_address = self.identity.site_address();
        s.displays = Some(self.screens.backend().to_string());
        let desktop =
            (cfg!(target_os = "linux") && self.screens.backend() == "window").then(|| {
                "a desktop runs on the display card: screens are shown as windows (stop the \
             desktop for KMS)"
                    .to_string()
            });
        let warnings: Vec<String> = [
            self.problem.clone(),
            self.screens.problem(),
            desktop,
            self.identity.warning(),
        ]
        .into_iter()
        .flatten()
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

    fn join(&self, req: &api::JoinRequest) -> Result<api::JoinState, ApiError> {
        self.identity
            .join(&req.code, req.site.as_deref())
            .map_err(|f| f.to_api())?;
        self.join_state()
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

/// Runs the box until SIGTERM / Ctrl+C.
pub fn run(opts: RunOptions) -> anyhow::Result<()> {
    std::fs::create_dir_all(&opts.state_dir)
        .with_context(|| format!("state folder {}", opts.state_dir.display()))?;
    tracing::info!(
        "Vesper Mosaic Display {VERSION}, state in {}",
        opts.state_dir.display()
    );
    let node = Arc::new(MachineNode::open(vesper_idn_host::Options {
        data_dir: opts.state_dir.clone(),
        hosting: opts.hosting,
        // The Site Manager shows the Node hosted here as managed by this program.
        product: Some(node::APP_NAME.into()),
    }));
    // Temporary files a crash or power cut left during a save (older than a minute).
    state::clean_temp(&opts.state_dir, Duration::from_secs(60));
    let machine = machine_id(
        opts.machine_id.as_deref(),
        &launcher_machine_id_file(),
        &opts.state_dir,
    );

    let source = displays::source(opts.displays);
    tracing::info!("displays: {}", source.backend());
    let renderer = render::Renderer::new(render::RendererOptions {
        system_fonts: false,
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
    let engine = Arc::new(player::GpuEngine::new(
        source.clone(),
        renderer,
        player::Sources::new(player::idn_opener()),
    ));
    let screens = screens::Screens::new(source, engine, &opts.state_dir);
    let app: Arc<dyn api::Backend> = Arc::new(App {
        screens: screens.clone(),
        identity: node.clone(),
        machine,
        problem,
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
                let s = s.clone();
                let _ = tokio::task::spawn_blocking(move || s.refresh()).await;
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
        let tokens: Arc<dyn api::Tokens> = Arc::new(node::SiteTokens::new(Arc::new(move || {
            n.token_check(protocol::mosaic_box::AUDIENCE)
        })));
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
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;

//! The Launcher: the manifest of installed products, the package store, updates with automatic
//! rollback, health checks and the report.
//!
//! State folder:
//!
//! | Path | What |
//! |---|---|
//! | `machine-id` | the machine's stable ID |
//! | `manifest.json` | installed and previous version per product, the last update, an update in progress |
//! | `packages/<product>/<version>/` | the package and its `package.minisig` (current and previous kept) |
//! | `products/<product>/<version>/` | folder-kind products' executables |
//! | `logs/<product>.log` | folder-kind products' output |

use crate::config::{Config, InstallKind, ProductConfig};
use crate::install::{self, Supervisor};
use crate::package::{self, Verified};
use crate::setup::{JoinState, ServerAt, SetupFile, SiteKeys};
use crate::sign::{self, Hasher, PublicKey};
use protocol::{
    FailedInstall, LauncherProduct, LauncherReport, PcApp, ProductState, UpdateOutcome,
    UpdateResult,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_client::pairing::PairAnswer;

/// Products added on this machine ("Add app"), in the state folder.
pub const ADDED_FILE: &str = "added-products.json";
/// Most failed "Add app" installs reported.
const MAX_FAILED_ADDS: usize = 8;

/// The signature file next to a stored package.
pub const SIGNATURE_FILE: &str = "package.minisig";

/// What the manifest keeps per product.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// The installed version.
    #[serde(default)]
    pub version: Option<String>,
    /// The kept previous version.
    #[serde(default)]
    pub previous: Option<String>,
    /// The last update or rollback.
    #[serde(default)]
    pub last_update: Option<UpdateOutcome>,
    /// An update or rollback under way: saved before the installer runs, cleared when its
    /// outcome is recorded. Still there when the Launcher starts, it was interrupted (a
    /// restart, a power cut): the Launcher finishes it ([`Launcher::start_products`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_progress: Option<InProgress>,
    /// An app's update waiting until the app is closed on this PC ([`crate::waiting`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<crate::waiting::Waiting>,
    /// Stopped by hand (Stop): shown `Stopped`, not `Failed`, also after the Launcher or the
    /// PC restarts (on Windows Stop disables its task, so it stays down), until it is started
    /// again or comes up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// An update or rollback under way (see [`Installed::in_progress`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InProgress {
    /// The version installed before (`None`: a first install).
    pub from: Option<String>,
    /// The version being installed.
    pub to: String,
    /// When it started (RFC 3339): the Launcher's own update says it failed when its helper
    /// hasn't started or finished in time ([`crate::selfupdate::stalled`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Manifest {
    products: BTreeMap<String, Installed>,
}

/// Why an action was refused before anything changed.
#[derive(Debug)]
pub enum LauncherError {
    /// No such product here.
    UnknownProduct(String),
    /// The request can't be done (no previous version, package missing, …).
    Invalid(String),
    /// The package's signature or description was refused.
    Signature(String),
    /// Something failed on this machine.
    Io(String),
    /// An update a person at this PC started while the site manages its updates
    /// ([`crate::local`]).
    ManagedBySite(String),
    /// Leaving the site on the PC whose own Vesper server runs it ([`Launcher::site_here`]):
    /// it would join again by itself (`409 siteRunHere`, with the site named).
    SiteRunHere(protocol::ErrorSite),
}

impl std::fmt::Display for LauncherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LauncherError::UnknownProduct(p) => write!(f, "this machine doesn't manage {p:?}"),
            LauncherError::SiteRunHere(site) => f.write_str(&protocol::site_run_here_message(site)),
            LauncherError::Invalid(m)
            | LauncherError::Signature(m)
            | LauncherError::Io(m)
            | LauncherError::ManagedBySite(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for LauncherError {}

/// Why one of the PC's app keys can't be handed over or re-issued.
#[derive(Debug)]
pub enum AppKeyError {
    /// Not in a site, or a display box (no app keys): `404`.
    NotHere(String),
    /// The site's server refused (or the PC left meanwhile): `409`.
    Refused(String),
    /// The site's server can't be reached or can't make one now: `503`.
    Unavailable(String),
    /// Something failed on this machine.
    Io(String),
}

impl std::fmt::Display for AppKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppKeyError::NotHere(m)
            | AppKeyError::Refused(m)
            | AppKeyError::Unavailable(m)
            | AppKeyError::Io(m) => f.write_str(m),
        }
    }
}

pub(crate) fn io(e: impl std::fmt::Display) -> LauncherError {
    LauncherError::Io(e.to_string())
}

struct Runtime {
    state: ProductState,
    /// Stopped by hand (Stop in the tray): shown `Stopped`, not `Failed`, until started.
    held: bool,
    restarts: Arc<AtomicU32>,
    supervisor: Option<Supervisor>,
    /// Since when it is expected to come up (started, or seen down after running): it shows
    /// `Starting` for the health timeout, then `Failed`.
    down_since: Option<Instant>,
}

/// A machine's Launcher.
pub struct Launcher {
    cfg: Config,
    /// Products added on this machine ("Add app", `added-products.json`), besides the
    /// configured ones.
    added: Mutex<Vec<ProductConfig>>,
    /// "Add app" installs that failed, newest first (reported until the product is added
    /// again).
    failed_adds: Mutex<Vec<FailedInstall>>,
    /// Products whose file appeared in `launcher.d` after the Launcher started (a package
    /// installed since, or configured after the Launcher's own: [`Launcher::pick_up_product_files`]).
    later: Mutex<Vec<ProductConfig>>,
    keys: Vec<PublicKey>,
    machine_id: String,
    platform: String,
    manifest: Mutex<Manifest>,
    runtimes: Mutex<BTreeMap<String, Runtime>>,
    /// One update or rollback at a time.
    busy: tokio::sync::Mutex<()>,
    /// `setup.json` ([`crate::setup`]).
    setup: Mutex<SetupFile>,
    /// `site.json`: the site joined, this machine's Launcher key and the PC's app keys held
    /// for its apps.
    pub(crate) site: Mutex<Option<SiteKeys>>,
    /// A join waiting for approval, or why the last one ended (when not joined).
    pub(crate) joining: Mutex<JoinState>,
    /// The PC's link to its site and its local proxy ([`crate::link`]).
    pub(crate) link: crate::link::LinkSlot,
    /// Newer versions the site's channel has for this machine, by product (as of the last
    /// report).
    pub(crate) available: Mutex<BTreeMap<String, String>>,
    /// The last report to the channel: when, and what went wrong.
    last_report: Mutex<Option<(String, Option<String>)>>,
    /// When a report last reached the site's server.
    report_ok: Mutex<Option<Instant>>,
    /// The same, as a time of day (RFC 3339), or the join: `vesper-launcher site info`.
    reached_at: Mutex<Option<String>>,
    /// How the site's server checks GitHub, as its last report answer said.
    site_github: Mutex<Option<protocol::ChannelGithub>>,
    /// When the Launcher started.
    started: Instant,
    /// Vesper's releases on GitHub ([`crate::github`]).
    pub(crate) direct: crate::github::Direct,
    /// `roles.json`: the roles made true on the machine ([`crate::roles`]).
    pub(crate) roles_file: Mutex<crate::roles::RolesFile>,
    /// One run of the roles at a time.
    pub(crate) roles_busy: tokio::sync::Mutex<()>,
    /// A failed run of the roles is tried again from then.
    pub(crate) roles_retry: Mutex<Option<Instant>>,
    /// The products a role run installs or removes, as they stand ([`crate::products`]).
    pub(crate) progress: Mutex<BTreeMap<String, crate::machine::ProductProgress>>,
    /// The person cancelled the role run: it stops at the next read or step.
    pub(crate) cancel: std::sync::atomic::AtomicBool,
    /// A role run is carrying out its steps (not only planning): what it downloads is its own
    /// ([`Launcher::download_progress`]), and Cancel applies to it.
    pub(crate) run_applying: std::sync::atomic::AtomicBool,
    /// The person saved a new choice ([`Launcher::set_machine`]): a run under way stops
    /// before its next step and plans again, and no earlier run's finished steps are reused.
    pub(crate) rechosen: std::sync::atomic::AtomicBool,
    /// The code typed for a server joining a site (single use: kept in memory only).
    pub(crate) site_code: Mutex<Option<String>>,
    /// The backup chosen for the setup ([`crate::restore`]; its passphrase in memory only).
    pub(crate) restore: Mutex<Option<crate::restore::Chosen>>,
    /// The Google sign-in its `restore` step waits for.
    pub(crate) restore_google: Mutex<crate::restore::Google>,
    /// Vesper Camera ([`crate::camera`]).
    pub(crate) camera: crate::camera::Camera,
    /// `settings.json` ([`crate::settings`]).
    pub(crate) settings: Mutex<crate::settings::Settings>,
    /// [`crate::settings::Settings::auto_restart`], as the supervisors read it.
    pub(crate) auto_restart: Arc<std::sync::atomic::AtomicBool>,
    /// The last check for updates (by hand, or the report loop's).
    pub(crate) last_check: Mutex<Option<crate::settings::CheckView>>,
    /// When "Check for updates" last ran (it runs at most once a minute).
    pub(crate) check_now_at: Mutex<Option<Instant>>,
    /// Updates installed by themselves ([`crate::settings::UpdateWhen`]): one pass at a time,
    /// the versions tried (each once), the night they last ran.
    pub(crate) auto_busy: tokio::sync::Mutex<()>,
    /// One app-key get-or-reissue at a time per app: two at once would each make a key and
    /// revoke the other's.
    app_key_busy: Mutex<BTreeMap<PcApp, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) auto_tried: Mutex<std::collections::BTreeSet<(String, String)>>,
    pub(crate) auto_night: Mutex<Option<chrono::NaiveDate>>,
    /// Apps a server goes without: when they are tried again, the night they were last
    /// installed by themselves, and whether a person asked for them since (chose what this PC
    /// has, or carried on).
    pub(crate) apps_retry: Mutex<Option<Instant>>,
    pub(crate) apps_night: Mutex<Option<chrono::NaiveDate>>,
    pub(crate) apps_asked: std::sync::atomic::AtomicBool,
    /// Those a person has installed right now ([`Launcher::install_now`]), by key.
    pub(crate) apps_now: Mutex<std::collections::BTreeSet<&'static str>>,
    /// The site's "Local control of updates", as its server last said
    /// (`site-updates.json`, [`crate::local`]).
    pub(crate) site_updates: Mutex<crate::local::SiteUpdates>,
    /// How the last "Open" of each app went, as the tray app said ([`crate::local`]).
    pub(crate) opened: Mutex<BTreeMap<String, crate::local::Opened>>,
    /// Apps closed for their update ("Close and update") and updated since: the tray app opens
    /// them again (`Overview.reopen`), by product, with when they were updated.
    pub(crate) reopen: Mutex<BTreeMap<String, Instant>>,
    /// When each app last said it shows its waiting update's question itself.
    asking: Mutex<BTreeMap<String, Instant>>,
    /// Whether apps are open, for tests ([`Launcher::set_open_lister`]); else
    /// [`crate::waiting::probe`]. One call per look, for every app looked for.
    #[allow(clippy::type_complexity)]
    open_probe: Mutex<Option<Arc<dyn Fn(&[String]) -> OpenApps + Send + Sync>>>,
    /// When each app with a waiting update was last looked for ([`crate::waiting::look_every`]).
    last_look: Mutex<BTreeMap<String, Instant>>,
    /// How often an app put off with "Later" is looked for ([`crate::waiting::LATER_LOOK`];
    /// tests shorten it, [`Launcher::set_later_look`]).
    later_look: Mutex<Duration>,
}

/// Whether each app is open, by product ([`crate::waiting::probe`]).
pub type OpenApps = BTreeMap<String, crate::waiting::Open>;

/// The site's update channel as the tray shows it (`GET /launcher/v1/overview`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelView {
    /// The site's server reports go to (`None`: no channel, not joined).
    pub server: Option<String>,
    /// The last report (RFC 3339).
    pub last_report: Option<String>,
    /// What went wrong with it.
    pub problem: Option<String>,
    /// When a report last reached the site's server (RFC 3339; else the join).
    pub last_reached: Option<String>,
    /// How the site's server checks GitHub for the releases it fills the channel with, as its
    /// last report answer said (`None`: no answer said yet).
    pub github: Option<protocol::ChannelGithub>,
}

/// The first-run setup as the wizard shows it (`GET /launcher/v1/setup`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupView {
    /// The wizard wasn't finished yet: the tray opens it.
    pub first_run: bool,
    /// The machine's roles.
    pub roles: Vec<String>,
    /// The roles offered: `{id, name, available}` (the others are "later").
    pub available_roles: Vec<serde_json::Value>,
    /// Joining the site.
    pub join: JoinState,
    /// The roles made true on the machine, and the last run towards the chosen ones.
    pub role_status: crate::roles::RolesView,
    /// The machine's name, as the site sees it.
    pub machine_name: String,
    /// The name it has without one typed (the configuration file's, else the host name).
    pub default_machine_name: String,
    /// Its ID.
    pub machine_id: String,
    /// What this PC does ([`crate::machine::ROLES`]; `GET /launcher/v1/machine` has the rest).
    pub role: Option<String>,
    /// How the change of what this PC does stands: `idle`, `applying`, `done`, `failed`,
    /// `cancelled`.
    pub run_state: String,
}

/// Everything the tray window shows (`GET /launcher/v1/overview`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// The report: products, versions, states, health.
    pub status: LauncherReport,
    /// Newer versions in the site's channel, by product (only newer than the installed one).
    pub available: BTreeMap<String, String>,
    /// How each product is installed, by product: `deb` and `nsis` (the system runs it, and
    /// Launch starts it whatever version is known), `dir` (the Launcher runs its installed
    /// folder), `self` (the Launcher itself: no Launch or Stop), or `package` (a package of
    /// programs, or an app people open themselves, Vesper Oriel: installed and updated only,
    /// no Launch or Stop; its state is `installed`).
    pub kinds: BTreeMap<String, &'static str>,
    /// Whether the Launcher has a log to show, by product (not for an app: Logs is hidden).
    pub has_log: BTreeMap<String, bool>,
    /// The site's channel.
    pub channel: ChannelView,
    /// The first-run setup.
    pub setup: SetupView,
    /// Vesper's releases on GitHub: whether the Launcher checks them itself now (no church
    /// server), and what it found.
    pub github: crate::github::GithubView,
    /// The change of what this PC does: each product's install or removal
    /// (`GET /launcher/v1/machine/run`).
    pub run: crate::products::RunView,
    /// The site's pages on the Vesper server here, for any web browser
    /// (`http://<this PC>:5555/admin/`; `None`: no server here).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_url: Option<String>,
    /// The Launcher's settings ([`crate::settings`]).
    pub settings: crate::settings::Settings,
    /// Which releases on GitHub this PC takes, and where that comes from.
    pub release_channel: crate::settings::ReleaseChannelView,
    /// The last check for updates.
    pub last_check: Option<crate::settings::CheckView>,
    /// The site this machine is in, when the Vesper server on this PC runs it
    /// ([`Launcher::site_here`]): the window offers no Leave then, and says why.
    pub site_here: Option<protocol::ErrorSite>,
    /// Whether a person at this PC may start updates here ([`crate::local`]): `false` when the
    /// site turned "Local control of updates" off.
    pub local_updates: bool,
    /// The program of each installed app with a window (Oriel, Transept, Cantor | Live), by
    /// product: the tray app opens it in the person's session ("Open").
    pub programs: BTreeMap<String, String>,
    /// How the last "Open" of each app went, by product (as the tray app said).
    pub opened: BTreeMap<String, crate::local::Opened>,
    /// Apps closed for their update ("Close and update") and updated: the tray app opens them
    /// again in the person's session (and says so: `POST …/opened`).
    pub reopen: Vec<String>,
    /// The PC's link to its site and the apps' proxy (`GET /launcher/v1/link`): the window
    /// says "Pair this PC again" for a PC paired before the link existed.
    pub link: protocol::LauncherLink,
    /// The tray icon's colour: `ok`, `updating` (an update, a rollback or a start under way, or
    /// the link to the site isn't up) or `attention` (a product failed, the channel can't be
    /// reached, the join failed, the PC has to pair again, setting up the machine's roles failed).
    pub light: &'static str,
}

/// What the PC's link to its site says for the tray icon: nothing outside a site or while the
/// link is up.
fn link_light(joined: bool, link: &protocol::LauncherLink) -> Option<&'static str> {
    if !joined || (link.proxy.is_some() && link.connected && !link.pair_again) {
        None
    } else if link.pair_again {
        Some("attention")
    } else {
        Some("updating")
    }
}

/// The tray icon's colour for `o` (see [`Overview::light`]).
fn light(
    status: &LauncherReport,
    channel: &ChannelView,
    setup: &SetupView,
    link: &protocol::LauncherLink,
) -> &'static str {
    use ProductState as S;
    let states = || status.products.iter().map(|p| p.state);
    let join_problem = matches!(&setup.join, JoinState::NotJoined { problem: Some(_) });
    let roles_failed = setup
        .role_status
        .run
        .as_ref()
        .is_some_and(|r| r.state == "failed");
    let joined = matches!(&setup.join, JoinState::Joined { .. });
    let link_light = link_light(joined, link);
    if states().any(|s| s == S::Failed)
        || channel.problem.is_some()
        || join_problem
        || roles_failed
        || link_light == Some("attention")
    {
        "attention"
    } else if states().any(|s| {
        matches!(
            s,
            S::Updating | S::RollingBack | S::Starting | S::NeedsClose
        )
    }) || link_light.is_some()
    {
        "updating"
    } else {
        "ok"
    }
}

/// What a check found of a product.
#[derive(Debug)]
pub(crate) enum Found {
    /// An app ([`ProductConfig::is_app`]): whether it is installed.
    App { installed: bool },
    /// A service: its health check's answer.
    Service(crate::health::Probe),
}

/// Whether an app is installed: dpkg has it (a `.deb`, Linux); else (a Windows installer) the
/// Launcher's manifest has a version of it and its program's file is still there when that
/// file is known (`program_there`).
pub(crate) fn app_installed(
    install: &InstallKind,
    dpkg_has: bool,
    in_manifest: bool,
    program_there: Option<bool>,
) -> bool {
    match install {
        InstallKind::Deb { .. } => dpkg_has,
        InstallKind::Nsis { .. } | InstallKind::Dir { .. } => {
            in_manifest && program_there != Some(false)
        }
    }
}

/// A product's state after a check, from the one before (`prev`), what the check `found`,
/// whether it was stopped by hand (`held`), whether the Launcher has a version of it
/// installed, and for how long a service has been expected up and isn't (`down_for`, timed
/// from when it went down: `Starting` for the health timeout `grace`, then `Failed`). An app
/// is `Installed` or (not installed) `Stopped`: never `Starting` or `Failed`.
pub(crate) fn checked_state(
    prev: ProductState,
    found: &Found,
    held: bool,
    installed: bool,
    down_for: Option<Duration>,
    grace: Duration,
) -> ProductState {
    use ProductState as S;
    match found {
        Found::App { installed: true } => S::Installed,
        Found::App { installed: false } => S::Stopped,
        Found::Service(crate::health::Probe::Up(_)) => S::Running,
        Found::Service(crate::health::Probe::Down(_)) if held => S::Stopped,
        Found::Service(crate::health::Probe::Down(_)) => match prev {
            S::Running | S::Starting if down_for.unwrap_or_default() < grace => S::Starting,
            S::Running | S::Starting => S::Failed,
            _ if !installed => S::Stopped,
            _ => S::Failed,
        },
    }
}

/// The state an app shows for one an update or a start sets: `Installed` for `Running`,
/// `Starting` and `Failed` (an app isn't run, so it neither starts nor fails; an update that
/// didn't work says so in its outcome), the others as they are.
pub(crate) fn app_state(state: ProductState) -> ProductState {
    use ProductState as S;
    match state {
        S::Running | S::Starting | S::Failed => S::Installed,
        s => s,
    }
}

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl Launcher {
    /// Opens the state folder (made if missing) and reads the keys.
    pub fn open(cfg: Config) -> anyhow::Result<Arc<Self>> {
        std::fs::create_dir_all(&cfg.state_dir)?;
        let mut texts: Vec<String> = sign::RELEASE_KEYS.iter().map(|s| s.to_string()).collect();
        texts.extend(cfg.keys.iter().cloned());
        if let Some(dir) = &cfg.key_dir
            && let Ok(entries) = std::fs::read_dir(dir)
        {
            for e in entries.flatten() {
                if e.path().extension().is_some_and(|x| x == "pub") {
                    texts.push(std::fs::read_to_string(e.path())?);
                }
            }
        }
        let keys = sign::parse_keys(&texts).map_err(|e| anyhow::anyhow!("update key: {e}"))?;
        if keys.is_empty() {
            tracing::warn!("no update signing key is configured: every package will be refused");
        }
        let id_file = cfg.state_dir.join("machine-id");
        let machine_id = match std::fs::read_to_string(&id_file) {
            Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => {
                let id = uuid::Uuid::new_v4().to_string();
                std::fs::write(&id_file, &id)?;
                id
            }
        };
        let manifest = match std::fs::read(cfg.state_dir.join("manifest.json")) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Manifest::default(),
            Err(e) => return Err(e.into()),
        };
        let added: Vec<ProductConfig> =
            crate::setup::read::<Vec<ProductConfig>>(&cfg.state_dir.join(ADDED_FILE))?
                .unwrap_or_default()
                .into_iter()
                .filter(|a| !cfg.products.iter().any(|p| p.product == a.product))
                .collect();
        let runtimes = cfg
            .products
            .iter()
            .chain(&added)
            .map(|p| {
                (
                    p.product.clone(),
                    Runtime {
                        state: ProductState::Stopped,
                        // Stopped by hand before the Launcher (or the PC) restarted.
                        held: manifest.products.get(&p.product).is_some_and(|i| i.held),
                        restarts: Arc::new(AtomicU32::new(0)),
                        supervisor: None,
                        down_since: None,
                    },
                )
            })
            .collect();
        let platform = cfg.platform.clone().unwrap_or_else(package::this_platform);
        let setup =
            crate::setup::read(&crate::setup::setup_path(&cfg.state_dir))?.unwrap_or_default();
        let site = crate::setup::read(&crate::setup::site_path(&cfg.state_dir))?;
        let roles_file = crate::setup::read(&cfg.state_dir.join("roles.json"))?.unwrap_or_default();
        let settings: crate::settings::Settings =
            crate::setup::read(&crate::settings::path(&cfg.state_dir))?.unwrap_or_default();
        let auto_restart = Arc::new(std::sync::atomic::AtomicBool::new(settings.auto_restart));
        let site_updates: crate::local::SiteUpdates =
            crate::setup::read(&crate::local::path(&cfg.state_dir))?.unwrap_or_default();
        let camera = crate::camera::Camera::open(&cfg.state_dir)?;
        let l = Arc::new(Launcher {
            cfg,
            camera,
            added: Mutex::new(added),
            failed_adds: Mutex::new(Vec::new()),
            later: Mutex::new(Vec::new()),
            keys,
            machine_id,
            platform,
            manifest: Mutex::new(manifest),
            runtimes: Mutex::new(runtimes),
            busy: tokio::sync::Mutex::new(()),
            setup: Mutex::new(setup),
            site: Mutex::new(site),
            joining: Mutex::new(JoinState::NotJoined { problem: None }),
            link: crate::link::LinkSlot::default(),
            available: Mutex::new(BTreeMap::new()),
            last_report: Mutex::new(None),
            reached_at: Mutex::new(None),
            site_github: Mutex::new(None),
            report_ok: Mutex::new(None),
            started: Instant::now(),
            direct: crate::github::Direct::default(),
            roles_file: Mutex::new(roles_file),
            roles_busy: tokio::sync::Mutex::new(()),
            roles_retry: Mutex::new(None),
            progress: Mutex::new(BTreeMap::new()),
            cancel: std::sync::atomic::AtomicBool::new(false),
            run_applying: std::sync::atomic::AtomicBool::new(false),
            rechosen: std::sync::atomic::AtomicBool::new(false),
            site_code: Mutex::new(None),
            restore: Mutex::new(None),
            restore_google: Mutex::default(),
            settings: Mutex::new(settings),
            auto_restart,
            last_check: Mutex::new(None),
            check_now_at: Mutex::new(None),
            auto_busy: tokio::sync::Mutex::new(()),
            app_key_busy: Mutex::new(BTreeMap::new()),
            auto_tried: Mutex::new(std::collections::BTreeSet::new()),
            auto_night: Mutex::new(None),
            apps_retry: Mutex::new(None),
            apps_night: Mutex::new(None),
            apps_asked: std::sync::atomic::AtomicBool::new(false),
            apps_now: Mutex::default(),
            site_updates: Mutex::new(site_updates),
            opened: Mutex::new(BTreeMap::new()),
            reopen: Mutex::new(BTreeMap::new()),
            asking: Mutex::new(BTreeMap::new()),
            open_probe: Mutex::new(None),
            last_look: Mutex::new(BTreeMap::new()),
            later_look: Mutex::new(crate::waiting::LATER_LOOK),
        });
        for p in &l.products() {
            if matches!(p.install, InstallKind::Deb { .. })
                && let Some(v) = install::deb_installed_version(&l.cfg.dpkg, &p.product)
            {
                l.adopt(&p.product, &v);
            }
        }
        Ok(l)
    }

    /// Takes `version` as `product`'s installed version when the manifest says otherwise: it
    /// was installed outside the Launcher (with apt, the Windows installer, by hand). Not while
    /// an update of it is under way, and not when the two only differ by a packaging revision
    /// (a package signed `0.2.0` that dpkg calls `0.2.0-1` is the same build). The version it
    /// replaces is kept as the previous one.
    fn adopt(&self, product: &str, version: &str) {
        let mut m = lock(&self.manifest);
        let i = m.products.entry(product.to_string()).or_default();
        let same = i.version.as_deref().is_some_and(|have| {
            crate::health::same_version(have, version) || crate::health::same_version(version, have)
        });
        if i.in_progress.is_some() || same {
            return;
        }
        let was = i.version.take();
        if was.is_some() {
            i.previous = was.clone();
        }
        i.version = Some(version.to_string());
        match &was {
            Some(w) => tracing::info!("{product}: {version} is installed (was {w} here)"),
            None => {
                tracing::info!("{product}: {version} is installed (installed outside the Launcher)")
            }
        }
        if let Err(e) = self.save_manifest(&m) {
            tracing::error!("can't save the manifest: {e}");
        }
    }

    /// Whether `product` is run by the system (a `deb` or `nsis` product), not by the Launcher.
    fn system_run(&self, product: &str) -> bool {
        self.product(product)
            .is_ok_and(|p| !matches!(p.install, InstallKind::Dir { .. }))
    }

    /// The machine's name, as the site sees it: the name typed for this PC, else
    /// [`Launcher::default_machine_name`].
    pub fn machine_name(&self) -> String {
        lock(&self.setup)
            .machine_name
            .clone()
            .unwrap_or_else(|| self.default_machine_name())
    }

    /// The machine's name without one typed: the configuration file's, else the host name.
    pub fn default_machine_name(&self) -> String {
        self.cfg
            .machine_name
            .clone()
            .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned())
    }

    /// Names this PC (`None`: back to [`Launcher::default_machine_name`]); saved in
    /// `setup.json`. The site sees the new name in the next report.
    pub fn set_machine_name(&self, name: Option<&str>) -> Result<(), LauncherError> {
        let name = name
            .map(crate::settings::clean_machine_name)
            .transpose()
            .map_err(LauncherError::Invalid)?;
        let mut s = lock(&self.setup);
        let mut next = s.clone();
        next.machine_name = name;
        crate::setup::write(&crate::setup::setup_path(&self.cfg.state_dir), &next, false)
            .map_err(io)?;
        *s = next;
        Ok(())
    }

    /// The machine's roles: chosen in the wizard, else the configuration file's.
    /// Without either, a machine with the Vesper server's product is a presentation server.
    pub fn roles(&self) -> Vec<String> {
        let chosen = lock(&self.setup).roles.clone();
        chosen.unwrap_or_else(|| {
            if self.cfg.roles.is_empty()
                && self
                    .products()
                    .iter()
                    .any(|p| p.product == protocol::PRODUCT_ID)
            {
                vec!["presentation".into()]
            } else {
                self.cfg.roles.clone()
            }
        })
    }

    /// `setup.json` as the Launcher holds it.
    pub(crate) fn setup_file(&self) -> &Mutex<SetupFile> {
        &self.setup
    }

    /// The roles chosen in the wizard (or with `PUT /launcher/v1/setup`): `None` when nobody
    /// chose any (the configuration file's are only reported, not acted on).
    pub fn chosen_roles(&self) -> Option<Vec<String>> {
        lock(&self.setup).roles.clone()
    }

    /// Marks `product` stopped on purpose (`held`: shown `Stopped`, not `Failed`) or not.
    pub(crate) fn hold(&self, product: &str, held: bool) {
        self.keep_held(product, held);
        if let Some(r) = lock(&self.runtimes).get_mut(product) {
            r.held = held;
            if held {
                r.state = ProductState::Stopped;
                r.down_since = None;
            } else {
                r.state = ProductState::Starting;
                r.down_since = Some(Instant::now());
            }
        }
    }

    /// Keeps whether `product` was stopped by hand in the manifest ([`Installed::held`]), so
    /// it still shows `Stopped` after a restart (written only when it changes).
    fn keep_held(&self, product: &str, held: bool) {
        if self.installed(product).held != held {
            self.set_installed(product, |i| i.held = held);
        }
    }

    /// The site's update channel: the site joined (with this machine's Launcher key), else
    /// the configuration file's.
    pub fn channel(&self) -> Option<crate::channel::Channel> {
        let interval = self.cfg.channel.as_ref().map_or(30, |c| c.interval_secs);
        match &*lock(&self.site) {
            Some(s) => Some(crate::channel::Channel::new(
                &crate::config::ChannelConfig {
                    url: s.server.clone(),
                    token: Some(s.token.clone()),
                    interval_secs: interval,
                },
            )),
            None => self.cfg.channel.as_ref().map(crate::channel::Channel::new),
        }
    }

    /// The site joined, if any.
    pub fn site(&self) -> Option<SiteKeys> {
        lock(&self.site).clone()
    }

    /// The pairing's link token is used (the PC joined with it, or it was refused): it is
    /// removed from the keys' file.
    pub(crate) fn link_token_used(&self) {
        let mut site = lock(&self.site);
        if let Some(s) = site.as_mut().filter(|s| s.link_token.is_some()) {
            s.link_token = None;
            if let Err(e) = s.write(&crate::setup::site_path(&self.cfg.state_dir)) {
                tracing::warn!("the PC's link: removing the used token from the keys' file: {e}");
            }
        }
    }

    pub(crate) fn join_state(&self) -> JoinState {
        match &*lock(&self.site) {
            Some(s) => JoinState::Joined {
                server: s.server.clone(),
                server_name: s.server_name.clone(),
                site_name: s.shown_name().to_string(),
                key_id: s.key_id.clone(),
                joined_at: s.joined_at.clone(),
                role: s.role,
                app_keys: s.app_keys.keys().copied().collect(),
            },
            None => lock(&self.joining).clone(),
        }
    }

    /// The first-run setup.
    pub fn setup_view(&self) -> SetupView {
        // (Not inside the literal: its temporaries, the lock, would live through `roles()`.)
        let first_run = !lock(&self.setup).done;
        SetupView {
            first_run,
            roles: self.roles(),
            available_roles: crate::setup::ROLES
                .iter()
                .map(
                    |(id, name, now)| serde_json::json!({"id": id, "name": name, "available": now}),
                )
                .collect(),
            join: self.join_state(),
            role_status: self.roles_view(),
            machine_name: self.machine_name(),
            default_machine_name: self.default_machine_name(),
            machine_id: self.machine_id.clone(),
            role: self.machine_role().0,
            run_state: self.machine_run().state,
        }
    }

    /// Sets the roles and/or the wizard's end (saved in `setup.json`).
    pub fn set_setup(
        &self,
        roles: Option<Vec<String>>,
        done: Option<bool>,
    ) -> Result<(), LauncherError> {
        if let Some(r) = &roles
            && let Some(bad) = r
                .iter()
                .find(|r| !crate::setup::ROLES.iter().any(|(id, _, _)| id == r))
        {
            return Err(LauncherError::Invalid(format!("{bad:?} isn't a role")));
        }
        if let Some(r) = &roles
            && r.iter().any(|x| x == "display")
            && r.iter().any(|x| x == "presentation")
        {
            // Mosaic (docs/MOSAIC-PLAN.md): a display box runs the IDN Node's display service
            // and no Vesper server.
            return Err(LauncherError::Invalid(
                "a display box isn't also a presentation server: it runs no Vesper server".into(),
            ));
        }
        let mut s = lock(&self.setup);
        let mut next = s.clone();
        if let Some(mut r) = roles {
            r.dedup();
            next.roles = Some(r);
            // The services' roles set directly: no role of this Launcher's (its products are
            // left as they are).
            next.role = None;
            next.products.clear();
        }
        if let Some(d) = done {
            next.done = d;
        }
        crate::setup::write(&crate::setup::setup_path(&self.cfg.state_dir), &next, false)
            .map_err(io)?;
        *s = next;
        drop(s);
        self.roles_changed();
        Ok(())
    }

    /// Joins the site at `server` (with its pairing code, or waiting for an admin's
    /// approval: asked again every two seconds in the background). `site_name`: the site's
    /// name as the site search listed it (kept for Oriel's hand-over).
    pub async fn join(
        self: &Arc<Self>,
        server: &str,
        code: Option<String>,
        site_name: Option<String>,
    ) -> Result<JoinState, LauncherError> {
        // An off-site join token pasted (or read off its QR code) where the address goes, or
        // where the code goes: this PC joins the site's link with it first.
        let token = vesper_link_client::as_join_token(server).or_else(|| {
            code.as_deref()
                .filter(|_| server.trim().is_empty())
                .and_then(vesper_link_client::as_join_token)
        });
        if let Some(token) = token {
            let code = code.filter(|c| vesper_link_client::as_join_token(c).is_none());
            return self.join_off_site(token, code).await;
        }
        crate::offsite::not_a_code(server)?;
        let url = crate::setup::server_url(server).map_err(LauncherError::Invalid)?;
        if lock(&self.site).is_some() {
            return Err(LauncherError::Invalid(
                "this machine is in a site already: leave it first".into(),
            ));
        }
        self.cancel_join();
        let req = protocol::PairRequest {
            code: code.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()),
            client_name: self.machine_name(),
            browser: None,
            launcher: Some(self.machine_id.clone()),
            // A display box gets no app keys.
            app_keys: self.is_display_box().then_some(false),
        };
        let site_name = site_name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .or_else(|| {
                let s = lock(&self.setup).site.clone();
                s.name.filter(|n| !n.trim().is_empty())
            })
            .unwrap_or_default();
        let url2 = url.clone();
        let (who, answer) = tokio::task::spawn_blocking(move || {
            let who = crate::setup::server_identity(&url2)?;
            let c = vesper_client::Client::new(&url2);
            Ok::<_, String>((who, vesper_client::pairing::pair(&c, &req)))
        })
        .await
        .map_err(io)?
        .map_err(LauncherError::Invalid)?;
        let at = ServerAt {
            server_id: who.id,
            site_id: who.site_id.unwrap_or_default(),
            site_name,
        };
        self.took_answer(&url, &who.name, &at, answer, false)?;
        if let JoinState::Waiting { .. } = self.join_state() {
            let l = self.clone();
            tokio::spawn(async move { l.wait_for_approval().await });
        }
        Ok(self.join_state())
    }

    /// This PC is a display box (its role, or its services' roles): it pairs without app
    /// keys.
    pub fn is_display_box(&self) -> bool {
        self.machine_role().0.as_deref() == Some("display")
            || self.roles().iter().any(|r| r == "display")
    }

    /// Takes the site's answer to the pairing.
    pub(crate) fn took_answer(
        &self,
        url: &str,
        server_name: &str,
        at: &ServerAt,
        a: PairAnswer,
        via_link: bool,
    ) -> Result<(), LauncherError> {
        match a {
            PairAnswer::Paired(r) => {
                let site = SiteKeys {
                    server: url.to_string(),
                    server_name: server_name.to_string(),
                    server_id: at.server_id.clone(),
                    site_id: at.site_id.clone(),
                    site_name: at.site_name.clone(),
                    pc_id: r.pc_id,
                    role: r.role,
                    token: r.token,
                    key_id: r.client_id,
                    joined_at: now(),
                    app_keys: r.app_keys.into_iter().map(|k| (k.app, k.key)).collect(),
                    // The PC joins its site over the link with it ([`crate::link`]); kept
                    // with the keys until used, so a restart before joining still joins.
                    // (None for a PC on the link already: joined off site.)
                    link_token: r.link_token.filter(|_| !via_link),
                    via_link,
                };
                site.write(&crate::setup::site_path(&self.cfg.state_dir))
                    .map_err(io)?;
                tracing::info!(server = %url, key = %site.key_id, app_keys = site.app_keys.len(), "joined the site: this machine's Launcher key is stored");
                *lock(&self.reached_at) = Some(site.joined_at.clone());
                *lock(&self.site) = Some(site);
                *lock(&self.joining) = JoinState::NotJoined { problem: None };
                *lock(&self.last_report) = None;
                // A display box's IDN Node joins now.
                self.roles_changed();
            }
            PairAnswer::Waiting(p) => {
                tracing::info!(server = %url, "joining the site: waiting for an admin's approval");
                // An off-site join's note that its code wasn't right stays while it waits.
                let note = match &*lock(&self.joining) {
                    JoinState::Waiting {
                        off_site: true,
                        note: Some(n),
                        ..
                    } if via_link && n.starts_with(crate::offsite::CODE_WRONG_NOTE) => {
                        Some(n.clone())
                    }
                    _ => None,
                };
                *lock(&self.joining) = JoinState::Waiting {
                    server: url.to_string(),
                    server_name: server_name.to_string(),
                    pairing_id: p.pairing_id,
                    expires_in_seconds: p.expires_in_seconds,
                    check_code: p.check_code,
                    identity: at.clone(),
                    off_site: via_link,
                    asking: false,
                    note,
                };
            }
            PairAnswer::No(why) => {
                tracing::warn!(server = %url, "joining the site: {why}");
                *lock(&self.joining) = JoinState::NotJoined { problem: Some(why) };
            }
        }
        Ok(())
    }

    /// Asks for the waiting pairing's answer every two seconds until there is one.
    async fn wait_for_approval(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let JoinState::Waiting {
                server,
                server_name,
                pairing_id,
                identity,
                off_site: false,
                ..
            } = lock(&self.joining).clone()
            else {
                return;
            };
            let (s2, id2) = (server.clone(), pairing_id.clone());
            let a = tokio::task::spawn_blocking(move || {
                vesper_client::pairing::status(&vesper_client::Client::new(&s2), &id2)
            })
            .await
            .ok()
            .flatten();
            let Some(a) = a else { continue };
            // Cancelled meanwhile, or another join started.
            if !matches!(&*lock(&self.joining), JoinState::Waiting { pairing_id: p, .. } if *p == pairing_id)
            {
                return;
            }
            if let Err(e) = self.took_answer(&server, &server_name, &identity, a, false) {
                tracing::error!("joining the site: {e}");
                *lock(&self.joining) = JoinState::NotJoined {
                    problem: Some(e.to_string()),
                };
            }
        }
    }

    /// Takes a waiting join back.
    pub fn cancel_join(&self) {
        let prev = std::mem::replace(
            &mut *lock(&self.joining),
            JoinState::NotJoined { problem: None },
        );
        // An off-site join not paired yet: its pairing is taken back, then the site's link left
        // (asking to join still: it stops asking).
        let off_site = self.off_site_cancelled();
        if let JoinState::Waiting {
            server, pairing_id, ..
        } = prev
            && !pairing_id.is_empty()
        {
            std::thread::spawn(move || {
                vesper_client::pairing::withdraw(&vesper_client::Client::new(&server), &pairing_id);
                if let Some(leave) = off_site {
                    leave();
                }
            });
        } else if let Some(leave) = off_site {
            std::thread::spawn(leave);
        }
    }

    /// Leaves the site here: forgets its keys, the Launcher's and the app keys it held (an
    /// admin removes the PC in Vesper Site Manager ▸ Devices; a new join replaces them). A waiting join is taken
    /// back.
    pub fn leave(&self) -> Result<(), LauncherError> {
        self.cancel_join();
        let path = crate::setup::site_path(&self.cfg.state_dir);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(e)),
        }
        if let Some(s) = lock(&self.site).take() {
            tracing::info!(server = %s.server, key = %s.key_id, "left the site here: its keys are forgotten");
        }
        lock(&self.available).clear();
        *lock(&self.last_report) = None;
        *lock(&self.reached_at) = None;
        *lock(&self.site_github) = None;
        Ok(())
    }

    /// The site this machine is in, when the Vesper server on this PC runs it: that server
    /// (asked on loopback, `GET /api/v1/server`) answers with the site's ID this machine
    /// joined (a server in another server's site answers none). Leaving it can't work then:
    /// the site keeps running here and the next role run joins it again (`ownJoin`), so
    /// [`Launcher::leave_site`] refuses, and the window says so on its Leave card. Named as a
    /// `409 siteRunHere` names it. `None`: not in a site, no server here, or it doesn't answer.
    pub fn site_here(&self) -> Option<protocol::ErrorSite> {
        let site = self.site()?;
        if site.site_id.is_empty() {
            return None;
        }
        let base = self.local_server().ok()?;
        let who = vesper_client::Client::new(&base)
            .with_timeout(Duration::from_secs(2))
            .server()
            .ok()?;
        (who.site_id.as_deref() == Some(site.site_id.as_str())).then(|| protocol::ErrorSite {
            site_name: site.shown_name().to_string(),
            server_name: who.name,
        })
    }

    /// The site this machine is in, as `GET /launcher/v1/site` shows it (key ids, never the
    /// keys); `None` when it isn't in one.
    pub fn site_info(&self) -> Option<protocol::LauncherSiteInfo> {
        let s = lock(&self.site).clone()?;
        let address = crate::roles::url_host_port(&s.server).to_string();
        Some(protocol::LauncherSiteInfo {
            site_name: s.shown_name().to_string(),
            site_id: s.site_id,
            server_name: s.server_name,
            server_id: s.server_id,
            server: s.server,
            address,
            pc_id: s.pc_id.unwrap_or_else(|| self.machine_id.clone()),
            role: s.role,
            launcher_key: s.key_id,
            app_keys: s
                .app_keys
                .into_iter()
                .map(|(app, k)| protocol::LauncherAppKey {
                    app,
                    key_id: k.key_id,
                })
                .collect(),
            joined_at: s.joined_at,
            last_reached: lock(&self.reached_at).clone(),
        })
    }

    /// The PC's key for `app` as the app takes it (`GET /launcher/v1/app-key/{app}`): `None`
    /// when this PC isn't in a site or holds no key for it (a display box).
    pub fn handoff(&self, app: PcApp) -> Option<protocol::AppKeyHandoff> {
        lock(&self.site).as_ref()?.handoff(app, &self.machine_id)
    }

    /// The PC's key for `app` as `GET /launcher/v1/app-key/{app}` hands it over: the key held,
    /// or, when none is held for it (the app is newer than this PC's join, or the Launcher's
    /// keys were stored before the app had one), one made now as [`Launcher::reissue_app_key`]
    /// makes it. `NotHere` when this PC isn't in a site or is a display box.
    ///
    /// Requests at once for an app with no key make one key between them.
    pub async fn app_key(&self, app: PcApp) -> Result<protocol::AppKeyHandoff, AppKeyError> {
        if let Some(h) = self.handoff(app) {
            return Ok(h);
        }
        let busy = self.app_key_lock(app);
        let _g = busy.lock().await;
        // Made by the request that held the lock before this one.
        match self.handoff(app) {
            Some(h) => Ok(h),
            None => self.make_app_key(app).await,
        }
    }

    /// The lock that serializes `app`'s key requests.
    fn app_key_lock(&self, app: PcApp) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.app_key_busy).entry(app).or_default().clone()
    }

    /// Asks the site's server for a new key for `app` on this PC (the one before is revoked:
    /// `POST /api/v1/updates/launchers/{machineId}/app-key/{app}` with this machine's Launcher
    /// key), stores it and hands it over. A Launcher key the server no longer takes (the PC
    /// was removed, the site reset) forgets the app keys held.
    pub async fn reissue_app_key(
        &self,
        app: PcApp,
    ) -> Result<protocol::AppKeyHandoff, AppKeyError> {
        let busy = self.app_key_lock(app);
        let _g = busy.lock().await;
        self.make_app_key(app).await
    }

    /// [`Launcher::reissue_app_key`] with `app`'s lock held.
    async fn make_app_key(&self, app: PcApp) -> Result<protocol::AppKeyHandoff, AppKeyError> {
        let Some(site) = self.site() else {
            return Err(AppKeyError::NotHere(
                "this PC isn't in a site: join one first".into(),
            ));
        };
        if self.is_display_box() {
            return Err(AppKeyError::NotHere(format!(
                "this PC is a display box: it has no {} key",
                app.name()
            )));
        }
        let (c, machine) = (site.client(), self.machine_id.clone());
        let r = tokio::task::spawn_blocking(move || c.app_key(&machine, app))
            .await
            .map_err(|e| AppKeyError::Io(e.to_string()))?;
        let key = match r {
            Ok(k) => k,
            Err(e) if e.is_unauthorized() => {
                self.launcher_key_refused();
                return Err(AppKeyError::Refused(
                    "the site's server no longer accepts this PC's Launcher key (the PC was removed from the site, or the site was reset): join the site again".into(),
                ));
            }
            Err(vesper_client::ClientError::Api {
                status: 503,
                message,
                ..
            }) => {
                return Err(AppKeyError::Unavailable(format!(
                    "the site's server can't make a {} key now: {message}",
                    app.name()
                )));
            }
            Err(e @ vesper_client::ClientError::Unreachable(_)) => {
                return Err(AppKeyError::Unavailable(format!(
                    "the site's server can't be reached: {}",
                    e.message()
                )));
            }
            Err(e) => {
                return Err(AppKeyError::Refused(format!(
                    "the site's server didn't make a {} key: {e}",
                    app.name()
                )));
            }
        };
        let mut g = lock(&self.site);
        // Left (or joined again) meanwhile: not this site's key any more.
        let Some(cur) = g.as_mut().filter(|s| s.key_id == site.key_id) else {
            return Err(AppKeyError::Refused(
                "this PC left the site meanwhile".into(),
            ));
        };
        let mut next = cur.clone();
        let id = key.key_id.clone();
        next.app_keys.insert(app, key);
        next.write(&crate::setup::site_path(&self.cfg.state_dir))
            .map_err(|e| AppKeyError::Io(e.to_string()))?;
        tracing::info!(key = %id, %app, "the PC's app key was re-issued");
        *cur = next;
        cur.handoff(app, &self.machine_id)
            .ok_or_else(|| AppKeyError::Io("the new key wasn't kept".into()))
    }

    /// The site's server refused this machine's Launcher key (`401`): the PC was removed (or
    /// the site reset), so the app keys held went with it and are forgotten. The Launcher key
    /// stays until the PC leaves or joins again (the report's problem says so).
    pub fn launcher_key_refused(&self) {
        let mut g = lock(&self.site);
        let Some(cur) = g.as_mut().filter(|s| !s.app_keys.is_empty()) else {
            return;
        };
        let mut next = cur.clone();
        next.app_keys.clear();
        match next.write(&crate::setup::site_path(&self.cfg.state_dir)) {
            Ok(()) => {
                tracing::warn!(
                    "the site's server refused this machine's Launcher key: the app keys held are forgotten"
                );
                *cur = next;
            }
            Err(e) => tracing::error!("can't forget the app keys held in site.json: {e}"),
        }
    }

    /// Notes a report to the channel (its error, if any) and the newer versions it has.
    pub fn reported(&self, problem: Option<String>, available: Option<BTreeMap<String, String>>) {
        if problem.is_none() {
            *lock(&self.report_ok) = Some(Instant::now());
            *lock(&self.reached_at) = Some(now());
        }
        *lock(&self.last_report) = Some((now(), problem));
        if let Some(a) = available {
            *lock(&self.available) = a;
        }
    }

    /// Notes how the site's server checks GitHub, as a report answer said (kept when it
    /// doesn't say).
    pub fn note_site_github(&self, github: Option<protocol::ChannelGithub>) {
        if github.is_some() {
            *lock(&self.site_github) = github;
        }
    }

    /// The site's channel over the PC's link (through the apps' proxy), while the link is up:
    /// its certificates prove that the site's own server answers, wherever it is now.
    pub(crate) fn channel_over_link(&self) -> Option<crate::channel::Channel> {
        let token = self.site()?.token;
        let (url, node) = {
            let running = lock(&self.link.running);
            let l = running
                .as_ref()
                .filter(|l| !l.pairing_only && !l.node.is_here())?;
            (l.proxy.url(), l.node.clone())
        };
        node.state().connected.then(|| {
            crate::channel::Channel::new(&crate::config::ChannelConfig {
                url,
                token: Some(token),
                interval_secs: 30,
            })
        })
    }

    /// The site's server, which didn't answer at `old`, said over the link that it is at
    /// `addresses` now: the first one where it answers is kept as its address (none: this PC is
    /// on another network; it goes on over the link).
    pub(crate) fn server_moved(&self, old: &str, addresses: &[String]) {
        let Some(site) = self
            .site()
            .filter(|s| !s.via_link && s.server.trim_end_matches('/') == old.trim_end_matches('/'))
        else {
            return;
        };
        let found = moved_urls(&site.server, addresses).into_iter().find(|u| {
            vesper_client::Client::new(u)
                .with_timeout(Duration::from_secs(3))
                .server()
                .is_ok_and(|s| s.id == site.server_id)
        });
        let Some(new) = found else { return };
        let mut kept = lock(&self.site);
        // (Left or joined again meanwhile: not that server any more.)
        let Some(s) = kept
            .as_mut()
            .filter(|s| s.server == site.server && s.token == site.token)
        else {
            return;
        };
        let mut next = s.clone();
        next.server = new;
        match next.write(&crate::setup::site_path(&self.cfg.state_dir)) {
            Ok(()) => {
                tracing::info!(
                    from = %site.server, to = %next.server,
                    "the site's server has another network address now"
                );
                *s = next;
            }
            Err(e) => tracing::warn!("can't keep the server's new address: {e}"),
        }
    }

    /// Keeps the site's name as its server said it with a report's answer (a site named or
    /// renamed after this PC joined), with the site's keys.
    pub fn note_site_name(&self, server: &str, name: Option<&str>) {
        let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
            return;
        };
        let mut site = lock(&self.site);
        let Some(s) = site
            .as_mut()
            .filter(|s| s.server.trim_end_matches('/') == server && s.site_name != name)
        else {
            return;
        };
        s.site_name = name.to_string();
        if let Err(e) = s.write(&crate::setup::site_path(&self.cfg.state_dir)) {
            tracing::warn!("can't keep the site's name: {e}");
        }
    }

    /// When a report last reached the site's server.
    pub fn last_report_ok(&self) -> Option<Instant> {
        *lock(&self.report_ok)
    }

    /// When the Launcher started.
    pub fn started(&self) -> Instant {
        self.started
    }

    /// Of the channel's packages, the newest version for this machine of each product newer
    /// than the installed one.
    pub fn newer(&self, pkgs: &[protocol::UpdatePackage]) -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        for p in pkgs.iter().filter(|p| p.platform == self.platform) {
            if self.product(&p.product).is_err() {
                continue;
            }
            let cur = self.installed(&p.product).version;
            if cur
                .as_deref()
                .is_some_and(|c| package::compare_versions(&p.version, c).is_le())
            {
                continue;
            }
            if cur.is_none() && self.system_run(&p.product) {
                // Installed outside the Launcher, its version not known yet: nothing is
                // offered (it could be older than the one installed).
                continue;
            }
            let better = out
                .get(&p.product)
                .is_none_or(|v| package::compare_versions(&p.version, v).is_gt());
            if better {
                out.insert(p.product.clone(), p.version.clone());
            }
        }
        out
    }

    /// Everything the tray window shows.
    pub fn overview(&self) -> Overview {
        let (last_report, problem) = lock(&self.last_report)
            .clone()
            .map_or((None, None), |(at, p)| (Some(at), p));
        let server = lock(&self.site)
            .as_ref()
            .map(|s| s.server.clone())
            .or_else(|| self.cfg.channel.as_ref().map(|c| c.url.clone()));
        let (status, setup) = (self.report(), self.setup_view());
        let channel = ChannelView {
            server,
            last_report,
            problem,
            last_reached: lock(&self.reached_at).clone(),
            github: lock(&self.site_github).clone(),
        };
        let direct = self.github_direct();
        let available = self.updates_available();
        let kinds = self
            .products()
            .iter()
            .map(|p| {
                let kind = match p.install {
                    _ if p.is_self => "self",
                    // A package of programs (no Launch or Stop).
                    _ if p.health_url.is_empty() => "package",
                    InstallKind::Deb { .. } => "deb",
                    InstallKind::Nsis { .. } => "nsis",
                    InstallKind::Dir { .. } => "dir",
                };
                (p.product.clone(), kind)
            })
            .collect();
        let has_log = self
            .products()
            .iter()
            .map(|p| (p.product.clone(), p.has_log()))
            .collect();
        let link = self.link_view();
        Overview {
            light: light(&status, &channel, &setup, &link),
            status,
            available,
            kinds,
            has_log,
            channel,
            setup,
            github: self
                .direct
                .view(&self.cfg.github, self.release_channel(), direct),
            release_channel: self.release_channel_view(),
            run: self.machine_run(),
            admin_url: self.admin_url(),
            settings: lock(&self.settings).clone(),
            last_check: lock(&self.last_check).clone(),
            site_here: self.site_here(),
            link,
            local_updates: self.local_updates(),
            programs: self.programs(),
            opened: lock(&self.opened).clone(),
            reopen: self.to_reopen(),
        }
    }

    /// The updates for this machine, by product: the site's channel's and, without a church
    /// server, GitHub's (where newer); only versions newer than the installed one (an update
    /// made here since the last report installed it).
    pub fn updates_available(&self) -> BTreeMap<String, String> {
        let mut available = lock(&self.available).clone();
        if self.github_direct() {
            // GitHub's, where newer than the channel's.
            for (p, v) in self.direct.available() {
                let newer = available
                    .get(&p)
                    .is_none_or(|have| package::compare_versions(&v, have).is_gt());
                if newer {
                    available.insert(p, v);
                }
            }
        }
        available.retain(|product, v| {
            self.installed(product)
                .version
                .is_none_or(|cur| package::compare_versions(v, &cur).is_gt())
        });
        available
    }

    /// Starts `product` (Launch in the tray): its system service or scheduled task, or the
    /// installed folder's executable.
    pub async fn start_product(&self, product: &str) -> Result<(), LauncherError> {
        let p = self.product(product)?;
        if p.is_self {
            return Err(LauncherError::Invalid("the Launcher is running".into()));
        }
        if p.is_app() {
            return Err(LauncherError::Invalid(format!(
                "{} isn't run by the Launcher (an app people open, or a package of programs): there is nothing to launch",
                p.name
            )));
        }
        let _busy = self.busy.lock().await;
        if let Some(r) = lock(&self.runtimes).get_mut(product) {
            r.held = false;
        }
        self.keep_held(product, false);
        match &p.install {
            InstallKind::Dir { .. } => {
                let v = self
                    .installed(product)
                    .version
                    .ok_or_else(|| LauncherError::Invalid(format!("{} isn't installed", p.name)))?;
                let pkg = self.verify_stored(product, &v)?;
                self.install_version(&p, &v, &pkg)
                    .await
                    .map_err(LauncherError::Io)?;
            }
            kind => {
                let kind = kind.clone();
                tokio::task::spawn_blocking(move || install::service(&kind, true))
                    .await
                    .map_err(io)?
                    .map_err(LauncherError::Io)?;
            }
        }
        self.set_state(product, ProductState::Starting);
        tracing::info!("{product}: started by hand");
        Ok(())
    }

    /// Stops `product` (Stop in the tray); it shows `Stopped` until started again.
    pub async fn stop_product(&self, product: &str) -> Result<(), LauncherError> {
        let p = self.product(product)?;
        if p.is_self {
            return Err(LauncherError::Invalid(
                "the Launcher doesn't stop itself from here (systemctl stop vesper-launcher, or its scheduled task)".into(),
            ));
        }
        if p.is_app() {
            return Err(LauncherError::Invalid(format!(
                "{} isn't run by the Launcher (an app people open, or a package of programs): there is nothing to stop",
                p.name
            )));
        }
        let _busy = self.busy.lock().await;
        match &p.install {
            InstallKind::Dir { .. } => {
                self.stop_supervisor(product).await;
            }
            kind => {
                let kind = kind.clone();
                // (Windows: the folder its programs run from, beside its uninstaller.)
                let dir = matches!(kind, InstallKind::Nsis { .. })
                    .then(|| self.cfg.system.uninstallers.get(product))
                    .flatten()
                    .and_then(|u| u.parent().map(Path::to_path_buf));
                tokio::task::spawn_blocking(move || {
                    install::service(&kind, false)?;
                    dir.map_or(Ok(()), |d| install::end_programs_under(&d))
                })
                .await
                .map_err(io)?
                .map_err(LauncherError::Io)?;
            }
        }
        if let Some(r) = lock(&self.runtimes).get_mut(product) {
            r.held = true;
            r.state = ProductState::Stopped;
            r.down_since = None;
        }
        self.keep_held(product, true);
        tracing::info!("{product}: stopped by hand");
        Ok(())
    }

    /// The configuration.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// The trusted public keys.
    pub fn keys(&self) -> &[PublicKey] {
        &self.keys
    }

    /// The machine's ID.
    pub fn machine_id(&self) -> &str {
        &self.machine_id
    }

    /// The platform its packages must be for.
    pub fn platform(&self) -> &str {
        &self.platform
    }

    pub(crate) fn product(&self, product: &str) -> Result<ProductConfig, LauncherError> {
        self.products()
            .into_iter()
            .find(|p| p.product == product)
            .ok_or_else(|| LauncherError::UnknownProduct(product.to_string()))
    }

    /// The products this machine manages: the configured ones (those whose `launcher.d` file
    /// appeared later too), then those added here ("Add app").
    pub fn products(&self) -> Vec<ProductConfig> {
        let mut v = self.cfg.products.clone();
        v.extend(lock(&self.later).iter().cloned());
        v.extend(lock(&self.added).iter().cloned());
        v
    }

    /// Manages the products whose file appeared in `launcher.d` since the Launcher started
    /// (blocking: reads the configuration again). A package installed by hand later, or one
    /// apt configured after the Launcher's own package in the same run, brings its product file
    /// while the Launcher runs; without this it would be managed only after a restart. A
    /// configuration that doesn't read is left alone (logged).
    pub fn pick_up_product_files(&self) {
        let Some(path) = self.cfg.path.clone() else {
            return;
        };
        let cfg = match Config::load(&path) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!("the product files aren't read again: {e:#}");
                return;
            }
        };
        for p in cfg.products {
            if self.product(&p.product).is_ok() {
                continue;
            }
            tracing::info!(
                "{}: its product file appeared; managed from now on",
                p.product
            );
            let held = self.installed(&p.product).held;
            lock(&self.runtimes).insert(
                p.product.clone(),
                Runtime {
                    state: ProductState::Stopped,
                    held,
                    restarts: Arc::new(AtomicU32::new(0)),
                    supervisor: None,
                    down_since: None,
                },
            );
            lock(&self.later).push(p);
        }
    }

    /// Manages `p` from now on (added with "Add app"; kept in `added-products.json`).
    pub fn add_product(&self, p: ProductConfig) -> Result<(), LauncherError> {
        if self.product(&p.product).is_ok() {
            return Ok(());
        }
        let mut added = lock(&self.added);
        let mut next = added.clone();
        next.push(p.clone());
        crate::setup::write(&self.cfg.state_dir.join(ADDED_FILE), &next, false).map_err(io)?;
        *added = next;
        let held = self.installed(&p.product).held;
        lock(&self.runtimes).insert(
            p.product.clone(),
            Runtime {
                state: ProductState::Stopped,
                held,
                restarts: Arc::new(AtomicU32::new(0)),
                supervisor: None,
                down_since: None,
            },
        );
        Ok(())
    }

    /// Notes an "Add app" install of `product` that failed (reported with its reason), unless
    /// the product is managed here (its own last update says it then).
    pub fn record_failed_add(&self, product: &str, outcome: UpdateOutcome) {
        if self.product(product).is_ok() {
            return;
        }
        let name = vesper_releases::github::product_name(product);
        let mut f = lock(&self.failed_adds);
        f.retain(|x| x.product != product);
        f.insert(
            0,
            FailedInstall {
                product: product.to_string(),
                name,
                outcome,
            },
        );
        f.truncate(MAX_FAILED_ADDS);
    }

    /// Forgets the failed "Add app" install of `product` (it is being added again).
    pub fn clear_failed_add(&self, product: &str) {
        lock(&self.failed_adds).retain(|x| x.product != product);
    }

    /// Forgets a product added here whose first install failed (nothing of it is installed).
    pub fn forget_added(&self, product: &str) {
        if self.installed(product).version.is_some() {
            return;
        }
        let mut added = lock(&self.added);
        if !added.iter().any(|p| p.product == product) {
            return;
        }
        let next: Vec<ProductConfig> = added
            .iter()
            .filter(|p| p.product != product)
            .cloned()
            .collect();
        if let Err(e) = crate::setup::write(&self.cfg.state_dir.join(ADDED_FILE), &next, false) {
            tracing::warn!("can't save {ADDED_FILE}: {e}");
            return;
        }
        *added = next;
        lock(&self.runtimes).remove(product);
    }

    /// What the manifest says about `product`.
    pub fn installed(&self, product: &str) -> Installed {
        lock(&self.manifest)
            .products
            .get(product)
            .cloned()
            .unwrap_or_default()
    }

    fn save_manifest(&self, m: &Manifest) -> Result<(), LauncherError> {
        let path = self.cfg.state_dir.join("manifest.json");
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(m).map_err(io)?).map_err(io)?;
        std::fs::rename(&tmp, &path).map_err(io)
    }

    pub(crate) fn set_installed(&self, product: &str, f: impl FnOnce(&mut Installed)) {
        let mut m = lock(&self.manifest);
        f(m.products.entry(product.to_string()).or_default());
        if let Err(e) = self.save_manifest(&m) {
            tracing::error!("can't save the manifest: {e}");
        }
    }

    /// Sets `product`'s state; an app's as [`app_state`] has it (an update's `Running` is
    /// `Installed` there).
    fn set_state(&self, product: &str, state: ProductState) {
        let state = match self.product(product) {
            Ok(p) if p.is_app() => app_state(state),
            _ => state,
        };
        if let Some(r) = lock(&self.runtimes).get_mut(product) {
            r.state = state;
            r.down_since = (state == ProductState::Starting).then(Instant::now);
        }
    }

    fn package_dir(&self, product: &str, version: &str) -> PathBuf {
        self.cfg
            .state_dir
            .join("packages")
            .join(product)
            .join(version)
    }

    /// The version as stored of `product` `version` ([`package::same_version`]: a tag's
    /// `0.3.8-beta23` is the stored `0.3.8~beta23`), when a package of it is stored.
    pub fn stored_version(&self, product: &str, version: &str) -> Option<String> {
        if self.stored_file(product, version).is_some() {
            return Some(version.to_string());
        }
        let dir = self.cfg.state_dir.join("packages").join(product);
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .find(|v| package::same_version(v, version) && self.stored_file(product, v).is_some())
    }

    /// The stored package of `product` `version` (the file other than its signature), the
    /// version as [`Launcher::stored_version`] matches it.
    pub fn stored_package(&self, product: &str, version: &str) -> Option<PathBuf> {
        let v = self.stored_version(product, version)?;
        self.stored_file(product, &v)
    }

    fn stored_file(&self, product: &str, version: &str) -> Option<PathBuf> {
        if !package::valid_word(version) {
            return None;
        }
        std::fs::read_dir(self.package_dir(product, version))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n != SIGNATURE_FILE) && p.is_file())
    }

    /// Verifies a downloaded or uploaded package (`file`, named `file_name`) with its signature
    /// text and moves it into the store. Refused: a bad signature, another platform, a product
    /// this machine doesn't manage.
    pub fn add_package(
        &self,
        file: &Path,
        file_name: &str,
        sig_text: &str,
    ) -> Result<Verified, LauncherError> {
        let digests = Hasher::file(file).map_err(io)?;
        let v = package::verify(&self.keys, &digests, sig_text)
            .map_err(|e| LauncherError::Signature(e.0))?;
        self.product(&v.meta.product)?;
        if v.meta.platform != self.platform {
            return Err(LauncherError::Invalid(format!(
                "the package is for {}, this machine is {}",
                v.meta.platform, self.platform
            )));
        }
        let name = Path::new(file_name)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != SIGNATURE_FILE && !n.starts_with('.'))
            .unwrap_or("package");
        let dir = self.package_dir(&v.meta.product, &v.meta.version);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(io)?;
        }
        std::fs::create_dir_all(&dir).map_err(io)?;
        std::fs::write(dir.join(SIGNATURE_FILE), sig_text).map_err(io)?;
        if std::fs::rename(file, dir.join(name)).is_err() {
            std::fs::copy(file, dir.join(name)).map_err(io)?;
        }
        Ok(v)
    }

    /// Checks a stored package again (the store is on this machine's disk, but checked again
    /// before every install).
    fn verify_stored(&self, product: &str, version: &str) -> Result<PathBuf, LauncherError> {
        let file = self.stored_package(product, version).ok_or_else(|| {
            LauncherError::Invalid(format!("{product} {version} isn't downloaded"))
        })?;
        let sig = std::fs::read_to_string(self.package_dir(product, version).join(SIGNATURE_FILE))
            .map_err(io)?;
        let digests = Hasher::file(&file).map_err(io)?;
        let v = package::verify(&self.keys, &digests, &sig)
            .map_err(|e| LauncherError::Signature(e.0))?;
        if v.meta.product != product || v.meta.version != version {
            return Err(LauncherError::Signature(format!(
                "the stored package is signed as {} {}",
                v.meta.product, v.meta.version
            )));
        }
        Ok(file)
    }

    /// Installs and starts `version` (blocking parts off the async threads).
    async fn install_version(
        &self,
        p: &ProductConfig,
        version: &str,
        package: &Path,
    ) -> Result<(), String> {
        match &p.install {
            InstallKind::Dir { args } => {
                let root = self.cfg.state_dir.join("products").join(&p.product);
                let exe = install::dir_install(&root, version, package)
                    .map_err(|e| format!("can't install: {e}"))?;
                let log = self.log_path(p);
                let restarts = self.stop_supervisor(&p.product).await;
                let sup =
                    Supervisor::start(exe, args.clone(), log, restarts, self.auto_restart.clone());
                if let Some(r) = lock(&self.runtimes).get_mut(&p.product) {
                    r.supervisor = Some(sup);
                }
                Ok(())
            }
            kind => {
                let with = if p.is_self {
                    Vec::new()
                } else {
                    self.deb_companions(p, package)?
                };
                // Without `Recommends` when the Launcher's own package is in the run (its
                // tray's desktop libraries: [`install::run_system_installer`]).
                let recommends = !p.is_self
                    && !with.iter().any(|(name, _)| {
                        self.cfg
                            .products
                            .iter()
                            .any(|q| q.is_self && &q.product == name)
                    });
                let with: Vec<PathBuf> = with.into_iter().map(|(_, pkg)| pkg).collect();
                let (kind, package) = (kind.clone(), package.to_path_buf());
                let dpkg = self.cfg.dpkg.clone();
                tokio::task::spawn_blocking(move || {
                    install::run_system_installer(&kind, &package, &with, &dpkg, recommends)
                })
                .await
                .map_err(|e| e.to_string())??;
                // A service the machine's roles run, whose package doesn't start it (Vesper
                // Mosaic on a display box): started, so its health check can pass.
                if self.role_runs(&p.product) {
                    self.start_for_role()
                        .await
                        .map_err(|e| format!("installed, but its service didn't start: {e}"))?;
                }
                Ok(())
            }
        }
    }

    async fn stop_supervisor(&self, product: &str) -> Arc<AtomicU32> {
        let (sup, restarts) = {
            let mut rt = lock(&self.runtimes);
            match rt.get_mut(product) {
                Some(r) => (r.supervisor.take(), r.restarts.clone()),
                None => (None, Arc::new(AtomicU32::new(0))),
            }
        };
        if let Some(s) = sup {
            s.stop().await;
        }
        restarts
    }

    async fn healthy(&self, p: &ProductConfig, version: &str) -> Result<(), String> {
        let (url, version) = (p.health_url.clone(), version.to_string());
        // A service the machine's roles have stopped (Vesper Mosaic after the display
        // role went) stays stopped through an update, so nothing answers its health URL: like
        // a package of programs, healthy once dpkg has the version (R9 A3-3).
        // A Windows program with no service (Oriel): its silent installer's success is the
        // check (there is no dpkg to ask).
        if url.is_empty() && matches!(p.install, InstallKind::Nsis { .. }) {
            return Ok(());
        }
        if url.is_empty() || self.role_stopped(&p.product).await {
            // A package of programs: healthy once dpkg has the version installed.
            let (dpkg, name) = (self.cfg.dpkg.clone(), p.product.clone());
            let have =
                tokio::task::spawn_blocking(move || install::deb_installed_version(&dpkg, &name))
                    .await
                    .map_err(|e| e.to_string())?;
            return match have {
                Some(v) if crate::health::same_version(&version, &v) => Ok(()),
                Some(v) => Err(format!("dpkg has {v} installed, not {version}")),
                None => Err(format!("dpkg doesn't have {version} installed")),
            };
        }
        let timeout = Duration::from_secs(self.cfg.health_timeout_secs);
        tokio::task::spawn_blocking(move || crate::health::wait_healthy(&url, &version, timeout))
            .await
            .map_err(|e| e.to_string())?
    }

    /// Installs stored `version` of `product`; if it isn't healthy within the health timeout,
    /// the previous version is installed again. The outcome is kept in the manifest.
    pub async fn update(
        &self,
        product: &str,
        version: &str,
    ) -> Result<UpdateOutcome, LauncherError> {
        let p = self.product(product)?;
        let _busy = self.busy.lock().await;
        if p.is_self && self.installed(product).in_progress.is_some() {
            return Err(LauncherError::Invalid(
                "an update of the Launcher is under way: it restarts to finish it".into(),
            ));
        }
        self.newer_than_installed(product, version)?;
        let before = self.installed(product);
        let package = self.verify_stored(product, version)?;
        if !p.is_self {
            // Refused before anything is installed when a product it needs isn't at hand.
            self.deb_companions(&p, &package)
                .map_err(|e| LauncherError::Invalid(format!("{} {version}: {e}", p.name)))?;
            // An app open on this PC: its update waits until it is closed ([`crate::waiting`]).
            if p.is_app()
                && before.version.is_some()
                && let Some(o) = self.wait_if_open(&p, &before, version).await
            {
                return Ok(o);
            }
        }
        Ok(self
            .install_update(&p, &before, version, Ok(Some(package)))
            .await)
    }

    /// The products `p`'s `.deb` (`package`) needs at a version this machine doesn't have
    /// (another product managed here, named in its `Depends`, such as the server's
    /// `vesper-launcher (>= …)`): `(product, bound)`. Blocking (dpkg-deb, dpkg-query).
    pub fn deb_needs(
        &self,
        p: &ProductConfig,
        package: &Path,
    ) -> Result<Vec<install::DebDepend>, String> {
        if !matches!(p.install, InstallKind::Deb { .. }) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for (name, bound) in install::deb_depends(&self.cfg.dpkg, package) {
            let ours = self.product(&name).is_ok_and(|o| {
                o.product != p.product && matches!(o.install, InstallKind::Deb { .. })
            });
            if !ours {
                // Not a product of the Launcher's: dpkg's (and apt's) business.
                continue;
            }
            let met = install::deb_installed_version(&self.cfg.dpkg, &name).is_some_and(|have| {
                bound
                    .as_ref()
                    .is_none_or(|(op, v)| install::satisfies(&have, op, v))
            });
            if !met {
                out.push((name, bound));
            }
        }
        Ok(out)
    }

    /// The stored versions of `product`.
    fn stored_versions(&self, product: &str) -> Vec<String> {
        std::fs::read_dir(self.cfg.state_dir.join("packages").join(product))
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The newest stored version of `product` meeting `bound`.
    pub fn stored_meeting(
        &self,
        product: &str,
        bound: Option<&(String, String)>,
    ) -> Option<String> {
        self.stored_versions(product)
            .into_iter()
            .filter(|v| self.stored_package(product, v).is_some())
            .filter(|v| bound.is_none_or(|(op, b)| install::satisfies(v, op, b)))
            .max_by(|a, b| package::compare_versions(a, b))
    }

    /// The checked packages to install with `p`'s `package` in one dpkg run: for each product
    /// it needs at a version not installed ([`Launcher::deb_needs`]), the newest stored one
    /// meeting the bound (revision 2 moved the Launcher into its own package; a server may
    /// need a newer Launcher), with its product ID. One isn't stored: why it can't be installed.
    fn deb_companions(
        &self,
        p: &ProductConfig,
        package: &Path,
    ) -> Result<Vec<(String, PathBuf)>, String> {
        let mut with = Vec::new();
        for (name, bound) in self.deb_needs(p, package)? {
            let need = match &bound {
                Some((op, v)) => format!("{name} ({op} {v})"),
                None => name.clone(),
            };
            let Some(v) = self.stored_meeting(&name, bound.as_ref()) else {
                return Err(format!(
                    "it needs {need}, which isn't installed here and isn't in the site's update channel: upload that package too"
                ));
            };
            let pkg = self.verify_stored(&name, &v).map_err(|e| e.to_string())?;
            tracing::info!(
                "{}: installing {name} {v} with it (it needs {need})",
                p.product
            );
            with.push((name, pkg));
        }
        Ok(with)
    }

    /// Refuses `version` of `product` as an update when it isn't newer than the installed one
    /// (the same version, or an older one: Roll back goes back to the previous version).
    pub fn newer_than_installed(&self, product: &str, version: &str) -> Result<(), LauncherError> {
        let name = self.product(product)?.name;
        let Some(cur) = self.installed(product).version else {
            return Ok(());
        };
        match package::compare_versions(version, &cur) {
            std::cmp::Ordering::Greater => Ok(()),
            std::cmp::Ordering::Equal => Err(LauncherError::Invalid(format!(
                "{name} {version} is already installed"
            ))),
            std::cmp::Ordering::Less => Err(LauncherError::Invalid(format!(
                "{name} {cur} is installed: {version} is older, not an update (Roll back goes back to the previous version)"
            ))),
        }
    }

    /// Installs `version` of `p` (its checked `package`; `None`: installed already, only
    /// checked) over `before`; back to `before` when it isn't healthy. The update is marked in
    /// progress in the manifest until its outcome is recorded.
    async fn install_update(
        &self,
        p: &ProductConfig,
        before: &Installed,
        version: &str,
        package: Result<Option<PathBuf>, String>,
    ) -> UpdateOutcome {
        let product = p.product.as_str();
        let from = before.version.clone();
        self.set_installed(product, |i| {
            i.in_progress = Some(InProgress {
                from,
                to: version.to_string(),
                since: Some(now()),
            });
            // (An update waiting for the app to close is this one, or one it replaces.)
            i.waiting = None;
        });
        self.set_state(product, ProductState::Updating);
        tracing::info!("{product}: installing {version}");
        if p.is_self {
            return self.self_update(p, before, version, package).await;
        }
        #[cfg(windows)]
        let started = std::time::SystemTime::now();
        let result = match package {
            Ok(Some(package)) => match self.install_version(p, version, &package).await {
                Ok(()) => self.healthy(p, version).await,
                Err(e) => Err(e),
            },
            Ok(None) => self.healthy(p, version).await,
            Err(e) => Err(e),
        };
        // What the Windows installer logged, when it or the health check after it failed.
        #[cfg(windows)]
        let result = result.map_err(|why| match self.install_log_note(p, started) {
            Some(note) => format!("{why} ({note})"),
            None => why,
        });
        let outcome = match result {
            Ok(()) => {
                self.set_installed(product, |i| {
                    if before.version.is_some() {
                        i.previous = before.version.clone();
                    }
                    i.version = Some(version.to_string());
                });
                self.set_state(product, ProductState::Running);
                self.prune(product);
                UpdateOutcome {
                    from: before.version.clone(),
                    to: version.to_string(),
                    result: UpdateResult::Installed,
                    message: String::new(),
                    at: now(),
                }
            }
            Err(why) => {
                tracing::warn!("{product} {version}: {why}");
                self.restore(p, before, version, why).await
            }
        };
        self.set_installed(product, |i| {
            i.last_update = Some(outcome.clone());
            i.in_progress = None;
        });
        outcome
    }

    /// The last run's lines of `p`'s Windows installer log (`logs\install.log` in its data
    /// folder: the server's and Vesper Mosaic's installers write it), when it was
    /// written since `since`: for the message of a failed update.
    #[cfg(windows)]
    fn install_log_note(&self, p: &ProductConfig, since: std::time::SystemTime) -> Option<String> {
        let dir = match p.product.as_str() {
            "vesper" => &self.cfg.system.server_data_dir,
            "vesper-mosaic-display" => &self.cfg.system.mosaic_display_state,
            _ => return None,
        };
        let path = dir.join("logs").join("install.log");
        if std::fs::metadata(&path).ok()?.modified().ok()? < since {
            return None;
        }
        let text = std::fs::read(&path).ok()?;
        install::install_log_tail(&String::from_utf8_lossy(&text), 6)
            .map(|tail| format!("{}: {tail}", path.display()))
    }

    /// The Launcher's own update: a helper installs `version`, restarts the Launcher and goes
    /// back when it isn't healthy ([`crate::selfupdate`]). The update stays marked under way;
    /// the Launcher that starts records its outcome ([`Launcher::start_products`]).
    async fn self_update(
        &self,
        p: &ProductConfig,
        before: &Installed,
        version: &str,
        package: Result<Option<PathBuf>, String>,
    ) -> UpdateOutcome {
        let product = p.product.as_str();
        let started = match package {
            Ok(Some(package)) => match &self.cfg.path {
                Some(config) => {
                    let back = before
                        .version
                        .as_ref()
                        .and_then(|v| self.package_to_go_back(p, v).ok());
                    let req = crate::selfupdate::Request {
                        config: config.clone(),
                        product: product.to_string(),
                        from: before.version.clone(),
                        to: version.to_string(),
                        package,
                        back,
                    };
                    let cfg = self.cfg.clone();
                    tokio::task::spawn_blocking(move || crate::selfupdate::spawn(&cfg, &req))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                None => Err("the Launcher's configuration file isn't known".into()),
            },
            Ok(None) => Err("the new version isn't stored".into()),
            Err(e) => Err(e),
        };
        match started {
            Ok(()) => {
                tracing::info!(
                    "{product}: the self-update helper installs {version} and restarts the Launcher"
                );
                UpdateOutcome {
                    from: before.version.clone(),
                    to: version.to_string(),
                    result: UpdateResult::Installed,
                    message: format!(
                        "the Launcher restarts into {version} to finish (it goes back by itself if {version} doesn't come up)"
                    ),
                    at: now(),
                }
            }
            Err(e) => {
                tracing::error!("{product}: {e}");
                self.set_state(product, ProductState::Running);
                let o = UpdateOutcome {
                    from: before.version.clone(),
                    to: version.to_string(),
                    result: UpdateResult::Failed,
                    message: e,
                    at: now(),
                };
                self.set_installed(product, |i| {
                    i.last_update = Some(o.clone());
                    i.in_progress = None;
                });
                o
            }
        }
    }

    /// Whether app `p` is open on this PC ([`Launcher::apps_open`]).
    async fn app_open(&self, p: &ProductConfig) -> crate::waiting::Open {
        self.apps_open(std::slice::from_ref(&p.product))
            .await
            .remove(&p.product)
            .unwrap_or(crate::waiting::Open::No)
    }

    /// Whether each of `products` (apps) is open on this PC: one listing of the running
    /// programs for all of them ([`crate::waiting::probe`], by their programs' folders).
    async fn apps_open(&self, products: &[String]) -> OpenApps {
        if products.is_empty() {
            return OpenApps::new();
        }
        let probe = lock(&self.open_probe).clone();
        let mut found = match probe {
            Some(f) => f(products),
            None => {
                let programs = &self.cfg.system.programs;
                let apps: Vec<(String, PathBuf)> = products
                    .iter()
                    .filter_map(|p| Some((p.clone(), programs.get(p)?.clone())))
                    .collect();
                tokio::task::spawn_blocking(move || crate::waiting::probe(&apps))
                    .await
                    .unwrap_or_default()
            }
        };
        // (An app whose program isn't known: not open, as far as the Launcher can tell.)
        for p in products {
            found.entry(p.clone()).or_insert(crate::waiting::Open::No);
        }
        found
    }

    /// For tests: whether an app is open, by product, instead of looking at the PC's programs.
    #[doc(hidden)]
    pub fn set_open_probe(&self, f: impl Fn(&str) -> crate::waiting::Open + Send + Sync + 'static) {
        self.set_open_lister(move |ps| ps.iter().map(|p| (p.clone(), f(p))).collect());
    }

    /// For tests: whether apps are open, one call per look for every app looked for, instead of
    /// listing the PC's programs.
    #[doc(hidden)]
    pub fn set_open_lister(&self, f: impl Fn(&[String]) -> OpenApps + Send + Sync + 'static) {
        *lock(&self.open_probe) = Some(Arc::new(f));
    }

    /// Whether the app of a waiting update `w` is to be looked for now
    /// ([`crate::waiting::look_every`]).
    fn look_due(&self, product: &str, w: &crate::waiting::Waiting) -> bool {
        let every = match crate::waiting::look_every(w) {
            d if d.is_zero() => d,
            _ => *lock(&self.later_look),
        };
        lock(&self.last_look)
            .get(product)
            .is_none_or(|t| t.elapsed() >= every)
    }

    /// For tests: how often an app put off with "Later" is looked for.
    #[doc(hidden)]
    pub fn set_later_look(&self, every: Duration) {
        *lock(&self.later_look) = every;
    }

    /// Whether app `p` is still installed: the manifest has a version, and dpkg has it (`.deb`)
    /// or its uninstaller is still there (Windows), as [`app_installed`] has it.
    async fn app_still_installed(&self, p: &ProductConfig) -> bool {
        if self.installed(&p.product).version.is_none() {
            return false;
        }
        let (install, dpkg, name) = (p.install.clone(), self.cfg.dpkg.clone(), p.product.clone());
        let uninstaller = self.cfg.system.uninstallers.get(&p.product).cloned();
        tokio::task::spawn_blocking(move || {
            let dpkg_has = matches!(install, InstallKind::Deb { .. })
                && install::deb_installed_version(&dpkg, &name).is_some();
            app_installed(&install, dpkg_has, true, uninstaller.map(|f| f.exists()))
        })
        .await
        .unwrap_or(true)
    }

    /// Ends what is left of app `p` (Windows: every program run from its folder).
    async fn end_app(&self, p: &ProductConfig) {
        if lock(&self.open_probe).is_some() {
            return;
        }
        let Some(dir) = self
            .cfg
            .system
            .programs
            .get(&p.product)
            .and_then(|f| f.parent())
            .map(Path::to_path_buf)
        else {
            return;
        };
        tracing::info!("{}: ending what is left of it for its update", p.name);
        let r = tokio::task::spawn_blocking(move || install::end_programs_under(&dir)).await;
        if let Ok(Err(e)) = r {
            tracing::warn!("{}: {e}", p.name);
        }
    }

    /// App `p` is open on this PC with someone to ask: the update to `version` waits until it
    /// is closed (`needsClose`; asked again when it waited already), and `Waiting` is its
    /// outcome. Open with nobody to ask: its programs are ended (`None`: install now). Not
    /// open: `None`.
    async fn wait_if_open(
        &self,
        p: &ProductConfig,
        before: &Installed,
        version: &str,
    ) -> Option<UpdateOutcome> {
        use crate::waiting::{self, Open};
        match self.app_open(p).await {
            Open::No => None,
            Open::NobodyToAsk => {
                self.end_app(p).await;
                None
            }
            Open::InSession => {
                let t = chrono::Utc::now();
                self.set_installed(&p.product, |i| {
                    i.waiting = Some(match &i.waiting {
                        Some(w) if w.to == version => waiting::again(w),
                        _ => waiting::Waiting::new(version, t),
                    })
                });
                self.set_state(&p.product, ProductState::NeedsClose);
                let message = waiting::words(&p.name, &self.machine_name());
                tracing::info!(
                    "{} {version}: waits until it is closed ({message})",
                    p.product
                );
                Some(UpdateOutcome {
                    from: before.version.clone(),
                    to: version.to_string(),
                    result: UpdateResult::Waiting,
                    message,
                    at: now(),
                })
            }
        }
    }

    /// A check of app `p` whose update waits ([`crate::waiting::step`]): still open, it keeps
    /// waiting; closed (or ended: asked to close and still open after a while, or open with
    /// nobody to ask), the update runs, and an app closed for it is opened again
    /// (`Overview.reopen`). Not while another update runs.
    /// `open`: whether it is open, when it was looked for at this check (`None`: not now,
    /// [`crate::waiting::look_every`]).
    async fn go_on_waiting(&self, p: &ProductConfig, open: Option<crate::waiting::Open>) {
        use crate::waiting::{self, Step};
        let Ok(_busy) = self.busy.try_lock() else {
            return;
        };
        let before = self.installed(&p.product);
        let Some(w) = before.waiting.clone() else {
            return;
        };
        // Removed meanwhile (Remove, or uninstalled by hand): nothing to update any more.
        if !self.app_still_installed(p).await {
            tracing::info!(
                "{}: not installed any more, so its update to {} doesn't wait any more",
                p.name,
                w.to
            );
            self.set_installed(&p.product, |i| i.waiting = None);
            self.set_state(&p.product, ProductState::Stopped);
            return;
        }
        // Installed meanwhile (by hand, or a newer one): nothing waits any more.
        if before
            .version
            .as_deref()
            .is_some_and(|cur| package::compare_versions(&w.to, cur) != std::cmp::Ordering::Greater)
        {
            self.set_installed(&p.product, |i| i.waiting = None);
            self.set_state(&p.product, ProductState::Installed);
            return;
        }
        let Some(open) = open else {
            self.set_state(&p.product, ProductState::NeedsClose);
            return;
        };
        let step = waiting::step(&w, open, chrono::Utc::now());
        if step == Step::Wait {
            self.set_state(&p.product, ProductState::NeedsClose);
            return;
        }
        if step == Step::EndThenInstall {
            self.end_app(p).await;
        }
        tracing::info!("{}: closed, so its update to {} goes on", p.name, w.to);
        let package = self
            .verify_stored(&p.product, &w.to)
            .map(Some)
            .map_err(|e| e.to_string());
        let o = self.install_update(p, &before, &w.to, package).await;
        // Closed for the update ("Close and update"): opened again whatever came of it, the new
        // version or (failed, rolled back) the one before.
        if w.reopen && self.installed(&p.product).version.is_some() {
            if o.result != UpdateResult::Installed {
                tracing::info!(
                    "{}: its update to {} didn't work ({:?}); opened again on {}",
                    p.name,
                    w.to,
                    o.result,
                    self.installed(&p.product).version.unwrap_or_default()
                );
            }
            lock(&self.reopen).insert(p.product.clone(), Instant::now());
        }
    }

    /// `product`'s update waiting until it is closed, as the window and the app show it.
    pub fn waiting(&self, product: &str) -> Result<Option<protocol::WaitingUpdate>, LauncherError> {
        self.product(product)?;
        Ok(self
            .installed(product)
            .waiting
            .map(|w| crate::waiting::view(&w, self.asked(product))))
    }

    /// How long ago app `product` last said it asks itself.
    fn asked(&self, product: &str) -> Option<Duration> {
        lock(&self.asking).get(product).map(Instant::elapsed)
    }

    /// The person's (or the app's) answer to `product`'s waiting update: "Close and update",
    /// "Later", or the app saying it asks itself. The waiting update after it.
    pub fn answer_waiting(
        &self,
        product: &str,
        answer: protocol::WaitingAnswer,
    ) -> Result<protocol::WaitingUpdate, LauncherError> {
        let p = self.product(product)?;
        let Some(w) = self.installed(product).waiting else {
            return Err(LauncherError::Invalid(format!(
                "no update of {} waits for it to close",
                p.name
            )));
        };
        if answer == protocol::WaitingAnswer::Asking {
            lock(&self.asking).insert(product.to_string(), Instant::now());
            return Ok(crate::waiting::view(&w, self.asked(product)));
        }
        lock(&self.asking).remove(product);
        tracing::info!("{} {}: {answer:?}", p.product, w.to);
        let t = chrono::Utc::now();
        let mut after = None;
        self.set_installed(product, |i| {
            // (Under the manifest's lock: not brought back once its update started.)
            if let Some(w) = &i.waiting {
                let w = crate::waiting::answer(w, answer, t);
                after = Some(crate::waiting::view(&w, None));
                i.waiting = Some(w);
            }
        });
        after.ok_or_else(|| {
            LauncherError::Invalid(format!("{}'s update is under way already", p.name))
        })
    }

    /// The apps to open again ([`Launcher::reopen`]): updated in the last two minutes.
    fn to_reopen(&self) -> Vec<String> {
        let mut r = lock(&self.reopen);
        r.retain(|_, at| at.elapsed() < Duration::from_secs(120));
        r.keys().cloned().collect()
    }

    /// The Launcher's own update (or rollback) this Launcher started is still under way: it
    /// shows `updating` while its helper may still install the new version and restart the
    /// Launcher. When the helper never started, or didn't restart the Launcher in time, or
    /// finished without restarting it, the outcome is recorded with why (`failed`, or the
    /// helper's own) and the update can be started again: `false`, checked as usual.
    fn self_update_waits(&self, p: &ProductConfig) -> bool {
        let Some(ip) = self.installed(&p.product).in_progress else {
            return false;
        };
        let elapsed = ip
            .since
            .as_deref()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|t| {
                (chrono::Utc::now() - t.with_timezone(&chrono::Utc))
                    .to_std()
                    .unwrap_or_default()
            })
            .unwrap_or_else(|| self.started.elapsed());
        let state = &self.cfg.state_dir;
        let verdict = crate::selfupdate::verdict(
            elapsed,
            crate::selfupdate::helper_started(state, &ip.to),
            crate::selfupdate::read_outcome(state).as_ref(),
            &ip.to,
            crate::selfupdate::limits(&self.cfg),
        );
        // (Not while the update itself still runs: it holds `busy` until the helper started.)
        let Some((result, message)) = verdict.filter(|_| self.busy.try_lock().is_ok()) else {
            self.set_state(&p.product, ProductState::Updating);
            return true;
        };
        tracing::error!("the Launcher's update to {}: {message}", ip.to);
        let o = UpdateOutcome {
            from: ip.from.clone(),
            to: ip.to.clone(),
            result,
            message,
            at: now(),
        };
        self.set_installed(&p.product, |i| {
            i.last_update = Some(o);
            i.in_progress = None;
        });
        self.set_state(&p.product, ProductState::Running);
        false
    }

    /// Finishes the updates and rollbacks a stopped Launcher left under way (the installer
    /// may have replaced the product already): the new version is checked again and kept
    /// when healthy, otherwise the one before goes back. A `.deb`'s install may still be
    /// running (the Launcher's unit leaves it running when the Launcher stops): it is waited
    /// for, and a new version it installed is only checked, not installed again. The products
    /// it finished.
    async fn finish_interrupted(&self) -> Vec<String> {
        let mut done = Vec::new();
        for p in self.products() {
            if self.installed(&p.product).in_progress.is_none() {
                continue;
            }
            let _busy = self.busy.lock().await;
            // (Read again under the lock: an action may have finished it meanwhile.)
            let i = self.installed(&p.product);
            let Some(ip) = i.in_progress.clone() else {
                continue;
            };
            if p.is_self {
                let (result, message) = crate::selfupdate::finish(self, &ip.to).await;
                tracing::info!("the Launcher's update to {}: {result:?} {message}", ip.to);
                self.set_installed(&p.product, |i| {
                    if result == UpdateResult::Installed {
                        if ip.from.is_some() {
                            i.previous = ip.from.clone();
                        }
                        i.version = Some(ip.to.clone());
                    } else if let Some(f) = &ip.from {
                        i.version = Some(f.clone());
                    }
                    i.last_update = Some(UpdateOutcome {
                        from: ip.from.clone(),
                        to: ip.to.clone(),
                        result,
                        message,
                        at: now(),
                    });
                    i.in_progress = None;
                });
                self.set_state(&p.product, ProductState::Running);
                done.push(p.product.clone());
                continue;
            }
            tracing::warn!(
                "{}: the update to {} was interrupted; checking it again",
                p.product,
                ip.to
            );
            let before = Installed {
                version: ip.from.clone(),
                previous: if ip.from == i.version {
                    i.previous.clone()
                } else {
                    i.version.clone()
                },
                ..i.clone()
            };
            let mut installed_already = false;
            if matches!(p.install, InstallKind::Deb { .. }) {
                self.set_state(&p.product, ProductState::Updating);
                let (dpkg, name) = (self.cfg.dpkg.clone(), p.product.clone());
                let now = tokio::task::spawn_blocking(move || {
                    let deadline = Instant::now() + Duration::from_secs(dpkg.lock_timeout_secs);
                    install::wait_dpkg_idle(&dpkg, deadline)
                        .then(|| install::deb_installed_version(&dpkg, &name))
                })
                .await
                .unwrap_or(None);
                let Some(now) = now else {
                    // Still installing: left under way, finished at the next start.
                    tracing::error!(
                        "{}: another install (dpkg or apt) is still running; the update to {} is checked at the Launcher's next start",
                        p.product,
                        ip.to
                    );
                    self.set_state(&p.product, ProductState::Failed);
                    done.push(p.product.clone());
                    continue;
                };
                installed_already = now.as_deref() == Some(ip.to.as_str());
            }
            let package = if installed_already {
                Ok(None)
            } else {
                self.verify_stored(&p.product, &ip.to)
                    .map(Some)
                    .map_err(|e| e.to_string())
            };
            let o = self.install_update(&p, &before, &ip.to, package).await;
            tracing::info!(
                "{}: interrupted update to {}: {:?}",
                p.product,
                ip.to,
                o.result
            );
            done.push(p.product.clone());
        }
        done
    }

    /// The package to go back to `version` of `p` with: the stored one, else (a `.deb`
    /// installed with apt from a repository, before the Launcher kept its packages) apt's
    /// cached download of it.
    fn package_to_go_back(
        &self,
        p: &ProductConfig,
        version: &str,
    ) -> Result<PathBuf, LauncherError> {
        match self.verify_stored(&p.product, version) {
            Ok(pkg) => Ok(pkg),
            Err(e) if self.stored_package(&p.product, version).is_none() => {
                if matches!(p.install, InstallKind::Deb { .. })
                    && let Some(cached) = install::apt_cached(&self.cfg.dpkg, &p.product, version)
                {
                    tracing::info!(
                        "{}: going back to {version} with apt's {}",
                        p.product,
                        cached.display()
                    );
                    return Ok(cached);
                }
                Err(LauncherError::Invalid(format!(
                    "{e}: {version} was installed outside the Launcher (with apt, or by hand), and its package isn't stored here{}, so there is nothing to go back to with (install {version} again by hand, or put it in the site's update channel before updating)",
                    if matches!(p.install, InstallKind::Deb { .. }) {
                        " or in apt's cache"
                    } else {
                        ""
                    }
                )))
            }
            Err(e) => Err(e),
        }
    }

    /// The new version failed: puts the one before back.
    async fn restore(
        &self,
        p: &ProductConfig,
        before: &Installed,
        version: &str,
        why: String,
    ) -> UpdateOutcome {
        let fail = |message: String| UpdateOutcome {
            from: before.version.clone(),
            to: version.to_string(),
            result: UpdateResult::Failed,
            message,
            at: now(),
        };
        let Some(old) = before.version.clone() else {
            self.set_state(&p.product, ProductState::Failed);
            return fail(format!("{why}; there is no earlier version to go back to"));
        };
        self.set_state(&p.product, ProductState::RollingBack);
        tracing::warn!("{}: rolling back to {old}", p.product);
        let back = match self.package_to_go_back(p, &old) {
            Ok(pkg) => match self.install_version(p, &old, &pkg).await {
                Ok(()) => self.healthy(p, &old).await,
                Err(e) => Err(e),
            },
            Err(e) => Err(e.to_string()),
        };
        match back {
            Ok(()) => {
                self.set_state(&p.product, ProductState::Running);
                UpdateOutcome {
                    from: Some(old.clone()),
                    to: version.to_string(),
                    result: UpdateResult::RolledBack,
                    message: format!("{why}; {old} is back"),
                    at: now(),
                }
            }
            Err(e) => {
                self.set_state(&p.product, ProductState::Failed);
                fail(format!("{why}; going back to {old} failed too: {e}"))
            }
        }
    }

    /// Records an update that failed before anything changed (a download, a bad signature), so
    /// the report shows it.
    pub fn record_failure(&self, product: &str, version: &str, message: &str) {
        if self.product(product).is_err() {
            return;
        }
        let from = self.installed(product).version;
        // (Asked for twice, or put in by hand meanwhile: it is there, so nothing failed.)
        if from.as_deref() == Some(version) {
            return;
        }
        self.set_installed(product, |i| {
            i.last_update = Some(UpdateOutcome {
                from,
                to: version.to_string(),
                result: UpdateResult::Failed,
                message: message.to_string(),
                at: now(),
            })
        });
    }

    /// Goes back to the kept previous version of `product`.
    pub async fn rollback(&self, product: &str) -> Result<UpdateOutcome, LauncherError> {
        let p = self.product(product)?;
        let _busy = self.busy.lock().await;
        let before = self.installed(product);
        let (Some(cur), Some(prev)) = (before.version.clone(), before.previous.clone()) else {
            return Err(LauncherError::Invalid(format!(
                "{} has no previous version to go back to",
                p.name
            )));
        };
        let package = self.package_to_go_back(&p, &prev)?;
        let from = Some(cur.clone());
        self.set_installed(product, |i| {
            i.in_progress = Some(InProgress {
                from,
                to: prev.clone(),
                since: Some(now()),
            });
            // Going back: no newer version waits any more.
            i.waiting = None;
        });
        self.set_state(product, ProductState::RollingBack);
        if p.is_self {
            // The Launcher's own package: the self-update helper installs it, restarts the
            // Launcher and goes back to `cur` when `prev` doesn't come up, as for an update
            // (installed here, the running Launcher would never restart into `prev`).
            let mut o = self
                .self_update(&p, &before, &prev, Ok(Some(package)))
                .await;
            if o.result == UpdateResult::Installed {
                o.message = format!("rolled back by hand: {}", o.message);
            }
            return Ok(o);
        }
        let result = match self.install_version(&p, &prev, &package).await {
            Ok(()) => self.healthy(&p, &prev).await,
            Err(e) => Err(e),
        };
        let outcome = match result {
            Ok(()) => {
                self.set_installed(product, |i| {
                    i.version = Some(prev.clone());
                    i.previous = Some(cur.clone());
                });
                self.set_state(product, ProductState::Running);
                UpdateOutcome {
                    from: Some(cur.clone()),
                    to: prev.clone(),
                    result: UpdateResult::Installed,
                    message: "rolled back by hand".into(),
                    at: now(),
                }
            }
            Err(why) => {
                // The version that was running goes back in.
                let mut o = self.restore(&p, &before, &prev, why).await;
                if o.result == UpdateResult::RolledBack {
                    o.result = UpdateResult::Failed;
                }
                o
            }
        };
        self.set_installed(product, |i| {
            i.last_update = Some(outcome.clone());
            i.in_progress = None;
        });
        Ok(outcome)
    }

    /// Keeps only the current and previous packages (and folders) of `product`.
    fn prune(&self, product: &str) {
        let i = self.installed(product);
        let keep = [i.version, i.previous];
        for base in [
            self.cfg.state_dir.join("packages").join(product),
            self.cfg.state_dir.join("products").join(product),
        ] {
            let Ok(entries) = std::fs::read_dir(&base) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !keep.iter().flatten().any(|k| *k == name) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    }

    /// At the Launcher's start: finishes interrupted updates, then starts the installed
    /// folder-kind products.
    pub async fn start_products(&self) {
        let finished = self.finish_interrupted().await;
        for p in self.products() {
            if !matches!(p.install, InstallKind::Dir { .. }) || finished.contains(&p.product) {
                continue;
            }
            let Some(v) = self.installed(&p.product).version else {
                continue;
            };
            match self.verify_stored(&p.product, &v) {
                Ok(pkg) => {
                    self.set_state(&p.product, ProductState::Starting);
                    if let Err(e) = self.install_version(&p, &v, &pkg).await {
                        tracing::error!("{}: {e}", p.product);
                        self.set_state(&p.product, ProductState::Failed);
                    }
                }
                Err(e) => {
                    tracing::error!("{} {v}: {e}", p.product);
                    self.set_state(&p.product, ProductState::Failed);
                }
            }
        }
    }

    /// Stops the processes the Launcher runs.
    pub async fn shutdown(&self) {
        for p in &self.products() {
            self.stop_supervisor(&p.product).await;
        }
    }

    /// Health-checks every product not being updated.
    pub async fn check(&self) {
        // (A few small files, read at every check.)
        self.pick_up_product_files();
        let busy = self.busy.try_lock().is_err();
        // Apps whose update waits until they are closed: those due looked for in one listing.
        let due: Vec<String> = self
            .products()
            .iter()
            .filter(|p| !p.is_self)
            .filter_map(|p| Some((p, self.installed(&p.product).waiting?)))
            .filter(|(p, w)| self.look_due(&p.product, w))
            .map(|(p, _)| p.product.clone())
            .collect();
        let open = self.apps_open(&due).await;
        {
            let mut last = lock(&self.last_look);
            for p in &due {
                last.insert(p.clone(), Instant::now());
            }
        }
        for p in &self.products() {
            // The Launcher's own update under way: its helper restarts it (shown updating
            // until then, not running on the old version), or said in time why not.
            if p.is_self && self.self_update_waits(p) {
                continue;
            }
            // An app's update waiting until the app is closed: goes on once it is.
            if !p.is_self && self.installed(&p.product).waiting.is_some() {
                self.go_on_waiting(p, open.get(&p.product).copied()).await;
                continue;
            }
            let state = lock(&self.runtimes).get(&p.product).map(|r| r.state);
            if busy
                && matches!(
                    state,
                    Some(ProductState::Updating | ProductState::RollingBack)
                )
            {
                continue;
            }
            // An app (Oriel): installed or not, never probed for health. A service: its health
            // check.
            let app = p.is_app().then(|| {
                (
                    p.install.clone(),
                    self.installed(&p.product).version.is_some(),
                    // On Windows, its uninstaller (the file Remove runs: `Program Files\Vesper
                    // Oriel\uninstall.exe`) is still there.
                    self.cfg.system.uninstallers.get(&p.product).cloned(),
                )
            });
            let (url, dpkg, name) = (
                p.health_url.clone(),
                self.cfg.dpkg.clone(),
                p.product.clone(),
            );
            let found = tokio::task::spawn_blocking(move || match app {
                Some((install, in_manifest, program)) => {
                    let dpkg_has = matches!(install, InstallKind::Deb { .. })
                        && install::deb_installed_version(&dpkg, &name).is_some();
                    let there = program.map(|f| f.exists());
                    Found::App {
                        installed: app_installed(&install, dpkg_has, in_manifest, there),
                    }
                }
                None => Found::Service(crate::health::probe(&url, Duration::from_secs(2))),
            })
            .await
            .unwrap_or(Found::Service(crate::health::Probe::Down(String::new())));
            // The version installed outside the Launcher (apt, the Windows installer), never
            // while an update runs: dpkg's for a `.deb`, the one it reports for an installer
            // (a newer one installed by hand over the Launcher's is taken too, so an older
            // channel package is never offered as an update).
            if let Ok(_idle) = self.busy.try_lock() {
                let adopted = match (&p.install, &found) {
                    (InstallKind::Deb { .. }, _) => {
                        let (dpkg, name) = (self.cfg.dpkg.clone(), p.product.clone());
                        tokio::task::spawn_blocking(move || {
                            install::deb_installed_version(&dpkg, &name)
                        })
                        .await
                        .ok()
                        .flatten()
                    }
                    (
                        InstallKind::Nsis { .. },
                        Found::Service(crate::health::Probe::Up(Some(v))),
                    ) => Some(v.clone()),
                    _ => None,
                };
                if let Some(v) = adopted {
                    self.adopt(&p.product, &v);
                }
            }
            let installed = self.installed(&p.product).version.is_some();
            let grace = Duration::from_secs(self.cfg.health_timeout_secs);
            let mut rt = lock(&self.runtimes);
            let Some(r) = rt.get_mut(&p.product) else {
                continue;
            };
            if matches!(r.state, ProductState::Updating | ProductState::RollingBack)
                && self.busy.try_lock().is_err()
            {
                // (An update started while it was probed.)
                continue;
            }
            let came_up = r.held && matches!(found, Found::Service(crate::health::Probe::Up(_)));
            match &found {
                Found::Service(crate::health::Probe::Up(_)) => {
                    r.down_since = None;
                    r.held = false;
                }
                // Starting, or restarting after it went down: timed from now.
                Found::Service(crate::health::Probe::Down(_))
                    if !r.held
                        && matches!(r.state, ProductState::Running | ProductState::Starting) =>
                {
                    r.down_since.get_or_insert_with(Instant::now);
                }
                _ => {}
            }
            r.state = checked_state(
                r.state,
                &found,
                r.held,
                installed,
                r.down_since.map(|t| t.elapsed()),
                grace,
            );
            drop(rt);
            // Started outside the Launcher (by hand, a restart of the PC): not held any more.
            if came_up {
                self.keep_held(&p.product, false);
            }
        }
    }

    /// The log file of a folder-kind product, or the configured one.
    pub fn log_path(&self, p: &ProductConfig) -> PathBuf {
        p.log_file.clone().unwrap_or_else(|| {
            self.cfg
                .state_dir
                .join("logs")
                .join(format!("{}.log", p.product))
        })
    }

    /// The last `lines` lines of `product`'s log.
    pub async fn logs(&self, product: &str, lines: usize) -> Result<String, LauncherError> {
        let p = self.product(product)?;
        let path = self.log_path(&p);
        tokio::task::spawn_blocking(move || match (&p.install, &p.log_file) {
            (InstallKind::Deb { units }, None) if !units.is_empty() => {
                let mut c = std::process::Command::new("journalctl");
                c.args(["--no-pager", "-o", "short-iso", "-n", &lines.to_string()]);
                for u in units {
                    c.arg("-u").arg(u);
                }
                c.output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .map_err(io)
            }
            _ => match std::fs::read(&path) {
                Ok(b) => {
                    let t = String::from_utf8_lossy(&b);
                    let all: Vec<&str> = t.lines().collect();
                    Ok(all[all.len().saturating_sub(lines)..].join("\n"))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                Err(e) => Err(io(e)),
            },
        })
        .await
        .map_err(io)?
    }

    /// The report: products, versions, states, the machine's numbers.
    pub fn report(&self) -> LauncherReport {
        let rt = lock(&self.runtimes);
        let products = self
            .products()
            .iter()
            .map(|p| {
                let i = self.installed(&p.product);
                let r = rt.get(&p.product);
                let last_update = still_said(i.last_update, i.version.as_deref());
                LauncherProduct {
                    product: p.product.clone(),
                    name: p.name.clone(),
                    version: i.version,
                    previous: i.previous,
                    state: match r.map(|r| r.state).unwrap_or(ProductState::Stopped) {
                        // Waiting for the app to close (also before the first check after a
                        // restart of the Launcher).
                        s @ (ProductState::Updating | ProductState::RollingBack) => s,
                        _ if i.waiting.is_some() => ProductState::NeedsClose,
                        s => s,
                    },
                    restarts: r.map(|r| r.restarts.load(Ordering::Relaxed)).unwrap_or(0),
                    last_update,
                    waiting: i
                        .waiting
                        .as_ref()
                        .map(|w| crate::waiting::view(w, self.asked(&p.product))),
                }
            })
            .collect();
        LauncherReport {
            machine_id: self.machine_id.clone(),
            machine_name: self.machine_name(),
            launcher_version: crate::VERSION.to_string(),
            platform: self.platform.clone(),
            roles: self.roles(),
            products,
            failed_installs: lock(&self.failed_adds).clone(),
            health: crate::health::machine(&self.cfg.state_dir),
            // Only while the display box role has the box (a short loopback ask; nothing
            // otherwise): once the role is gone (`mosaicOff`) the package stays installed, and
            // a box an admin started by hand is no longer this machine's display box, so the
            // site's server drops its claim.
            mosaic_display: (lock(&self.roles_file).mosaic
                && self
                    .installed(crate::mosaic_display::PRODUCT_ID)
                    .version
                    .is_some())
            .then(|| crate::mosaic_display::probe_at(self.cfg.system.mosaic_display_addr))
            .flatten(),
        }
    }
}

/// A product's last update as it is reported: a failure to get a version that is installed by now
/// is over.
fn still_said(last: Option<UpdateOutcome>, installed: Option<&str>) -> Option<UpdateOutcome> {
    last.filter(|u| u.result != UpdateResult::Failed || installed != Some(u.to.as_str()))
}

/// The server's URL `old` at each of `addresses` (its port kept), without `old` itself.
fn moved_urls(old: &str, addresses: &[String]) -> Vec<String> {
    let Some(host) = vesper_link_client::server_host(old) else {
        return Vec::new();
    };
    let port = old
        .rsplit_once(&format!("{host}:"))
        .map(|(_, p)| p.trim_end_matches('/'))
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(80);
    addresses
        .iter()
        .filter(|a| **a != host && a.parse::<std::net::Ipv4Addr>().is_ok())
        .map(|a| format!("http://{a}:{port}"))
        .collect()
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An update that failed because its version was there already, or that was put in by hand
    /// after it failed, is no failure any more.
    #[test]
    fn a_failed_update_is_over_once_its_version_is_installed() {
        let failed = UpdateOutcome {
            from: Some("0.1.4".into()),
            to: "0.1.5".into(),
            result: UpdateResult::Failed,
            message: "it is already installed".into(),
            at: String::new(),
        };
        let said = |v| still_said(Some(failed.clone()), v).is_some();
        assert!(said(Some("0.1.4")) && said(None));
        assert!(!said(Some("0.1.5")));
        let done = UpdateOutcome {
            result: UpdateResult::Installed,
            ..failed.clone()
        };
        assert!(still_said(Some(done), Some("0.1.5")).is_some());
    }

    #[test]
    fn a_moved_server_keeps_its_port_and_only_addresses_count() {
        let to = |old: &str, a: &[&str]| {
            moved_urls(old, &a.iter().map(|a| a.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            to(
                "http://192.0.2.10:5555",
                &["192.0.2.10", "192.0.2.77", "evil.example/x"]
            ),
            ["http://192.0.2.77:5555"]
        );
        assert_eq!(
            to("http://main.example", &["192.0.2.77"]),
            ["http://192.0.2.77:80"]
        );
        assert!(to("http://192.0.2.10:5555", &[]).is_empty());
    }

    /// The tray icon is green only while the PC reaches its site.
    #[test]
    fn the_tray_icon_follows_the_link_to_the_site() {
        let up = protocol::LauncherLink {
            proxy: Some("http://127.0.0.1:5559".into()),
            enrolled: true,
            connected: true,
            ..Default::default()
        };
        assert_eq!(link_light(true, &up), None);
        let down = protocol::LauncherLink {
            connected: false,
            ..up.clone()
        };
        assert_eq!(link_light(true, &down), Some("updating"));
        assert_eq!(link_light(false, &down), None);
        let again = protocol::LauncherLink {
            pair_again: true,
            ..Default::default()
        };
        assert_eq!(link_light(true, &again), Some("attention"));
    }

    /// The report carries the machine's Vesper Mosaic box only while the display box
    /// role has it: after `mosaicOff` the package stays and the box may still answer (an
    /// admin started it by hand), but the site's server must drop the machine's claim.
    #[test]
    fn the_report_carries_the_box_only_while_the_role_has_it() {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let box_api = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = box_api.local_addr().unwrap();
        std::thread::spawn(move || {
            let body = r#"{"product":"vesper-mosaic-display","version":"0.2.0","api":1,"capabilities":[],"fingerprint":"fp-box","machine":"m-1"}"#;
            for s in box_api.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join("state"),
            "keyDir": null,
            "products": [],
            "system": {"mosaicDisplayAddr": addr},
        }))
        .unwrap();
        let l = Launcher::open(cfg).unwrap();
        let fingerprint = || l.report().mosaic_display.and_then(|m| m.fingerprint);
        assert_eq!(fingerprint(), None, "not installed");
        l.set_installed(crate::mosaic_display::PRODUCT_ID, |i| {
            i.version = Some("0.2.0".into())
        });
        assert_eq!(fingerprint(), None, "installed, but no role set it up");
        lock(&l.roles_file).mosaic = true;
        assert_eq!(fingerprint().as_deref(), Some("fp-box"), "the role's box");
        // `mosaicOff`: the service is stopped and the package stays; the box still answering
        // doesn't make it this machine's display box again.
        lock(&l.roles_file).mosaic = false;
        assert_eq!(fingerprint(), None, "the role is gone");
    }

    /// A product that was up and then stays down shows `Starting` for the health timeout
    /// (systemd or the Launcher restarting it), then `Failed`: not `Starting` for ever.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_product_that_stays_down_fails_after_the_health_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join("state"),
            "keyDir": null,
            "healthTimeoutSecs": 1,
            "products": [{
                "product": "fake", "name": "Fake", "install": {"kind": "deb"},
                "healthUrl": format!("http://127.0.0.1:{port}/api/v1/server"),
            }],
        }))
        .unwrap();
        let l = Launcher::open(cfg).unwrap();
        l.set_installed("fake", |i| i.version = Some("1.0.0".into()));
        l.set_state("fake", ProductState::Running);
        let state = || l.report().products[0].state;
        l.check().await;
        assert_eq!(state(), ProductState::Starting, "just went down");
        l.check().await;
        assert_eq!(state(), ProductState::Starting, "within the health timeout");
        tokio::time::sleep(Duration::from_millis(1100)).await;
        l.check().await;
        assert_eq!(
            state(),
            ProductState::Failed,
            "still down after the health timeout"
        );
        l.check().await;
        assert_eq!(state(), ProductState::Failed);
    }

    /// The state a check gives: an app installed or not (Windows, by the manifest and its
    /// program's file; Linux, by dpkg), a service up or down (held, within the health timeout,
    /// after it).
    #[test]
    fn the_checked_state_of_apps_and_services() {
        use crate::health::Probe;
        use ProductState as S;
        let nsis = InstallKind::Nsis {
            args: Vec::new(),
            task: None,
        };
        let deb = InstallKind::Deb { units: Vec::new() };
        // Windows: the manifest, and the uninstaller when its path is known.
        assert!(app_installed(&nsis, false, true, Some(true)));
        assert!(app_installed(&nsis, false, true, None));
        assert!(
            !app_installed(&nsis, false, true, Some(false)),
            "removed by hand"
        );
        assert!(!app_installed(&nsis, false, false, Some(true)));
        assert!(
            !app_installed(&nsis, true, false, None),
            "no dpkg on Windows"
        );
        // Linux: dpkg alone.
        assert!(app_installed(&deb, true, false, None));
        assert!(!app_installed(&deb, false, true, Some(true)));

        let grace = Duration::from_secs(60);
        let app = |installed| Found::App { installed };
        for prev in [S::Running, S::Stopped, S::Starting, S::Failed, S::Installed] {
            for held in [false, true] {
                let installed = checked_state(prev, &app(true), held, true, None, grace);
                assert_eq!(installed, S::Installed, "{prev:?}, held {held}");
                let gone = checked_state(prev, &app(false), held, true, None, grace);
                assert_eq!(gone, S::Stopped, "{prev:?}, held {held}");
            }
        }

        let up = Found::Service(Probe::Up(None));
        let down = Found::Service(Probe::Down("refused".into()));
        let secs = |s| Some(Duration::from_secs(s));
        assert_eq!(
            checked_state(S::Failed, &up, false, true, None, grace),
            S::Running
        );
        assert_eq!(
            checked_state(S::Running, &down, true, true, secs(0), grace),
            S::Stopped
        );
        assert_eq!(
            checked_state(S::Running, &down, false, true, secs(5), grace),
            S::Starting
        );
        assert_eq!(
            checked_state(S::Starting, &down, false, true, secs(61), grace),
            S::Failed
        );
        assert_eq!(
            checked_state(S::Stopped, &down, false, false, None, grace),
            S::Stopped
        );
        assert_eq!(
            checked_state(S::Stopped, &down, false, true, None, grace),
            S::Failed
        );

        // An update or a start never leaves an app `Running`, `Starting` or `Failed`.
        assert_eq!(app_state(S::Running), S::Installed);
        assert_eq!(app_state(S::Starting), S::Installed);
        assert_eq!(app_state(S::Failed), S::Installed);
        assert_eq!(app_state(S::Updating), S::Updating);
        assert_eq!(app_state(S::RollingBack), S::RollingBack);
        assert_eq!(app_state(S::Stopped), S::Stopped);
    }

    /// The owner's report (Windows, Oriel installed by the Launcher with its installer, no
    /// health URL, no task): `Installed`, not `Failed`; once its program is gone, `Stopped`.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_app_installed_with_its_installer_shows_installed() {
        let dir = tempfile::tempdir().unwrap();
        let uninstaller = dir.path().join("uninstall.exe");
        std::fs::write(&uninstaller, "").unwrap();
        let mut cfg: Config = serde_json::from_value(serde_json::json!({
            "stateDir": dir.path().join("state"),
            "keyDir": null,
            "dpkg": {"query": dir.path().join("no-dpkg-query")},
            "products": [],
        }))
        .unwrap();
        cfg.products
            .push(crate::github::template("vesper-oriel", "windows-x86_64").unwrap());
        cfg.system
            .uninstallers
            .insert("vesper-oriel".into(), uninstaller.clone());
        let l = Launcher::open(cfg).unwrap();
        let state = || l.report().products[0].state;
        l.check().await;
        assert_eq!(state(), ProductState::Stopped, "not installed yet");
        l.set_installed("vesper-oriel", |i| i.version = Some("0.4.1".into()));
        l.set_state("vesper-oriel", ProductState::Running);
        assert_eq!(state(), ProductState::Installed, "as an update leaves it");
        for _ in 0..3 {
            l.check().await;
            assert_eq!(state(), ProductState::Installed);
        }
        assert!(!l.overview().has_log["vesper-oriel"]);
        assert_eq!(l.overview().light, "ok");
        std::fs::remove_file(&uninstaller).unwrap();
        l.check().await;
        assert_eq!(state(), ProductState::Stopped, "removed by hand");
    }
}

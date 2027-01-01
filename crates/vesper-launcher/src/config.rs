//! The Launcher's configuration file (JSON): where it keeps its state, which products it
//! manages and how each is installed, its keys and the site's update channel.
//!
//! ```json
//! {
//!   "stateDir": "/var/lib/vesper-launcher",
//!   "roles": ["presentation"],
//!   "channel": { "url": "http://192.0.2.10:5555", "token": "…" },
//!   "products": [
//!     { "product": "vesper", "name": "Vesper",
//!       "install": { "kind": "deb", "units": ["vesper.service", "vesper-display.service"] },
//!       "healthUrl": "http://127.0.0.1:5555/api/v1/server" }
//!   ]
//! }
//! ```

use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;

/// The local API's default address (loopback only).
pub const DEFAULT_LISTEN: &str = "127.0.0.1:5556";

/// The configuration.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// Packages, the manifest, the machine ID and logs.
    #[serde(default = "default_state_dir")]
    pub state_dir: PathBuf,
    /// The local API's address (loopback).
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// A folder of trusted public keys (`*.pub`, minisign), writable by administrators only.
    #[serde(default = "default_key_dir")]
    pub key_dir: Option<PathBuf>,
    /// More trusted public keys (minisign text), besides [`crate::sign::RELEASE_KEYS`].
    #[serde(default)]
    pub keys: Vec<String>,
    /// The machine's roles (`presentation`, `display`, `siteManager`, …).
    #[serde(default)]
    pub roles: Vec<String>,
    /// The machine's name (default: its host name).
    #[serde(default)]
    pub machine_name: Option<String>,
    /// The platform packages must be for (default: this machine's).
    #[serde(default)]
    pub platform: Option<String>,
    /// The site's update channel (`None` = local API only).
    #[serde(default)]
    pub channel: Option<ChannelConfig>,
    /// How long a new version has to answer its health check before it is rolled back.
    #[serde(default = "default_health_timeout")]
    pub health_timeout_secs: u64,
    /// How often products are health-checked.
    #[serde(default = "default_check_interval")]
    pub check_interval_secs: u64,
    /// The products. More come from `launcher.d/*.json` next to the configuration file, one
    /// product each, which each product's own package installs (the Vesper server's
    /// `vesper.json`); a product listed here wins over a file of the same ID.
    #[serde(default)]
    pub products: Vec<ProductConfig>,
    /// The system's package manager (Linux, `deb` products): its programs and lock folder.
    /// The defaults are the system's; other values are for tests.
    #[serde(default)]
    pub dpkg: DpkgConfig,
    /// The programs the machine's roles are acted on with (the service manager, the bundled
    /// IDN Node and tools). The defaults are the system's; other values are for tests.
    #[serde(default)]
    pub system: SystemConfig,
    /// Checking Vesper's releases on GitHub when there is no church server, and for "Add app"
    /// ([`crate::github`]).
    #[serde(default)]
    pub github: crate::github::GithubConfig,
    /// The folder holding the Launcher's window (`launcher.html` and its `assets/`, from Oriel's
    /// web build), default [`default_ui_dir`]; `--ui-dir` or `VESPER_LAUNCHER_UI_DIR` override
    /// it. Without it the local API serves a short page saying the window isn't installed.
    #[serde(default)]
    pub ui_dir: Option<PathBuf>,
    /// The file it was read from ([`Config::load`]): the self-update's helper reads it too.
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

/// The programs [`crate::roles`] and [`crate::diagnostics`] run ([`Config::system`]).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SystemConfig {
    /// `systemctl` (Linux).
    #[serde(default = "default_systemctl")]
    pub systemctl: PathBuf,
    /// `schtasks` (Windows).
    #[serde(default = "default_schtasks")]
    pub schtasks: PathBuf,
    /// The machine's IDN Node endpoint (IDN's `node::system_endpoint()`:
    /// `/run/idn-node/node.sock`, the pipe `\\.\pipe\idn-node` on Windows), where the Node
    /// the server or Vesper Mosaic hosts listens: the diagnostics count the Node's
    /// checks while it exists.
    #[serde(default = "default_idn_node_endpoint")]
    pub idn_node_endpoint: String,
    /// A saved IDN doctor report (`idn doctor --json`) the diagnostics page shows instead of
    /// running IDN's checks: for tests and screenshots (`None`: run them).
    #[serde(default)]
    pub idn_doctor_report: Option<PathBuf>,
    /// Vesper Mosaic's program (the display box role's join: `… join CODE`).
    #[serde(default = "default_mosaic_display")]
    pub mosaic_display: PathBuf,
    /// Vesper Mosaic's state folder (Windows: the display box role hands the box the
    /// machine ID there, in [`crate::mosaic_display::LAUNCHER_DIR`]).
    #[serde(default = "default_mosaic_display_state")]
    pub mosaic_display_state: PathBuf,
    /// Vesper Mosaic's loopback API (`GET box`: the report, the role's join).
    #[serde(default = "default_mosaic_display_addr")]
    pub mosaic_display_addr: SocketAddr,
    /// systemd's folder for administrators' unit files (Linux): the display box role puts a
    /// drop-in for Vesper Mosaic's unit there (the machine ID). A desktop's display
    /// manager has its `display-manager.service` there
    /// ([`crate::launcher::Launcher::has_desktop`]).
    #[serde(default = "default_systemd_dir")]
    pub systemd_dir: PathBuf,
    /// How long the display box role waits for the box to join the site (its IDN Node to
    /// start, then the site to take the code).
    #[serde(default = "default_mosaic_join_wait")]
    pub mosaic_join_wait_secs: u64,
    /// The Vesper server's data folder (`/var/lib/vesper`; Windows `%ProgramData%\Vesper`):
    /// its library and settings are backed up from there before the server is removed.
    #[serde(default = "default_server_data_dir")]
    pub server_data_dir: PathBuf,
    /// The silent uninstallers of products installed with an NSIS installer (Windows), by
    /// product (run with `/S`).
    #[serde(default = "default_uninstallers")]
    pub uninstallers: std::collections::BTreeMap<String, PathBuf>,
    /// The programs of the apps with a window, by product (Oriel, Site Manager, Transept, Cantor | Live): the
    /// tray app starts them for "Open" ([`crate::local`]). Linux: `/usr/bin/<program>`;
    /// Windows: `%ProgramFiles%\<app>\<program>.exe`, where their installers put them.
    #[serde(default = "default_programs")]
    pub programs: std::collections::BTreeMap<String, PathBuf>,
    /// Vesper Camera's driver (Linux, [`crate::camera`]).
    #[serde(default)]
    pub camera: CameraConfig,
    /// How long a server joining a site waits for the site's answer (an admin's approval).
    #[serde(default = "default_site_join_wait")]
    pub site_join_wait_secs: u64,
}

impl Default for SystemConfig {
    fn default() -> Self {
        SystemConfig {
            systemctl: default_systemctl(),
            schtasks: default_schtasks(),
            idn_node_endpoint: default_idn_node_endpoint(),
            idn_doctor_report: None,
            mosaic_display: default_mosaic_display(),
            mosaic_display_state: default_mosaic_display_state(),
            mosaic_display_addr: default_mosaic_display_addr(),
            systemd_dir: default_systemd_dir(),
            mosaic_join_wait_secs: default_mosaic_join_wait(),
            server_data_dir: default_server_data_dir(),
            uninstallers: default_uninstallers(),
            programs: default_programs(),
            camera: CameraConfig::default(),
            site_join_wait_secs: default_site_join_wait(),
        }
    }
}

/// Where Vesper Camera's driver is set up ([`crate::camera::set_up`]). The defaults are the
/// system's; other values are for tests.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct CameraConfig {
    /// The system's root folder: `etc/`, `sys/`, `dev/`, `proc/`, `lib/modules/` and `var/lib/`
    /// are looked for in it.
    pub root: PathBuf,
    /// `modprobe`.
    pub modprobe: PathBuf,
}

impl Default for CameraConfig {
    fn default() -> Self {
        CameraConfig {
            root: "/".into(),
            modprobe: "/usr/sbin/modprobe".into(),
        }
    }
}

fn default_mosaic_display() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("ProgramW6432")
            .or_else(|| std::env::var_os("ProgramFiles"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join("Vesper Mosaic Display")
            .join("vesper-mosaic-display.exe")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/usr/bin/vesper-mosaic-display")
    }
}

fn default_mosaic_display_state() -> PathBuf {
    #[cfg(windows)]
    {
        program_data().join("Vesper Mosaic Display")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper-mosaic-display")
    }
}

fn default_mosaic_display_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], protocol::mosaic_box::LOOPBACK_PORT))
}

fn default_systemd_dir() -> PathBuf {
    PathBuf::from("/etc/systemd/system")
}

fn default_mosaic_join_wait() -> u64 {
    90
}

fn default_server_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        program_data().join("Vesper")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper")
    }
}

fn default_uninstallers() -> std::collections::BTreeMap<String, PathBuf> {
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    [
        ("vesper", pf.join("Vesper").join("uninstall.exe")),
        (
            "vesper-oriel",
            pf.join("Vesper Oriel").join("uninstall.exe"),
        ),
        (
            "vesper-site-manager",
            pf.join("Vesper Site Manager").join("uninstall.exe"),
        ),
        (
            "vesper-transept",
            pf.join("Vesper Transept").join("uninstall.exe"),
        ),
        (
            "vesper-cantor",
            // Cantor Live's installer keeps the product name "Vesper Cantor" (its folder,
            // uninstall key and Debian package `vesper-cantor`); only its shortcuts say
            // "Vesper Cantor Live" (apps/cantor/src-tauri/windows/hooks.nsh).
            pf.join("Vesper Cantor").join("uninstall.exe"),
        ),
        (
            "vesper-mosaic-display",
            pf.join("Vesper Mosaic Display").join("uninstall.exe"),
        ),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

fn default_programs() -> std::collections::BTreeMap<String, PathBuf> {
    // (Cantor | Live's installer keeps the product name "Vesper Cantor": see
    // [`default_uninstallers`].)
    let apps = [
        ("vesper-oriel", "Vesper Oriel"),
        ("vesper-site-manager", "Vesper Site Manager"),
        ("vesper-transept", "Vesper Transept"),
        ("vesper-cantor", "Vesper Cantor"),
    ];
    #[cfg(windows)]
    let pf = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    apps.into_iter()
        .map(|(product, _folder)| {
            #[cfg(windows)]
            let exe = pf.join(_folder).join(format!("{product}.exe"));
            #[cfg(not(windows))]
            let exe = PathBuf::from("/usr/bin").join(product);
            (product.to_string(), exe)
        })
        .collect()
}

fn default_site_join_wait() -> u64 {
    600
}

fn default_idn_node_endpoint() -> String {
    idn_open_protocol::node::system_endpoint()
}

fn default_systemctl() -> PathBuf {
    PathBuf::from("systemctl")
}

fn default_schtasks() -> PathBuf {
    PathBuf::from("schtasks")
}

/// The system's package manager, for `deb` products ([`Config::dpkg`]).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DpkgConfig {
    /// `apt-get` (installs a package with the dependencies it needs from the system's
    /// repositories: `apt-get install ./<package>.deb`).
    #[serde(default = "default_apt")]
    pub apt: PathBuf,
    /// `dpkg`: no longer used (packages are installed with [`DpkgConfig::apt`]); still accepted
    /// so an older `launcher.json` loads.
    #[serde(default = "default_dpkg")]
    pub program: PathBuf,
    /// `dpkg-query` (the installed version of a package).
    #[serde(default = "default_dpkg_query")]
    pub query: PathBuf,
    /// `dpkg-deb` (a package's dependencies, before it is installed).
    #[serde(default = "default_dpkg_deb")]
    pub deb: PathBuf,
    /// dpkg's database folder, where its locks are (`lock-frontend`, `lock`).
    #[serde(default = "default_dpkg_admin_dir")]
    pub admin_dir: PathBuf,
    /// How long an install waits for another dpkg or apt run (an install the Launcher
    /// started before a restart, unattended upgrades) to end.
    #[serde(default = "default_dpkg_lock_timeout")]
    pub lock_timeout_secs: u64,
    /// apt's cache of the packages it downloaded: a version installed with apt from a
    /// repository is found there to go back to when the Launcher has no package of it.
    #[serde(default = "default_apt_archives")]
    pub apt_archives: PathBuf,
}

impl Default for DpkgConfig {
    fn default() -> Self {
        DpkgConfig {
            apt: default_apt(),
            program: default_dpkg(),
            query: default_dpkg_query(),
            deb: default_dpkg_deb(),
            admin_dir: default_dpkg_admin_dir(),
            lock_timeout_secs: default_dpkg_lock_timeout(),
            apt_archives: default_apt_archives(),
        }
    }
}

fn default_apt() -> PathBuf {
    PathBuf::from("apt-get")
}

fn default_dpkg() -> PathBuf {
    PathBuf::from("dpkg")
}

fn default_dpkg_query() -> PathBuf {
    PathBuf::from("dpkg-query")
}

fn default_dpkg_deb() -> PathBuf {
    PathBuf::from("dpkg-deb")
}

fn default_dpkg_admin_dir() -> PathBuf {
    PathBuf::from("/var/lib/dpkg")
}

fn default_dpkg_lock_timeout() -> u64 {
    900
}

fn default_apt_archives() -> PathBuf {
    PathBuf::from("/var/cache/apt/archives")
}

/// The site's update channel: the site's Vesper server.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChannelConfig {
    /// The server's address (`http://host:5555`).
    pub url: String,
    /// A site API key (not needed on the server's own machine).
    #[serde(default)]
    pub token: Option<String>,
    /// How often the Launcher reports and picks up its actions.
    #[serde(default = "default_report_interval")]
    pub interval_secs: u64,
}

/// A product the Launcher manages.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProductConfig {
    /// Its ID: the `product=` of its packages.
    pub product: String,
    /// Its name for people.
    pub name: String,
    /// How its packages are installed and how it runs.
    pub install: InstallKind,
    /// Its health check: answers `200` (with `{"version": …}` when it reports one). Empty: an
    /// app or a package of programs rather than a service ([`ProductConfig::is_app`]: Vesper
    /// Oriel, added with its `.deb` or its Windows installer; the bundled IDN Node,
    /// `vesper-idn-node`, in a product file: `deb` only), `Installed` while installed and
    /// healthy once dpkg has the new version (or its Windows installer succeeded); it has
    /// nothing to Launch or Stop. (Older Launchers need the field: product
    /// files write `"healthUrl": ""`.)
    #[serde(default)]
    pub health_url: String,
    /// A log file to show (default: the unit's journal, or the supervised process's log).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_file: Option<PathBuf>,
    /// This is the Launcher itself (its own package, `vesper-launcher`): an update goes
    /// through [`crate::selfupdate`], a helper that outlives the Launcher's restart.
    #[serde(default, rename = "self")]
    pub is_self: bool,
}

impl ProductConfig {
    /// Installed by the Launcher but never run by it (no health URL): an app people open
    /// (Vesper Oriel, on Linux and Windows) or a package of programs. It shows
    /// [`protocol::ProductState::Installed`], has nothing to Launch or Stop, and no log of its
    /// own unless one is configured.
    pub fn is_app(&self) -> bool {
        self.health_url.is_empty() && !self.is_self
    }

    /// Whether the Launcher has a log to show for it: a configured file, a unit's journal, the
    /// supervised process's log, a service's; not an app's (it keeps none the Launcher knows).
    pub fn has_log(&self) -> bool {
        self.log_file.is_some()
            || !self.is_app()
            || matches!(&self.install, InstallKind::Deb { units } if !units.is_empty())
    }
}

/// How a product's packages are installed.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum InstallKind {
    /// Linux: the package is a `.deb`, installed with apt (`apt-get install ./<pkg>.deb`, with
    /// the system packages it needs; its maintainer scripts restart the enabled unit; an edited
    /// configuration file is kept); systemd restarts it after a crash. The Debian package's name is the product's ID; the version dpkg has installed is
    /// the product's (adopted when it was installed with apt).
    Deb {
        /// Its systemd units (for logs and restart counts; the first enabled one counts).
        #[serde(default)]
        units: Vec<String>,
    },
    /// Windows: the package is an NSIS installer, run silently (`/S` and `args`).
    Nsis {
        /// More installer arguments (`/DESKTOP`, …).
        #[serde(default)]
        args: Vec<String>,
        /// Its scheduled task (`Vesper`), for Launch and Stop.
        #[serde(default)]
        task: Option<String>,
    },
    /// The package is the product's executable, kept in a folder per version and run by the
    /// Launcher itself (restarted after a crash with back-off): portable installs and tests.
    Dir {
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
    },
}

fn default_listen() -> SocketAddr {
    DEFAULT_LISTEN.parse().expect("a valid address")
}

fn default_health_timeout() -> u64 {
    60
}

fn default_check_interval() -> u64 {
    10
}

fn default_report_interval() -> u64 {
    30
}

/// The default state folder.
pub fn default_state_dir() -> PathBuf {
    #[cfg(windows)]
    {
        program_data().join("Vesper Launcher")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/var/lib/vesper-launcher")
    }
}

/// The default key folder (administrators only).
pub fn default_key_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(program_data().join("Vesper").join("update-keys"))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from("/etc/vesper/update-keys"))
    }
}

/// Where the packages install the Launcher's window: `/usr/share/vesper-launcher/ui` (the
/// .deb), `ui` next to `vesper-launcher.exe` (the Windows installer).
pub fn default_ui_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("ui")))
            .unwrap_or_else(|| PathBuf::from("ui"))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/usr/share/vesper-launcher/ui")
    }
}

/// The default configuration file.
pub fn default_config_file() -> PathBuf {
    #[cfg(windows)]
    {
        program_data().join("Vesper Launcher").join("launcher.json")
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/etc/vesper/launcher.json")
    }
}

#[cfg(windows)]
fn program_data() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

impl Config {
    /// The folder the Launcher's window is served from ([`Config::ui_dir`]).
    pub fn ui_folder(&self) -> PathBuf {
        self.ui_dir.clone().unwrap_or_else(default_ui_dir)
    }

    /// Reads a configuration file.
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("can't read {}: {e}", path.display()))?;
        let mut c: Config = serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("{} isn't a valid configuration: {e}", path.display()))?;
        let dir = path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("launcher.d");
        let mut extra: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|x| x == "json"))
                    .collect()
            })
            .unwrap_or_default();
        extra.sort();
        for f in extra {
            let text = std::fs::read_to_string(&f)
                .map_err(|e| anyhow::anyhow!("can't read {}: {e}", f.display()))?;
            let p: ProductConfig = serde_json::from_str(&text)
                .map_err(|e| anyhow::anyhow!("{} isn't a valid product: {e}", f.display()))?;
            if !c.products.iter().any(|q| q.product == p.product) {
                c.products.push(p);
            }
        }
        c.path = Some(path.to_path_buf());
        for p in &c.products {
            anyhow::ensure!(
                crate::package::valid_word(&p.product),
                "product ID {:?} isn't valid",
                p.product
            );
            anyhow::ensure!(
                !p.health_url.is_empty()
                    || (!p.is_self && matches!(p.install, InstallKind::Deb { .. })),
                "product {:?} needs a healthUrl (only a deb package of programs goes without)",
                p.product
            );
        }
        Ok(c)
    }
}

#[cfg(test)]
mod channel_tests {
    use super::Config;
    use protocol::ReleaseChannel;

    /// The starting configuration a beta release's Launcher packages carry
    /// (`packaging/launcher-channel.sh`) puts the Launcher on the beta channel; without the
    /// `github` key it stays on stable.
    #[test]
    fn a_beta_releases_configuration_starts_on_the_beta_channel() {
        let dir = std::env::temp_dir().join(format!("vl-channel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let beta = dir.join("beta.json");
        std::fs::write(&beta, r#"{"products": [], "github": {"channel": "beta"}}"#).unwrap();
        assert_eq!(
            Config::load(&beta).unwrap().github.channel,
            ReleaseChannel::Beta
        );
        let plain = dir.join("plain.json");
        std::fs::write(&plain, r#"{"products": []}"#).unwrap();
        assert_eq!(
            Config::load(&plain).unwrap().github.channel,
            ReleaseChannel::Stable
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

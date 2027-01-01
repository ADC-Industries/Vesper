//! Updates (G10, `docs/LAUNCHER-PLAN.md`): the site's update channel on the Vesper server
//! (`/api/v1/updates/…`) and what each machine's Vesper Launcher reports to it.
//!
//! - **Packages** ([`UpdatePackage`]): signed product packages an admin uploaded, which the
//!   site's Launchers download.
//! - **Launchers** ([`LauncherReport`], [`LauncherEntry`]): each machine's Launcher reports its
//!   products, versions and health, and gets back the [`LauncherAction`]s queued for it.
//!
//! The Launcher's own local API (`127.0.0.1:5556/launcher/v1/…`) uses the same types.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A signed package in the site's update channel (`GET /api/v1/updates/packages`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePackage {
    /// Its ID (the first 16 hex digits of its SHA-256).
    pub id: String,
    /// The product (`vesper`, `oriel`, …), from the signed trusted comment.
    pub product: String,
    /// Its version, from the signed trusted comment.
    pub version: String,
    /// The platform it installs on (`linux-x86_64`, `windows-x86_64`), from the signed trusted
    /// comment.
    pub platform: String,
    /// The uploaded file's name.
    pub file_name: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256 (hex).
    pub sha256: String,
    /// The signing key's ID (minisign's 16 hex digits).
    pub key_id: String,
    /// The signature's trusted comment.
    pub trusted_comment: String,
    /// When it was uploaded (RFC 3339 UTC).
    pub uploaded_at: String,
    /// Where it came from: `github` (the server's GitHub release checker, [`GithubReleases`]);
    /// absent: uploaded by an admin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
}

/// What a product is doing on its machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ProductState {
    /// Up and answering its health check.
    Running,
    /// Not running (stopped by an admin, or not started).
    Stopped,
    /// Started, not answering yet.
    Starting,
    /// An update is being installed.
    Updating,
    /// The update failed its health check; the previous version is going back in.
    RollingBack,
    /// Not answering and not coming back by itself.
    Failed,
    /// An app the Launcher installs but doesn't run (Vesper Oriel): installed, opened by
    /// people from the Start menu or the app menu. Never `Failed` or `Starting`.
    Installed,
    /// An app's update waits until the app is closed on its PC (Windows: its installer can't
    /// replace the program of an app open in someone's session). The PC asks whoever uses it
    /// ([`LauncherProduct::waiting`], [`WaitingUpdate`]); the update goes on once the app is
    /// closed.
    NeedsClose,
    /// A state of a newer Launcher this version doesn't know ("Unknown state"): the rest of
    /// its report still counts.
    #[serde(other)]
    Unknown,
}

/// How an update (or a rollback) ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum UpdateResult {
    /// The new version is installed and healthy.
    Installed,
    /// The new version wasn't healthy: the previous one is back.
    RolledBack,
    /// It failed before anything changed (bad signature, wrong platform, download), or the
    /// rollback failed too.
    Failed,
    /// The update waits until the app is closed on the PC ([`ProductState::NeedsClose`]):
    /// nothing changed yet; its outcome comes when it ran.
    Waiting,
    /// An outcome of a newer Launcher this version doesn't know.
    #[serde(other)]
    Unknown,
}

/// The last update of a product on a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    /// The version before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub from: Option<String>,
    /// The version asked for.
    pub to: String,
    /// How it ended.
    pub result: UpdateResult,
    /// What happened, in words (empty when it simply worked).
    #[serde(default)]
    pub message: String,
    /// When it ended (RFC 3339 UTC).
    pub at: String,
}

/// A product a Launcher manages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherProduct {
    /// Its ID (`vesper`, `oriel`, …): the `product=` of its packages.
    pub product: String,
    /// Its name for people.
    pub name: String,
    /// The installed version (`None` = not installed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// The kept previous version, what "Roll back" goes back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous: Option<String>,
    /// What it is doing.
    pub state: ProductState,
    /// How often it was restarted after a crash since the Launcher started.
    #[serde(default)]
    pub restarts: u32,
    /// Its last update or rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_update: Option<UpdateOutcome>,
    /// An update waiting until the app is closed on the PC ([`ProductState::NeedsClose`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub waiting: Option<WaitingUpdate>,
}

/// An app's update that waits until the app is closed on its PC ([`ProductState::NeedsClose`]).
/// The PC asks the person using it ("Vesper Oriel is open. Close it and update now?"): the app
/// itself when it can ask (Vesper Oriel, [`WaitingUpdate::asking`]), else the Launcher's tray
/// window. Closed by hand, or "Close and update", the update goes on and the app opens again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WaitingUpdate {
    /// The version waiting.
    pub to: String,
    /// Since when (RFC 3339 UTC).
    pub since: String,
    /// "Later" was chosen: not asked again until the update is started again; closing the app
    /// still lets it go on.
    #[serde(default)]
    pub later: bool,
    /// "Close and update" was chosen: the app is being closed (ended after a short while if it
    /// stays open), then the update runs and the app opens again.
    #[serde(default)]
    pub closing: bool,
    /// The app itself is asking right now (Vesper Oriel shows the question in its own window),
    /// so the tray doesn't ask a second time.
    #[serde(default)]
    pub asking: bool,
}

/// An answer to a waiting update on the PC (`POST /launcher/v1/products/{product}/waiting`,
/// from a program on the PC: the tray, or the app itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WaitingAnswer {
    /// The app shows the question itself (said again every few seconds while it does).
    Asking,
    /// Close the app and update now.
    CloseAndUpdate,
    /// Not now: asked again only when the update is started again.
    Later,
}

/// The body of `POST /launcher/v1/products/{product}/waiting`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaitingAnswerBody {
    /// The answer.
    pub answer: WaitingAnswer,
}

/// A machine's health numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MachineHealth {
    /// Logical CPUs.
    pub cpus: u32,
    /// CPU load over the last minute, in percent of all CPUs (`None` = not known here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cpu_percent: Option<f32>,
    /// Memory in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory_total: Option<u64>,
    /// Memory available in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub memory_available: Option<u64>,
    /// The disk holding the Launcher's packages, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub disk_total: Option<u64>,
    /// Its free bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub disk_free: Option<u64>,
    /// The machine's GPUs (driver or model names).
    #[serde(default)]
    pub gpus: Vec<String>,
}

/// What a Launcher reports (`PUT /api/v1/updates/launchers/{machineId}`; its own
/// `GET /launcher/v1/status`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherReport {
    /// The machine's stable ID (the Launcher makes one on first start).
    pub machine_id: String,
    /// The machine's name (its host name).
    pub machine_name: String,
    /// The Launcher's version.
    pub launcher_version: String,
    /// The platform its packages must be for (`linux-x86_64`, `windows-x86_64`).
    pub platform: String,
    /// The machine's roles (`presentation`, `display`, `siteManager`, …).
    #[serde(default)]
    pub roles: Vec<String>,
    /// The products it manages.
    pub products: Vec<LauncherProduct>,
    /// "Add app" installs that failed (the product isn't managed here then), newest first;
    /// one per product, until it is added again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<FailedInstall>>", optional)]
    pub failed_installs: Vec<FailedInstall>,
    /// Health numbers.
    pub health: MachineHealth,
    /// Vesper Mosaic on this machine, as it answers on loopback (`GET box`; absent:
    /// not installed, or not answering): the site's server reaches the box with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mosaic_display: Option<LauncherMosaicDisplay>,
}

/// Vesper Mosaic on a Launcher's machine (`LauncherReport.mosaicDisplay`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherMosaicDisplay {
    /// The box's fingerprint in the site (its embedded Node's; absent: not enrolled yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// Its HTTPS port on the network (`mosaic_box::HTTPS_PORT` by default).
    pub port: u16,
    /// Its version.
    pub version: String,
}

/// An "Add app" install that failed on a machine, with the Launcher's reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FailedInstall {
    /// The product.
    pub product: String,
    /// Its name for people.
    pub name: String,
    /// How it ended (`failed` or `rolledBack`, the version asked for, the reason, when).
    pub outcome: UpdateOutcome,
}

/// An action for a Launcher, queued in Oriel (`POST /api/v1/updates/launchers/{id}/actions`) or
/// sent to its local API (`POST /launcher/v1/actions`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LauncherAction {
    /// Install `version` of `product` from the site's update channel.
    Update {
        /// The product.
        product: String,
        /// The version.
        version: String,
    },
    /// Go back to the kept previous version of `product`.
    Rollback {
        /// The product.
        product: String,
    },
    /// "Add app": install `product`, which the machine doesn't have yet, at `version` (from the
    /// site's update channel, else from GitHub when the Launcher checks GitHub itself).
    Install {
        /// The product.
        product: String,
        /// The version.
        version: String,
    },
    /// An action of a newer server this Launcher doesn't know: skipped (and never queued).
    #[serde(other)]
    Unknown,
}

/// The answer to a Launcher's report: the actions queued for it (each is given out once), and
/// how the site's server checks GitHub for Vesper's releases (the channel the Launcher takes
/// its updates from is filled from there).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherActions {
    /// What to do, in order.
    pub actions: Vec<LauncherAction>,
    /// The site's server checking GitHub (absent: the server doesn't say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub github: Option<ChannelGithub>,
    /// The site's "Local control of updates" ([`UpdateSettings::local_control`]): `false`, a
    /// person at the PC can't start updates from its Launcher (its window, its own automatic
    /// updates, its local API), and updates are started from Oriel only. Absent: on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub local_control: Option<bool>,
    /// The site's name as it is now, for the Launcher's window and the apps (absent: this
    /// server runs no site).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_name: Option<String>,
    /// The server's addresses on its network now (IPv4, the one of its default route first). A
    /// Launcher whose server no longer answers where it was (the router gave it another address)
    /// takes the new one from here, and only when this answer came over the site's link.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub server_addresses: Vec<String>,
}

/// The site's update settings (the server's `GET`/`PUT /api/v1/updates/settings`, Oriel's
/// Vesper Site Manager ▸ Devices).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettings {
    /// "Local control of updates" (on by default): a person at a PC may start updates from its
    /// Vesper Launcher (Update, Update everything, Go back, its "Install updates" setting).
    /// Off: only updates started in Vesper Site Manager ▸ Devices run there. A PC in no site is always
    /// under local control.
    pub local_control: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            local_control: true,
        }
    }
}

/// How the site's server checks GitHub for Vesper's releases, as a Launcher's report answer
/// gives it (`LauncherActions.github`): the Launcher's window says where updates come from and
/// when that source last looked.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChannelGithub {
    /// The server checks GitHub (off: an admin turned it off in Vesper Site Manager ▸ Devices).
    pub enabled: bool,
    /// When it last checked (RFC 3339 UTC; absent: not yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_check: Option<String>,
    /// Hours between its checks.
    pub interval_hours: u32,
}

/// A join code minted for a Launcher's machine (`POST
/// /api/v1/updates/launchers/{machineId}/join-code`): a display
/// box's IDN Node joins the site with it (`vesper-mosaic-display join CODE`), without a second
/// code for anyone to type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherJoinCode {
    /// The code (six digits; single use).
    pub code: String,
    /// Seconds until it expires (10 minutes when made).
    pub expires_in_seconds: u64,
}

/// The pictures this server sends on the network now that a PC can show as a webcam, Vesper
/// Camera in the Vesper Launcher (`GET /api/v1/updates/launchers/{machineId}/pictures`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CameraPictures {
    /// The screens' outputs in the order set up, then Transept's.
    pub pictures: Vec<CameraPicture>,
}

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CameraPicture {
    /// Which one, the same after it is renamed: the output's id, `transept` or
    /// `transeptVertical`.
    pub id: String,
    /// The name people know: the screen's (with the output's where the screen has several), or
    /// Transept's.
    pub name: String,
    /// The IDN source, `HOST (name)`.
    pub source: String,
}

/// The PC's link to its site as the Launcher keeps it (`GET /launcher/v1/link` on the
/// Launcher's local API): one link per PC over IDN's link, joined at pairing; the apps reach
/// the server through `proxy` (plain HTTP and WebSocket, carried over the link to the Vesper
/// API, `LINK_API_SERVICE`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherLink {
    /// The local proxy's base URL (`http://127.0.0.1:<port>`): absent while there is no link
    /// (not in a site, or the site gave no enrolment token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub proxy: Option<String>,
    /// The PC has joined its site over the link.
    pub enrolled: bool,
    /// The link is up now (a new connection to the proxy waits a while for it otherwise).
    pub connected: bool,
    /// `quic` or `websocket`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub transport: Option<String>,
    /// Where it is linked to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// What went wrong last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// The site's name, while the PC is in a site (the apps say "Waiting for the Launcher's
    /// connection to <site>" while the link isn't up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site: Option<String>,
    /// The site's server the link reaches (`ServerInfo.id`): the server the apps reach through
    /// `proxy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_id: Option<String>,
    /// The PC is in a site but has no link and none to make: it was paired before the link
    /// existed (or its link token was lost). The apps and the Launcher say "Pair this PC
    /// again"; nothing reaches the server until it is.
    #[serde(default)]
    pub pair_again: bool,
    /// The IPC endpoint (a socket path, or a pipe name on Windows) of the IDN Node the
    /// Launcher hosts for this PC's link, for the PC's apps that receive IDN media through
    /// it (Transept's previews: IDN's `node::Node::connect_to`). Absent when the link is the
    /// machine's Node another Vesper program hosts (found on the machine's own endpoint) or
    /// there is no link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub node_endpoint: Option<String>,
}

/// The site a Launcher's machine is in, as the Launcher holds it (`GET /launcher/v1/site` on
/// the Launcher's local API; `vesper-launcher site info`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherSiteInfo {
    /// The site's id.
    pub site_id: String,
    /// The site's name, as it was known when joining (else the server's name).
    pub site_name: String,
    /// The site's server: its name.
    pub server_name: String,
    /// Its id (`ServerInfo.id`).
    pub server_id: String,
    /// Its address as a URL (`http://host:port`).
    pub server: String,
    /// Its address as `host:port`.
    pub address: String,
    /// This PC's row in the site (a Launcher's is its machine ID).
    pub pc_id: String,
    /// This PC's role in the site, as paired (absent: not told).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub role: Option<crate::PcRole>,
    /// The id of this machine's Launcher key in the site (Vesper Site Manager ▸ Security).
    pub launcher_key: String,
    /// The ids of the PC's app keys the Launcher holds for its apps (empty: none held, a
    /// display box).
    #[serde(default)]
    pub app_keys: Vec<LauncherAppKey>,
    /// When the machine joined (RFC 3339).
    pub joined_at: String,
    /// When the Launcher last reached the site's server (its last report that got through, or
    /// the join; RFC 3339). Absent: not since the Launcher service started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_reached: Option<String>,
}

/// One of the PC's app keys a Launcher holds ([`LauncherSiteInfo::app_keys`]): its id only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherAppKey {
    /// The app.
    pub app: crate::PcApp,
    /// The key's id in the site.
    pub key_id: String,
}

/// What leaving the site did (`POST /launcher/v1/leave` on the Launcher's local API;
/// `vesper-launcher leave`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherLeft {
    /// The site left (absent: the machine wasn't in one; a join waiting for approval is taken
    /// back all the same).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_name: Option<String>,
    /// The site's server was told: the PC's row is gone there, its keys revoked
    /// (`DELETE /api/v1/updates/launchers/{machineId}`).
    pub server_told: bool,
    /// Why it wasn't, for people (an admin then removes the PC in Vesper Site Manager ▸ Devices).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// What was stopped because it needs a site (product names: Vesper Mosaic on a
    /// display box); joining a site again sets it up again.
    #[serde(default)]
    pub stopped: Vec<String>,
}

/// A newer version in the channel for one of a machine's products.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AvailableUpdate {
    /// The product.
    pub product: String,
    /// The newest version for the machine's platform.
    pub version: String,
    /// Its package.
    pub package: String,
}

/// A machine's Launcher as the site's server knows it (`GET /api/v1/updates/launchers`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LauncherEntry {
    /// Its last report.
    pub report: LauncherReport,
    /// Seconds since that report.
    pub last_seen_seconds: u64,
    /// It reported within the last 90 seconds.
    pub online: bool,
    /// Actions queued and not yet picked up.
    #[serde(default)]
    pub pending: Vec<LauncherAction>,
    /// Newer versions in the channel for its products.
    #[serde(default)]
    pub updates: Vec<AvailableUpdate>,
}

/// A release channel on GitHub: `stable` takes normal releases only, `beta` pre-releases too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseChannel {
    /// Normal releases.
    #[default]
    Stable,
    /// Pre-releases as well.
    Beta,
}

/// Checking Vesper's releases on GitHub (the server's `GET`/`PUT
/// /api/v1/updates/github`; the Launcher's own when it has no church server).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GithubSettings {
    /// Check at all (the off switch).
    pub enabled: bool,
    /// The repository (`owner/name`).
    pub repository: String,
    /// Which releases.
    pub channel: ReleaseChannel,
    /// Hours between checks (1–168).
    pub interval_hours: u32,
}

impl Default for GithubSettings {
    fn default() -> Self {
        GithubSettings {
            enabled: true,
            repository: "ADC-Industries/Vesper".into(),
            channel: ReleaseChannel::Stable,
            interval_hours: 6,
        }
    }
}

/// What checking GitHub found last (`GET /api/v1/updates/github`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GithubReleases {
    /// The settings.
    pub settings: GithubSettings,
    /// When it last checked (RFC 3339 UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_check: Option<String>,
    /// When the last check worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_success: Option<String>,
    /// What went wrong with the last check (offline, rate-limited, a refused package).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// When it checks next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_check: Option<String>,
    /// The packages the last checks brought in (`<product> <version> <platform>`, newest first,
    /// at most 20).
    #[serde(default)]
    pub added: Vec<String>,
    /// A check is running now.
    #[serde(default)]
    pub checking: bool,
}

/// A product that can be added to a machine ("Add app"; `GET /api/v1/updates/catalogue`, the
/// Launcher's `GET /launcher/v1/catalogue`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueProduct {
    /// Its ID (`vesper`, `vesper-oriel`, …).
    pub product: String,
    /// Its name for people.
    pub name: String,
    /// The newest stable version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stable: Option<String>,
    /// The newest beta, when newer than the newest stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub beta: Option<String>,
    /// The platforms it has packages for.
    pub platforms: Vec<String>,
    /// Where it comes from: `channel` (the site's update channel has it), `github`, or both.
    pub sources: Vec<String>,
}

/// The products that can be added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Catalogue {
    /// By name.
    pub products: Vec<CatalogueProduct>,
}

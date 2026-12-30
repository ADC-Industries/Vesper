//! Acting on the machine's roles (`docs/LAUNCHER-PLAN.md`, round 3): the roles chosen in the
//! wizard are made true on the machine, and a role taken away is undone.
//!
//! | Role | Made true | Undone |
//! |---|---|---|
//! | presentation server | the Vesper server's service enabled and started (`vesper.service`, or `vesper-display.service` when that one is enabled; Windows: the "Vesper" task) | disabled and stopped |
//! | display box (Mosaic) | no Vesper server (disabled and stopped); Vesper Mosaic Display installed (the "Add app" machinery: the site's channel, else GitHub), its service told the Launcher's machine ID (a systemd drop-in; Windows: a file in the box's state folder) and enabled and started (Windows: its logon task "Vesper Mosaic Display", in the display account's automatic sign-in), then joined to the site with a code the site's server makes for this machine ([`crate::channel::Channel::join_code`], so nobody types a second code; `vesper-mosaic-display --idn-node client-only join CODE`, which hands it to the Node the service hosts) | its service stopped and disabled (the package stays installed, with the box's site membership) |
//!
//! Since the roles of `docs/LAUNCHER-PLAN.md` "Roles and products" ([`crate::machine`]), a
//! role chosen with `PUT /launcher/v1/machine` also installs what it ticks and removes what is
//! unticked ([`plan_machine`]):
//!
//! | Product | Installed | Removed |
//! |---|---|---|
//! | Oriel | `orielInstall` (from the site's channel, else GitHub, or the packages given) | `orielRemove` (apt remove; Windows: its uninstaller, silent) |
//! | Site Manager | `siteManagerInstall` (as Oriel, last) | `siteManagerRemove` (as Oriel) |
//! | Transept | `transeptInstall` (as Oriel) | `transeptRemove` (as Oriel) |
//! | Cantor | `cantorInstall` (as Oriel) | `cantorRemove` (as Oriel) |
//! | Vesper server | `serverInstall`, then `serverOn`; for a server joining a site `siteJoin` (the server joins it, `POST /api/v1/site/join` on this PC); for one set up from a backup `restore` ([`crate::restore`]); `ownJoin` (the Launcher joins its own server's site with that server's code) | `serverOff`, `serverBackup` (its library and settings copied into the Launcher's `backups/`), `serverRemove` |
//! | Codex | `library`: the server's library here or the site's (recorded; the server keeps a library by itself while it runs its own site) | the same step |
//! | Mosaic Display | as the display box role above | `mosaicOff`, then `mosaicRemove` |
//!
//! **An app never fails a server's setup.** On a PC with the server, an app
//! ([`crate::machine::APPS`]) that can't be had or installed is left out: its step is `skipped`
//! with the reason, the run goes on and ends `done`, and a note names what is missing
//! ([`RolesFile::missing`]). It is tried again by itself every hour ([`APPS_RETRY_AFTER`]),
//! without a run of its own: downloaded at any hour, but installed only at night, as nightly
//! updates are ([`Launcher::app_night_due`]), so never in the middle of a service; at once only
//! when a person asks (chooses what this PC has, carries on, or "Install now" on the app's
//! card: [`Launcher::install_now`]) or while the first setup is open. An app nobody asked for (a newer Launcher ticks it for a server set
//! up before) is installed the same quiet way, only when updates install by themselves
//! ([`Launcher::app_by_itself_due`]). Vesper Site Manager is ticked only on a PC with a desktop
//! ([`Launcher::has_desktop`]).
//!
//! Only roles chosen in the wizard (or with `PUT /launcher/v1/setup`) are acted on, never the
//! configuration file's default, so an admin's own service setup isn't touched until someone
//! picks a role. Each step is recorded in `roles.json` as it succeeds, so a run that failed
//! (no site yet, the server unreachable) is retried from where it stopped, every minute and as
//! soon as the machine joins the site. A role whose undo has begun leaves `applied` at once, and
//! Vesper Mosaic Display's service is stopped whenever the display role isn't wanted, so a run
//! that stopped partway never leaves the machine half set up when the roles change back.
//!
//! No IDN Node is installed with the Launcher (the server and Vesper Mosaic Display host the
//! machine's Node; `docs/MOSAIC-DISPLAY-PLAN.md` §6a, §7). Windows display boxes get Vesper
//! Mosaic Display too (its installer registers the logon task; the role's note asks for the
//! automatic sign-in, [`WINDOWS_AUTOLOGON_NOTE`]).

use crate::config::InstallKind;
use crate::launcher::{Launcher, LauncherError, lock};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long one program the roles run may take (the box's join waits for the site).
const STEP_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a failed run waits before it is tried again.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// How long an app a server goes without waits before it is tried again.
pub const APPS_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// How often the display box role's join looks again (the box's Node starting, the box in the
/// site).
const JOIN_RETRY: Duration = Duration::from_millis(500);

/// Vesper Mosaic Display's product and unit.
const MOSAIC: &str = crate::mosaic_display::PRODUCT_ID;
const MOSAIC_UNIT: &str = crate::mosaic_display::UNIT;
const MOSAIC_TASK: &str = crate::mosaic_display::TASK;

/// PowerShell's arguments that print the state of Vesper Mosaic Display's task (`Ready`,
/// `Running`, `Disabled`, …: the enum's names, the same in every Windows language, unlike
/// `schtasks /Query`'s), or fail when there is no such task.
const TASK_STATE: [&str; 4] = [
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "(Get-ScheduledTask -TaskName 'Vesper Mosaic Display' -ErrorAction Stop).State",
];

/// Whether [`TASK_STATE`]'s answer says the task runs.
pub fn task_running(state: &str) -> bool {
    state.trim().eq_ignore_ascii_case("running")
}

/// The drop-in that hands Vesper Mosaic Display's service the machine ID.
fn mosaic_drop_in(machine_id: &str) -> String {
    format!(
        "# Written by the Vesper Launcher (display box role): the box reports the Launcher's\n# machine ID to the site's server.\n[Service]\nEnvironment=VESPER_MACHINE_ID={machine_id}\n"
    )
}

/// The drop-in the display box role writes for Vesper Mosaic Display's unit (in
/// [`crate::config::SystemConfig::systemd_dir`]).
pub const MOSAIC_DROP_IN: &str = "vesper-mosaic-display.service.d/vesper-launcher.conf";

/// Marks (in the Launcher's state folder) a `daemon-reload` still owed for [`MOSAIC_DROP_IN`].
const MOSAIC_RELOAD_PENDING: &str = "mosaic-drop-in.reload-pending";

/// What the Windows display box needs, shown with its role.
pub const WINDOWS_AUTOLOGON_NOTE: &str = "On Windows the display box runs in a signed-in session (Windows shows no picture from a service): set this PC to sign in to its display account automatically (Windows' own setting, netplwiz, or Sysinternals Autologon) and leave it signed in. It starts when that account signs in.";

/// `roles.json`: what the Launcher has made true.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RolesFile {
    /// The roles made true on the machine.
    #[serde(default)]
    pub applied: Vec<String>,
    /// The display box role set up Vesper Mosaic Display (its service is the Launcher's to
    /// enable, start after an install, and stop again when the role goes).
    #[serde(default)]
    pub mosaic: bool,
    /// The run towards these roles (`target`), with the steps done so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RoleRun>,
    /// The run was stopped by the person (Cancel): it isn't tried again until they carry on
    /// (`POST /launcher/v1/machine/run/retry`) or choose again.
    #[serde(default)]
    pub paused: bool,
    /// The library setting made true for the server here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<crate::machine::Library>,
    /// The site the server here joined (`siteJoin`): its server's host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_site: Option<String>,
    /// The machine left its site (`vesper-launcher leave`): the display box role, which needs
    /// one, was stopped and waits until the machine is in a site again (or the person chooses
    /// again or carries on).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_site: bool,
    /// The apps a server here goes without, as they couldn't be installed: the product's key
    /// and a note for people. Tried again quietly.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub missing: std::collections::BTreeMap<String, String>,
}

/// A run towards a set of roles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleRun {
    /// The roles it makes true.
    pub target: Vec<String>,
    /// `applying`, `done` or `failed`.
    pub state: String,
    /// The steps, in order, with how each went.
    pub steps: Vec<RoleStep>,
    /// Notes for people (what the machine still needs).
    #[serde(default)]
    pub notes: Vec<String>,
    /// When it last changed (RFC 3339).
    pub at: String,
}

/// One step of a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleStep {
    /// Its ID (`serverOn`, `serverOff`, `mosaicInstall`, `mosaicOn`, `mosaicJoin`,
    /// `mosaicOff`).
    pub id: String,
    /// What it does, for people.
    pub label: String,
    /// `pending`, `done`, `failed` or `skipped`.
    pub state: String,
    /// What went wrong, or what was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// A failure's technical details (the plain words are in `message`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// The product it installs or removes (`oriel`, `site-manager`, `transept`, `cantor`, `server`, `display`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
}

/// An app a server goes without for now ([`RolesFile::missing`]), as the screens show it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingApp {
    /// Its key (`oriel`), as in the run's progress.
    pub key: &'static str,
    /// Its product (`vesper-oriel`).
    pub product: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it is, in a few words.
    pub what: &'static str,
    /// Why it isn't here and what happens next, for people.
    pub note: String,
    /// A person chose "Install now", and it is under way (or waits for a run to end).
    pub installing: bool,
}

/// The roles as the wizard and the window show them (`SetupView::role_status`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RolesView {
    /// The roles made true on the machine.
    pub applied: Vec<String>,
    /// The last run (or the one under way).
    pub run: Option<RoleRun>,
}

/// A step of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The Vesper server's service enabled and started.
    ServerOn,
    /// The Vesper server's service stopped and disabled.
    ServerOff,
    /// Vesper Mosaic Display installed ("Add app": the site's channel, else GitHub).
    MosaicInstall,
    /// Its service told the machine ID, enabled and started.
    MosaicOn,
    /// A join code from the site's server, handed to the box's Node; done once the box
    /// reports a fingerprint in the site.
    MosaicJoin,
    /// Its service stopped and disabled (the package stays).
    MosaicOff,
    /// Oriel installed.
    OrielInstall,
    /// Oriel uninstalled.
    OrielRemove,
    /// Vesper Site Manager installed.
    SiteManagerInstall,
    /// Vesper Site Manager uninstalled.
    SiteManagerRemove,
    /// Vesper Transept installed.
    TranseptInstall,
    /// Vesper Transept uninstalled.
    TranseptRemove,
    /// Vesper Cantor installed.
    CantorInstall,
    /// Vesper Cantor uninstalled.
    CantorRemove,
    /// The Vesper server installed.
    ServerInstall,
    /// The server's library and settings copied into the Launcher's `backups/`.
    ServerBackup,
    /// The Vesper server uninstalled.
    ServerRemove,
    /// Vesper Mosaic Display uninstalled.
    MosaicRemove,
    /// The library's setting for the server here.
    Library,
    /// The server here joins the chosen site as another of its servers.
    SiteJoin,
    /// The server here takes a lost server's place from its backup ([`crate::restore`]).
    Restore,
    /// The Launcher joins the site of the server on this PC (with that server's code).
    OwnJoin,
}

impl Step {
    fn id(self) -> &'static str {
        match self {
            Step::ServerOn => "serverOn",
            Step::ServerOff => "serverOff",
            Step::MosaicInstall => "mosaicInstall",
            Step::MosaicOn => "mosaicOn",
            Step::MosaicJoin => "mosaicJoin",
            Step::MosaicOff => "mosaicOff",
            Step::OrielInstall => "orielInstall",
            Step::OrielRemove => "orielRemove",
            Step::SiteManagerInstall => "siteManagerInstall",
            Step::SiteManagerRemove => "siteManagerRemove",
            Step::TranseptInstall => "transeptInstall",
            Step::TranseptRemove => "transeptRemove",
            Step::CantorInstall => "cantorInstall",
            Step::CantorRemove => "cantorRemove",
            Step::ServerInstall => "serverInstall",
            Step::ServerBackup => "serverBackup",
            Step::ServerRemove => "serverRemove",
            Step::MosaicRemove => "mosaicRemove",
            Step::Library => "library",
            Step::SiteJoin => "siteJoin",
            Step::Restore => "restore",
            Step::OwnJoin => "ownJoin",
        }
    }

    /// The product it installs or removes.
    pub fn product(self) -> Option<&'static str> {
        match self {
            Step::OrielInstall | Step::OrielRemove => Some("oriel"),
            Step::SiteManagerInstall | Step::SiteManagerRemove => Some("site-manager"),
            Step::TranseptInstall | Step::TranseptRemove => Some("transept"),
            Step::CantorInstall | Step::CantorRemove => Some("cantor"),
            Step::ServerInstall | Step::ServerRemove | Step::ServerBackup => Some("server"),
            Step::MosaicInstall | Step::MosaicRemove => Some("display"),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Step::ServerOn => "Start the Vesper server (and at every boot)",
            Step::ServerOff => "Stop the Vesper server here (a display box runs none)",
            Step::MosaicInstall => "Install Vesper Mosaic Display",
            Step::MosaicOn if cfg!(windows) => {
                "Start Vesper Mosaic Display (at the display account's automatic sign-in)"
            }
            Step::MosaicOn => "Start Vesper Mosaic Display (from boot, no desktop)",
            Step::MosaicJoin => "Join the display box to the site",
            Step::MosaicOff => "Stop Vesper Mosaic Display (it stays installed)",
            Step::OrielInstall => "Install Oriel",
            Step::OrielRemove => "Remove Oriel",
            Step::SiteManagerInstall => "Install Vesper Site Manager",
            Step::SiteManagerRemove => "Remove Vesper Site Manager",
            Step::TranseptInstall => "Install Transept",
            Step::TranseptRemove => "Remove Transept",
            Step::CantorInstall => "Install Cantor | Live",
            Step::CantorRemove => "Remove Cantor | Live",
            Step::ServerInstall => "Install the Vesper server",
            Step::ServerBackup => "Back up the server's library and settings",
            Step::ServerRemove => "Remove the Vesper server",
            Step::MosaicRemove => "Remove Vesper Mosaic Display",
            Step::Library => "Set where the site's library is kept",
            Step::SiteJoin => "Join the server to the site",
            Step::Restore => "Restore the backup",
            Step::OwnJoin => "Join this PC's Launcher to the site",
        }
    }
}

/// What the machine has of the display box role, for [`plan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayState {
    /// [`RolesFile::mosaic`].
    pub mosaic: bool,
}

/// The steps from `applied` to `target`: what goes is undone first, then what comes is made
/// true.
pub fn plan(applied: &[String], target: &[String], d: DisplayState) -> Vec<Step> {
    let has = |v: &[String], r: &str| v.iter().any(|x| x == r);
    let mut steps = Vec::new();
    // What the Launcher set up while the display role isn't wanted (a run towards it stopped
    // partway, or its undo stopped partway) is undone too.
    if !has(target, "display") && d.mosaic {
        steps.push(Step::MosaicOff);
    }
    if has(applied, "presentation") && !has(target, "presentation") {
        steps.push(Step::ServerOff);
    }
    if has(target, "presentation") && !has(applied, "presentation") {
        steps.push(Step::ServerOn);
    }
    if has(target, "display") && !has(applied, "display") {
        if !steps.contains(&Step::ServerOff) {
            steps.push(Step::ServerOff);
        }
        // Started before the join: the join is handed to the Node the service hosts (a Node
        // hosted by a join run as root would leave root's files in its state).
        steps.extend([Step::MosaicInstall, Step::MosaicOn, Step::MosaicJoin]);
    }
    steps
}

/// What the machine has, for [`plan_machine`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MachineHave {
    /// The service roles made true ([`RolesFile::applied`]).
    pub applied: Vec<String>,
    /// Its display box state.
    pub display: Option<DisplayState>,
    /// The products installed.
    pub have: crate::machine::Have,
    /// The library setting made true ([`RolesFile::library`]).
    pub library: Option<crate::machine::Library>,
    /// The site the server here joined ([`RolesFile::server_site`]).
    pub server_site: Option<String>,
    /// The Launcher is in a site.
    pub joined: bool,
}

/// What the person chose, for [`plan_machine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineWant {
    /// The products.
    pub wanted: crate::machine::Wanted,
    /// The server's library.
    pub library: Option<crate::machine::Library>,
    /// The site.
    pub site: crate::machine::SiteChoice,
}

/// The steps from what the machine has to what `want` asks: what goes is undone first (the
/// services stopped, then products removed, the server's library backed up before the
/// server goes), then what comes is installed and made true, then a server's library and site.
pub fn plan_machine(h: &MachineHave, want: &MachineWant) -> Vec<Step> {
    let w = &want.wanted;
    let d = h.display.unwrap_or(DisplayState { mosaic: false });
    let services = plan(&h.applied, &w.service_roles(), d);
    let undo = |s: &Step| matches!(s, Step::MosaicOff | Step::ServerOff);
    let mut steps: Vec<Step> = services.iter().copied().filter(undo).collect();
    if !w.display && h.have.display {
        steps.push(Step::MosaicRemove);
    }
    if !w.server && h.have.server {
        if !steps.contains(&Step::ServerOff) {
            steps.push(Step::ServerOff);
        }
        steps.extend([Step::ServerBackup, Step::ServerRemove]);
    }
    if !w.oriel && h.have.oriel {
        steps.push(Step::OrielRemove);
    }
    if w.oriel && !h.have.oriel {
        steps.push(Step::OrielInstall);
    }
    if !w.site_manager && h.have.site_manager {
        steps.push(Step::SiteManagerRemove);
    }
    if !w.transept && h.have.transept {
        steps.push(Step::TranseptRemove);
    }
    if w.transept && !h.have.transept {
        steps.push(Step::TranseptInstall);
    }
    if !w.cantor && h.have.cantor {
        steps.push(Step::CantorRemove);
    }
    if w.cantor && !h.have.cantor {
        steps.push(Step::CantorInstall);
    }
    if w.server && !h.have.server {
        steps.push(Step::ServerInstall);
    }
    steps.extend(services.iter().copied().filter(|s| !undo(s)));
    if w.server {
        if want.library.is_some() && want.library != h.library {
            steps.push(Step::Library);
        }
        if want.site.mode == crate::machine::SiteMode::Join
            && h.server_site.as_deref() != want.site.server.as_deref().map(str::trim)
        {
            steps.push(Step::SiteJoin);
        }
        if !h.joined {
            // Before the Launcher joins: the restore replaces the server's site.
            if want.site.mode == crate::machine::SiteMode::Restore {
                steps.push(Step::Restore);
            }
            steps.push(Step::OwnJoin);
        }
    }
    // Last: the server runs before the app that looks after its site is fetched.
    if w.site_manager && !h.have.site_manager {
        steps.push(Step::SiteManagerInstall);
    }
    steps
}

/// A step not run yet.
fn new_step(s: Step) -> RoleStep {
    RoleStep {
        id: s.id().into(),
        label: s.label().into(),
        state: "pending".into(),
        message: None,
        details: None,
        product: s.product().map(str::to_string),
    }
}

/// The app `s` installs, when it installs one (a server runs without it).
fn app_installed_by(s: Step) -> Option<&'static str> {
    match s {
        Step::OrielInstall
        | Step::SiteManagerInstall
        | Step::TranseptInstall
        | Step::CantorInstall => s.product(),
        _ => None,
    }
}

/// The note for an app a server goes without: `key`'s name, why (`text`, the install's plain
/// words) and, for Vesper Site Manager, where its pages are meanwhile (`admin`).
fn missing_note(key: &str, text: &str, admin: Option<&str>) -> String {
    let name = crate::machine::product_def(key).map_or(key, |d| d.name);
    let why = text.strip_prefix(&format!("{name}: ")).unwrap_or(text);
    let mut n = format!("{name} isn't installed yet: {why}");
    if !n.ends_with('.') {
        n.push('.');
    }
    n.push_str(
        " The server runs without it, and the Launcher installs it by itself at night, between 2:00 and 3:00, once it can be had. To have it sooner, choose Install now.",
    );
    if key == "site-manager"
        && let Some(u) = admin
    {
        n.push_str(&format!(
            " Until then its pages are at {u} in a web browser."
        ));
    }
    n
}

/// The roles that are acted on (the others are only recorded): sorted.
fn acted(roles: &[String]) -> Vec<String> {
    let mut v: Vec<String> = roles
        .iter()
        .filter(|r| matches!(r.as_str(), "presentation" | "display"))
        .cloned()
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Runs `program` with `args` (at most [`STEP_TIMEOUT`]); its output, or why it failed.
async fn run(program: &Path, args: &[&str]) -> Result<String, String> {
    run_shown(program, args, &args.join(" ")).await
}

/// [`run`], with `shown_args` in place of the arguments in what it says (a secret kept out of
/// the logs, `roles.json` and the report).
async fn run_shown(program: &Path, args: &[&str], shown_args: &str) -> Result<String, String> {
    run_coded(program, args, shown_args)
        .await
        .map_err(|(_, e)| e)
}

/// `vesper-mosaic-display join`'s exit codes the Launcher waits on: the site took the code and
/// waits for approval; no answer from the site within the command's `--wait`.
const MOSAIC_JOIN_WAITING: i32 = 4;
const MOSAIC_JOIN_NO_ANSWER: i32 = 6;

/// As [`run_shown`], a failure with the program's exit code (`None`: it didn't start, timed
/// out or was killed).
async fn run_coded(
    program: &Path,
    args: &[&str],
    shown_args: &str,
) -> Result<String, (Option<i32>, String)> {
    let name = program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let shown = format!("{name} {shown_args}");
    let out = tokio::time::timeout(
        STEP_TIMEOUT,
        tokio::process::Command::new(program)
            .args(args)
            // Its error text is read (and shown) in English (R10 B5-2).
            .env(crate::install::C_LOCALE.0, crate::install::C_LOCALE.1)
            .env_remove("LANGUAGE")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| {
        (
            None,
            format!(
                "`{shown}` didn't finish within {} s",
                STEP_TIMEOUT.as_secs()
            ),
        )
    })?
    .map_err(|e| (None, format!("`{shown}` didn't start: {e}")))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if out.status.success() {
        Ok(text(&out.stdout))
    } else {
        let err = text(&out.stderr);
        let err = if err.is_empty() {
            text(&out.stdout)
        } else {
            err
        };
        let tail: Vec<&str> = err.lines().rev().take(3).collect();
        Err((
            out.status.code(),
            format!(
                "`{shown}` failed ({}): {}",
                out.status,
                tail.into_iter().rev().collect::<Vec<_>>().join(" / ")
            ),
        ))
    }
}

/// `vesper-mosaic-display join`'s arguments for `code` and the site's server `host`, and what
/// the step shows of them (the code is a secret until it's used: never shown).
fn mosaic_join_args(code: &str, host: &str) -> (Vec<String>, String) {
    let args = [
        "--idn-node",
        "client-only",
        "join",
        code,
        "--site",
        host,
        "--wait",
        "10",
    ];
    let shown = format!("--idn-node client-only join ****** --site {host} --wait 10");
    (args.iter().map(|a| a.to_string()).collect(), shown)
}

/// The display box role's join failed because the box's service is another IDN Node's client
/// (`warning`: the box's own words; `e`: what the join said).
fn another_node_error(warning: &str, e: &str) -> String {
    let restart = if cfg!(windows) {
        "restart the box (in Task Scheduler, end and run the task \"Vesper Mosaic Display\", or \
         sign the display account out and in)"
    } else {
        "restart the box's service (systemctl restart vesper-mosaic-display)"
    };
    format!(
        "the box can't join the site: another IDN Node runs on this machine and the box's \
         service uses it ({warning}). Remove that IDN Node (`idn-node service uninstall`, or the package \
         that installed it), then {restart}; the role is tried again. (The join said: {e})"
    )
}

/// The `host:port` of a server URL (`https://host:port/path` → `host:port`): any scheme and
/// path left out.
pub fn url_host_port(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split('/').next().unwrap_or_default()
}

/// The site's server a `409` from leaving at another server of the site names
/// ([`protocol::leave_elsewhere_message`]: its discovery address, `host:5959`), as a URL on the
/// port of `current` (the server joined through; servers of a site use the same port, else
/// the default).
pub fn site_server_named(message: &str, current: &str) -> Option<String> {
    let host = protocol::leave_elsewhere_host(message)?;
    let port = url_host_port(current)
        .rsplit_once(':')
        .and_then(|(h, p)| (!h.ends_with(':')).then_some(p))
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(protocol::DEFAULT_PORT);
    Some(if host.contains(':') {
        format!("http://[{host}]:{port}")
    } else {
        format!("http://{host}:{port}")
    })
}

/// The host of a server URL (`http://host:port` → `host`, IPv6 without brackets).
pub fn url_host(url: &str) -> Option<String> {
    let hostport = url_host_port(url);
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next()?.to_string()
    } else {
        hostport
            .rsplit_once(':')
            .map_or(hostport, |(h, _)| h)
            .to_string()
    };
    (!host.is_empty()).then_some(host)
}

/// What the apps a server goes without may do in one [`Launcher::act_on_roles`].
struct AppsTurn {
    /// This PC's time.
    now: chrono::NaiveDateTime,
    /// It is their hour of the night ([`Launcher::app_night_due`]).
    night: bool,
    /// A person asked for them.
    asked: bool,
}

/// Marks the end of a role run's pass ([`Launcher::act_on_roles`]), however it ends.
struct Applying<'a>(&'a Launcher);

impl Drop for Applying<'_> {
    fn drop(&mut self) {
        self.0.run_applying.store(false, Ordering::SeqCst);
        self.0.cancel_run(false);
    }
}

impl Launcher {
    /// The roles as the wizard shows them.
    pub fn roles_view(&self) -> RolesView {
        let f = lock(&self.roles_file);
        RolesView {
            applied: f.applied.clone(),
            run: f.run.clone(),
        }
    }

    fn save_roles(&self, f: &RolesFile) {
        let path = self.config().state_dir.join("roles.json");
        if let Err(e) = crate::setup::write(&path, f, false) {
            tracing::error!("can't save {}: {e}", path.display());
        }
    }

    /// Roles are to be acted on again now (the machine joined the site, the roles changed).
    pub fn roles_changed(&self) {
        *lock(&self.roles_retry) = None;
        *lock(&self.apps_retry) = None;
    }

    /// The person chose again (or carries on): roles the machine stopped when it left its site
    /// no longer wait for one.
    pub(crate) fn chose_again(&self) {
        let mut f = lock(&self.roles_file);
        if f.left_site {
            f.left_site = false;
            let f2 = f.clone();
            drop(f);
            self.save_roles(&f2);
        }
    }

    /// Whether a run towards `target` waits for a site: the machine left its site and the
    /// display box role is wanted. Once it is in a site again nothing waits.
    fn waits_for_a_site(&self, target: &[String]) -> bool {
        let joined = self.site().is_some();
        let mut f = lock(&self.roles_file);
        if !f.left_site {
            return false;
        }
        if joined {
            f.left_site = false;
            let f2 = f.clone();
            drop(f);
            self.save_roles(&f2);
            return false;
        }
        target.iter().any(|t| t == "display")
    }

    /// Leaves the site (`POST /launcher/v1/leave`, `vesper-launcher leave`): the site's server
    /// is told with the Launcher key (the PC's row and every key of it go there), the keys
    /// are forgotten here ([`Launcher::leave`]), and what needs a site stops
    /// ([`Launcher::stop_what_needs_a_site`]). Not told (unreachable, the key refused), the
    /// machine still leaves here and `problem` says why. Not in a site: a waiting join is taken
    /// back.
    ///
    /// The server joined through may be one in another server's site (`409`, naming the site's
    /// server): the leave goes to that server, with the same key, and only once it took the PC
    /// out (or says it is gone already) are the keys forgotten; when it can't, nothing changes
    /// here and the error says what to do.
    ///
    /// On the PC whose own Vesper server runs the site ([`Launcher::site_here`]) it refuses
    /// ([`LauncherError::SiteRunHere`], nothing changes): the site keeps running here and the
    /// next role run would join it again by itself.
    pub async fn leave_site(self: &Arc<Self>) -> Result<protocol::LauncherLeft, LauncherError> {
        let l = self.clone();
        let here = tokio::task::spawn_blocking(move || l.site_here())
            .await
            .map_err(|e| LauncherError::Io(e.to_string()))?;
        if let Some(site) = here {
            tracing::info!(site = %site.site_name, "not leaving: the server on this PC runs the site");
            return Err(LauncherError::SiteRunHere(site));
        }
        let site = self.site();
        let mut left = protocol::LauncherLeft::default();
        let mut problems = Vec::new();
        if let Some(s) = &site {
            left.site_name = Some(if s.site_name.is_empty() {
                s.server_name.clone()
            } else {
                s.site_name.clone()
            });
            let c = s.client().with_timeout(Duration::from_secs(15));
            let machine = self.machine_id().to_string();
            let (token, server) = (s.token.clone(), s.server.clone());
            let told = tokio::task::spawn_blocking(move || {
                let r = c.leave_site(&machine);
                // Not the site's server: through the one it names, else not left.
                let Err(e) = &r else { return Ok(r) };
                let Some(site_server) = (e.status() == Some(409))
                    .then(|| site_server_named(e.message(), &server))
                    .flatten()
                else {
                    return Ok(r);
                };
                let at = vesper_client::Client::new(&site_server)
                    .with_key(token)
                    .with_timeout(Duration::from_secs(15));
                match at.leave_site(&machine) {
                    Ok(()) => Ok(Ok(())),
                    // The PC is gone there already (its row, or its key).
                    Err(e) if matches!(e.status(), Some(404 | 401)) => Ok(Ok(())),
                    Err(e) => Err(format!(
                        "not left: the server this machine joined through isn't the site's \
                         server, and the site's server ({}) didn't take this PC out ({e}). This \
                         machine keeps its keys: run the leave again once that server is on, or \
                         an admin removes this PC in Vesper Site Manager ▸ Devices there",
                        crate::roles::url_host_port(&site_server)
                    )),
                }
            })
            .await
            .map_err(|e| LauncherError::Io(e.to_string()))?
            .map_err(LauncherError::Invalid)?;
            match told {
                Ok(()) => left.server_told = true,
                Err(e) if e.is_unauthorized() => problems.push(
                    "the site's server no longer takes this machine's key (the PC was removed from the site already, or the site was reset)".to_string(),
                ),
                Err(e) => problems.push(format!(
                    "the site's server wasn't told ({}): an admin removes this PC in Vesper Site Manager ▸ Devices",
                    e.message()
                )),
            }
        }
        let l = self.clone();
        tokio::task::spawn_blocking(move || l.leave())
            .await
            .map_err(|e| LauncherError::Io(e.to_string()))??;
        if site.is_some() {
            match self.stop_what_needs_a_site().await {
                Ok(stopped) => left.stopped = stopped,
                Err(e) => problems.push(e),
            }
        }
        if !problems.is_empty() {
            left.problem = Some(problems.join("; "));
        }
        tracing::info!(told = left.server_told, stopped = ?left.stopped, "left the site");
        Ok(left)
    }

    /// Stops what needs a site, the machine having left its own: the display box role's Vesper
    /// Mosaic Display (stopped and disabled, as `mosaicOff`; it stays installed). The role
    /// isn't made true any more: it is set up again (and the box joined) once the machine is
    /// in a site again. The products stopped, by name.
    async fn stop_what_needs_a_site(self: &Arc<Self>) -> Result<Vec<String>, String> {
        let display = {
            let f = lock(&self.roles_file);
            f.mosaic || f.applied.iter().any(|a| a == "display")
        };
        if !display {
            return Ok(Vec::new());
        }
        {
            let mut f = lock(&self.roles_file);
            f.left_site = true;
            let f2 = f.clone();
            drop(f);
            self.save_roles(&f2);
        }
        // A run under way stops before its next step (and plans again: it now waits).
        self.rechosen.store(true, Ordering::SeqCst);
        let _busy = self.roles_busy.lock().await;
        let r = self.step(Step::MosaicOff).await;
        {
            let mut f = lock(&self.roles_file);
            f.applied.retain(|a| a != "display");
            let f2 = f.clone();
            drop(f);
            self.save_roles(&f2);
        }
        match r {
            Ok(Some(note)) if note.starts_with('-') => Ok(Vec::new()),
            Ok(_) => Ok(vec!["Vesper Mosaic Display".to_string()]),
            Err(e) => Err(format!("Vesper Mosaic Display couldn't be stopped: {e}")),
        }
    }

    /// Makes the machine's chosen roles true, if they aren't (one run at a time; a failed run
    /// is tried again after [`RETRY_AFTER`] or when [`Launcher::roles_changed`] is called).
    /// A new choice saved while a run is under way ([`Launcher::set_machine`]) stops that run
    /// before its next step, and the steps are planned again from the new choice (R11 B4-2).
    pub async fn act_on_roles(self: &Arc<Self>) {
        self.act_on_roles_at(chrono::Local::now().naive_local())
            .await;
    }

    /// [`Launcher::act_on_roles`] at `now` (this PC's time).
    pub async fn act_on_roles_at(self: &Arc<Self>, now: chrono::NaiveDateTime) {
        let Ok(_busy) = self.roles_busy.try_lock() else {
            return;
        };
        // Decided once: an app installed here is ticked, which plans again, and the others
        // still have their turn then.
        let mut turn = AppsTurn {
            now,
            night: self.app_night_due(now),
            asked: false,
        };
        while self.act_on_roles_once(&mut turn).await {}
    }

    /// Whether the first setup is open: nobody finished it yet.
    fn setup_open(&self) -> bool {
        !lock(self.setup_file()).done
    }

    /// Whether a person asked for the app `key` on this PC: ticked by hand, or wanted when they
    /// chose what this PC does.
    fn app_asked(&self, key: &str) -> bool {
        let s = lock(self.setup_file());
        s.products.get(key) == Some(&true) || s.asked.iter().any(|k| k == key)
    }

    /// Notes that the server here goes without the app `key` (`note`), or no longer (`None`).
    fn set_missing(&self, key: &str, note: Option<String>) {
        let mut f = lock(&self.roles_file);
        let same = f.missing.get(key) == note.as_ref();
        match note {
            Some(n) => f.missing.insert(key.to_string(), n),
            None => f.missing.remove(key),
        };
        let f2 = f.clone();
        drop(f);
        if !same {
            self.save_roles(&f2);
        }
    }

    /// An app that couldn't be installed on a PC with the server: noted, tried again later.
    /// Its plain words.
    fn app_left_out(&self, key: &str, error: &str) -> (String, Option<String>) {
        let (text, details) = match self.progress_failure(key) {
            Some((t, d)) => (t, Some(d)),
            None => (error.to_string(), None),
        };
        self.progress_later(key);
        self.set_missing(
            key,
            Some(missing_note(key, &text, self.admin_url().as_deref())),
        );
        *lock(&self.apps_retry) = Some(Instant::now() + APPS_RETRY_AFTER);
        (text, details)
    }

    /// Whether something is on at the Vesper server on this PC (a service, a recording, a stream,
    /// live captions), as it says itself. A server that isn't here or doesn't answer shows
    /// nothing.
    pub async fn server_in_use(self: &Arc<Self>) -> bool {
        let Ok(base) = self.local_server() else {
            return false;
        };
        tokio::task::spawn_blocking(move || {
            vesper_client::Client::new(base)
                .with_timeout(Duration::from_secs(3))
                .server()
                .is_ok_and(|s| s.in_use)
        })
        .await
        .unwrap_or(false)
    }

    /// "Install now": the app `product`, which the server here goes without, is installed at
    /// once instead of at night, alone and without a run of its own; its progress shows in
    /// [`Launcher::machine_run`]. One that fails is noted as any other try, and the night's
    /// stays as it was. It goes on after this returns, once a run under way is over.
    pub fn install_now(self: &Arc<Self>, product: &str) -> Result<(), LauncherError> {
        let (step, key) = [
            Step::OrielInstall,
            Step::SiteManagerInstall,
            Step::TranseptInstall,
            Step::CantorInstall,
        ]
        .into_iter()
        .filter_map(|s| Some((s, app_installed_by(s)?)))
        .find(|(_, k)| crate::machine::product_def(k).is_some_and(|d| d.product == product))
        .ok_or_else(|| LauncherError::UnknownProduct(product.to_string()))?;
        if !lock(&self.roles_file).missing.contains_key(key) {
            return Err(LauncherError::Invalid(format!(
                "{product} isn't waiting to be installed on this PC"
            )));
        }
        if !lock(&self.apps_now).insert(key) {
            return Ok(()); // under way already
        }
        self.progress_waits(key);
        let l = self.clone();
        tokio::spawn(async move {
            {
                let _busy = l.roles_busy.lock().await;
                // (Another try may have installed it meanwhile.)
                if lock(&l.roles_file).missing.contains_key(key)
                    && l.install_apps_quietly(&[(step, key, true)]).await
                {
                    l.app_left_out(key, "other changes to this PC came first");
                }
                lock(&l.apps_now).remove(key);
            }
            // A choice made meanwhile found the Launcher busy.
            if l.rechosen.load(Ordering::SeqCst) {
                l.act_on_roles().await;
            }
        });
        Ok(())
    }

    /// The apps the server here goes without, for people.
    pub(crate) fn missing_apps(&self) -> Vec<MissingApp> {
        let missing = lock(&self.roles_file).missing.clone();
        let now = lock(&self.apps_now).clone();
        missing
            .into_iter()
            .filter_map(|(k, note)| {
                let d = crate::machine::product_def(&k)?;
                Some(MissingApp {
                    key: d.key,
                    product: d.product,
                    name: d.name,
                    what: d.what,
                    note,
                    installing: now.contains(d.key),
                })
            })
            .collect()
    }

    /// Installs `apps` (steps of a server's plan; `false`: only downloads it, to be installed
    /// at night) without a run of its own: nothing shows but the app once it is here. `true`:
    /// a new choice stopped it.
    async fn install_apps_quietly(self: &Arc<Self>, apps: &[(Step, &'static str, bool)]) -> bool {
        self.cancel_run(false);
        self.run_applying.store(true, Ordering::SeqCst);
        let _applying = Applying(self.as_ref());
        for (s, key, install) in apps {
            if self.rechosen.load(Ordering::SeqCst) {
                return true;
            }
            if !install {
                match self.fetch_app(key).await {
                    Ok(()) => {
                        tracing::info!("roles: {}: downloaded, installed at night", s.label());
                        self.app_left_out(key, "it is downloaded");
                    }
                    Err(_) if self.rechosen.load(Ordering::SeqCst) => return true,
                    Err(e) => {
                        tracing::info!("roles: {}: {e}; tried again later", s.label());
                        self.app_left_out(key, &e);
                    }
                }
                continue;
            }
            match self.step(*s).await {
                Ok(_) => {
                    tracing::info!("roles: {}: done", s.label());
                    self.set_missing(key, None);
                }
                Err(_) if self.rechosen.load(Ordering::SeqCst) => return true,
                Err(e) => {
                    tracing::info!("roles: {}: {e}; tried again later", s.label());
                    self.app_left_out(key, &e);
                }
            }
        }
        false
    }

    /// One pass of [`Launcher::act_on_roles`]; `true`: a new choice stopped it, to be planned
    /// again.
    async fn act_on_roles_once(self: &Arc<Self>, turn: &mut AppsTurn) -> bool {
        // A new choice, taken before the choice is read: one saved while this pass plans
        // stops its run before the first step.
        let fresh = self.rechosen.swap(false, Ordering::SeqCst);
        // A person's choice of what this PC has (not one app added or uninstalled): the apps
        // left out are wanted now.
        let chosen_now = fresh && self.apps_asked.load(Ordering::SeqCst);
        // Not acted on now: the next pass still sees the new choice.
        let not_now = || {
            if fresh {
                self.rechosen.store(true, Ordering::SeqCst);
            }
            false
        };
        // Only roles someone chose (the wizard, PUT /launcher/v1/setup).
        let Some(chosen) = self.chosen_roles() else {
            return not_now();
        };
        let target = acted(&chosen);
        // Left the site: the display box role waits until the machine is in one again.
        if self.waits_for_a_site(&target) {
            return not_now();
        }
        let (applied, mosaic, mut run, paused) = {
            let f = lock(&self.roles_file);
            (acted(&f.applied), f.mosaic, f.run.clone(), f.paused)
        };
        // Stopped by the person: not until they carry on or choose again.
        if paused {
            return not_now();
        }
        let display = DisplayState { mosaic };
        let mut server = false;
        let mut steps = match self.machine_want() {
            // A role chosen in this Launcher: its products too.
            Some(want) => {
                server = want.wanted.server;
                let have = self.machine_have(display).await;
                plan_machine(&have, &want)
            }
            None => plan(&applied, &target, display),
        };
        // An app a server goes without waits its hour and the night, one nobody asked for until
        // updates may be installed by themselves; both are then installed without a run.
        let missing = lock(&self.roles_file).missing.clone();
        let planned: Vec<&str> = steps.iter().filter_map(|s| app_installed_by(*s)).collect();
        for k in missing.keys().filter(|k| !planned.contains(&k.as_str())) {
            // Here by now, or no longer wanted.
            self.set_missing(k, None);
        }
        let running = run.as_ref().filter(|r| r.state != "done");
        let quiet = |s: &Step| {
            app_installed_by(*s).filter(|k| {
                let running = running.is_some_and(|r| r.steps.iter().any(|x| x.id == s.id()));
                let waits = !chosen_now && missing.contains_key(*k);
                server && (waits || !running && !self.app_asked(k))
            })
        };
        let apps: Vec<(Step, &'static str)> = steps
            .iter()
            .filter_map(|s| quiet(s).map(|k| (*s, k)))
            .collect();
        steps.retain(|s| quiet(s).is_none());
        if steps.is_empty() {
            // Nothing to do. A run that stopped partway towards other roles is over: what it
            // undid is no longer in `applied` (so going back redoes it), and it isn't retried.
            if run.as_ref().is_some_and(|r| r.state != "done") {
                let mut f = lock(&self.roles_file);
                f.run = None;
                f.applied = target;
                let f2 = f.clone();
                drop(f);
                self.save_roles(&f2);
            }
            *lock(&self.roles_retry) = None;
            turn.asked |= self.apps_asked.swap(false, Ordering::SeqCst);
            // The night's turn doesn't wait for the hour since the last try.
            let waiting = lock(&self.apps_retry).is_some_and(|t| Instant::now() < t);
            if apps.is_empty() || waiting && !turn.asked && !turn.night {
                return false;
            }
            let by_itself = self.app_by_itself_due(turn.now);
            let now = turn.asked || turn.night || self.setup_open();
            let due: Vec<(Step, &'static str, bool)> = apps
                .into_iter()
                .filter(|(_, k)| by_itself || self.app_asked(k))
                .map(|(s, k)| (s, k, now || !missing.contains_key(k)))
                .collect();
            if turn.night && !due.is_empty() {
                *lock(&self.apps_night) = Some(turn.now.date());
            }
            return self.install_apps_quietly(&due).await;
        }
        if let Some(t) = *lock(&self.roles_retry)
            && Instant::now() < t
        {
            return not_now();
        }
        // A run towards the same roles, the same way, keeps the steps it finished: only one
        // that hasn't finished (failed, cancelled, stopped) and only for the same choice. A
        // finished run's steps are never reused: a step planned again (the library or the
        // site to join changed, a product removed outside the Launcher) runs again (R11 B3-1).
        let same = !fresh
            && run.as_ref().is_some_and(|r| {
                r.state != "done"
                    && r.target == target
                    && steps.iter().all(|s| r.steps.iter().any(|x| x.id == s.id()))
            });
        if !same {
            run = None;
        }
        if !same {
            self.clear_progress();
        }
        let mut r = run.unwrap_or_else(|| RoleRun {
            target: target.clone(),
            state: "applying".into(),
            steps: steps.iter().map(|s| new_step(*s)).collect(),
            notes: Vec::new(),
            at: crate::launcher::now(),
        });
        // Carrying out its steps from here: Cancel applies to it, and what it downloads is its
        // own. Over when this pass ends (a cancel isn't kept for later downloads: R11 B3-2).
        self.cancel_run(false);
        self.run_applying.store(true, Ordering::SeqCst);
        let _applying = Applying(self.as_ref());
        // Cancelled while it was planned.
        if lock(&self.roles_file).paused {
            return false;
        }
        for s in &steps {
            if let Some(k) = s.product()
                && *s != Step::ServerBackup
            {
                let remove = matches!(
                    s,
                    Step::OrielRemove
                        | Step::SiteManagerRemove
                        | Step::TranseptRemove
                        | Step::CantorRemove
                        | Step::ServerRemove
                        | Step::MosaicRemove
                );
                self.progress_plan(k, if remove { "remove" } else { "install" });
            }
        }

        r.state = "applying".into();
        if target.iter().any(|t| t == "display") && cfg!(windows) {
            r.notes = vec![WINDOWS_AUTOLOGON_NOTE.into()];
        }
        self.record_run(&r);
        tracing::info!(?applied, ?target, "acting on the machine's roles");
        let mut failed = false;
        let mut cancelled = false;
        let mut rechosen = false;
        for s in &steps {
            let i = r
                .steps
                .iter()
                .position(|x| x.id == s.id())
                .unwrap_or_else(|| {
                    r.steps.push(new_step(*s));
                    r.steps.len() - 1
                });
            if matches!(r.steps[i].state.as_str(), "done" | "skipped") {
                continue;
            }
            // A new choice: no more of this plan (the server it no longer removes stays).
            if self.rechosen.load(Ordering::SeqCst) {
                rechosen = true;
                break;
            }
            // Cancelled: the run stops here (what was downloaded is kept) until the person
            // carries on.
            if self.run_cancelled() {
                cancelled = true;
                break;
            }
            // A step tried again shows as under way, not with its last failure.
            if r.steps[i].state == "failed" {
                r.steps[i].state = "pending".into();
                r.steps[i].message = None;
                r.steps[i].details = None;
                self.record_run(&r);
            }
            match self.step(*s).await {
                Ok(note) => {
                    r.steps[i].state = if note.as_deref().is_some_and(|n| n.starts_with('-')) {
                        "skipped".into()
                    } else {
                        "done".into()
                    };
                    r.steps[i].message = note.map(|n| n.trim_start_matches('-').to_string());
                    tracing::info!("roles: {}: done", s.label());
                    if let Some(k) = app_installed_by(*s) {
                        self.set_missing(k, None);
                    }
                    // A role whose undo has begun is no longer made true: a later run (back
                    // to it, or on) plans from what the machine really has.
                    let undone = match s {
                        Step::MosaicOff | Step::MosaicRemove => Some("display"),
                        Step::ServerOff if !target.iter().any(|t| t == "presentation") => {
                            Some("presentation")
                        }
                        _ => None,
                    };
                    if let Some(role) = undone {
                        let mut f = lock(&self.roles_file);
                        if f.applied.iter().any(|a| a == role) {
                            f.applied.retain(|a| a != role);
                            let f2 = f.clone();
                            drop(f);
                            self.save_roles(&f2);
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("roles: {}: {e}", s.label());
                    if self.rechosen.load(Ordering::SeqCst) {
                        // Stopped by a new choice (its download): planned again.
                        r.steps[i].state = "pending".into();
                        rechosen = true;
                    } else if self.run_cancelled() {
                        // Stopped by the person partway: not a failure, carried on later.
                        r.steps[i].state = "pending".into();
                        cancelled = true;
                    } else if let Some(k) = app_installed_by(*s).filter(|_| server) {
                        // The server runs without the app: noted, and tried again later.
                        let (text, details) = self.app_left_out(k, &e);
                        r.steps[i].state = "skipped".into();
                        r.steps[i].message = Some(text);
                        r.steps[i].details = details;
                    } else {
                        // An install's plain words and its details ([`Launcher::progress_fail`]).
                        let (text, details) =
                            match s.product().and_then(|k| self.progress_failure(k)) {
                                Some((t, d)) => (t, Some(d)),
                                None => (e, None),
                            };
                        r.steps[i].state = "failed".into();
                        r.steps[i].message = Some(text);
                        r.steps[i].details = details;
                        failed = true;
                    }
                }
            }
            r.at = crate::launcher::now();
            self.record_run(&r);
            if failed || cancelled || rechosen {
                break;
            }
        }
        if rechosen {
            // The next pass plans from the new choice and records its own run.
            tracing::info!("roles: a new choice; planned again");
            return true;
        }
        if cancelled {
            r.state = "cancelled".into();
            self.progress_stopped();
            lock(&self.roles_file).paused = true;
        } else if failed {
            r.state = "failed".into();
            *lock(&self.roles_retry) = Some(Instant::now() + RETRY_AFTER);
        } else {
            r.state = "done".into();
            lock(&self.roles_file).applied = target.clone();
            // The person's choice had its try of every app.
            if chosen_now && !self.rechosen.load(Ordering::SeqCst) {
                self.apps_asked.store(false, Ordering::SeqCst);
            }
        }
        r.at = crate::launcher::now();
        self.record_run(&r);
        false
    }

    fn record_run(&self, r: &RoleRun) {
        let mut f = lock(&self.roles_file);
        f.run = Some(r.clone());
        let f2 = f.clone();
        drop(f);
        self.save_roles(&f2);
    }

    /// One step: `Ok(note)` (a note starting with `-`: nothing to do, skipped).
    async fn step(self: &Arc<Self>, s: Step) -> Result<Option<String>, String> {
        let sys = self.config().system.clone();
        match s {
            Step::ServerOn | Step::ServerOff => self.server_service(s == Step::ServerOn).await,
            Step::MosaicInstall => self.install_product("display").await,
            Step::MosaicOn => {
                self.start_mosaic().await?;
                self.hold(MOSAIC, false);
                Ok(None)
            }
            Step::MosaicJoin => {
                if lock(self.setup_file()).site.on_tv {
                    return Ok(Some(
                        "-the box asks to join from the TV: approve it in Vesper Site Manager ▸ Devices when its code shows"
                            .into(),
                    ));
                }
                self.mosaic_join().await
            }
            Step::OrielInstall
            | Step::SiteManagerInstall
            | Step::TranseptInstall
            | Step::CantorInstall
            | Step::ServerInstall => self.install_product(s.product().unwrap_or_default()).await,
            Step::OrielRemove
            | Step::SiteManagerRemove
            | Step::TranseptRemove
            | Step::CantorRemove
            | Step::ServerRemove
            | Step::MosaicRemove => self.remove_product(s.product().unwrap_or_default()).await,
            Step::ServerBackup => self.backup_server().await,
            Step::Library => self.set_library(),
            Step::SiteJoin => self.server_join_site().await,
            Step::Restore => self.restore_server().await,
            Step::OwnJoin => self.own_join().await,

            Step::MosaicOff => {
                if !self.mosaic_installed().await {
                    self.set_mosaic(false);
                    return Ok(Some("-Vesper Mosaic Display isn't installed".into()));
                }
                if cfg!(windows) {
                    // Ended and disabled: its trigger repeats every minute.
                    let _ = run(&sys.schtasks, &["/End", "/TN", MOSAIC_TASK]).await;
                    run(&sys.schtasks, &["/Change", "/TN", MOSAIC_TASK, "/DISABLE"]).await?;
                } else {
                    run(&sys.systemctl, &["disable", "--now", MOSAIC_UNIT]).await?;
                }
                self.set_mosaic(false);
                self.hold(MOSAIC, true);
                Ok(None)
            }
        }
    }

    pub(crate) fn set_mosaic(&self, on: bool) {
        let mut f = lock(&self.roles_file);
        if f.mosaic != on {
            f.mosaic = on;
            let f2 = f.clone();
            drop(f);
            self.save_roles(&f2);
        }
    }

    /// Whether `product` is a service the roles run (Vesper Mosaic Display on a display box
    /// the role set up): it is enabled and started after each install, so its health check
    /// (and a first install's) can pass.
    pub(crate) fn role_runs(&self, product: &str) -> bool {
        product == MOSAIC && lock(&self.roles_file).mosaic
    }

    /// Whether `product` is a service the roles have stopped: Vesper Mosaic Display while no
    /// display role runs it ([`Launcher::role_runs`]) and its service isn't running (an
    /// admin's own start of it is still health checked). Its install neither starts it nor
    /// is checked by its health URL.
    pub(crate) async fn role_stopped(&self, product: &str) -> bool {
        if product != MOSAIC || self.role_runs(product) {
            return false;
        }
        let sys = self.config().system.clone();
        if cfg!(windows) {
            return !run(Path::new("powershell"), &TASK_STATE)
                .await
                .is_ok_and(|state| task_running(&state));
        }
        let systemctl = sys.systemctl;
        // `is-active` exits 0 only for an active unit.
        run(&systemctl, &["is-active", "--quiet", MOSAIC_UNIT])
            .await
            .is_err()
    }

    /// [`Launcher::role_runs`]'s service enabled and started (after an install).
    pub(crate) async fn start_for_role(&self) -> Result<(), String> {
        self.start_mosaic().await
    }

    /// Vesper Mosaic Display's service enabled and started with the Launcher's machine ID in
    /// its unit ([`Launcher::mosaic_machine_id`]). A service already running when that drop-in
    /// was written or changed (an admin started it, or the ID changed) read its machine ID at
    /// its start, and `enable --now` doesn't restart it: it is restarted, so the box reports
    /// the Launcher's ID and the site confirms the Launcher's claim (R10 X2-2).
    async fn start_mosaic(&self) -> Result<(), String> {
        if cfg!(windows) {
            return self.start_mosaic_task().await;
        }
        let systemctl = self.config().system.systemctl.clone();
        let changed = self.mosaic_machine_id().await?;
        // `is-active` exits 0 only for an active unit.
        let running = changed
            && run(&systemctl, &["is-active", "--quiet", MOSAIC_UNIT])
                .await
                .is_ok();
        run(&systemctl, &["enable", "--now", MOSAIC_UNIT]).await?;
        if running {
            run(&systemctl, &["restart", MOSAIC_UNIT]).await?;
        }
        Ok(())
    }

    /// Whether Vesper Mosaic Display is installed: dpkg's word (its package), else the
    /// Launcher's record when dpkg can't be asked. A record dpkg contradicts (the package
    /// removed outside the Launcher, `apt remove`) is forgotten, so the role installs it again
    /// rather than counting it as installed and failing on its masked unit for ever (R9 A3-1).
    pub(crate) async fn mosaic_installed(&self) -> bool {
        if cfg!(windows) {
            // Its installer's program (no dpkg): the Launcher's record follows it.
            let there = self.config().system.mosaic_display.is_file();
            if !there && self.installed(MOSAIC).version.is_some() {
                tracing::info!("{MOSAIC}: removed outside the Launcher: forgotten");
                self.set_installed(MOSAIC, |i| i.version = None);
            }
            return there;
        }
        let dpkg = self.config().dpkg.clone();
        let state =
            tokio::task::spawn_blocking(move || crate::install::deb_package_state(&dpkg, MOSAIC))
                .await
                .ok()
                .flatten();
        match state {
            Some(Some(_)) => true,
            Some(None) => {
                let i = self.installed(MOSAIC);
                // (Not while an update of it is under way: dpkg has it half installed then.)
                if i.in_progress.is_some() {
                    return i.version.is_some();
                }
                if let Some(v) = i.version {
                    tracing::info!(
                        "{MOSAIC}: {v} was removed outside the Launcher (dpkg has none): forgotten"
                    );
                    self.set_installed(MOSAIC, |i| i.version = None);
                }
                false
            }
            None => self.installed(MOSAIC).version.is_some(),
        }
    }

    /// The machine ID handed to Vesper Mosaic Display's service (a systemd drop-in, with
    /// `daemon-reload` when it changed): the Launcher's state folder, where its ID file is,
    /// isn't readable by the service's user, and the box must report the Launcher's ID.
    /// Whether the drop-in was written (or its reload was owed): a running service then still
    /// has the ID it started with.
    async fn mosaic_machine_id(&self) -> Result<bool, String> {
        let sys = self.config().system.clone();
        let id = self.machine_id().to_string();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(format!(
                "the machine ID {id:?} can't be handed to Vesper Mosaic Display"
            ));
        }
        let path = sys.systemd_dir.join(MOSAIC_DROP_IN);
        let text = mosaic_drop_in(&id);
        // Marked before the drop-in is written and cleared once systemd has reloaded, so a
        // reload that failed (or a Launcher stopped between the two) is done at the next call
        // although the file is already right (R9 A3-4).
        let pending = self.config().state_dir.join(MOSAIC_RELOAD_PENDING);
        if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str())
            && !pending.exists()
        {
            return Ok(false);
        }
        let write = || -> std::io::Result<()> {
            std::fs::write(&pending, b"")?;
            std::fs::create_dir_all(path.parent().unwrap_or(&sys.systemd_dir))?;
            let tmp = path.with_extension("conf.tmp");
            std::fs::write(&tmp, &text)?;
            std::fs::rename(&tmp, &path)
        };
        write().map_err(|e| format!("can't write {}: {e}", path.display()))?;
        run(&sys.systemctl, &["daemon-reload"]).await?;
        let _ = std::fs::remove_file(&pending);
        Ok(true)
    }

    /// Windows: Vesper Mosaic Display's logon task enabled and started, the machine ID in the
    /// box's state folder first ([`crate::mosaic_display::write_machine_id_copy`]; a box
    /// already running with another ID is ended and started again, as on Linux). The task runs
    /// only while the display account is signed in: when it isn't, the box starts at its next
    /// sign-in (the role's note asks for the automatic sign-in).
    async fn start_mosaic_task(&self) -> Result<(), String> {
        let sys = self.config().system.clone();
        let id = self.machine_id().to_string();
        let changed = crate::mosaic_display::write_machine_id_copy(&sys.mosaic_display_state, &id)
            .map_err(|e| {
                format!(
                    "can't hand the machine ID to Vesper Mosaic Display in {}: {e}",
                    sys.mosaic_display_state.display()
                )
            })?;
        let state = run(Path::new("powershell"), &TASK_STATE).await.map_err(|e| {
            format!(
                "Vesper Mosaic Display's scheduled task \"{MOSAIC_TASK}\" isn't there ({e}): run its installer again"
            )
        })?;
        if changed && task_running(&state) {
            let _ = run(&sys.schtasks, &["/End", "/TN", MOSAIC_TASK]).await;
        }
        run(&sys.schtasks, &["/Change", "/TN", MOSAIC_TASK, "/ENABLE"]).await?;
        // Refused while the display account isn't signed in: it starts at its sign-in.
        if let Err(e) = run(&sys.schtasks, &["/Run", "/TN", MOSAIC_TASK]).await {
            tracing::info!(
                "{MOSAIC_TASK}: not started now ({e}); it starts at the display account's sign-in"
            );
        }
        Ok(())
    }

    /// A product installed (`key`: `oriel`, `server`, `display`), as "Add app" installs one:
    /// the newest version for this machine from where the person chose ([`Source`]: the site's
    /// channel, else GitHub; or the packages given), verified, installed and health checked
    /// (Vesper Mosaic Display's service is started for that: [`Launcher::role_runs`]). Its
    /// progress is kept for the screens ([`Launcher::machine_run`]).
    ///
    /// [`Source`]: crate::machine::Source
    pub(crate) async fn install_product(
        self: &Arc<Self>,
        key: &str,
    ) -> Result<Option<String>, String> {
        let def =
            crate::machine::product_def(key).ok_or_else(|| format!("{key:?} isn't a product"))?;
        let product = def.product;
        if product == MOSAIC {
            // From now on the service is the role's: started after the install, stopped when
            // the role goes (also when this run stops partway).
            // (The machine ID goes into the unit before the service first starts:
            // [`Launcher::start_for_role`].)
            self.set_mosaic(true);
        }
        let have = if product == MOSAIC {
            self.mosaic_installed().await
        } else {
            self.product_installed(product)
        };
        if have {
            self.progress_done(key, "done", "Installed");
            let v = self.installed(product).version;
            return Ok(Some(match v {
                Some(v) => format!("-already installed ({v})"),
                None => "-already installed".into(),
            }));
        }
        let (version, from) = self.find_newest(key, product).await?;
        let action = protocol::LauncherAction::Install {
            product: product.into(),
            version: version.clone(),
        };
        let r = match crate::channel::run_action(self, &action).await {
            Ok(o) if o.result == protocol::UpdateResult::Installed => {
                Ok(Some(format!("{} installed from {}", o.to, from.1)))
            }
            Ok(o) => Err(format!(
                "{} {version} wasn't installed: {}",
                vesper_releases::github::product_name(product),
                o.message
            )),
            Err(e) => Err(format!(
                "{} {version} wasn't installed: {e}",
                vesper_releases::github::product_name(product)
            )),
        };
        match &r {
            Ok(_) => self.progress_done(key, "done", "Installed"),
            Err(e) => self.progress_fail(key, e),
        }
        r
    }

    /// The version of `product` (`key`) to install and where it is ([`Launcher::newest`]), its
    /// progress begun. An app the server goes without that was downloaded for the night is
    /// taken from the store when nothing can be asked then.
    async fn find_newest(
        self: &Arc<Self>,
        key: &str,
        product: &'static str,
    ) -> Result<(String, (&'static str, &'static str)), String> {
        let source = self.run_source();
        self.progress_begin(key);
        let stored = lock(&self.roles_file).missing.contains_key(key);
        let l = self.clone();
        let found = tokio::task::spawn_blocking(move || {
            l.newest(product, source).or_else(|e| {
                stored
                    .then(|| l.newest_stored(product))
                    .flatten()
                    .map(|v| (v, ("file", "the package downloaded earlier")))
                    .ok_or(e)
            })
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        match &found {
            Ok((_, from)) => self.progress_from(key, from.0),
            Err(e) => self.progress_fail(key, e),
        }
        found
    }

    /// Downloads an app the server goes without (`key`), verified, for its install at night.
    async fn fetch_app(self: &Arc<Self>, key: &str) -> Result<(), String> {
        let def =
            crate::machine::product_def(key).ok_or_else(|| format!("{key:?} isn't a product"))?;
        let (version, _) = self.find_newest(key, def.product).await?;
        crate::channel::fetch_only(self, def.product, &version)
            .await
            .map_err(|e| {
                let e = format!("{} {version} wasn't downloaded: {e}", def.name);
                self.progress_fail(key, &e);
                e
            })
    }

    /// The newest `product` for this machine and where it is (`(site|internet|file, words)`):
    /// the site's update channel, else GitHub, as `source` allows (blocking).
    pub(crate) fn newest(
        &self,
        product: &str,
        source: crate::machine::Source,
    ) -> Result<(String, (&'static str, &'static str)), String> {
        use crate::machine::Source;
        let name = vesper_releases::github::product_name(product);
        if source == Source::File {
            return self.newest_stored(product).map(|v| (v, ("file", "the packages given"))).ok_or_else(|| {
                format!("no package of {name} for {} was given to the Launcher (its installer and its .minisig file)", self.platform())
            });
        }
        let mut why = Vec::new();
        if source != Source::Internet {
            match self.channel() {
                Some(c) => match c.packages() {
                    Ok(pkgs) => {
                        let best = pkgs
                            .iter()
                            .filter(|p| p.product == product && p.platform == self.platform())
                            .max_by(|a, b| {
                                vesper_releases::package::compare_versions(&a.version, &b.version)
                            });
                        if let Some(p) = best {
                            return Ok((p.version.clone(), ("site", "the site's update channel")));
                        }
                        why.push("the site's update channel has none".to_string());
                    }
                    Err(e) => why.push(format!("the site's update channel: {e}")),
                },
                None => why.push("no site's update channel".into()),
            }
        }
        if source != Source::Site {
            let cfg = &self.config().github;
            if cfg.enabled {
                let found =
                    self.github_releases()
                        .map_err(|e| e.to_string())
                        .and_then(|(gh, rs)| {
                            gh.latest(&rs, product, self.platform(), self.release_channel())
                                .map_err(|e| e.to_string())
                        });
                match found {
                    Ok(Some(c)) => return Ok((c.version, ("internet", "GitHub"))),
                    Ok(None) => why.push("GitHub has none".into()),
                    Err(e) => why.push(format!("GitHub: {e}")),
                }
            } else {
                why.push("checking GitHub is off".into());
            }
        }
        Err(format!(
            "no {name} package for {} was found ({}): add one to the site's update channel (Vesper Site Manager ▸ Devices), then the role is tried again",
            self.platform(),
            why.join("; ")
        ))
    }

    /// The box joined to the site: a join code from the site's server for this machine,
    /// handed to the Node the box's service hosts (`vesper-mosaic-display --idn-node
    /// client-only join CODE --site HOST`, the site this Launcher is in; tried again while that
    /// Node starts, not when the service is another IDN Node's client), then done once the box
    /// reports a fingerprint in the site; within [`SystemConfig::mosaic_join_wait_secs`], else
    /// a clear error. A box already in this site is left as it is; one whose active site is
    /// another (its `GET state` says so) joins this one too, its IDN Node keeping the other
    /// remembered.
    ///
    /// [`SystemConfig::mosaic_join_wait_secs`]: crate::config::SystemConfig::mosaic_join_wait_secs
    async fn mosaic_join(self: &Arc<Self>) -> Result<Option<String>, String> {
        let sys = self.config().system.clone();
        let addr = sys.mosaic_display_addr;
        let probe = move || async move {
            tokio::task::spawn_blocking(move || crate::mosaic_display::probe_at(addr))
                .await
                .ok()
                .flatten()
        };
        let Some(site) = self.site() else {
            if let Some(fp) = probe().await.and_then(|b| b.fingerprint) {
                return Ok(Some(format!("-already in a site (fingerprint {fp})")));
            }
            return Err("join this machine to the site first (the setup's second step): the display box then joins with a code from the site's server".into());
        };
        let host = url_host(&site.server).ok_or_else(|| format!("{} has no host", site.server))?;
        // In this site, unless the box says its active site is another (an older box says
        // nothing: a fingerprint is taken as this site's). The machine's key is the same in
        // every site, so the fingerprint alone doesn't tell. The site is matched by the id its
        // server reports, else by the server's host: the box may know the server under another
        // address (R12 B3-2).
        let site_id = match self.channel() {
            Some(c) => tokio::task::spawn_blocking(move || c.site_id())
                .await
                .ok()
                .flatten(),
            None => None,
        };
        let in_this_site = {
            let host = host.clone();
            move || {
                let (host, site_id) = (host.clone(), site_id.clone());
                async move {
                    tokio::task::spawn_blocking(move || {
                        let sites = crate::mosaic_display::sites_at(addr)
                            .map(|(s, _)| s)
                            .unwrap_or_default();
                        crate::mosaic_display::active_site_is(&sites, &host, site_id.as_deref())
                            != Some(false)
                    })
                    .await
                    .unwrap_or(true)
                }
            }
        };
        if let Some(fp) = probe().await.and_then(|b| b.fingerprint) {
            if in_this_site().await {
                return Ok(Some(format!("-already in the site (fingerprint {fp})")));
            }
            // A box in another site joins this one too; its IDN Node keeps the other remembered.
            tracing::info!(site = %host, "display box role: the box is in another site; it joins this one too (the other stays remembered)");
        }
        let channel = self.channel().ok_or("no site to join")?;
        let machine = self.machine_id().to_string();
        let code = tokio::task::spawn_blocking(move || channel.join_code(&machine))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("the site's server didn't make a join code: {e}"))?;
        let wait = Duration::from_secs(sys.mosaic_join_wait_secs);
        let until = Instant::now() + wait;
        let program = sys.mosaic_display.clone();
        // The site this Launcher is in (its server's host, the site's discovery server at its
        // default port): not left to the box's own
        // address or a site search, which finds none, or several sites (R10 B1-3).
        let (args, shown) = mosaic_join_args(&code.code, &host);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        // The box's service is another IDN Node's client: no join through it, however long
        // it is tried (R10 B3-4).
        let other_node = move || async move {
            tokio::task::spawn_blocking(move || crate::mosaic_display::warning_at(addr))
                .await
                .ok()
                .flatten()
                .filter(|w| crate::mosaic_display::another_node(w))
        };
        let said = loop {
            let r = run_coded(&program, &args, &shown).await;
            if let Err((_, e)) = &r
                && let Some(w) = other_node().await
            {
                return Err(another_node_error(&w, e));
            }
            match r {
                Ok(said) => break said,
                // The service (or its Node) is still starting: tried again.
                Err((_, e)) if e.contains("no IDN Node to join with") && Instant::now() < until => {
                    tokio::time::sleep(JOIN_RETRY).await;
                }
                // Taken: the site waits for an admin's approval (4), or hasn't answered within
                // the command's wait (6). The box joins once the site says so.
                Err((Some(MOSAIC_JOIN_WAITING | MOSAIC_JOIN_NO_ANSWER), e)) => {
                    break e
                        .rsplit_once("): ")
                        .map(|(_, why)| why.to_string())
                        .unwrap_or(e);
                }
                // Refused (a wrong or expired code, denied, …): said as the box said it.
                Err((_, e)) => return Err(format!("the box didn't take the site's code: {e}")),
            }
        };
        loop {
            if let Some(fp) = probe().await.and_then(|b| b.fingerprint)
                && in_this_site().await
            {
                return Ok(Some(format!(
                    "joined through {} (fingerprint {fp})",
                    site.server_name
                )));
            }
            if Instant::now() >= until {
                return Err(format!(
                    "the box took the site's code ({}), but it isn't in the site after {} s: if the site asks for approval, approve it in Vesper Site Manager ▸ Devices; the role is tried again with a new code",
                    if said.is_empty() {
                        "no answer"
                    } else {
                        said.as_str()
                    },
                    wait.as_secs()
                ));
            }
            tokio::time::sleep(JOIN_RETRY).await;
        }
    }

    /// The Vesper server's service on (enabled and started) or off (stopped and disabled).
    async fn server_service(self: &Arc<Self>, on: bool) -> Result<Option<String>, String> {
        let Some(p) = self
            .products()
            .into_iter()
            .find(|p| p.product == protocol::PRODUCT_ID)
        else {
            return if on {
                Err(if cfg!(windows) {
                    "the Vesper server isn't installed on this PC: install it (vesper-server setup) first".into()
                } else {
                    "the Vesper server isn't installed on this machine: install the vesper package first".into()
                })
            } else {
                Ok(Some("-no Vesper server on this machine".into()))
            };
        };
        let sys = self.config().system.clone();
        match &p.install {
            InstallKind::Deb { units } => {
                if units.is_empty() {
                    return Err("no systemd unit is configured for the Vesper server".into());
                }
                if on {
                    let mut unit = units[0].clone();
                    for u in units {
                        if run(&sys.systemctl, &["is-enabled", "--quiet", u])
                            .await
                            .is_ok()
                        {
                            unit = u.clone();
                            break;
                        }
                    }
                    run(&sys.systemctl, &["enable", "--now", &unit]).await?;
                } else {
                    let mut args = vec!["disable", "--now"];
                    args.extend(units.iter().map(String::as_str));
                    run(&sys.systemctl, &args).await?;
                }
            }
            InstallKind::Nsis { task, .. } => {
                let t = task
                    .as_deref()
                    .ok_or("no scheduled task is configured for the Vesper server")?;
                if on {
                    run(&sys.schtasks, &["/Change", "/TN", t, "/ENABLE"]).await?;
                    run(&sys.schtasks, &["/Run", "/TN", t]).await?;
                } else {
                    let _ = run(&sys.schtasks, &["/End", "/TN", t]).await;
                    run(&sys.schtasks, &["/Change", "/TN", t, "/DISABLE"]).await?;
                }
            }
            InstallKind::Dir { .. } => {
                let r = if on {
                    self.start_product(&p.product).await
                } else {
                    self.stop_product(&p.product).await
                };
                r.map_err(|e: LauncherError| e.to_string())?;
                return Ok(None);
            }
        }
        self.hold(&p.product, !on);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_server_a_leave_409_names() {
        // Review 4: the very message a member server answers, naming the membership's
        // discovery address (with its port).
        let real = |typed: &str| {
            protocol::leave_elsewhere_message(&protocol::site_discovery_address(typed).unwrap())
        };
        let m = real("192.0.2.10");
        assert!(m.contains("192.0.2.10:5959"), "{m}");
        assert_eq!(
            site_server_named(&m, "http://192.0.2.20:8080").as_deref(),
            Some("http://192.0.2.10:8080")
        );
        assert_eq!(
            site_server_named(&m, "http://box.local").as_deref(),
            Some("http://192.0.2.10:5555")
        );
        assert_eq!(
            site_server_named(&real("2001:db8::1"), "http://[2001:db8::2]:5555").as_deref(),
            Some("http://[2001:db8::1]:5555")
        );
        assert_eq!(
            site_server_named(&real("site-server.local"), "http://[2001:db8::2]:5555").as_deref(),
            Some("http://site-server.local:5555")
        );
        assert_eq!(
            site_server_named("this server runs no site now", "http://x:1"),
            None
        );
        assert_eq!(site_server_named("(the machine at )", "http://x:1"), None);
    }

    fn v(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| s.to_string()).collect()
    }

    fn mosaic(on: bool) -> DisplayState {
        DisplayState { mosaic: on }
    }

    fn want(role: &str, ticks: &[(&str, bool)], site: crate::machine::SiteChoice) -> MachineWant {
        let c = crate::machine::Choice {
            role: role.into(),
            products: ticks.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            site,
        };
        let wanted = crate::machine::wanted(&c, true, true).unwrap();
        MachineWant {
            wanted,
            library: crate::machine::library_for(&c, &wanted),
            site: c.site,
        }
    }

    /// A machine with `products` installed (`oriel`, `site-manager`, `transept`, `cantor`, `server`, `display`), the services of
    /// `applied` made true, in a site or not.
    fn have(products: &[&str], applied: &[&str], joined: bool) -> MachineHave {
        use crate::machine::Library;
        let server = products.contains(&"server");
        MachineHave {
            applied: v(applied),
            display: Some(DisplayState {
                mosaic: applied.contains(&"display"),
            }),
            have: crate::machine::Have {
                oriel: products.contains(&"oriel"),
                site_manager: products.contains(&"site-manager"),
                transept: products.contains(&"transept"),
                cantor: products.contains(&"cantor"),
                server,
                codex: server,
                display: products.contains(&"display"),
            },
            library: server.then_some(Library::Here),
            server_site: None,
            joined,
        }
    }

    fn joining(host: &str) -> crate::machine::SiteChoice {
        crate::machine::SiteChoice {
            mode: crate::machine::SiteMode::Join,
            server: Some(host.into()),
            ..Default::default()
        }
    }

    /// Every role from a new PC: what it installs, starts and joins.
    #[test]
    fn a_new_pc_gets_what_its_role_ticks() {
        use Step::*;
        let new = crate::machine::SiteChoice::default();
        let bare = have(&[], &[], false);
        assert_eq!(
            plan_machine(&bare, &want("both", &[], new.clone())),
            vec![
                OrielInstall,
                ServerInstall,
                ServerOn,
                Library,
                OwnJoin,
                SiteManagerInstall
            ]
        );
        // An operator station joins the site from the setup's join step (ask or a code).
        assert_eq!(
            plan_machine(&bare, &want("operator", &[], new.clone())),
            vec![OrielInstall]
        );
        assert_eq!(
            plan_machine(&bare, &want("server", &[], new.clone())),
            vec![
                ServerInstall,
                ServerOn,
                Library,
                OwnJoin,
                SiteManagerInstall
            ]
        );
        // A server joining a site: the server joins it, then the Launcher through it.
        assert_eq!(
            plan_machine(&bare, &want("server", &[], joining("main.local"))),
            vec![
                ServerInstall,
                ServerOn,
                Library,
                SiteJoin,
                OwnJoin,
                SiteManagerInstall
            ]
        );
        // A lost server's place: restored before the Launcher joins, once.
        let lost = crate::machine::SiteChoice {
            mode: crate::machine::SiteMode::Restore,
            ..Default::default()
        };
        assert_eq!(
            plan_machine(&bare, &want("server", &[], lost.clone())),
            vec![
                ServerInstall,
                ServerOn,
                Library,
                Restore,
                OwnJoin,
                SiteManagerInstall
            ]
        );
        let back = have(&["server"], &["presentation"], true);
        assert!(!plan_machine(&back, &want("server", &[], lost)).contains(&Restore));
        assert_eq!(
            plan_machine(&bare, &want("display", &[], new.clone())),
            vec![ServerOff, MosaicInstall, MosaicOn, MosaicJoin]
        );
        // Ticks: Oriel added to a server, nothing on an operator station.
        assert_eq!(
            plan_machine(&bare, &want("server", &[("oriel", true)], new.clone())),
            vec![
                OrielInstall,
                ServerInstall,
                ServerOn,
                Library,
                OwnJoin,
                SiteManagerInstall
            ]
        );
        assert!(
            plan_machine(&bare, &want("operator", &[("oriel", false)], new.clone())).is_empty()
        );
        // Site Manager on an operator station, then taken away; a server without it.
        assert_eq!(
            plan_machine(
                &bare,
                &want("operator", &[("site-manager", true)], new.clone())
            ),
            vec![OrielInstall, SiteManagerInstall]
        );
        let with = have(&["oriel", "site-manager"], &[], true);
        assert_eq!(
            plan_machine(&with, &want("operator", &[], new.clone())),
            vec![SiteManagerRemove]
        );
        assert_eq!(
            plan_machine(
                &bare,
                &want("server", &[("site-manager", false)], new.clone())
            ),
            vec![ServerInstall, ServerOn, Library, OwnJoin]
        );
        assert_eq!(SiteManagerInstall.product(), Some("site-manager"));
        assert_eq!(SiteManagerRemove.id(), "siteManagerRemove");
        // Transept ticked: installed after Oriel, as Oriel is; unticked: removed.
        assert_eq!(
            plan_machine(&bare, &want("operator", &[("transept", true)], new.clone())),
            vec![OrielInstall, TranseptInstall]
        );
        let with = have(&["oriel", "transept"], &[], true);
        assert_eq!(
            plan_machine(&with, &want("operator", &[], new.clone())),
            vec![TranseptRemove]
        );
        assert_eq!(TranseptInstall.product(), Some("transept"));
        // Cantor: as Transept, after it.
        assert_eq!(
            plan_machine(
                &bare,
                &want(
                    "operator",
                    &[("transept", true), ("cantor", true)],
                    new.clone()
                )
            ),
            vec![OrielInstall, TranseptInstall, CantorInstall]
        );
        let with = have(&["oriel", "cantor"], &[], true);
        assert_eq!(
            plan_machine(&with, &want("operator", &[], new)),
            vec![CantorRemove]
        );
        assert_eq!(CantorRemove.product(), Some("cantor"));
        assert_eq!(CantorInstall.id(), "cantorInstall");
    }

    /// Products removed and added (Add or remove products, or a first setup on a PC that has
    /// some already): what goes is stopped and removed first (the server's library backed up
    /// before it goes), then what comes is installed; the PC keeps its place in the site.
    #[test]
    fn a_change_of_role_removes_then_installs() {
        use Step::*;
        let new = crate::machine::SiteChoice::default();
        let both = have(
            &["oriel", "site-manager", "server"],
            &["presentation"],
            true,
        );
        assert!(plan_machine(&both, &want("both", &[], new.clone())).is_empty());
        assert_eq!(
            plan_machine(&both, &want("operator", &[], new.clone())),
            vec![ServerOff, ServerBackup, ServerRemove, SiteManagerRemove]
        );
        assert_eq!(
            plan_machine(&both, &want("server", &[], new.clone())),
            vec![OrielRemove]
        );
        assert_eq!(
            plan_machine(&both, &want("display", &[], new.clone())),
            vec![
                ServerOff,
                ServerBackup,
                ServerRemove,
                OrielRemove,
                SiteManagerRemove,
                MosaicInstall,
                MosaicOn,
                MosaicJoin
            ]
        );
        let operator = have(&["oriel"], &[], true);
        assert_eq!(
            plan_machine(&operator, &want("both", &[], new.clone())),
            vec![ServerInstall, ServerOn, Library, SiteManagerInstall]
        );
        assert_eq!(
            plan_machine(&operator, &want("server", &[], joining("main.local"))),
            vec![
                OrielRemove,
                ServerInstall,
                ServerOn,
                Library,
                SiteJoin,
                SiteManagerInstall
            ]
        );
        let display = have(&["display"], &["display"], true);
        assert_eq!(
            plan_machine(&display, &want("operator", &[], new.clone())),
            vec![MosaicOff, MosaicRemove, OrielInstall]
        );
        assert_eq!(
            plan_machine(&display, &want("server", &[], new.clone())),
            vec![
                MosaicOff,
                MosaicRemove,
                ServerInstall,
                ServerOn,
                Library,
                SiteManagerInstall
            ]
        );
        // A server installed but stopped (an earlier Launcher's roles: none): stopped again
        // before it is removed.
        let stopped = have(&["server"], &[], true);
        assert_eq!(
            plan_machine(
                &stopped,
                &want("operator", &[("oriel", false)], new.clone())
            ),
            vec![ServerOff, ServerBackup, ServerRemove]
        );
        // The library's setting alone (Codex unticked: kept on another server).
        assert_eq!(
            plan_machine(&both, &want("both", &[("codex", false)], new.clone())),
            vec![Library]
        );
        // A run that stopped partway (the server installed, not joined yet) carries on.
        let mut partway = have(&["server"], &["presentation"], false);
        partway.library = Some(crate::machine::Library::Site);
        assert_eq!(
            plan_machine(&partway, &want("server", &[], joining("main.local"))),
            vec![SiteJoin, OwnJoin, SiteManagerInstall]
        );
        let mut joined = partway.clone();
        joined.server_site = Some("main.local".into());
        joined.joined = true;
        joined.have.site_manager = true;
        assert!(plan_machine(&joined, &want("server", &[], joining("main.local"))).is_empty());
    }

    #[test]
    fn plans_make_roles_true_and_undo_what_goes() {
        use Step::*;
        assert_eq!(
            plan(&[], &v(&["presentation"]), mosaic(false)),
            vec![ServerOn]
        );
        assert_eq!(
            plan(&v(&["presentation"]), &[], mosaic(false)),
            vec![ServerOff]
        );
        // A display role applied without Vesper Mosaic Display's service has nothing to undo.
        assert_eq!(
            plan(&v(&["display"]), &v(&["presentation"]), mosaic(false)),
            vec![ServerOn]
        );
        assert_eq!(acted(&v(&["mixer", "display"])), v(&["display"]));
    }

    /// A display box gets Vesper Mosaic Display: installed, started, then joined;
    /// undone by stopping it (the package stays). Where it can't be set up, nothing is
    /// stopped: the one step says why.
    #[test]
    fn display_boxes_get_vesper_mosaic_display() {
        use Step::*;
        assert_eq!(
            plan(&[], &v(&["display"]), mosaic(false)),
            vec![ServerOff, MosaicInstall, MosaicOn, MosaicJoin]
        );
        assert_eq!(
            plan(&v(&["presentation"]), &v(&["display"]), mosaic(false)),
            vec![ServerOff, MosaicInstall, MosaicOn, MosaicJoin]
        );
        assert!(plan(&v(&["display"]), &v(&["display"]), mosaic(true)).is_empty());
        assert_eq!(
            plan(&v(&["display"]), &v(&["presentation"]), mosaic(true)),
            vec![MosaicOff, ServerOn]
        );
        assert_eq!(plan(&v(&["display"]), &[], mosaic(true)), vec![MosaicOff]);
        // A run that stopped partway (the service the role's already) is undone too.
        assert_eq!(plan(&[], &[], mosaic(true)), vec![MosaicOff]);
        assert_eq!(
            plan(&[], &v(&["presentation"]), mosaic(true)),
            vec![MosaicOff, ServerOn]
        );
        assert!(plan(&[], &[], mosaic(false)).is_empty());
    }

    /// The Windows box's task runs only when its state says "Running" (Ready, Disabled and
    /// Queued don't); the state is asked of the task the installer registers.
    #[test]
    fn the_windows_task_runs_when_its_state_says_so() {
        assert!(task_running("Running\r\n"));
        assert!(!task_running("Ready\r\n"));
        assert!(!task_running("Disabled"));
        assert!(!task_running(""));
        assert!(TASK_STATE[3].contains(&format!("'{MOSAIC_TASK}'")));
    }

    /// The role's note and its start step say what a Windows box needs.
    #[test]
    fn the_windows_role_asks_for_the_automatic_sign_in() {
        assert!(WINDOWS_AUTOLOGON_NOTE.contains("sign in to its display account automatically"));
        assert!(WINDOWS_AUTOLOGON_NOTE.contains("no picture from a service"));
        let e = another_node_error("w", "e");
        if cfg!(windows) {
            assert!(e.contains("Vesper Mosaic Display"), "{e}");
        } else {
            assert!(e.contains("systemctl restart vesper-mosaic-display"), "{e}");
        }
    }

    /// A `daemon-reload` that failed after the drop-in was written is done again at the next
    /// call, although the file is already right; then no more (R9 A3-4).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_reload_after_the_drop_in_is_done_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (calls, fail) = (root.join("calls"), root.join("fail"));
        let systemctl = root.join("systemctl");
        crate::test_program(
            &systemctl,
            &format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\n[ -e '{}' ] && exit 1\nexit 0\n",
                calls.display(),
                fail.display()
            ),
        );
        let cfg: crate::config::Config = serde_json::from_value(serde_json::json!({
            "stateDir": root.join("state"),
            "keyDir": null,
            "products": [],
            "github": {"enabled": false},
            "system": {"systemctl": systemctl, "systemdDir": root.join("systemd")},
        }))
        .unwrap();
        let l = Launcher::open(cfg).unwrap();
        let reloads = || {
            std::fs::read_to_string(&calls)
                .unwrap_or_default()
                .lines()
                .filter(|l| *l == "daemon-reload")
                .count()
        };
        std::fs::write(&fail, "").unwrap();
        assert!(l.mosaic_machine_id().await.is_err());
        assert_eq!(reloads(), 1);
        assert!(root.join("systemd").join(MOSAIC_DROP_IN).is_file());
        std::fs::remove_file(&fail).unwrap();
        l.mosaic_machine_id().await.unwrap();
        assert_eq!(reloads(), 2, "the reload owed is done");
        l.mosaic_machine_id().await.unwrap();
        assert_eq!(reloads(), 2, "nothing owed: no reload");
    }

    #[test]
    fn the_drop_in_hands_over_the_machine_id() {
        let t = mosaic_drop_in("m-1");
        assert!(
            t.contains("[Service]\nEnvironment=VESPER_MACHINE_ID=m-1\n"),
            "{t}"
        );
        assert!(
            t.lines()
                .all(|l| l.starts_with('#') || !l.contains(' ') || l.is_empty())
        );
    }

    /// A join code never shows in what a failed step says (the journal, `roles.json`, the
    /// report).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_join_doesnt_show_its_code() {
        let e = run_shown(Path::new("/bin/false"), &["join", "482913"], "join ******")
            .await
            .unwrap_err();
        assert!(e.contains("join ******"), "{e}");
        assert!(!e.contains("482913"), "{e}");
    }

    #[test]
    fn server_hosts_come_out_of_urls() {
        assert_eq!(
            url_host("http://192.0.2.10:5555").as_deref(),
            Some("192.0.2.10")
        );
        assert_eq!(
            url_host("http://main.local:5555").as_deref(),
            Some("main.local")
        );
        assert_eq!(
            url_host("http://[2001:db8::1]:5555").as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(url_host("http://:5555"), None);
        assert_eq!(url_host_port("https://main.local:5555/"), "main.local:5555");
        assert_eq!(
            url_host_port("http://[2001:db8::1]:5555/api/v1"),
            "[2001:db8::1]:5555"
        );
        assert_eq!(url_host_port("192.0.2.10:5555"), "192.0.2.10:5555");
    }
}

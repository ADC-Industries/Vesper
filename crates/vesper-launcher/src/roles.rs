//! Acting on the machine's roles (`docs/LAUNCHER-PLAN.md`, round 3): the roles chosen in the
//! wizard are made true on the machine, and a role taken away is undone.
//!
//! | Role | Made true | Undone |
//! |---|---|---|
//! | presentation server | the Vesper server's service enabled and started (`vesper.service`, or `vesper-display.service` when that one is enabled; Windows: the "Vesper" task) | disabled and stopped |
//! | display box (Mosaic) | no Vesper server (disabled and stopped); Vesper Mosaic Display installed (the "Add app" machinery: the site's channel, else GitHub), its service told the Launcher's machine ID (a systemd drop-in) and enabled and started, then joined to the site with a code the site's server makes for this machine ([`crate::channel::Channel::join_code`], so nobody types a second code; `vesper-mosaic-display --idn-node client-only join CODE`, which hands it to the Node the service hosts) | its service stopped and disabled (the package stays installed, with the box's site membership) |
//! | display box, IDN Node from an earlier release | no Vesper server; that Node installed as the system's service (`idn-node install`); joined with the site's code; its display service switched on (`apps-display=on` and `apps-display-boot=on` on Linux: from boot, headless; `apps-display=on` on Windows, which needs a signed-in session) | the display service off; the Node's service removed when the Launcher installed it (`idn-node uninstall` keeps its state) |
//!
//! Only roles chosen in the wizard (or with `PUT /launcher/v1/setup`) are acted on, never the
//! configuration file's default, so an admin's own service setup isn't touched until someone
//! picks a role. Each step is recorded in `roles.json` as it succeeds, so a run that failed
//! (no site yet, the server unreachable) is retried from where it stopped, every minute and as
//! soon as the machine joins the site. A role whose undo has begun leaves `applied` at once, and
//! a Node service the Launcher installed is removed whenever the display role isn't wanted, so a
//! run that stopped partway never leaves the machine half set up when the roles change back.
//!
//! Since 0.2.0 no IDN Node is installed with the Launcher (the server and Vesper Mosaic Display
//! host the machine's Node; `docs/MOSAIC-DISPLAY-PLAN.md` §6a, §7): a display box an earlier
//! Launcher set up with the Node an earlier release installed (`idn-node` in
//! [`crate::config::SystemConfig::idn_dir`]) keeps the old steps until it is migrated; every
//! other display box gets Vesper Mosaic Display ([`display_way`]). Windows has no Vesper Mosaic Display yet: the role says so
//! ([`WINDOWS_LATER`]) and changes nothing.

use crate::config::InstallKind;
use crate::launcher::{Launcher, LauncherError, lock};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one program the roles run may take (`idn-node join` waits for the site).
const STEP_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a failed run waits before it is tried again.
pub const RETRY_AFTER: Duration = Duration::from_secs(60);

/// How often the display box role's join looks again (the box's Node starting, the box in the
/// site).
const JOIN_RETRY: Duration = Duration::from_millis(500);

/// Vesper Mosaic Display's product and unit.
const MOSAIC: &str = crate::mosaic_display::PRODUCT_ID;
const MOSAIC_UNIT: &str = crate::mosaic_display::UNIT;

/// The drop-in that hands Vesper Mosaic Display's service the machine ID.
fn mosaic_drop_in(machine_id: &str) -> String {
    format!(
        "# Written by the Vesper Launcher (display box role): the box reports the Launcher's\n# machine ID to the site's server.\n[Service]\nEnvironment=VESPER_MACHINE_ID={machine_id}\n"
    )
}

/// How the bundled IDN Node is updated, as the diagnostics page says (H04-2 / R3-2): no longer,
/// since its package was retired.
const UPDATED_BY: &str = "no longer updated: Vesper 0.2.0 retired the separately installed IDN Node (the Vesper server hosts the machine's Node), so this box keeps the one an earlier release installed until it is migrated";

/// Why the old display box steps can't go on: the IDN Node an earlier release installed is
/// gone (Launchers from 0.2.0 on install none). The run is planned again with Vesper Mosaic
/// Display when it is retried.
pub const NO_NODE: &str = "the IDN Node an earlier Vesper release installed here is gone (this Launcher installs none: Vesper Mosaic Display hosts the display box's Node). The role sets up Vesper Mosaic Display instead when it is tried again";

/// Why the display box role changes nothing on Windows (no IDN Node from an earlier release):
/// Vesper Mosaic Display has no Windows package yet.
pub const WINDOWS_LATER: &str = "Windows display boxes come in a later release: this Vesper release has Vesper Mosaic Display for Linux only (and no IDN Node from an earlier release is installed on this PC). Nothing was changed here; choose another role for this PC, or make a Linux machine the display box";

/// The drop-in the display box role writes for Vesper Mosaic Display's unit (in
/// [`crate::config::SystemConfig::systemd_dir`]).
pub const MOSAIC_DROP_IN: &str = "vesper-mosaic-display.service.d/vesper-launcher.conf";

/// Marks (in the Launcher's state folder) a `daemon-reload` still owed for [`MOSAIC_DROP_IN`].
const MOSAIC_RELOAD_PENDING: &str = "mosaic-drop-in.reload-pending";

/// The IDN Node's service is put back on the bundled `idn-node` at most this often (another
/// product fighting over it isn't restarted every check).
pub const GUARD_EVERY: Duration = Duration::from_secs(600);

/// What the Windows display box needs, shown with its role.
pub const WINDOWS_AUTOLOGON_NOTE: &str = "On Windows the display service runs in a signed-in session: set this PC to sign in to its display account automatically (Windows' own auto sign-in, or Sysinternals Autologon) and leave it signed in.";

/// `roles.json`: what the Launcher has made true.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RolesFile {
    /// The roles made true on the machine.
    #[serde(default)]
    pub applied: Vec<String>,
    /// The IDN Node's service was installed by the Launcher (removed again when the display
    /// role goes).
    #[serde(default)]
    pub node_installed: bool,
    /// The display box role set up Vesper Mosaic Display (its service is the Launcher's to
    /// enable, start after an install, and stop again when the role goes).
    #[serde(default)]
    pub mosaic: bool,
    /// The run towards these roles (`target`), with the steps done so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RoleRun>,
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
    /// `mosaicOff`; for a box with an earlier release's IDN Node `nodeInstall`, `nodeJoin`,
    /// `displayOn`, `displayOff`, `nodeUninstall`).
    pub id: String,
    /// What it does, for people.
    pub label: String,
    /// `pending`, `done`, `failed` or `skipped`.
    pub state: String,
    /// What went wrong, or what was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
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
    /// `idn-node install`.
    NodeInstall,
    /// A join code from the site's server, then `idn-node join CODE`.
    NodeJoin,
    /// The IDN Node's display service on.
    DisplayOn,
    /// The IDN Node's display service off.
    DisplayOff,
    /// `idn-node uninstall` (only when the Launcher installed it).
    NodeUninstall,
    /// Vesper Mosaic Display installed ("Add app": the site's channel, else GitHub).
    MosaicInstall,
    /// Its service told the machine ID, enabled and started.
    MosaicOn,
    /// A join code from the site's server, handed to the box's Node; done once the box
    /// reports a fingerprint in the site.
    MosaicJoin,
    /// Its service stopped and disabled (the package stays).
    MosaicOff,
}

/// How a display box is set up on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayWay {
    /// Vesper Mosaic Display (since 0.2.0).
    Mosaic,
    /// The IDN Node an earlier release installed, kept until the box is migrated.
    Node,
    /// Neither (Windows, no earlier Node): the role says why and changes nothing.
    Unavailable,
}

impl Step {
    fn id(self) -> &'static str {
        match self {
            Step::ServerOn => "serverOn",
            Step::ServerOff => "serverOff",
            Step::NodeInstall => "nodeInstall",
            Step::NodeJoin => "nodeJoin",
            Step::DisplayOn => "displayOn",
            Step::DisplayOff => "displayOff",
            Step::NodeUninstall => "nodeUninstall",
            Step::MosaicInstall => "mosaicInstall",
            Step::MosaicOn => "mosaicOn",
            Step::MosaicJoin => "mosaicJoin",
            Step::MosaicOff => "mosaicOff",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Step::ServerOn => "Start the Vesper server (and at every boot)",
            Step::ServerOff => "Stop the Vesper server here (a display box runs none)",
            Step::NodeInstall => "Install the IDN Node service",
            Step::NodeJoin => "Join the IDN Node to the site",
            Step::DisplayOn if cfg!(windows) => "Switch the display service on",
            Step::DisplayOn => "Switch the display service on (from boot, no desktop)",
            Step::DisplayOff => "Switch the display service off",
            Step::NodeUninstall => "Remove the IDN Node service",
            Step::MosaicInstall => "Install Vesper Mosaic Display",
            Step::MosaicOn => "Start Vesper Mosaic Display (from boot, no desktop)",
            Step::MosaicJoin => "Join the display box to the site",
            Step::MosaicOff => "Stop Vesper Mosaic Display (it stays installed)",
        }
    }
}

/// What the machine has of the display box role, for [`plan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayState {
    /// [`RolesFile::node_installed`].
    pub node_installed: bool,
    /// [`RolesFile::mosaic`].
    pub mosaic: bool,
    /// How the role is made true here.
    pub way: DisplayWay,
}

/// The steps from `applied` to `target`: what goes is undone first, then what comes is made
/// true.
pub fn plan(applied: &[String], target: &[String], d: DisplayState) -> Vec<Step> {
    let has = |v: &[String], r: &str| v.iter().any(|x| x == r);
    let mut steps = Vec::new();
    // What the Launcher set up while the display role isn't wanted (a run towards it stopped
    // partway, or its undo stopped partway) is undone too.
    if !has(target, "display") {
        if d.mosaic {
            steps.push(Step::MosaicOff);
        }
        if (has(applied, "display") && !d.mosaic) || d.node_installed {
            steps.push(Step::DisplayOff);
            if d.node_installed {
                steps.push(Step::NodeUninstall);
            }
        }
    }
    if has(applied, "presentation") && !has(target, "presentation") {
        steps.push(Step::ServerOff);
    }
    if has(target, "presentation") && !has(applied, "presentation") {
        steps.push(Step::ServerOn);
    }
    if has(target, "display") && !has(applied, "display") {
        // Nothing is stopped for a role that can't be set up here (not even the Vesper server
        // of the role it replaces): its one step says why.
        if d.way == DisplayWay::Unavailable {
            steps.retain(|s| *s != Step::ServerOff);
            steps.push(Step::MosaicInstall);
            return steps;
        }
        if !steps.contains(&Step::ServerOff) {
            steps.push(Step::ServerOff);
        }
        steps.extend(match d.way {
            DisplayWay::Node => [Step::NodeInstall, Step::NodeJoin, Step::DisplayOn],
            // Started before the join: the join is handed to the Node the service hosts (a
            // Node hosted by a join run as root would leave root's files in its state).
            _ => [Step::MosaicInstall, Step::MosaicOn, Step::MosaicJoin],
        });
    }
    steps
}

/// How the display box role is made true: with the IDN Node an earlier release installed only
/// on a box an earlier Launcher set up that way (it installed the Node's service, or applied the
/// display role without Vesper Mosaic Display) while that `idn-node` (`node_binary`) is still
/// here; else with Vesper Mosaic Display (Linux only, so far). On Linux a bare leftover
/// `idn-node` (0.1.x Launchers recommended its package on every machine) doesn't count (R9
/// X2-4); Windows has no Vesper Mosaic Display yet, so there any `idn-node` still here does.
pub fn display_way(
    node_binary: bool,
    node_installed: bool,
    node_display_applied: bool,
    windows: bool,
) -> DisplayWay {
    if node_binary && (node_installed || node_display_applied || windows) {
        DisplayWay::Node
    } else if windows {
        DisplayWay::Unavailable
    } else {
        DisplayWay::Mosaic
    }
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
    format!(
        "the box can't join the site: another IDN Node runs on this machine and the box's \
         service uses it ({warning}). Remove that IDN Node (`idn-node uninstall`, or the package \
         that installed it), then restart the box's service (systemctl restart \
         vesper-mosaic-display); the role is tried again. (The join said: {e})"
    )
}

/// The host of a server URL (`http://host:port` → `host`, IPv6 without brackets).
pub fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let hostport = rest.split('/').next()?;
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
    }

    /// Makes the machine's chosen roles true, if they aren't (one run at a time; a failed run
    /// is tried again after [`RETRY_AFTER`] or when [`Launcher::roles_changed`] is called).
    pub async fn act_on_roles(self: &Arc<Self>) {
        let Ok(_busy) = self.roles_busy.try_lock() else {
            return;
        };
        // Only roles someone chose (the wizard, PUT /launcher/v1/setup).
        let Some(chosen) = self.chosen_roles() else {
            return;
        };
        let target = acted(&chosen);
        let (applied, node_installed, mosaic, mut run) = {
            let f = lock(&self.roles_file);
            (acted(&f.applied), f.node_installed, f.mosaic, f.run.clone())
        };
        let way = self.display_way();
        let steps = plan(
            &applied,
            &target,
            DisplayState {
                node_installed,
                mosaic,
                way,
            },
        );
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
            return;
        }
        if let Some(t) = *lock(&self.roles_retry)
            && Instant::now() < t
        {
            return;
        }
        // A run towards the same roles, the same way, keeps the steps it finished.
        let same = run.as_ref().is_some_and(|r| {
            r.target == target && steps.iter().all(|s| r.steps.iter().any(|x| x.id == s.id()))
        });
        if !same {
            run = None;
        }
        let mut r = run.unwrap_or_else(|| RoleRun {
            target: target.clone(),
            state: "applying".into(),
            steps: steps
                .iter()
                .map(|s| RoleStep {
                    id: s.id().into(),
                    label: s.label().into(),
                    state: "pending".into(),
                    message: None,
                })
                .collect(),
            notes: Vec::new(),
            at: crate::launcher::now(),
        });
        r.state = "applying".into();
        if target.iter().any(|t| t == "display") && cfg!(windows) && way == DisplayWay::Node {
            r.notes = vec![WINDOWS_AUTOLOGON_NOTE.into()];
        }
        self.record_run(&r);
        tracing::info!(?applied, ?target, "acting on the machine's roles");
        let mut failed = false;
        for s in &steps {
            let i = r
                .steps
                .iter()
                .position(|x| x.id == s.id())
                .unwrap_or_else(|| {
                    r.steps.push(RoleStep {
                        id: s.id().into(),
                        label: s.label().into(),
                        state: "pending".into(),
                        message: None,
                    });
                    r.steps.len() - 1
                });
            if matches!(r.steps[i].state.as_str(), "done" | "skipped") {
                continue;
            }
            // A step tried again shows as under way, not with its last failure.
            if r.steps[i].state == "failed" {
                r.steps[i].state = "pending".into();
                r.steps[i].message = None;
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
                    // A role whose undo has begun is no longer made true: a later run (back
                    // to it, or on) plans from what the machine really has.
                    let undone = match s {
                        Step::DisplayOff | Step::NodeUninstall | Step::MosaicOff => Some("display"),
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
                    r.steps[i].state = "failed".into();
                    r.steps[i].message = Some(e);
                    failed = true;
                }
            }
            r.at = crate::launcher::now();
            self.record_run(&r);
            if failed {
                break;
            }
        }
        if failed {
            r.state = "failed".into();
            *lock(&self.roles_retry) = Some(Instant::now() + RETRY_AFTER);
        } else {
            r.state = "done".into();
            lock(&self.roles_file).applied = target.clone();
        }
        r.at = crate::launcher::now();
        self.record_run(&r);
    }

    /// The bundled IDN Node stays Vesper's to update ([`crate::idn_node`]): its marker put back
    /// when missing, and (Linux and Windows) the system's IDN Node service put back on the bundled
    /// `idn-node` when the Launcher installed it and another program replaced it, with a
    /// warning (the log, the diagnostics page).
    pub async fn idn_node_guard(self: &Arc<Self>) {
        use crate::idn_node::{self, Marker};
        let sys = self.config().system.clone();
        let dir = sys.idn_dir.clone();
        let marker = tokio::task::spawn_blocking(move || idn_node::ensure_marker(&dir))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        let warn = |w: String| {
            tracing::warn!("{w}");
            lock(&self.idn_guard).warning = Some((crate::launcher::now(), w));
        };
        match &marker {
            Ok(Marker::Restored(had)) => {
                warn(format!(
                    "the bundled IDN Node's {} {}: put back (Vesper updates this IDN Node, not the Site Manager)",
                    idn_node::MARKER,
                    match had {
                        Some(p) => format!("named {p}"),
                        None => "was missing".into(),
                    }
                ));
            }
            Ok(Marker::Kept) => {}
            Ok(Marker::NoNode) => {
                // No bundled Node (the package removed): nothing to show.
                let mut g = lock(&self.idn_guard);
                *g = crate::launcher::IdnGuard {
                    put_back: g.put_back,
                    ..Default::default()
                };
            }
            Err(e) => {
                // Said once (H04-3: also when it fails from the first check on), again when
                // the reason changes.
                let e = e.to_string();
                if lock(&self.idn_guard).marker_error.as_deref() != Some(e.as_str()) {
                    warn(format!(
                        "the bundled IDN Node's {} can't be written: {e}",
                        idn_node::MARKER
                    ));
                }
            }
        }
        {
            let mut g = lock(&self.idn_guard);
            g.node = !matches!(marker, Ok(Marker::NoNode));
            g.marker_error = marker.as_ref().err().map(|e| e.to_string());
        }
        let installed = lock(&self.roles_file).node_installed;
        let service = if installed {
            self.idn_node_service(&sys).await
        } else {
            None
        };
        // H04-4 / R3-4: flagged while the service runs another program, not after.
        lock(&self.idn_guard).replaced = service.as_ref().is_some_and(|s| !s.ours);
        let node = sys.idn_program("idn-node");
        let since = lock(&self.idn_guard).put_back.map(|t| t.elapsed());
        let action = |role_run| {
            idn_node::guard_action(
                installed,
                service.as_ref(),
                node.is_file(),
                since,
                GUARD_EVERY,
                role_run,
            )
        };
        if action(false) != idn_node::GuardAction::PutBack {
            return;
        }
        // Not while the roles are being made true (they install and remove the service); the
        // run's lock is held while the service is put back. Taken only when it would be put
        // back, so a role run is never kept waiting by an idle check.
        let busy = self.roles_busy.try_lock();
        if action(busy.is_err()) != idn_node::GuardAction::PutBack {
            return;
        }
        let Some(service) = service else {
            return;
        };
        let program = service.shown;
        lock(&self.idn_guard).put_back = Some(Instant::now());
        match run(&node, &["install"]).await {
            Ok(_) => {
                lock(&self.idn_guard).replaced = false;
                warn(format!(
                    "the IDN Node's service ran {program} instead of Vesper's bundled IDN Node (another IDN install replaced it): Vesper's was put back. Remove the other IDN Node {} from this display box; Vesper updates its IDN Node",
                    if cfg!(windows) {
                        "install (IDN Media)"
                    } else {
                        "package"
                    }
                ))
            }
            Err(e) => warn(format!(
                "the IDN Node's service runs {program} instead of Vesper's bundled IDN Node (another IDN install replaced it), and Vesper's couldn't be put back: {e}"
            )),
        }
    }

    /// The program the system's IDN Node service runs (`None`: no service, or it can't be
    /// read): Linux, its systemd unit's `ExecStart`; Windows, the service manager's image path
    /// of the service `idn-node`.
    async fn idn_node_service(
        &self,
        sys: &crate::config::SystemConfig,
    ) -> Option<crate::idn_node::ServiceProgram> {
        use crate::idn_node::{self, ServiceProgram};
        #[cfg(windows)]
        {
            let image = tokio::task::spawn_blocking(|| {
                idn_node::windows_service_image(idn_node::WINDOWS_SERVICE)
            })
            .await
            .ok()?;
            let image = match image {
                Ok(i) => i?,
                Err(e) => {
                    tracing::debug!("the IDN Node's service can't be read: {e}");
                    return None;
                }
            };
            let program = idn_node::windows_image_program(&image)?;
            Some(ServiceProgram {
                ours: idn_node::windows_is_ours(&program, &sys.idn_dir),
                shown: program,
            })
        }
        #[cfg(not(windows))]
        {
            let program = idn_node::service_program(&sys.idn_node_unit)?;
            Some(ServiceProgram {
                ours: idn_node::is_ours(&program, &sys.idn_dir),
                shown: program.display().to_string(),
            })
        }
    }

    /// The bundled IDN Node for the diagnostics page: who updates it, and the guard's last
    /// warning (`None`: no bundled Node here). Flagged while its marker can't be written or
    /// the Node's service runs another program (as of the last check), not for what was put
    /// right since (H04-4 / R3-4).
    pub fn idn_node_view(&self) -> Option<(String, bool)> {
        let g = lock(&self.idn_guard).clone();
        if !g.node {
            return None;
        }
        let mut text = match &g.marker_error {
            None => format!(
                "updates managed by Vesper, not the Site Manager ({})",
                UPDATED_BY
            ),
            Some(e) => format!("its updates marker can't be written ({e})"),
        };
        if g.replaced {
            text.push_str("; its service runs another IDN Node");
        }
        if let Some((at, w)) = &g.warning {
            text.push_str(&format!("; last: {at}: {w}"));
        }
        Some((text, g.marker_error.is_some() || g.replaced))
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
        let node = sys.idn_program("idn-node");
        let node_missing = || format!("{NO_NODE} ({} is missing)", node.display());
        match s {
            Step::ServerOn | Step::ServerOff => self.server_service(s == Step::ServerOn).await,
            Step::NodeInstall => {
                if !node.is_file() {
                    return Err(node_missing());
                }
                run(&node, &["install"]).await?;
                lock(&self.roles_file).node_installed = true;
                let f = lock(&self.roles_file).clone();
                self.save_roles(&f);
                Ok(None)
            }
            Step::NodeJoin => {
                if !node.is_file() {
                    return Err(node_missing());
                }
                let Some(site) = self.site() else {
                    return Err("join this machine to the site first (the setup's second step): its IDN Node then joins with a code from the site's server".into());
                };
                let channel = self.channel().ok_or("no site to join")?;
                let machine = self.machine_id().to_string();
                let code = tokio::task::spawn_blocking(move || channel.join_code(&machine))
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| format!("the site's server didn't make a join code: {e}"))?;
                let host =
                    url_host(&site.server).ok_or_else(|| format!("{} has no host", site.server))?;
                run(&node, &["set", &format!("server={host}")]).await?;
                // The code is a secret until it's used: never in what the step says.
                run_shown(&node, &["join", &code.code], "join ******").await?;
                Ok(Some(format!("joined through {}", site.server_name)))
            }
            Step::DisplayOn | Step::DisplayOff => {
                if !node.is_file() {
                    return if s == Step::DisplayOff {
                        Ok(Some("-the IDN Node isn't installed".into()))
                    } else {
                        Err(node_missing())
                    };
                }
                let on = if s == Step::DisplayOn { "on" } else { "off" };
                // Windows: the service in the signed-in session. Linux: headless from boot,
                // which needs both settings on (the IDN maintainers' answer of 2026-11-26, as
                // Mosaic sends them); off means both off.
                run(&node, &["set", &format!("apps-display={on}")]).await?;
                if !cfg!(windows) {
                    run(&node, &["set", &format!("apps-display-boot={on}")]).await?;
                }
                Ok(None)
            }
            Step::NodeUninstall => {
                if !node.is_file() {
                    return Ok(Some("-the IDN Node isn't installed".into()));
                }
                run(&node, &["uninstall"]).await?;
                lock(&self.roles_file).node_installed = false;
                let f = lock(&self.roles_file).clone();
                self.save_roles(&f);
                Ok(None)
            }
            Step::MosaicInstall => self.mosaic_install().await,
            Step::MosaicOn => {
                if cfg!(windows) {
                    return Err(WINDOWS_LATER.into());
                }
                self.start_mosaic().await?;
                self.hold(MOSAIC, false);
                Ok(None)
            }
            Step::MosaicJoin => self.mosaic_join().await,
            Step::MosaicOff => {
                if cfg!(windows) || !self.mosaic_installed().await {
                    self.set_mosaic(false);
                    return Ok(Some("-Vesper Mosaic Display isn't installed".into()));
                }
                run(&sys.systemctl, &["disable", "--now", MOSAIC_UNIT]).await?;
                self.set_mosaic(false);
                self.hold(MOSAIC, true);
                Ok(None)
            }
        }
    }

    /// How the display box role is made true here ([`display_way`]).
    fn display_way(&self) -> DisplayWay {
        let node = self.config().system.idn_program("idn-node").is_file();
        let f = lock(&self.roles_file);
        display_way(
            node,
            f.node_installed,
            f.applied.iter().any(|r| r == "display") && !f.mosaic,
            cfg!(windows),
        )
    }

    fn set_mosaic(&self, on: bool) {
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
        if cfg!(windows) || product != MOSAIC || self.role_runs(product) {
            return false;
        }
        let systemctl = self.config().system.systemctl.clone();
        // `is-active` exits 0 only for an active unit.
        run(&systemctl, &["is-active", "--quiet", MOSAIC_UNIT])
            .await
            .is_err()
    }

    /// [`Launcher::role_runs`]'s service enabled and started (after an install).
    pub(crate) async fn start_for_role(&self) -> Result<(), String> {
        if cfg!(windows) {
            return Ok(());
        }
        self.start_mosaic().await
    }

    /// Vesper Mosaic Display's service enabled and started with the Launcher's machine ID in
    /// its unit ([`Launcher::mosaic_machine_id`]). A service already running when that drop-in
    /// was written or changed (an admin started it, or the ID changed) read its machine ID at
    /// its start, and `enable --now` doesn't restart it: it is restarted, so the box reports
    /// the Launcher's ID and the site confirms the Launcher's claim (R10 X2-2).
    async fn start_mosaic(&self) -> Result<(), String> {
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
    async fn mosaic_installed(&self) -> bool {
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

    /// Vesper Mosaic Display installed, as "Add app" installs a product: the newest version
    /// for this machine in the site's channel, else on GitHub, verified, installed and health
    /// checked (its service is started for that: [`Launcher::role_runs`]).
    async fn mosaic_install(self: &Arc<Self>) -> Result<Option<String>, String> {
        if cfg!(windows) {
            return Err(WINDOWS_LATER.into());
        }
        // From now on the service is the role's: started after the install, stopped when the
        // role goes (also when this run stops partway).
        // (The machine ID goes into the unit before the service first starts:
        // [`Launcher::start_for_role`].)
        self.set_mosaic(true);
        if self.mosaic_installed().await {
            let v = self.installed(MOSAIC).version;
            return Ok(Some(match v {
                Some(v) => format!("-already installed ({v})"),
                None => "-already installed".into(),
            }));
        }
        let l = self.clone();
        let (version, from) = tokio::task::spawn_blocking(move || l.newest_mosaic())
            .await
            .map_err(|e| e.to_string())??;
        let action = protocol::LauncherAction::Install {
            product: MOSAIC.into(),
            version: version.clone(),
        };
        match crate::channel::run_action(self, &action).await {
            Ok(o) if o.result == protocol::UpdateResult::Installed => {
                Ok(Some(format!("{} installed from {from}", o.to)))
            }
            Ok(o) => Err(format!(
                "Vesper Mosaic Display {version} wasn't installed: {}",
                o.message
            )),
            Err(e) => Err(format!(
                "Vesper Mosaic Display {version} wasn't installed: {e}"
            )),
        }
    }

    /// The newest Vesper Mosaic Display for this machine, and where it is: the site's update
    /// channel, else GitHub (blocking).
    fn newest_mosaic(&self) -> Result<(String, &'static str), String> {
        let mut why = Vec::new();
        match self.channel() {
            Some(c) => match c.packages() {
                Ok(pkgs) => {
                    let best = pkgs
                        .iter()
                        .filter(|p| p.product == MOSAIC && p.platform == self.platform())
                        .max_by(|a, b| {
                            vesper_releases::package::compare_versions(&a.version, &b.version)
                        });
                    if let Some(p) = best {
                        return Ok((p.version.clone(), "the site's update channel"));
                    }
                    why.push("the site's update channel has none".to_string());
                }
                Err(e) => why.push(format!("the site's update channel: {e}")),
            },
            None => why.push("no site's update channel".into()),
        }
        let cfg = &self.config().github;
        if cfg.enabled {
            let found = self
                .github_releases()
                .map_err(|e| e.to_string())
                .and_then(|(gh, rs)| {
                    gh.latest(&rs, MOSAIC, self.platform(), cfg.channel)
                        .map_err(|e| e.to_string())
                });
            match found {
                Ok(Some(c)) => return Ok((c.version, "GitHub")),
                Ok(None) => why.push("GitHub has none".into()),
                Err(e) => why.push(format!("GitHub: {e}")),
            }
        } else {
            why.push("checking GitHub is off".into());
        }
        Err(format!(
            "no Vesper Mosaic Display package for {} was found ({}): add one to the site's update channel (Site ▸ Updates), then the role is tried again",
            self.platform(),
            why.join("; ")
        ))
    }

    /// The box joined to the site: a join code from the site's server for this machine,
    /// handed to the Node the box's service hosts (`vesper-mosaic-display --idn-node
    /// client-only join CODE --site HOST`, the site this Launcher is in; tried again while that
    /// Node starts, not when the service is another IDN Node's client), then done once the box
    /// reports a fingerprint in the site; within [`SystemConfig::mosaic_join_wait_secs`], else
    /// a clear error. A box already in a site is left as it is.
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
        if let Some(fp) = probe().await.and_then(|b| b.fingerprint) {
            return Ok(Some(format!("-already in the site (fingerprint {fp})")));
        }
        let Some(site) = self.site() else {
            return Err("join this machine to the site first (the setup's second step): the display box then joins with a code from the site's server".into());
        };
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
        // default port, as the IDN Node role's `server=` is set): not left to the box's own
        // address or a site search, which finds none, or several sites (R10 B1-3).
        let host = url_host(&site.server).ok_or_else(|| format!("{} has no host", site.server))?;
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
            if let Some(fp) = probe().await.and_then(|b| b.fingerprint) {
                return Ok(Some(format!(
                    "joined through {} (fingerprint {fp})",
                    site.server_name
                )));
            }
            if Instant::now() >= until {
                return Err(format!(
                    "the box took the site's code ({}), but it isn't in the site after {} s: if the site asks for approval, approve it in Site ▸ Devices; the role is tried again with a new code",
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

    fn v(r: &[&str]) -> Vec<String> {
        r.iter().map(|s| s.to_string()).collect()
    }

    fn node(node_installed: bool) -> DisplayState {
        DisplayState {
            node_installed,
            mosaic: false,
            way: DisplayWay::Node,
        }
    }

    fn mosaic(on: bool) -> DisplayState {
        DisplayState {
            node_installed: false,
            mosaic: on,
            way: DisplayWay::Mosaic,
        }
    }

    /// A box with an earlier release's IDN Node keeps the old steps.
    #[test]
    fn plans_make_roles_true_and_undo_what_goes() {
        use Step::*;
        assert_eq!(
            plan(&[], &v(&["presentation"]), node(false)),
            vec![ServerOn]
        );
        assert_eq!(
            plan(&[], &v(&["display"]), node(false)),
            vec![ServerOff, NodeInstall, NodeJoin, DisplayOn]
        );
        assert_eq!(
            plan(&v(&["presentation"]), &v(&["display"]), node(false)),
            vec![ServerOff, NodeInstall, NodeJoin, DisplayOn]
        );
        assert_eq!(
            plan(&v(&["display"]), &v(&["presentation"]), node(true)),
            vec![DisplayOff, NodeUninstall, ServerOn]
        );
        assert_eq!(
            plan(&v(&["display"]), &v(&["presentation"]), node(false)),
            vec![DisplayOff, ServerOn]
        );
        assert_eq!(
            plan(&v(&["presentation"]), &[], node(false)),
            vec![ServerOff]
        );
        assert!(plan(&v(&["display"]), &v(&["display"]), node(true)).is_empty());
        // A Node service left from a run that stopped partway goes with the role.
        assert_eq!(plan(&[], &[], node(true)), vec![DisplayOff, NodeUninstall]);
        assert_eq!(
            plan(&[], &v(&["presentation"]), node(true)),
            vec![DisplayOff, NodeUninstall, ServerOn]
        );
        assert_eq!(acted(&v(&["mixer", "display"])), v(&["display"]));
    }

    /// Every other display box gets Vesper Mosaic Display: installed, started, then joined;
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
        // A box migrated half-way (both): both undone.
        let both = DisplayState {
            node_installed: true,
            mosaic: true,
            way: DisplayWay::Mosaic,
        };
        assert_eq!(
            plan(&v(&["display"]), &[], both),
            vec![MosaicOff, DisplayOff, NodeUninstall]
        );
        let windows = DisplayState {
            node_installed: false,
            mosaic: false,
            way: DisplayWay::Unavailable,
        };
        assert_eq!(
            plan(&v(&["presentation"]), &v(&["display"]), windows),
            vec![MosaicInstall]
        );
        assert_eq!(plan(&[], &v(&["display"]), windows), vec![MosaicInstall]);
    }

    /// The old Node steps only on a box an earlier Launcher set up with that Node; a leftover
    /// `idn-node` alone (the 0.1.x Launcher's Recommends) gets Vesper Mosaic Display.
    #[test]
    fn only_boxes_set_up_with_the_old_node_keep_it() {
        assert_eq!(display_way(true, false, false, false), DisplayWay::Mosaic);
        // Windows has nothing else: any Node still there.
        assert_eq!(display_way(true, false, false, true), DisplayWay::Node);
        assert_eq!(display_way(true, true, false, false), DisplayWay::Node);
        assert_eq!(display_way(true, false, true, false), DisplayWay::Node);
        assert_eq!(display_way(true, true, true, true), DisplayWay::Node);
        // The Node gone: Vesper Mosaic Display (the run is planned again with it).
        assert_eq!(display_way(false, true, true, false), DisplayWay::Mosaic);
        assert_eq!(
            display_way(false, false, false, true),
            DisplayWay::Unavailable
        );
    }

    /// A `daemon-reload` that failed after the drop-in was written is done again at the next
    /// call, although the file is already right; then no more (R9 A3-4).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_reload_after_the_drop_in_is_done_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (calls, fail) = (root.join("calls"), root.join("fail"));
        let systemctl = root.join("systemctl");
        std::fs::write(
            &systemctl,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}'\n[ -e '{}' ] && exit 1\nexit 0\n",
                calls.display(),
                fail.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&systemctl, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    }
}

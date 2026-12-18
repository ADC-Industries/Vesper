//! The Launcher's own update (`docs/LAUNCHER-PLAN.md`, round 3). The Launcher can't wait for
//! its own new version while the installer replaces and restarts it, so a **helper** does: a
//! copy of the running Launcher (`self-update/vesper-launcher-update`, so nothing that stops
//! `vesper-launcher` stops it), started outside the Launcher's service (Linux: a transient
//! systemd unit, `systemd-run`; Windows: a one-time scheduled task as SYSTEM, "Vesper Launcher
//! Update"). The helper:
//!
//! 1. installs the new package (`apt-get install --no-install-recommends ./<pkg>.deb`: the
//!    tray's desktop libraries stay out of a headless machine; or the setup `/S`, which ends
//!    the Launcher's task);
//! 2. restarts the Launcher (`systemctl restart vesper-launcher`; Windows: runs its task);
//! 3. waits for the Launcher's health check (`GET /launcher/v1/version` answering the new
//!    version) for the health timeout;
//! 4. healthy: records `installed`; otherwise installs the kept previous package again,
//!    restarts it, and records `rolledBack` (or `failed`, with why).
//!
//! The outcome is written to `self-update/result.json`; the Launcher that starts (new or old)
//! finds its update marked under way in the manifest and records the outcome from there
//! ([`finish`]). The helper writes `self-update/started` first and logs to
//! `self-update/helper.log`. The Launcher that started it shows its own product `updating`
//! until it is restarted; a helper that never starts (within [`HELPER_START`]) or doesn't
//! restart it in time is recorded as a failed update with why ([`verdict`]), so it never
//! looks as if nothing happened, and the update can be started again.
//!
//! On Windows the helper's task is made from a task definition (XML) that lets it start and
//! keep running on battery and without a time limit, as every other Vesper task (a task
//! `schtasks /Create` makes by itself starts only on AC power, and `schtasks /Run` then
//! "attempts" it and says it succeeded), and it is run with `/I` (whatever its conditions).

use crate::config::{Config, InstallKind, ProductConfig};
use crate::launcher::Launcher;
use protocol::UpdateResult;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The helper's scheduled task on Windows.
pub const WINDOWS_TASK: &str = "Vesper Launcher Update";

/// What the helper is asked to do (`self-update/request.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    /// The Launcher's configuration file.
    pub config: PathBuf,
    /// The Launcher's product ID.
    pub product: String,
    /// The version installed now.
    pub from: Option<String>,
    /// The version to install.
    pub to: String,
    /// Its checked package.
    pub package: PathBuf,
    /// The package to go back to `from` with, if there is one.
    pub back: Option<PathBuf>,
}

/// What the helper did (`self-update/result.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// The version it installed.
    pub to: String,
    /// Its result so far.
    pub result: UpdateResult,
    /// Why it went back, or failed.
    pub message: String,
    /// It finished (the Launcher it left is healthy, or nothing more can be done).
    pub done: bool,
    /// When (RFC 3339).
    pub at: String,
}

/// The helper's folder in the state folder.
pub fn dir(state: &Path) -> PathBuf {
    state.join("self-update")
}

fn result_path(state: &Path) -> PathBuf {
    dir(state).join("result.json")
}

fn started_path(state: &Path) -> PathBuf {
    dir(state).join("started")
}

/// The helper's log (`self-update/helper.log`).
pub fn log_path(state: &Path) -> PathBuf {
    dir(state).join("helper.log")
}

/// How long a started helper may take to say it runs.
pub const HELPER_START: Duration = Duration::from_secs(120);

/// Whether the helper for the update to `to` started (its `started` marker names `to`).
pub fn helper_started(state: &Path, to: &str) -> bool {
    std::fs::read_to_string(started_path(state)).is_ok_and(|t| t.lines().next() == Some(to))
}

/// How long the Launcher waits for its helper: `(to start, to restart it)`: the install (dpkg's
/// lock waited for), the restart and the health check, and going back the same way.
pub fn limits(cfg: &Config) -> (Duration, Duration) {
    let health = cfg.health_timeout_secs.max(1);
    let whole = cfg.dpkg.lock_timeout_secs + 2 * health + 10 * 60;
    (HELPER_START, Duration::from_secs(whole))
}

/// The Launcher's own update to `to`, under way for `elapsed`, seen from the Launcher that
/// started it (still running: the helper hasn't restarted it): `None` while the helper may
/// still do it, else what is recorded: the helper's own outcome when it finished without
/// restarting the Launcher, or `failed` when it never started (`started`: its marker) within
/// `limits.0` or didn't finish within `limits.1`.
pub fn verdict(
    elapsed: Duration,
    started: bool,
    outcome: Option<&Outcome>,
    to: &str,
    (start_limit, whole_limit): (Duration, Duration),
) -> Option<(UpdateResult, String)> {
    if let Some(o) = outcome.filter(|o| o.done && o.to == to) {
        return Some(match o.result {
            // (Installed, and this Launcher still runs: it wasn't restarted into it.)
            UpdateResult::Installed => (
                UpdateResult::Failed,
                format!(
                    "{to} was installed, but the Launcher wasn't restarted into it: restart the computer, or the Launcher's service"
                ),
            ),
            r => (r, o.message.clone()),
        });
    }
    if !started && elapsed >= start_limit {
        let how = if cfg!(windows) {
            format!(
                "Windows didn't run its scheduled task \"{WINDOWS_TASK}\" (Task Scheduler shows why)"
            )
        } else {
            "systemd-run didn't start it (the Launcher's log may say why)".to_string()
        };
        return Some((
            UpdateResult::Failed,
            format!("the update to {to} didn't start, so nothing changed: {how}. Try again."),
        ));
    }
    if started && elapsed >= whole_limit {
        return Some((
            UpdateResult::Failed,
            format!(
                "the update to {to} didn't finish in {} minutes: see self-update/helper.log in the Launcher's folder. Try again.",
                whole_limit.as_secs() / 60
            ),
        ));
    }
    None
}

/// The helper's last outcome, if any.
pub fn read_outcome(state: &Path) -> Option<Outcome> {
    crate::setup::read(&result_path(state)).ok().flatten()
}

fn write_outcome(state: &Path, o: &Outcome) {
    if let Err(e) = crate::setup::write(&result_path(state), o, false) {
        tracing::error!("can't write the self-update's outcome: {e}");
    }
}

/// Starts the helper for `req` (the Launcher keeps running until the helper restarts it).
pub fn spawn(cfg: &Config, req: &Request) -> Result<(), String> {
    let d = dir(&cfg.state_dir);
    std::fs::create_dir_all(&d).map_err(|e| format!("can't make {}: {e}", d.display()))?;
    let _ = std::fs::remove_file(result_path(&cfg.state_dir));
    let _ = std::fs::remove_file(started_path(&cfg.state_dir));
    // Linux: the running program itself, even when an upgrade by hand already replaced its file.
    let exe = if cfg!(target_os = "linux") && Path::new("/proc/self/exe").exists() {
        PathBuf::from("/proc/self/exe")
    } else {
        std::env::current_exe().map_err(|e| format!("the Launcher's program: {e}"))?
    };
    let helper = d.join(format!(
        "vesper-launcher-update{}",
        std::env::consts::EXE_SUFFIX
    ));
    let tmp = d.join(".helper");
    std::fs::copy(&exe, &tmp).map_err(|e| format!("can't copy the Launcher: {e}"))?;
    std::fs::rename(&tmp, &helper).map_err(|e| format!("can't copy the Launcher: {e}"))?;
    let req_path = d.join("request.json");
    crate::setup::write(&req_path, req, false)
        .map_err(|e| format!("can't write {}: {e}", req_path.display()))?;
    start_helper(cfg, &helper, &req_path)
}

/// The helper's scheduled task (Windows), as Task Scheduler's XML: run as SYSTEM with the
/// highest rights, by hand only (no trigger), on battery too and never stopped for it, no time
/// limit, one at a time. (`schtasks /Create /TR` alone makes a task that starts only on AC
/// power: on a laptop on battery the Launcher's update never started.)
pub fn windows_task_xml(helper: &Path, req: &Path) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let args = format!("self-update --request \"{}\"", req.display());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Vesper Launcher: installs the Launcher's own update and restarts it</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{}</Command>
      <Arguments>{}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        esc(&helper.display().to_string()),
        esc(&args)
    )
}

/// `schtasks` arguments that make the helper's task from its XML file (`xml`) and run it now,
/// whatever its conditions (`/I`).
pub fn windows_task_commands(xml: &Path) -> [Vec<String>; 2] {
    let s = |v: &str| v.to_string();
    [
        vec![
            s("/Create"),
            s("/F"),
            s("/TN"),
            s(WINDOWS_TASK),
            s("/XML"),
            xml.display().to_string(),
        ],
        vec![s("/Run"), s("/I"), s("/TN"), s(WINDOWS_TASK)],
    ]
}

/// UTF-16 (little-endian, with its byte-order mark), as Task Scheduler reads a task's XML.
pub fn utf16_le(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[cfg(windows)]
fn start_helper(cfg: &Config, helper: &Path, req: &Path) -> Result<(), String> {
    let run = |args: &[String]| {
        std::process::Command::new(&cfg.system.schtasks)
            .args(args)
            .output()
            .map_err(|e| format!("schtasks didn't start: {e}"))
            .and_then(|o| {
                if o.status.success() {
                    Ok(())
                } else {
                    Err(format!(
                        "schtasks failed: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    ))
                }
            })
    };
    let xml = dir(&cfg.state_dir).join("task.xml");
    std::fs::write(&xml, utf16_le(&windows_task_xml(helper, req)))
        .map_err(|e| format!("can't write {}: {e}", xml.display()))?;
    let [create, start] = windows_task_commands(&xml);
    run(&create)?;
    run(&start)
}

#[cfg(not(windows))]
fn start_helper(_cfg: &Config, helper: &Path, req: &Path) -> Result<(), String> {
    let mut cmd = if Path::new("/run/systemd/system").is_dir() {
        // Its own transient unit: a restart or stop of vesper-launcher.service doesn't reach it.
        let unit = format!(
            "vesper-launcher-update-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        );
        let mut c = std::process::Command::new("systemd-run");
        c.args([
            "--unit",
            &unit,
            "--collect",
            "--quiet",
            "--service-type=exec",
        ])
        .arg(helper);
        c
    } else {
        // No systemd (a container, a dev machine): a process of its own group.
        let mut c = std::process::Command::new(helper);
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        c
    };
    cmd.arg("self-update")
        .arg("--request")
        .arg(req)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("the self-update helper didn't start: {e}"))?;
    // systemd-run returns once the unit runs; a direct helper is left running.
    if Path::new("/run/systemd/system").is_dir() {
        let s = child.wait().map_err(|e| e.to_string())?;
        if !s.success() {
            return Err(format!("systemd-run failed ({s})"));
        }
    } else {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

/// Restarts the Launcher after its package was installed (the helper, blocking).
fn restart(cfg: &Config, p: &ProductConfig) -> Result<(), String> {
    let (program, args): (&Path, Vec<String>) = match &p.install {
        InstallKind::Deb { units } => {
            let unit = units
                .first()
                .cloned()
                .unwrap_or_else(|| "vesper-launcher.service".into());
            (&cfg.system.systemctl, vec!["restart".into(), unit])
        }
        InstallKind::Nsis { task, .. } => {
            let task = task.clone().unwrap_or_else(|| "Vesper Launcher".into());
            // The installer ended and started the task again; running it again is harmless
            // (it is already running then) and starts it if the installer didn't.
            let _ = std::process::Command::new(&cfg.system.schtasks)
                .args(["/Run", "/I", "/TN", &task])
                .output();
            return Ok(());
        }
        InstallKind::Dir { .. } => return Ok(()),
    };
    let o = std::process::Command::new(program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("{} didn't start: {e}", program.display()))?;
    if o.status.success() {
        Ok(())
    } else {
        Err(format!(
            "restarting the Launcher failed ({}): {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        ))
    }
}

/// The helper (`vesper-launcher self-update --request FILE`, blocking): installs, restarts,
/// checks, and goes back when the new Launcher isn't healthy. Returns the outcome it wrote.
pub fn run_helper(request: &Path) -> anyhow::Result<Outcome> {
    let req: Request = crate::setup::read(request)?
        .ok_or_else(|| anyhow::anyhow!("{} is missing", request.display()))?;
    let cfg = Config::load(&req.config)?;
    let p = cfg
        .products
        .iter()
        .find(|p| p.product == req.product)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no product {} in the configuration", req.product))?;
    let state = cfg.state_dir.clone();
    // Said first: the Launcher waiting for it knows it runs.
    if let Err(e) = std::fs::write(
        started_path(&state),
        format!("{}\n{}\n", req.to, crate::launcher::now()),
    ) {
        tracing::warn!("can't write {}: {e}", started_path(&state).display());
    }
    tracing::info!(
        "the Launcher's update {} → {}: installing",
        req.from.as_deref().unwrap_or("?"),
        req.to
    );
    let timeout = Duration::from_secs(cfg.health_timeout_secs);
    let outcome = |result, message: String, done| Outcome {
        to: req.to.clone(),
        result,
        message,
        done,
        at: crate::launcher::now(),
    };
    let tried =
        crate::install::run_system_installer(&p.install, &req.package, &[], &cfg.dpkg, false)
            .and_then(|()| restart(&cfg, &p))
            .and_then(|()| crate::health::wait_healthy(&p.health_url, &req.to, timeout));
    let why = match tried {
        Ok(()) => {
            let o = outcome(UpdateResult::Installed, String::new(), true);
            write_outcome(&state, &o);
            return Ok(o);
        }
        Err(why) => why,
    };
    tracing::warn!("the Launcher's update to {}: {why}", req.to);
    let (Some(from), Some(back)) = (req.from.clone(), req.back.clone()) else {
        // Nothing to go back to: whatever runs now stays.
        let _ = restart(&cfg, &p);
        let o = outcome(
            UpdateResult::Failed,
            format!("{why}; there is no kept package of the version before to go back to"),
            true,
        );
        write_outcome(&state, &o);
        return Ok(o);
    };
    // Said before the old Launcher starts, so it finds why.
    write_outcome(
        &state,
        &outcome(
            UpdateResult::RolledBack,
            format!("{why}; going back to {from}"),
            false,
        ),
    );
    let back = crate::install::run_system_installer(&p.install, &back, &[], &cfg.dpkg, false)
        .and_then(|()| restart(&cfg, &p))
        .and_then(|()| crate::health::wait_healthy(&p.health_url, &from, timeout));
    let o = match back {
        Ok(()) => outcome(
            UpdateResult::RolledBack,
            format!("{why}; {from} is back"),
            true,
        ),
        Err(e) => outcome(
            UpdateResult::Failed,
            format!("{why}; going back to {from} failed too: {e}"),
            true,
        ),
    };
    write_outcome(&state, &o);
    Ok(o)
}

/// At the Launcher's start, its own update found under way (`from` → `to`): waits for the
/// helper's last word (at most the health timeout and a minute), then says what happened.
/// `(result, message, the version running now)`.
pub async fn finish(l: &Launcher, to: &str) -> (UpdateResult, String) {
    let state = l.config().state_dir.clone();
    let deadline = Instant::now() + Duration::from_secs(l.config().health_timeout_secs.max(1) + 60);
    let mut last = None;
    while Instant::now() < deadline {
        last = read_outcome(&state);
        if last.as_ref().is_some_and(|o| o.done && o.to == to) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let running_new = crate::health::same_version(crate::VERSION, to);
    match last.filter(|o| o.to == to) {
        Some(o) if o.result == UpdateResult::Installed && running_new => {
            (UpdateResult::Installed, String::new())
        }
        Some(o) if o.result != UpdateResult::Installed => (o.result, o.message),
        _ if running_new => (UpdateResult::Installed, String::new()),
        _ => (
            UpdateResult::Failed,
            format!(
                "the Launcher's update to {to} didn't finish (its helper stopped): {} is running",
                crate::VERSION
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's laptop (Launcher 0.5.6 → 0.5.7 from Oriel): the helper's task was made with
    /// `schtasks /Create /SC ONCE … /TR`, which starts only on AC power, and run with a plain
    /// `/Run`, which on battery "attempts" it and succeeds without starting it. The task is
    /// now made from XML that allows battery and no time limit, and run with `/I`.
    #[test]
    fn the_windows_helper_task_runs_on_battery_and_at_once() {
        let helper =
            Path::new(r"C:\ProgramData\Vesper Launcher\self-update\vesper-launcher-update.exe");
        let req = Path::new(r"C:\ProgramData\Vesper Launcher\self-update\request.json");
        let xml = windows_task_xml(helper, req);
        for want in [
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<UserId>S-1-5-18</UserId>",
            "<RunLevel>HighestAvailable</RunLevel>",
            r"<Command>C:\ProgramData\Vesper Launcher\self-update\vesper-launcher-update.exe</Command>",
            r"<Arguments>self-update --request &quot;C:\ProgramData\Vesper Launcher\self-update\request.json&quot;</Arguments>",
        ] {
            assert!(xml.contains(want), "{want} missing in\n{xml}");
        }
        let [create, run] = windows_task_commands(Path::new(r"C:\x\task.xml"));
        assert_eq!(
            create,
            [
                "/Create",
                "/F",
                "/TN",
                WINDOWS_TASK,
                "/XML",
                r"C:\x\task.xml"
            ]
        );
        assert_eq!(run, ["/Run", "/I", "/TN", WINDOWS_TASK]);
        // UTF-16 with its byte-order mark, as the XML says.
        let b = utf16_le("<T");
        assert_eq!(b, [0xFF, 0xFE, b'<', 0, b'T', 0]);
    }

    #[test]
    fn a_helper_that_never_starts_or_never_finishes_is_said_in_time() {
        let limits = (Duration::from_secs(120), Duration::from_secs(1800));
        let min = |m: u64| Duration::from_secs(m * 60);
        // Still in time: nothing to say.
        assert_eq!(verdict(min(1), false, None, "0.5.7", limits), None);
        assert_eq!(verdict(min(20), true, None, "0.5.7", limits), None);
        // Never started: failed, nothing changed, try again.
        let (r, m) = verdict(min(3), false, None, "0.5.7", limits).unwrap();
        assert_eq!(r, UpdateResult::Failed);
        assert!(m.contains("didn't start, so nothing changed"), "{m}");
        // Started, never done.
        let (r, m) = verdict(min(31), true, None, "0.5.7", limits).unwrap();
        assert_eq!(r, UpdateResult::Failed);
        assert!(m.contains("helper.log"), "{m}");
        // The helper's own word, when it finished without restarting this Launcher.
        let o = |result, done, to: &str| Outcome {
            to: to.into(),
            result,
            message: "the installer failed (exit 2); 0.5.6 is back".into(),
            done,
            at: "2026-12-17T10:00:00Z".into(),
        };
        let back = o(UpdateResult::RolledBack, true, "0.5.7");
        assert_eq!(
            verdict(Duration::ZERO, true, Some(&back), "0.5.7", limits),
            Some((UpdateResult::RolledBack, back.message.clone()))
        );
        // Not finished yet, or another update's: waited for.
        let going = o(UpdateResult::RolledBack, false, "0.5.7");
        assert_eq!(verdict(min(1), true, Some(&going), "0.5.7", limits), None);
        let other = o(UpdateResult::Failed, true, "0.5.5");
        assert_eq!(verdict(min(1), true, Some(&other), "0.5.7", limits), None);
        let (r, _) = verdict(
            min(1),
            true,
            Some(&o(UpdateResult::Installed, true, "0.5.7")),
            "0.5.7",
            limits,
        )
        .unwrap();
        assert_eq!(r, UpdateResult::Failed);
    }
}

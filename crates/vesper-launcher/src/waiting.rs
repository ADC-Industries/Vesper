//! An app's update that waits until the app is closed (Windows).
//!
//! An app (Vesper Oriel, Vesper Transept, Vesper Cantor | Live) runs in the person's session;
//! the Launcher runs its silent installer as SYSTEM. Tauri's installer can't replace the program
//! of an app that is open: it asks Windows' Restart Manager to end it, which can't end a program
//! of another session, and the installer gives up ("… is running! Please close it first"). So
//! before an app's installer runs, the Launcher looks whether the app is open ([`probe`]):
//!
//! - not open: the update runs as before;
//! - open in a session where the tray app runs (someone to ask): the update waits
//!   ([`protocol::ProductState::NeedsClose`]) and the PC asks "Vesper Oriel is open. Close it
//!   and update now?" — Oriel itself when it is the app ([`protocol::WaitingAnswer::Asking`]),
//!   else the tray's window. "Close and update" closes the app properly (the tray asks it to
//!   close; Oriel closes itself), ends what is left after [`CLOSE_GRACE`], installs and opens it
//!   again; "Later" leaves it waiting, not asked again until the update is started again.
//!   Closing the app by hand lets the update go on;
//! - open with nobody to ask (no tray app in its session: nobody signed in, a session left
//!   behind): its programs are ended and the update runs.
//!
//! [`step`] decides, from the waiting update and what [`probe`] found, at every check.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// How long an app asked to close ("Close and update") may take before its programs are ended.
pub const CLOSE_GRACE: Duration = Duration::from_secs(20);

/// How long an app's "I'm asking" ([`protocol::WaitingAnswer::Asking`]) counts: it says it
/// again every few seconds while it shows the question.
pub const ASKING_FOR: Duration = Duration::from_secs(15);

/// The tray app's program (Windows): a session with it has someone to ask.
pub const TRAY_EXE: &str = "vesper-launcher-tray.exe";

/// A waiting update as the manifest keeps it ([`crate::launcher::Installed::waiting`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    /// The version waiting.
    pub to: String,
    /// Since when (RFC 3339).
    pub since: String,
    /// "Later": not asked again until the update is started again.
    #[serde(default)]
    pub later: bool,
    /// "Close and update" was chosen then (RFC 3339): its programs are ended after
    /// [`CLOSE_GRACE`] when it is still open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closing_since: Option<String>,
    /// Open the app again once updated ("Close and update": closed for the update, not by the
    /// person).
    #[serde(default)]
    pub reopen: bool,
}

impl Waiting {
    /// An update to `to` waiting from `now`.
    pub fn new(to: &str, now: DateTime<Utc>) -> Self {
        Self {
            to: to.to_string(),
            since: stamp(now),
            later: false,
            closing_since: None,
            reopen: false,
        }
    }
}

/// Whether an app is open on the PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// Not open (or not known: off Windows, the installer copes).
    No,
    /// Open in a session where the tray app runs: someone to ask.
    InSession,
    /// Open with nobody to ask (no tray app in its session).
    NobodyToAsk,
}

/// What a waiting update does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Keep waiting.
    Wait,
    /// The app is closed: install.
    Install,
    /// End what is left of the app, then install.
    EndThenInstall,
}

/// What a waiting update `w` does next, the app being `open`, at `now`.
pub fn step(w: &Waiting, open: Open, now: DateTime<Utc>) -> Step {
    match open {
        Open::No => Step::Install,
        Open::NobodyToAsk => Step::EndThenInstall,
        Open::InSession => match w.closing_since.as_deref().and_then(parse) {
            Some(t) if elapsed(t, now) >= CLOSE_GRACE => Step::EndThenInstall,
            _ => Step::Wait,
        },
    }
}

/// The waiting update as reports and the window show it; `asked`: how long ago the app last
/// said it asks itself (kept in memory only: it says so every few seconds).
pub fn view(w: &Waiting, asked: Option<Duration>) -> protocol::WaitingUpdate {
    protocol::WaitingUpdate {
        to: w.to.clone(),
        since: w.since.clone(),
        later: w.later,
        closing: w.closing_since.is_some(),
        asking: !w.later && w.closing_since.is_none() && asked.is_some_and(|a| a < ASKING_FOR),
    }
}

/// `w` after the person's (or the app's) `answer` at `now` (`Asking` changes nothing kept: see
/// [`view`]).
pub fn answer(w: &Waiting, answer: protocol::WaitingAnswer, now: DateTime<Utc>) -> Waiting {
    use protocol::WaitingAnswer as A;
    let mut w = w.clone();
    match answer {
        A::Asking => {}
        A::CloseAndUpdate => {
            w.later = false;
            w.reopen = true;
            if w.closing_since.is_none() {
                w.closing_since = Some(stamp(now));
            }
        }
        A::Later => {
            w.later = true;
            w.reopen = false;
            w.closing_since = None;
        }
    }
    w
}

/// `w` when its update is started again (the window's or the site's Update): asked again.
pub fn again(w: &Waiting) -> Waiting {
    Waiting {
        later: false,
        ..w.clone()
    }
}

/// The words for a waiting update: "Vesper Oriel is open on FRONT-PC. Close it to update."
pub fn words(name: &str, machine: &str) -> String {
    format!(
        "{} is open on {machine}. Close it to update.",
        full_name(name)
    )
}

/// A product's name as the prompts say it ("Vesper Oriel"; names without "Vesper" get it).
pub fn full_name(name: &str) -> String {
    if name.starts_with("Vesper") {
        name.to_string()
    } else {
        format!("Vesper {name}")
    }
}

/// A running program: its process, session and program file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    /// Its process ID.
    pub pid: u32,
    /// Its Windows session (0: services).
    pub session: u32,
    /// Its program file.
    pub path: String,
}

/// The PowerShell command listing the running programs (Windows): `pid<TAB>session<TAB>path`
/// per line, those with a program file.
pub const LIST_COMMAND: &str = "Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | \
     Where-Object { $_.ExecutablePath } | \
     ForEach-Object { \"$($_.ProcessId)`t$($_.SessionId)`t$($_.ExecutablePath)\" }";

/// The processes [`LIST_COMMAND`] printed (lines it can't read are left out).
pub fn parse_processes(out: &str) -> Vec<Process> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.trim_end_matches('\r').splitn(3, '\t');
            let pid = f.next()?.trim().parse().ok()?;
            let session = f.next()?.trim().parse().ok()?;
            let path = f.next()?.trim().to_string();
            (!path.is_empty()).then_some(Process { pid, session, path })
        })
        .collect()
}

/// Whether a program under `folder` is open among `procs`, and whether its session has the
/// tray app (`tray`, the tray's program name) to ask. Matched by the program's path under the
/// folder, with its `\`, as [`crate::install::end_programs_command`] does.
pub fn open_in(procs: &[Process], folder: &Path, tray: &str) -> Open {
    let prefix = format!(
        "{}\\",
        folder.to_string_lossy().trim_end_matches(['\\', '/'])
    )
    .to_lowercase();
    let app: Vec<u32> = procs
        .iter()
        .filter(|p| p.path.to_lowercase().starts_with(&prefix))
        .map(|p| p.session)
        .collect();
    if app.is_empty() {
        return Open::No;
    }
    let tray = tray.to_lowercase();
    let asked = procs.iter().any(|p| {
        app.contains(&p.session)
            && p.path
                .rsplit(['\\', '/'])
                .next()
                .is_some_and(|n| n.to_lowercase() == tray)
    });
    if asked {
        Open::InSession
    } else {
        Open::NobodyToAsk
    }
}

/// Whether each app is open on this PC, by product, from its program (`(product, program)`):
/// one listing of the running programs for all of them (blocking). Windows only: elsewhere
/// [`Open::No`] (a `.deb` installs under an open app). When the programs can't be listed,
/// [`Open::No`] too: the installer then says what it says, as before.
pub fn probe(apps: &[(String, std::path::PathBuf)]) -> std::collections::BTreeMap<String, Open> {
    let none = || apps.iter().map(|(p, _)| (p.clone(), Open::No)).collect();
    if !cfg!(windows) || apps.is_empty() {
        return none();
    }
    let mut c = std::process::Command::new("powershell");
    c.args(["-NoProfile", "-NonInteractive", "-Command", LIST_COMMAND]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW.
        c.creation_flags(0x0800_0000);
    }
    let procs = match c.output() {
        Ok(o) if o.status.success() => parse_processes(&String::from_utf8_lossy(&o.stdout)),
        Ok(o) => {
            tracing::warn!(
                "can't list the running programs ({}): {}",
                o.status,
                String::from_utf8_lossy(&o.stderr).trim()
            );
            return none();
        }
        Err(e) => {
            tracing::warn!("can't list the running programs: {e}");
            return none();
        }
    };
    apps.iter()
        .map(|(product, program)| {
            let open = program
                .parent()
                .map_or(Open::No, |folder| open_in(&procs, folder, TRAY_EXE));
            (product.clone(), open)
        })
        .collect()
}

/// How often a check looks whether the app of waiting update `w` is still open: once "Later"
/// was chosen (and not "Close and update" since), every [`LATER_LOOK`]; otherwise at every
/// check.
pub fn look_every(w: &Waiting) -> Duration {
    if w.later && w.closing_since.is_none() {
        LATER_LOOK
    } else {
        Duration::ZERO
    }
}

/// How often an app put off with "Later" is looked for ([`look_every`]).
pub const LATER_LOOK: Duration = Duration::from_secs(60);

fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn parse(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn elapsed(from: DateTime<Utc>, now: DateTime<Utc>) -> Duration {
    (now - from).to_std().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::WaitingAnswer as A;

    fn t(secs: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-18T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
            + chrono::Duration::seconds(secs)
    }

    /// Open → waiting and asked → "Close and update" → the app closes → installed and opened
    /// again.
    #[test]
    fn close_and_update_waits_for_the_app_then_installs_and_reopens() {
        let w = Waiting::new("0.5.8", t(0));
        assert_eq!(step(&w, Open::InSession, t(5)), Step::Wait);
        let v = view(&w, None);
        assert!(!v.later && !v.closing && !v.asking, "{v:?}");
        let w = answer(&w, A::CloseAndUpdate, t(10));
        assert!(view(&w, None).closing && w.reopen);
        // Still closing: waits for it.
        assert_eq!(step(&w, Open::InSession, t(15)), Step::Wait);
        // Closed: installs.
        assert_eq!(step(&w, Open::No, t(16)), Step::Install);
        // Still open after the grace: ended, then installed.
        assert_eq!(step(&w, Open::InSession, t(31)), Step::EndThenInstall);
        // A second "Close and update" doesn't restart the grace.
        let w2 = answer(&w, A::CloseAndUpdate, t(29));
        assert_eq!(w2.closing_since, w.closing_since);
    }

    /// "Later": still waiting, not asked again (no loop); closing the app by hand lets it go
    /// on without opening it again; starting the update again asks again.
    #[test]
    fn later_waits_quietly_until_closed_by_hand_or_started_again() {
        let w = answer(&Waiting::new("0.5.8", t(0)), A::Later, t(3));
        let v = view(&w, None);
        assert!(v.later && !v.closing, "{v:?}");
        for s in [10, 600, 86_400] {
            assert_eq!(step(&w, Open::InSession, t(s)), Step::Wait);
        }
        assert_eq!(step(&w, Open::No, t(90_000)), Step::Install);
        assert!(!w.reopen, "closed by the person: not opened again");
        let w = again(&w);
        assert!(!view(&w, None).later, "asked again");
        // "Close and update" after "Later".
        let w = answer(&answer(&w, A::Later, t(6)), A::CloseAndUpdate, t(7));
        assert!(!w.later && w.reopen && w.closing_since.is_some());
        // "Later" after "Close and update" stops the closing.
        let w = answer(&w, A::Later, t(8));
        assert!(w.closing_since.is_none() && !w.reopen);
        assert_eq!(step(&w, Open::InSession, t(60)), Step::Wait);
    }

    /// Oriel asks itself: the tray doesn't while it says so, and does again once it stops;
    /// answered, nobody asks any more.
    #[test]
    fn an_app_asking_itself_counts_for_a_short_while() {
        let w = answer(&Waiting::new("0.5.8", t(0)), A::Asking, t(2));
        assert_eq!(w, Waiting::new("0.5.8", t(0)), "nothing kept");
        assert!(view(&w, Some(Duration::from_secs(8))).asking);
        assert!(!view(&w, Some(ASKING_FOR)).asking);
        let later = answer(&w, A::Later, t(3));
        assert!(!view(&later, Some(Duration::from_secs(1))).asking);
    }

    /// Put off with "Later": looked for once a minute; asked, closing or asked again: at every
    /// check.
    #[test]
    fn an_app_put_off_is_looked_for_once_a_minute() {
        let w = Waiting::new("0.5.8", t(0));
        assert_eq!(look_every(&w), Duration::ZERO);
        let later = answer(&w, A::Later, t(1));
        assert_eq!(look_every(&later), LATER_LOOK);
        assert_eq!(look_every(&again(&later)), Duration::ZERO);
        assert_eq!(
            look_every(&answer(&later, A::CloseAndUpdate, t(2))),
            Duration::ZERO
        );
        // Off Windows nothing is listed: every app is "not open".
        if !cfg!(windows) {
            let apps = [(
                "vesper-oriel".to_string(),
                std::path::PathBuf::from("/usr/bin/vesper-oriel"),
            )];
            assert_eq!(probe(&apps)["vesper-oriel"], Open::No);
        }
    }

    /// Nobody to ask (no tray app in the app's session): its programs are ended and it is
    /// installed.
    #[test]
    fn nobody_to_ask_ends_the_app_and_installs() {
        let w = Waiting::new("0.5.8", t(0));
        assert_eq!(step(&w, Open::NobodyToAsk, t(1)), Step::EndThenInstall);
    }

    #[test]
    fn the_app_is_found_by_its_folder_and_the_tray_by_its_session() {
        let out = "4\t0\tC:\\Windows\\System32\\svchost.exe\r\n\
                   1200\t1\tC:\\Program Files\\Vesper Oriel\\vesper-oriel.exe\r\n\
                   1300\t1\tC:\\Program Files\\Vesper Launcher\\vesper-launcher-tray.exe\r\n\
                   1400\t2\tC:\\Program Files\\Vesper Oriel Extra\\x.exe\r\n\
                   bad line\r\n";
        let procs = parse_processes(out);
        assert_eq!(procs.len(), 4);
        assert_eq!(procs[1].pid, 1200);
        let oriel = Path::new("C:\\Program Files\\Vesper Oriel");
        assert_eq!(open_in(&procs, oriel, TRAY_EXE), Open::InSession);
        // Another session's tray doesn't count.
        let other: Vec<Process> = procs
            .iter()
            .cloned()
            .map(|mut p| {
                if p.pid == 1300 {
                    p.session = 3;
                }
                p
            })
            .collect();
        assert_eq!(open_in(&other, oriel, TRAY_EXE), Open::NobodyToAsk);
        // A folder that only starts like it isn't it.
        let transept = Path::new("C:\\Program Files\\Vesper Transept\\");
        assert_eq!(open_in(&procs, transept, TRAY_EXE), Open::No);
        assert_eq!(
            open_in(
                &procs[..1],
                Path::new("C:\\Program Files\\Vesper Oriel Ex"),
                TRAY_EXE
            ),
            Open::No
        );
    }

    #[test]
    fn the_words_name_the_product_and_the_pc() {
        assert_eq!(
            words("Oriel", "FRONT-PC"),
            "Vesper Oriel is open on FRONT-PC. Close it to update."
        );
        assert_eq!(
            words("Vesper Cantor | Live", "BOOTH"),
            "Vesper Cantor | Live is open on BOOTH. Close it to update."
        );
    }
}

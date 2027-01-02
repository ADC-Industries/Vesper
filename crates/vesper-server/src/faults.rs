//! What is wrong on this machine now, and which of its programs keep crashing
//! ([`protocol::MachineFaults`]; Vesper Site Manager ▸ Devices).
//!
//! | What | Where it comes from |
//! |---|---|
//! | What IDN's programs say is wrong: the Node, the sound desk, the switcher | the machine's one list, at the IDN Node this server hosts ([`crate::mosaic::Mosaic::node_faults`]); the desk and the switcher hand theirs to it themselves |
//! | A program that crashed and isn't back | the starter ([`protocol::ProgramStatus`]) |
//! | The crashes of the last hour | the starter too, in its memory (`vesper_programs::starter`): it is the one that goes on when any other program crashes |
//! | A service that can't start though its program runs | [`crate::services`] |
//!
//! One thing is listed once ([`joined`]): a program that is down is one fault, with its crashes
//! counted in it, and neither its services nor what it said last come on top.
//!
//! On the site's server the other servers are asked over the site's link
//! ([`link::FAULTS`], as their services are): when somebody opens one, and for the counts in the
//! devices list ([`Others::fill`]) at most every [`OTHERS`], only while somebody reads that list
//! (or while one of its faults is acknowledged: [`crate::alerts`]) and never while it waits.
//! Those counts leave out the faults somebody acknowledged.

use crate::services::{self, NotRunning};
use crate::{Shared, lock, programs};
use protocol::{
    ApiError, DeviceHealth, ErrorCode, FaultCounts, FaultLevel, MachineFault, MachineFaults,
    ProgramCrash, ProgramRestarts, ProgramRole, ProgramState, ProgramStatus, SiteDevice, SitePart,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_codex::{link, site_codexes};
use vesper_idn_host::Fault;
use vesper_programs::{CRASHES_FOR, crashes_lately};

/// How often another server is asked for its counts, at most.
const OTHERS: Duration = Duration::from_secs(30);

/// What is wrong on this machine now. Blocking.
pub fn now(sh: &Shared) -> MachineFaults {
    let programs = programs::statuses(sh);
    joined(
        &sh.mosaic.node_faults(),
        &programs,
        &services::not_running(sh, &programs),
    )
}

/// A program by the name people know.
fn name_of(role: ProgramRole) -> &'static str {
    match role {
        ProgramRole::Node => "IDN connection",
        ProgramRole::Desk => "Sound desk",
        ProgramRole::Display => "Screens",
        ProgramRole::Switcher => "Livestream switcher",
        ProgramRole::Control => "Server control",
    }
}

/// The program an IDN fault is of, by the name people know, and which of Vesper's own programs
/// that is.
fn idn_name(f: &Fault) -> (String, Option<ProgramRole>) {
    let role = match f.program.as_str() {
        "node" => ProgramRole::Node,
        "desk" => ProgramRole::Desk,
        "switcher" => ProgramRole::Switcher,
        "offline_desk" => return ("Offline sound desk".into(), None),
        "display" => return ("IDN display".into(), None),
        other => {
            let app = f.app.trim();
            let name = if app.is_empty() { other } else { app };
            return (name.into(), None);
        }
    };
    (name_of(role).into(), Some(role))
}

/// The program ended by itself and isn't back. (Control answers, so it is.)
fn is_down(p: &ProgramStatus) -> bool {
    p.role != ProgramRole::Control
        && p.text.is_some()
        && matches!(p.state, ProgramState::Down | ProgramState::Starting)
}

/// Everything known, each thing once.
fn joined(idn: &[Fault], programs: &[ProgramStatus], services: &[NotRunning]) -> MachineFaults {
    let down = |role| programs.iter().any(|p| p.role == role && is_down(p));
    let mut faults: Vec<MachineFault> = Vec::new();
    let mut restarts = Vec::new();
    for p in programs {
        let crashes: Vec<_> = crashes_lately(&p.crashes).collect();
        if is_down(p) {
            let since = p.ended.as_ref().map_or(&p.since, |e| &e.at);
            faults.push(MachineFault {
                // (No time and no count: both move with each crash while it goes on.)
                key: format!("{}:error:crashed", name_of(p.role)),
                program: name_of(p.role).into(),
                level: FaultLevel::Error,
                text: match crashes.len() {
                    0 | 1 => "It crashed and is starting again.".into(),
                    n => format!("It crashed {n} times in the last hour and is starting again."),
                },
                since: since.clone(),
            });
        } else if let Some(last) = crashes.last()
            && p.state != ProgramState::Off
        {
            restarts.push(ProgramRestarts {
                name: name_of(p.role).into(),
                restarts: p.restarts,
                crashes: crashes.len() as u32,
                window_secs: CRASHES_FOR.as_secs() as u32,
                last_crash: Some(ProgramCrash {
                    at: last.at.clone(),
                    why: last.why.clone(),
                }),
            });
        }
    }
    let idn = idn.iter().filter_map(|f| {
        let (program, role) = idn_name(f);
        let level = match f.level.as_str() {
            "error" => FaultLevel::Error,
            "info" => FaultLevel::Info,
            _ => FaultLevel::Warning,
        };
        let since = crate::site::events::rfc3339(f.since);
        // (Its name rather than its text, which may count something.)
        let what = match f.problem.as_str() {
            "" => in_key(&f.text),
            problem => problem.to_owned(),
        };
        (!role.is_some_and(down)).then(|| MachineFault {
            key: format!("{program}:{}:{since}:{what}", level.as_str()),
            program,
            level,
            text: f.text.clone(),
            since,
        })
    });
    let services = (services.iter())
        .filter(|s| !down(s.role))
        .map(|s| MachineFault {
            // (Without its time: that is when this server first saw it, another one after
            // each start of the server.)
            key: format!("{}:error:{}", name_of(s.role), in_key(&s.problem)),
            program: name_of(s.role).into(),
            level: FaultLevel::Error,
            text: s.problem.clone(),
            since: s.since.clone(),
        });
    for f in idn.chain(services) {
        if !(faults.iter()).any(|g| g.program == f.program && g.text == f.text) {
            faults.push(f);
        }
    }
    // Two of a kind at the same moment (two sound cards gone at once) are told apart by what
    // they say, so that acknowledging one never hides the other.
    let twice: HashSet<String> = (faults.iter().enumerate())
        .filter(|(i, f)| faults[..*i].iter().any(|g| g.key == f.key))
        .map(|(_, f)| f.key.clone())
        .collect();
    for f in faults.iter_mut().filter(|f| twice.contains(&f.key)) {
        f.key = format!("{}:{}", f.key, in_key(&f.text));
    }
    // (RFC 3339 in UTC: the texts sort as the times do.)
    faults.sort_by(|a, b| (a.level, &a.since).cmp(&(b.level, &b.since)));
    MachineFaults {
        faults,
        programs: restarts,
    }
}

/// A fault's text as a part of its key: enough of it to know it by.
fn in_key(text: &str) -> String {
    text.chars().take(120).collect()
}

/// How many of `server`'s faults nobody acknowledged (`server`: its fingerprint).
fn open_counts(said: &MachineFaults, server: &str, acknowledged: &HashSet<String>) -> FaultCounts {
    let mut open = said.clone();
    (open.faults).retain(|f| !acknowledged.contains(&protocol::fault_key(server, f)));
    open.counts()
}

/// What the site's other servers said last.
#[derive(Default)]
pub struct Others(Mutex<HashMap<String, Other>>);

#[derive(Default)]
struct Other {
    said: Option<MachineFaults>,
    asked: Option<Instant>,
    asking: bool,
}

/// Asks the site's server `fingerprint` what is wrong on it. Blocking.
pub fn ask_other(sh: &Shared, fingerprint: &str) -> Result<MachineFaults, ApiError> {
    let ask = serde_json::json!({ "v": link::VERSION });
    let r: Result<MachineFaults, ApiError> = sh.codex_link.ask_box(fingerprint, link::FAULTS, &ask);
    // (Out of reach: the devices list says so itself.)
    let said = r.as_ref().ok().cloned();
    // (The times of a fault that goes on may move: no news.)
    let keys = |f: &Option<MachineFaults>| -> Option<Vec<String>> {
        let f = f.as_ref()?;
        Some(f.faults.iter().map(|f| f.key.clone()).collect())
    };
    let changed = {
        let mut m = lock(&sh.other_faults.0);
        let o = m.entry(fingerprint.to_owned()).or_default();
        o.asked = Some(Instant::now());
        let is = keys(&said);
        keys(&std::mem::replace(&mut o.said, said)) != is
    };
    if changed {
        sh.site.changed([SitePart::Devices]);
    }
    r
}

impl Others {
    /// Answers what the box `fingerprint` said last; `true`: it is to be asked now.
    fn of(&self, fingerprint: &str) -> (Option<MachineFaults>, bool) {
        let mut m = lock(&self.0);
        let o = m.entry(fingerprint.to_owned()).or_default();
        let ask = !o.asking && o.asked.is_none_or(|at| at.elapsed() >= OTHERS);
        o.asking |= ask;
        (o.said.clone(), ask)
    }

    fn gone(&self, fingerprint: &str) {
        let mut m = lock(&self.0);
        if m.get(fingerprint).is_some_and(|o| !o.asking) {
            m.remove(fingerprint);
        }
    }

    /// What the site's server `fingerprint` said last (`None`: nothing yet, or it is out of
    /// reach); asks it again in the background when that is old.
    pub fn heard(sh: &Arc<Shared>, fingerprint: &str) -> Option<MachineFaults> {
        let (said, ask) = sh.other_faults.of(fingerprint);
        if ask {
            ask_soon(sh, fingerprint.to_owned());
        }
        said
    }

    /// Fills [`SiteDevice::faults`] of a list somebody reads: this server's own as they are
    /// now, the others' as last heard. Blocking, but never for another server.
    pub fn fill(sh: &Arc<Shared>, devices: &mut [SiteDevice]) {
        let codex = sh.codex_server();
        if !site_codexes::is_site_server(&codex) {
            return;
        }
        let own = sh.site.idn_node_status().fingerprint;
        let acknowledged = sh.site.acknowledged_keys();
        for d in devices.iter_mut().filter(|d| !d.built_in) {
            let fp = d.fingerprint.as_str();
            if matches!(d.health, DeviceHealth::Offline | DeviceHealth::Removed) {
                sh.other_faults.gone(fp);
                continue;
            }
            if own.as_deref() == Some(fp) {
                d.faults = Some(open_counts(&now(sh), fp, &acknowledged));
                continue;
            }
            if !site_codexes::is_vesper(&codex, fp) {
                continue;
            }
            d.faults = Others::heard(sh, fp).map(|said| open_counts(&said, fp, &acknowledged));
        }
    }
}

/// Asks box `fingerprint` on a thread of its own.
fn ask_soon(sh: &Arc<Shared>, fingerprint: String) {
    let (weak, fp) = (Arc::downgrade(sh), fingerprint.clone());
    let asking = std::thread::Builder::new()
        .name("faults-ask".into())
        .spawn(move || {
            let Some(sh) = weak.upgrade() else { return };
            if let Err(e) = ask_other(&sh, &fp) {
                tracing::debug!("what is wrong on {fp}: {}", e.message);
            }
            done(&sh, &fp);
        });
    if asking.is_err() {
        done(sh, &fingerprint);
    }
}

fn done(sh: &Shared, fingerprint: &str) {
    if let Some(o) = lock(&sh.other_faults.0).get_mut(fingerprint) {
        o.asking = false;
    }
}

/// Answers the site's server ([`link::FAULTS`]). Blocking.
pub fn answer(sh: &Shared) -> Result<Vec<u8>, ApiError> {
    serde_json::to_vec(&now(sh)).map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::ProgramEnd;

    fn ago(minutes: i64) -> String {
        (chrono::Utc::now() - chrono::Duration::minutes(minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    /// A program that crashed so many minutes ago each, the newest last; `down`: not back yet.
    fn program(role: ProgramRole, crashed: &[i64], down: bool) -> ProgramStatus {
        let end = |m: &i64| ProgramEnd {
            at: ago(*m),
            why: "ended by signal 9 (killed)".into(),
            error: None,
        };
        ProgramStatus {
            role,
            state: if down {
                ProgramState::Down
            } else {
                ProgramState::Running
            },
            since: ago(0),
            pid: None,
            restarts: crashed.len() as u32,
            ended: crashed.last().map(end),
            crashes: crashed.iter().map(end).collect(),
            starts_again_at: None,
            text: down.then(|| "It stopped.".into()),
        }
    }

    fn idn(program: &str, level: &str, text: &str, since: u64) -> Fault {
        Fault {
            program: program.into(),
            level: level.into(),
            text: text.into(),
            since,
            ..Fault::default()
        }
    }

    fn texts(f: &MachineFaults) -> Vec<String> {
        (f.faults.iter())
            .map(|f| format!("{}: {}", f.program, f.text))
            .collect()
    }

    #[test]
    fn nothing_wrong_is_nothing_listed() {
        let all = [
            program(ProgramRole::Node, &[], false),
            // (Longer ago than an hour.)
            program(ProgramRole::Desk, &[90, 61], false),
        ];
        let f = joined(&[], &all, &[]);
        assert_eq!(f, MachineFaults::default());
        assert_eq!(f.counts(), FaultCounts::default());
    }

    #[test]
    fn errors_come_first_and_the_oldest_of_them() {
        let said = [
            idn("node", "info", "An update waits.", 10),
            idn("desk", "warning", "The clock isn't locked.", 20),
            idn("desk", "error", "The sound card is gone.", 40),
            idn("switcher", "error", "A stream can't connect.", 30),
            idn("offline_desk", "new", "Odd.", 50),
        ];
        let f = joined(&said, &[program(ProgramRole::Desk, &[], false)], &[]);
        assert_eq!(
            texts(&f),
            [
                "Livestream switcher: A stream can't connect.",
                "Sound desk: The sound card is gone.",
                "Sound desk: The clock isn't locked.",
                "Offline sound desk: Odd.",
                "IDN connection: An update waits.",
            ]
        );
        assert_eq!(f.faults[0].since, "1970-01-01T00:00:30Z");
        let counts = f.counts();
        assert_eq!((counts.errors, counts.warnings), (2, 2));
    }

    #[test]
    fn a_program_that_runs_again_is_listed_with_its_crashes() {
        let all = [
            program(ProgramRole::Desk, &[80, 40, 20, 3], false),
            program(ProgramRole::Control, &[5], true),
        ];
        let f = joined(&[], &all, &[]);
        assert_eq!(f.faults, [], "control answers: it is back");
        let desk = &f.programs[0];
        assert_eq!((desk.name.as_str(), desk.crashes), ("Sound desk", 3));
        assert_eq!((desk.restarts, desk.window_secs), (4, 3600));
        let last = desk.last_crash.as_ref().unwrap();
        assert_eq!(last.why, "ended by signal 9 (killed)");
        assert_eq!(Some(&last.at), all[0].crashes.last().map(|c| &c.at));
        assert_eq!(f.programs[1].name, "Server control");
        // Turned off since: nobody waits for it.
        let mut off = program(ProgramRole::Desk, &[3], false);
        off.state = ProgramState::Off;
        assert_eq!(joined(&[], &[off], &[]), MachineFaults::default());
    }

    #[test]
    fn a_program_that_is_down_is_one_fault() {
        let cantor = NotRunning {
            role: ProgramRole::Desk,
            problem: "It stopped.".into(),
            since: ago(0),
        };
        let said = [
            idn("desk", "error", "The sound card is gone.", 40),
            idn("node", "warning", "The site can't be reached.", 40),
        ];
        let all = [program(ProgramRole::Desk, &[9, 1], true)];
        let f = joined(&said, &all, std::slice::from_ref(&cantor));
        assert_eq!(
            texts(&f),
            [
                "Sound desk: It crashed 2 times in the last hour and is starting again.",
                "IDN connection: The site can't be reached.",
            ]
        );
        assert_eq!(f.faults[0].since, all[0].ended.as_ref().unwrap().at);
        assert_eq!(f.programs, []);
        // The first time, and while it starts.
        let mut first = program(ProgramRole::Desk, &[1], true);
        first.state = ProgramState::Starting;
        let f = joined(&[], &[first], &[cantor]);
        assert_eq!(texts(&f), ["Sound desk: It crashed and is starting again."]);
    }

    #[test]
    fn a_service_that_cant_start_is_listed_once() {
        let cantor = NotRunning {
            role: ProgramRole::Desk,
            problem: "No sound card.".into(),
            since: "2026-01-04T09:00:00Z".into(),
        };
        let all = [program(ProgramRole::Desk, &[], false)];
        let said = [idn("desk", "error", "No sound card.", 40)];
        for said in [&said[..], &[]] {
            let f = joined(said, &all, std::slice::from_ref(&cantor));
            assert_eq!(texts(&f), ["Sound desk: No sound card."]);
        }
    }

    fn keys(f: &MachineFaults) -> Vec<&str> {
        f.faults.iter().map(|f| f.key.as_str()).collect()
    }

    #[test]
    fn a_fault_keeps_its_key_while_it_goes_on() {
        // Crashing on and on: the count and the time move, the key doesn't.
        let crashed = |ago: &[i64]| joined(&[], &[program(ProgramRole::Desk, ago, true)], &[]);
        let (once, again) = (crashed(&[9]), crashed(&[9, 1]));
        assert_ne!(once.faults[0].text, again.faults[0].text);
        assert_eq!(keys(&once), ["Sound desk:error:crashed"]);
        assert_eq!(keys(&once), keys(&again));

        // A service is first seen down anew after each start of the server.
        let down = |since: &str| NotRunning {
            role: ProgramRole::Desk,
            problem: "No sound card.".into(),
            since: since.into(),
        };
        for since in ["2026-01-04T09:00:00Z", "2026-01-05T09:00:00Z"] {
            let f = joined(&[], &[], &[down(since)]);
            assert_eq!(keys(&f), ["Sound desk:error:No sound card."]);
        }

        // IDN's by its name, which stays while its text counts; worse or later is another.
        let late = |level: &str, text: &str, since| Fault {
            problem: "blocks_late".into(),
            ..idn("desk", level, text, since)
        };
        let said = |f: Fault| joined(&[f], &[], &[]).faults.remove(0).key;
        let first = said(late("warning", "3 blocks were late.", 30));
        assert_eq!(first, "Sound desk:warning:1970-01-01T00:00:30Z:blocks_late");
        assert_eq!(first, said(late("warning", "4 blocks were late.", 30)));
        assert_ne!(first, said(late("error", "4 blocks were late.", 30)));
        assert_ne!(first, said(late("warning", "3 blocks were late.", 90)));
    }

    #[test]
    fn what_is_acknowledged_isnt_counted_and_hides_nothing_else() {
        let gone = |card: &str| Fault {
            problem: "card_gone".into(),
            ..idn("desk", "error", &format!("{card} is gone."), 30)
        };
        let all = [
            gone("Example Audio 32"),
            gone("Example Audio 8"),
            idn("node", "warning", "The clock isn't locked.", 20),
        ];
        let f = joined(&all, &[], &[]);
        let none = HashSet::new();
        let counts = |acked: &HashSet<String>| {
            let c = open_counts(&f, "fp", acked);
            (c.errors, c.warnings)
        };
        assert_eq!(counts(&none), (2, 1));
        let key = protocol::fault_key("fp", &f.faults[0]);
        assert_eq!(counts(&HashSet::from([key])), (1, 1), "{:?}", keys(&f));
        // The same fault on another server.
        let key = protocol::fault_key("fp2", &f.faults[2]);
        assert_eq!(counts(&HashSet::from([key])), (2, 1));
    }

    #[test]
    fn another_server_is_asked_every_half_minute_and_one_question_at_a_time() {
        let o = Others::default();
        assert_eq!(o.of("fp"), (None, true));
        assert_eq!(o.of("fp"), (None, false), "it is being asked");
        {
            let mut m = lock(&o.0);
            let x = m.get_mut("fp").unwrap();
            (x.asking, x.asked) = (false, Some(Instant::now()));
            let gone = idn("desk", "error", "The sound card is gone.", 40);
            x.said = Some(joined(&[gone], &[], &[]));
        }
        let (said, ask) = o.of("fp");
        assert_eq!((said.map(|f| f.counts().errors), ask), (Some(1), false));
        // Gone and back: what it said is old.
        o.gone("fp");
        assert_eq!(o.of("fp"), (None, true));
    }
}

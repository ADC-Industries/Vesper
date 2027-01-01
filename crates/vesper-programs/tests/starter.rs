//! The starter with small fake programs: this test binary, started again as [`fake_program`].
//! What a fake does is said by its arguments (`fake:<what>`, which the test runner takes for
//! names of tests that don't exist).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_programs::local::Address;
use vesper_programs::starter::{Handle, Options, Plan, Starter, Waits};
use vesper_programs::{Duty, Entry, ProgramState, Role};

fn args(test: &str, what: &[String]) -> Vec<std::ffi::OsString> {
    [test, "--exact", "--nocapture", "--test-threads=1"]
        .iter()
        .map(|s| s.to_string())
        .chain(what.iter().map(|w| format!("fake:{w}")))
        .map(Into::into)
        .collect()
}

fn asked(what: &str) -> Option<String> {
    std::env::args().find_map(|a| Some(a.strip_prefix("fake:")?.strip_prefix(what)?.to_owned()))
}

/// Adds a line to the file the test reads.
fn note(line: &str) {
    if let Some(f) = asked("notes=") {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(f)
            .unwrap();
        f.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
}

/// Not a test: a program the starter runs (nothing when run as a test).
#[test]
fn fake_program() {
    let Some(name) = asked("name=") else { return };
    if asked("dies").is_some() {
        eprintln!("2026-01-01T00:00:00Z ERROR fake: no luck");
        std::process::exit(3);
    }
    let n = name.clone();
    let duty = Duty::take_up(move |l| {
        if l.contains("a word") {
            note(&format!("{n} heard {l}"));
        }
    })
    .unwrap();
    if asked("child").is_some() {
        // Something it started, holding its standard error.
        // (Left running on purpose: the starter is to end it.)
        #[allow(clippy::zombie_processes)]
        let c = std::process::Command::new(std::env::current_exe().unwrap())
            .args(args("fake_child", &["child-runs".into()]))
            .spawn()
            .unwrap();
        note(&format!("child {}", c.id()));
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let l = duty.listen().unwrap();
            let at = l.address();
            tokio::spawn(l.serve(axum::Router::new(), std::future::pending()));
            println!("a word from {name}");
            note(&format!("{name} up {}", std::process::id()));
            note(&format!(
                "{name} epoch {}",
                vesper_clock::to_ns(duty.epoch())
            ));
            duty.ready(Some(at));
            if asked("switches").is_some() {
                // What the test writes is what control says.
                let (file, mut done) = (PathBuf::from(asked("notes=").unwrap()), 0);
                let file = file.with_extension("say");
                std::thread::spawn(move || {
                    loop {
                        let t = std::fs::read_to_string(&file).unwrap_or_default();
                        for l in t.lines().skip(done) {
                            done += 1;
                            match l.split_once(' ') {
                                Some(("restart", r)) => Duty::restart(r.parse().unwrap()),
                                _ => Duty::switch_off(
                                    l.split(' ').skip(1).map(|r| r.parse().unwrap()).collect(),
                                ),
                            }
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                });
            }
            if asked("keeps").is_some() {
                std::fs::write(duty.folder().join(format!("{name}-kept")), "x").unwrap();
                note(&format!("folder {}", duty.folder().display()));
            }
            duty.stopped().await;
            note(&format!("{name} told to stop"));
            if duty.turned_off() {
                note(&format!("{name} turned off"));
            }
            if asked("hangs").is_some() {
                std::thread::sleep(Duration::from_secs(600));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            note(&format!("{name} stopped"));
        });
    duty.finished();
    // (Not the test runner's own end: no lines of its own.)
    std::process::exit(0);
}

/// Not a test: what a fake program starts.
#[test]
fn fake_child() {
    if asked("child-runs").is_some() {
        std::thread::sleep(Duration::from_secs(600));
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Running {
    handle: Handle,
    log: Log,
    notes: PathBuf,
    thread: Option<std::thread::JoinHandle<()>>,
    _dir: tempfile::TempDir,
}

fn plan(role: Role, step: u8, notes: &Path, what: &[&str]) -> Plan {
    let mut w = vec![format!("name={role}"), format!("notes={}", notes.display())];
    w.extend(what.iter().map(|s| s.to_string()));
    Plan {
        role,
        args: args("fake_program", &w),
        step,
        time_to_stop: Duration::from_secs(5),
        hears_log: role == Role::Control,
    }
}

fn options(plans: Vec<Plan>, log: Log) -> Options {
    Options {
        program: None,
        plans,
        version: "1.2.3".into(),
        waits: Waits {
            list: [0, 300, 600].map(Duration::from_millis).to_vec(),
            settled: Duration::from_secs(60),
        },
        log: Box::new(log),
        cover: None,
        off: Vec::new(),
    }
}

fn run(make: impl FnOnce(&Path) -> Vec<Plan>) -> Running {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let log = Log::default();
    let s = Starter::new(options(make(&notes), log.clone())).unwrap();
    let handle = s.handle();
    Running {
        handle,
        log,
        notes,
        thread: Some(std::thread::spawn(move || s.run())),
        _dir: dir,
    }
}

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(t) = f() {
            return t;
        }
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Running {
    fn entry(&self, role: Role) -> Entry {
        let all = self.handle.programs();
        all.into_iter().find(|e| e.status.role == role).unwrap()
    }
    fn ready(&self, role: Role) -> Entry {
        until(&format!("{role} runs"), || {
            Some(self.entry(role)).filter(|e| e.status.state == ProgramState::Running)
        })
    }
    fn notes(&self) -> Vec<String> {
        let t = std::fs::read_to_string(&self.notes).unwrap_or_default();
        t.lines().map(str::to_owned).collect()
    }
    fn log(&self) -> String {
        String::from_utf8_lossy(&self.log.0.lock().unwrap()).into_owned()
    }
    fn end(&mut self) {
        self.handle.stop("the test");
        self.thread.take().unwrap().join().unwrap();
    }
}

#[cfg(unix)]
fn kill(pid: u32) {
    let st = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    assert!(st.unwrap().success());
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // (A zombie waiting for its parent isn't.)
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        !s.rsplit(')')
            .next()
            .unwrap_or("")
            .trim_start()
            .starts_with('Z')
    })
}

#[test]
fn programs_start_and_stop_in_order_and_log_in_one_place() {
    let mut r = run(|n| vec![plan(Role::Node, 1, n, &[]), plan(Role::Control, 0, n, &[])]);
    let node = r.ready(Role::Node);
    r.ready(Role::Control);
    assert!(node.status.pid.is_some() && node.status.ended.is_none());
    if cfg!(unix) {
        let Some(Address::Unix(p)) = &node.address else {
            panic!("{node:?}")
        };
        assert!(p.exists());
    }
    r.end();
    let notes = r.notes();
    let at = |what: &str| {
        notes
            .iter()
            .position(|l| l == what)
            .unwrap_or_else(|| panic!("no {what}: {notes:?}"))
    };
    assert!(
        at("control stopped") < at("node told to stop"),
        "the node is told once control has ended: {notes:?}"
    );
    at("node stopped");
    let log = r.log();
    // (The test harness may have begun the line.)
    for role in ["node", "control"] {
        let (from, word) = (format!("[{role}] "), format!("a word from {role}"));
        assert!(
            log.lines()
                .any(|l| l.starts_with(&from) && l.ends_with(&word)),
            "{log}"
        );
    }
    assert!(
        log.contains("[starter] ") && log.contains("control is ready"),
        "{log}"
    );
    // (Neither the messages nor the key is in it.)
    assert!(
        !log.contains("vesper-program") && !log.contains("\"key\""),
        "{log}"
    );
    if let Some(Address::Unix(p)) = node.address {
        assert!(!p.exists() && !p.parent().unwrap().exists(), "cleaned up");
    }
}

#[cfg(unix)]
#[test]
fn a_killed_program_comes_back_with_what_it_started_gone() {
    let mut r = run(|n| {
        vec![
            plan(Role::Node, 1, n, &["child"]),
            plan(Role::Control, 0, n, &[]),
        ]
    });
    let first = r.ready(Role::Node).status.pid.unwrap();
    let control = r.ready(Role::Control).status.pid;
    let child: u32 = until("its child runs", || {
        let n = r.notes();
        n.iter()
            .find_map(|l| l.strip_prefix("child ")?.parse().ok())
    });
    assert!(alive(child));
    let t0 = Instant::now();
    kill(first);
    let back = until("it is back", || {
        let e = r.entry(Role::Node).status;
        (e.state == ProgramState::Running && e.pid != Some(first)).then_some(e)
    });
    println!("back after {:?}", t0.elapsed());
    assert_eq!(back.restarts, 1);
    let ended = back.ended.expect("how it ended");
    assert_eq!(ended.why, "ended by signal 9 (killed)");
    let crashes: Vec<_> = back.crashes.iter().map(|c| (&c.at, &c.why)).collect();
    assert_eq!(crashes, [(&ended.at, &ended.why)], "kept once it is back");
    assert!(back.text.is_none() && back.starts_again_at.is_none());
    assert!(!alive(child), "what it started is gone");
    assert_eq!(
        r.entry(Role::Control).status.pid,
        control,
        "the other goes on"
    );
    // Control heard the log of the node's second run.
    until("control is told the node's lines", || {
        let n = r.notes();
        (n.iter())
            .any(|l| l.starts_with("control heard [node] ") && l.ends_with("a word from node"))
            .then_some(())
    });
    // Each run of each program counts time from the same zero.
    let zeros = until("every run noted its zero", || {
        let n = r.notes();
        let z: Vec<String> = (n.iter())
            .filter_map(|l| Some(l.split_once(" epoch ")?.1.to_string()))
            .collect();
        (z.len() == 3).then_some(z)
    });
    assert!(zeros.iter().all(|z| *z == zeros[0]), "{zeros:?}");
    r.end();
}

#[test]
fn one_that_keeps_failing_waits_longer_and_says_why() {
    let mut r = run(|n| {
        vec![
            plan(Role::Node, 1, n, &["dies"]),
            plan(Role::Control, 0, n, &[]),
        ]
    });
    let t0 = Instant::now();
    let st = until("it failed three times", || {
        Some(r.entry(Role::Node).status).filter(|s| s.restarts >= 3)
    });
    assert!(t0.elapsed() >= Duration::from_millis(300), "it waited");
    assert_eq!(st.state, ProgramState::Down);
    let ended = st.ended.unwrap();
    assert_eq!(ended.why, "ended with exit code 3");
    assert!(ended.error.unwrap().ends_with("no luck"));
    assert_eq!(st.crashes.len(), st.restarts as usize);
    assert_eq!(st.crashes.last().map(|c| &c.at), Some(&ended.at));
    assert!(st.crashes.iter().all(|c| c.error.is_none()));
    assert!(st.starts_again_at.is_some() && st.text.is_some());
    r.ready(Role::Control);
    // Stopped while one waits to be started again.
    r.end();
}

#[test]
fn one_that_hangs_at_the_stop_is_killed_and_the_rest_still_stops() {
    let mut r = run(|n| {
        let mut c = plan(Role::Control, 0, n, &["hangs"]);
        c.time_to_stop = Duration::from_millis(500);
        vec![plan(Role::Node, 1, n, &[]), c]
    });
    r.ready(Role::Node);
    r.ready(Role::Control);
    let t0 = Instant::now();
    r.end();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert!(r.notes().contains(&"node stopped".to_owned()));
    assert!(r.log().contains("control didn't stop within 500ms: killed"));
}

/// Control turns a program off and on: no crash either way. One off from the start is started
/// when it is turned on; one started anew stops in order first.
#[test]
fn a_program_is_turned_off_and_on_and_started_anew_as_control_says() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let mut o = options(
        vec![
            plan(Role::Desk, 1, &notes, &[]),
            plan(Role::Display, 2, &notes, &["keeps"]),
            plan(Role::Control, 3, &notes, &["switches"]),
        ],
        Log::default(),
    );
    o.off = vec![Role::Desk];
    let s = Starter::new(o).unwrap();
    let mut r = Running {
        handle: s.handle(),
        log: Log::default(),
        notes,
        thread: Some(std::thread::spawn(move || s.run())),
        _dir: dir,
    };
    let mut said = String::new();
    let mut say = |r: &Running, line: &str| {
        said.push_str(&format!("{line}\n"));
        // (Whole or not at all: it is read all the time.)
        let new = r.notes.with_extension("new");
        std::fs::write(&new, &said).unwrap();
        std::fs::rename(new, r.notes.with_extension("say")).unwrap();
    };
    r.ready(Role::Control);
    let first = r.ready(Role::Display).status.pid;
    let desk = r.entry(Role::Desk).status;
    assert_eq!((desk.state, desk.pid), (ProgramState::Off, None));

    // The desk on, the display off.
    say(&r, "off display");
    r.ready(Role::Desk);
    let off = until("the display is off", || {
        Some(r.entry(Role::Display)).filter(|e| e.status.state == ProgramState::Off)
    });
    let st = off.status;
    assert_eq!((st.pid, st.restarts, off.address), (None, 0, None));
    assert!(st.text.is_none() && st.ended.is_none() && st.starts_again_at.is_none());
    let notes = r.notes();
    assert!(
        notes.contains(&"display turned off".to_owned()),
        "{notes:?}"
    );
    let folder = notes.iter().find_map(|l| l.strip_prefix("folder "));
    assert!(!Path::new(folder.unwrap()).join("display-kept").exists());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(r.entry(Role::Display).status.state, ProgramState::Off);

    // And on again; control itself is never turned off.
    say(&r, "off control");
    let st = r.ready(Role::Display).status;
    assert!(st.pid != first && st.restarts == 0);
    assert_eq!(r.entry(Role::Control).status.state, ProgramState::Running);

    // Started anew, in order.
    let before = r.entry(Role::Desk).status.pid;
    say(&r, "restart desk");
    let st = until("the desk is back", || {
        Some(r.entry(Role::Desk).status)
            .filter(|s| s.state == ProgramState::Running && s.pid != before)
    });
    assert!(st.restarts == 0 && st.ended.is_none() && st.text.is_none());
    assert_eq!(st.crashes, [], "a stop that was asked for is no crash");
    assert!(r.notes().contains(&"desk stopped".to_owned()));

    // The server stops with one of them off.
    say(&r, "off desk");
    until("the desk is off", || {
        (r.entry(Role::Desk).status.state == ProgramState::Off).then_some(())
    });
    r.end();
}

/// Turned off and on while it still ends, and one that hangs is killed: off all the same.
#[test]
fn one_that_hangs_is_off_all_the_same() {
    let mut r = run(|n| {
        let mut d = plan(Role::Desk, 1, n, &["hangs"]);
        d.time_to_stop = Duration::from_millis(500);
        vec![d, plan(Role::Control, 3, n, &["switches"])]
    });
    r.ready(Role::Control);
    r.ready(Role::Desk);
    std::fs::write(r.notes.with_extension("say"), "off desk\n").unwrap();
    let st = until("the desk is off", || {
        Some(r.entry(Role::Desk).status).filter(|s| s.state == ProgramState::Off)
    });
    assert!(st.restarts == 0 && st.text.is_none());
    r.end();
}

/// Not a test: a starter in a process of its own.
#[test]
fn fake_starter() {
    let Some(notes) = asked("starter=") else {
        return;
    };
    let notes = PathBuf::from(notes);
    let plans = vec![
        plan(Role::Node, 1, &notes, &["hangs", "child"]),
        plan(Role::Control, 0, &notes, &["child"]),
    ];
    Starter::new(options(plans, Log::default())).unwrap().run();
}

#[cfg(unix)]
#[test]
fn nothing_is_left_when_the_starter_is_killed() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let mut s = std::process::Command::new(std::env::current_exe().unwrap())
        .args(args(
            "fake_starter",
            &[format!("starter={}", notes.display())],
        ))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let pids: Vec<u32> = until("both and their children run", || {
        let t = std::fs::read_to_string(&notes).unwrap_or_default();
        let p: Vec<u32> = (t.lines())
            .filter_map(|l| {
                let up = l.split_once(" up ").map(|(_, p)| p);
                up.or_else(|| l.strip_prefix("child "))?.parse().ok()
            })
            .collect();
        (p.len() == 4).then_some(p)
    });
    s.kill().unwrap();
    s.wait().unwrap();
    // (One of them hangs in its stop: it ends for good after 5 s.)
    until("they end themselves", || {
        (!pids.iter().any(|p| alive(*p))).then_some(())
    });
}

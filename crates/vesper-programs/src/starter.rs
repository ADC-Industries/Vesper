//! The starter: the service's main process. It runs the server's programs ([`Plan`]) and nothing
//! else.
//!
//! - **A program that ends by itself** is started again at once, then after 1, 2, 5, 10 and 30 s
//!   ([`Waits`]); one that ran for a minute starts from the front again. How it ended and its
//!   last error are kept ([`protocol::ProgramStatus`]) and told to the other programs, and so
//!   are the times it did in the last hour: here, because the starter outlives them all.
//!   What it left running (a decoder, a plugin host) is ended first.
//! - **A stop** ([`Handle::stop`], SIGTERM, Ctrl-C) goes in the plans' order ([`Plan::step`]):
//!   the next step's programs are told once the ones before have ended. Each has its own time
//!   ([`Plan::time_to_stop`]); one that hangs is killed. A second stop kills what still runs.
//! - **One that is turned off** ([`Options::off`], control's [`FromProgram::Off`]) doesn't run:
//!   it is stopped in order, and that is no crash (nothing is told, counted or covered). It
//!   starts when it is turned on again. Control may also have one started anew
//!   ([`FromProgram::Restart`]), in order as well.
//! - **The log**: the programs' standard error comes here and goes out in one place, each line
//!   with its program's name; the program that wants them ([`Plan::hears_log`]) is told the others' lines.
//! - **No orphans**: when the starter is gone, however it went, its programs end
//!   ([`crate::duty`]; Windows: a job object).
//!
//! Plain threads and one loop that owns all state: a thread each for a program's standard
//! error, standard output, standard input and end. The loop never waits on a program.

use crate::local::Address;
use crate::talk::{Entry, FromProgram, Hello, Key, SocketFolder, ToProgram};
use crate::{Role, crashes_lately, lock, now, os};
use protocol::{ProgramEnd, ProgramState, ProgramStatus};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// One program to run.
#[derive(Clone, Debug)]
pub struct Plan {
    pub role: Role,
    /// Its arguments (its role among them).
    pub args: Vec<OsString>,
    /// When it is stopped: the lowest step first.
    pub step: u8,
    /// How long it may take to stop before it is killed.
    pub time_to_stop: Duration,
    /// It is told the lines the other programs log.
    pub hears_log: bool,
}

/// The most crashes kept of one program ([`protocol::ProgramStatus::crashes`]): more than fit in
/// an hour with 30 s between them.
const CRASHES_KEPT: usize = 128;

/// How long a program that ended waits before it is started again.
#[derive(Clone, Debug)]
pub struct Waits {
    /// The first time, the second, …; the last one from then on.
    pub list: Vec<Duration>,
    /// One that ran this long starts from the front of the list again.
    pub settled: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Waits {
            list: [0, 1, 2, 5, 10, 30].map(Duration::from_secs).to_vec(),
            settled: Duration::from_secs(60),
        }
    }
}

impl Waits {
    /// The wait after a run of `ran`, `failed` runs having ended early before it; and the
    /// count from here on.
    fn after(&self, ran: Duration, failed: usize) -> (Duration, usize) {
        let failed = if ran >= self.settled { 0 } else { failed };
        let wait = self.list.get(failed).or(self.list.last());
        (wait.copied().unwrap_or_default(), failed + 1)
    }
}

/// How the starter runs its programs.
pub struct Options {
    /// The executable every program is (`None`: this one, as it runs now, even when a new
    /// version has already taken its place on the disk).
    pub program: Option<PathBuf>,
    pub plans: Vec<Plan>,
    /// The version told to the programs.
    pub version: String,
    pub waits: Waits,
    /// Where the log goes.
    pub log: Box<dyn Write + Send>,
    /// The option that makes this program the black windows over the places given after it,
    /// where a desktop would show through ([`FromProgram::Covers`]).
    pub cover: Option<&'static str>,
    /// The programs that are turned off from the start ([`FromProgram::Off`]).
    pub off: Vec<Role>,
}

/// Tells a running starter from other threads.
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Event>,
    seen: Arc<Mutex<Vec<Entry>>>,
}

impl Handle {
    /// Stop every program in order; asked again: kill what still runs.
    pub fn stop(&self, why: &str) {
        let _ = self.tx.send(Event::Stop(why.to_owned()));
    }

    /// The programs as they are now.
    pub fn programs(&self) -> Vec<Entry> {
        lock(&self.seen).clone()
    }
}

enum Event {
    Said(Role, u64, FromProgram),
    Ended(Role, u64, String),
    Stop(String),
}

/// The programs' log, written in one place.
struct Log {
    out: Mutex<Box<dyn Write + Send>>,
    hears: Mutex<Hears>,
}

/// Who is told the others' lines.
#[derive(Default)]
struct Hears {
    role: Option<Role>,
    /// Its present run (none yet, or none now: closed).
    out: Option<Arc<Outbox>>,
    /// The lines since the last run ended, for the next.
    missed: VecDeque<String>,
}

impl Log {
    /// `line`, as `from` wrote it.
    fn line(&self, from: &str, line: &str) {
        let line = format!("[{from}] {line}\n");
        {
            let mut o = lock(&self.out);
            // (A log that can't be written stops nothing.)
            let _ = o.write_all(line.as_bytes());
            let _ = o.flush();
        }
        let mut h = lock(&self.hears);
        if h.role.is_none_or(|r| r.as_str() == from) {
            return;
        }
        let line = line.trim_end().to_owned();
        match &h.out {
            Some(o) if !lock(&o.waiting).closed => o.log(line),
            _ => keep(&mut h.missed, line),
        }
    }

    /// `out` is the present run of the one that hears the lines: it gets those it missed.
    fn heard_by(&self, out: Arc<Outbox>) {
        let mut h = lock(&self.hears);
        out.change(|w| w.log.append(&mut h.missed));
        h.out = Some(out);
    }

    /// A line of the starter's own.
    fn say(&self, level: &str, text: &str) {
        self.line("starter", &format!("{} {level:>5} {text}", now()));
    }
}

/// What waits to be written to a program's standard input: a program that doesn't read it holds
/// up its own thread here, nothing else.
#[derive(Default)]
struct Outbox {
    waiting: Mutex<Waiting>,
    more: Condvar,
}

#[derive(Default)]
struct Waiting {
    hello: Option<Hello>,
    stop: Option<Ending>,
    /// Only the latest.
    programs: Option<Vec<Entry>>,
    log: VecDeque<String>,
    closed: bool,
}

/// How a program is told to end.
#[derive(Clone, Copy)]
enum Ending {
    /// The server stops, or it is started again.
    Stop,
    /// It is turned off.
    Off,
}

/// Log lines kept for a program that is slow to read them; older ones go.
const LOG_WAITING: usize = 2000;

fn keep(lines: &mut VecDeque<String>, line: String) {
    if lines.len() >= LOG_WAITING {
        lines.pop_front();
    }
    lines.push_back(line);
}

impl Outbox {
    fn change(&self, f: impl FnOnce(&mut Waiting)) {
        f(&mut lock(&self.waiting));
        self.more.notify_one();
    }

    fn log(&self, line: String) {
        self.change(|w| keep(&mut w.log, line));
    }

    /// Writes what comes until the program is gone.
    fn write(&self, mut to: ChildStdin) {
        loop {
            let next = {
                let mut w = lock(&self.waiting);
                loop {
                    if w.closed {
                        return;
                    }
                    if let Some(h) = w.hello.take() {
                        break ToProgram::Hello(h);
                    }
                    match w.stop.take() {
                        Some(Ending::Stop) => break ToProgram::Stop,
                        Some(Ending::Off) => break ToProgram::Off,
                        None => {}
                    }
                    if let Some(p) = w.programs.take() {
                        break ToProgram::Programs(p);
                    }
                    if let Some(l) = w.log.pop_front() {
                        break ToProgram::Log(l);
                    }
                    w = self.more.wait(w).unwrap_or_else(|p| p.into_inner());
                }
            };
            let mut line = serde_json::to_string(&next).unwrap_or_default();
            line.push('\n');
            if to.write_all(line.as_bytes()).is_err() {
                return;
            }
        }
    }
}

/// The last error in what a program logged.
#[derive(Default)]
struct LastError {
    text: Option<String>,
    /// The line before was a panic's first; its message is on the next.
    panicked: bool,
}

/// Longer errors are cut.
const ERROR_LENGTH: usize = 400;

impl LastError {
    fn hear(&mut self, line: &str) {
        if std::mem::take(&mut self.panicked)
            && let Some(t) = &mut self.text
        {
            t.push(' ');
            t.push_str(line.trim());
        } else if line.starts_with("thread '") && line.contains("panicked at") {
            self.panicked = true;
            self.text = Some(line.trim().to_owned());
        } else if is_error(line) {
            self.text = Some(line.trim().to_owned());
        }
        if let Some(t) = &mut self.text
            && t.len() > ERROR_LENGTH
        {
            let cut = (0..=ERROR_LENGTH).rev().find(|&i| t.is_char_boundary(i));
            t.truncate(cut.unwrap_or(0));
            t.push('…');
        }
    }
}

/// Whether a line of the log says an error: one logged as such, what `main` returned, or what
/// the C libraries write before they abort.
fn is_error(line: &str) -> bool {
    line.split_whitespace().take(3).any(|w| w == "ERROR")
        || [
            "Error: ",
            "error: ",
            "terminate called",
            "fatal runtime error",
        ]
        .iter()
        .any(|p| line.starts_with(p))
        || (line.contains("Assertion") && line.contains("failed"))
}

/// A program that runs.
struct Run {
    number: u64,
    started: Instant,
    family: Arc<os::Family>,
    out: Arc<Outbox>,
    error: Arc<Mutex<LastError>>,
    /// Told to stop: killed at this time.
    kill_at: Option<Instant>,
}

impl Run {
    /// Tells it to end, once, and to be done in `within`.
    fn end(&mut self, how: Ending, within: Duration) {
        if self.kill_at.is_none() {
            self.kill_at = Some(Instant::now() + within);
            self.out.change(|w| w.stop = Some(how));
        }
    }
}

/// A program and how it does.
struct Slot {
    plan: Plan,
    run: Option<Run>,
    /// Runs that ended early in a row.
    failed: usize,
    /// When it is started (again).
    due: Option<Instant>,
    /// It is turned off.
    off: bool,
    entry: Entry,
}

/// The starter, ready to [`run`](Starter::run).
pub struct Starter {
    program: PathBuf,
    version: String,
    waits: Waits,
    key: Key,
    folder: SocketFolder,
    log: Arc<Log>,
    slots: Vec<Slot>,
    runs: u64,
    /// This starter's start: the zero of every program's timecodes.
    epoch: u64,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    seen: Arc<Mutex<Vec<Entry>>>,
    stopping: bool,
    /// What the programs' next runs get back.
    #[cfg(unix)]
    held: Option<crate::held::Held>,
    cover: Cover,
    cover_flag: Option<&'static str>,
}

/// Black windows where a program that crashed had its pictures ([`FromProgram::Covers`]).
#[derive(Default)]
struct Cover {
    places: Vec<[i32; 4]>,
    /// (On the desktop until its next run has them all, or `until`.)
    child: Option<std::process::Child>,
    until: Option<Instant>,
}

impl Cover {
    /// The longest they stay once the program runs again: a monitor may be gone.
    const LONGEST: Duration = Duration::from_secs(20);

    fn put(&mut self, program: &std::path::Path, flag: Option<&str>) -> std::io::Result<()> {
        self.until = None;
        let Some(flag) = flag.filter(|_| !self.places.is_empty() && self.child.is_none()) else {
            return Ok(());
        };
        let places = self.places.iter();
        let mut cmd = Command::new(program);
        cmd.arg(flag)
            .args(places.map(|p| p.map(|n| n.to_string()).join(",")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        os::prepare(&mut cmd, "vesper-cover");
        self.child = Some(cmd.spawn()?);
        Ok(())
    }

    /// The program has its pictures at `places`.
    fn at(&mut self, places: Vec<[i32; 4]>) {
        if self.child.is_none() || self.places.iter().all(|p| places.contains(p)) {
            self.places = places;
            self.end();
        }
    }

    fn end(&mut self) {
        self.until = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        self.end();
    }
}

impl Starter {
    pub fn new(o: Options) -> std::io::Result<Starter> {
        os::tie_to_this_process().or_else(|e| {
            // (Each program still ends itself when the starter is gone.)
            eprintln!("the programs can't be tied to the starter: {e}");
            Ok::<_, std::io::Error>(())
        })?;
        let program = match o.program {
            Some(p) => p,
            None if cfg!(target_os = "linux") => PathBuf::from("/proc/self/exe"),
            None => std::env::current_exe()?,
        };
        let (tx, rx) = channel();
        let since = now();
        let folder = SocketFolder::make()?;
        #[cfg(unix)]
        let held = crate::held::Held::serve(folder.path())
            .inspect_err(|e| eprintln!("nothing can be held for the programs: {e}"))
            .ok();
        let slots: Vec<Slot> = (o.plans.into_iter())
            .map(|plan| (o.off.contains(&plan.role), plan))
            .map(|(off, plan)| Slot {
                entry: Entry {
                    status: ProgramStatus {
                        role: plan.role,
                        state: if off {
                            ProgramState::Off
                        } else {
                            ProgramState::Starting
                        },
                        since: since.clone(),
                        pid: None,
                        restarts: 0,
                        ended: None,
                        crashes: Vec::new(),
                        starts_again_at: None,
                        text: None,
                    },
                    address: None,
                },
                plan,
                run: None,
                failed: 0,
                due: (!off).then(Instant::now),
                off,
            })
            .collect();
        Ok(Starter {
            program,
            version: o.version,
            epoch: vesper_clock::now_ns(),
            waits: o.waits,
            key: Key::random(),
            folder,
            #[cfg(unix)]
            held,
            cover: Cover::default(),
            cover_flag: o.cover,
            log: Arc::new(Log {
                out: Mutex::new(o.log),
                hears: Mutex::new(Hears {
                    role: slots.iter().find(|s| s.plan.hears_log).map(|s| s.plan.role),
                    ..Hears::default()
                }),
            }),
            seen: Arc::new(Mutex::new(slots.iter().map(|s| s.entry.clone()).collect())),
            slots,
            runs: 0,
            tx,
            rx,
            stopping: false,
        })
    }

    pub fn handle(&self) -> Handle {
        Handle {
            tx: self.tx.clone(),
            seen: self.seen.clone(),
        }
    }

    /// Runs the programs until a stop, and returns once they have all ended.
    pub fn run(mut self) {
        self.log.say(
            "INFO",
            &format!("Vesper {}: starting its programs", self.version),
        );
        for s in self.slots.iter().filter(|s| s.off) {
            (self.log).say("INFO", &format!("{} is turned off", s.plan.role));
        }
        loop {
            let now = Instant::now();
            for i in 0..self.slots.len() {
                if !self.stopping && self.slots[i].due.is_some_and(|d| d <= now) {
                    self.start(i);
                }
                self.kill_when_due(i, now);
            }
            if self.stopping {
                self.stop_next();
                if self.slots.iter().all(|s| s.run.is_none()) {
                    self.log.say("INFO", "every program has ended");
                    return;
                }
            }
            if self.cover.until.is_some_and(|t| t <= now) {
                self.cover.end();
            }
            let next = (self.slots.iter())
                .flat_map(|s| [s.due, s.run.as_ref().and_then(|r| r.kill_at)])
                .chain([self.cover.until])
                .flatten()
                .min();
            let event = match next {
                Some(t) => self
                    .rx
                    .recv_timeout(t.saturating_duration_since(Instant::now())),
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            // (`Disconnected` can't be: this holds a sender.)
            match event {
                Ok(Event::Said(role, number, said)) => self.said(role, number, said),
                Ok(Event::Ended(role, number, why)) => self.ended(role, number, why),
                Ok(Event::Stop(why)) => self.stop(&why),
                Err(_) => {}
            }
        }
    }

    /// Slot `role`'s index while run `number` is its present one.
    fn of(&self, role: Role, number: u64) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| s.plan.role == role && s.run.as_ref().is_some_and(|r| r.number == number))
    }

    fn start(&mut self, i: usize) {
        self.runs += 1;
        let number = self.runs;
        self.slots[i].due = None;
        match self.spawn(i, number) {
            Ok((run, pid)) => {
                let slot = &mut self.slots[i];
                slot.run = Some(run);
                slot.entry.status.pid = Some(pid);
                slot.entry.status.starts_again_at = None;
                self.state(i, ProgramState::Starting);
                let role = self.slots[i].plan.role;
                self.log
                    .say("INFO", &format!("{role} started (process {pid})"));
            }
            Err(e) => self.down(i, Duration::ZERO, format!("couldn't be started: {e}"), None),
        }
        self.tell();
    }

    fn spawn(&self, i: usize, number: u64) -> std::io::Result<(Run, u32)> {
        let plan = &self.slots[i].plan;
        let role = plan.role;
        let mut cmd = Command::new(&self.program);
        cmd.args(&plan.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        os::prepare(&mut cmd, &format!("vesper-{role}"));
        let mut child = cmd.spawn()?;
        let family = match os::Family::of(&child) {
            Ok(f) => Arc::new(f),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        let pid = child.id();
        let out = Arc::new(Outbox::default());
        out.change(|w| {
            w.hello = Some(Hello {
                key: self.key.clone(),
                place: self.folder.place(role.as_str()),
                version: self.version.clone(),
                epoch: self.epoch,
                folder: self.folder.path().to_owned(),
            });
        });
        if plan.hears_log {
            self.log.heard_by(out.clone());
        }
        let error = Arc::new(Mutex::new(LastError::default()));
        // Dropped by each reader once its pipe is at its end.
        let (read, done) = channel::<()>();
        let threads = (|| {
            let stdin = child.stdin.take().expect("piped");
            let o = out.clone();
            thread(role, "in", move || o.write(stdin))?;
            let stdout = child.stdout.take().expect("piped");
            let (log, err, tx, r) = (
                self.log.clone(),
                error.clone(),
                self.tx.clone(),
                read.clone(),
            );
            thread(role, "out", move || {
                let _read = r;
                lines(stdout, |l| match FromProgram::read(l) {
                    Some(m) => {
                        let _ = tx.send(Event::Said(role, number, m));
                    }
                    None => heard(&log, &err, role, l),
                });
            })?;
            let stderr = child.stderr.take().expect("piped");
            let (log, err) = (self.log.clone(), error.clone());
            thread(role, "err", move || {
                let _read = read;
                lines(stderr, |l| heard(&log, &err, role, l));
            })
        })();
        if let Err(e) = threads {
            family.kill();
            let _ = child.wait();
            out.change(|w| w.closed = true);
            return Err(e);
        }
        let (f, tx, o) = (family.clone(), self.tx.clone(), out.clone());
        thread(role, "end", move || {
            let why = match f.wait(&mut child) {
                Ok(st) => os::why(st),
                Err(e) => format!("was lost sight of ({e})"),
            };
            // Its last words: until its pipes are at their end, and not for long (something it
            // started may still hold them).
            let _ = done.recv_timeout(Duration::from_millis(500));
            o.change(|w| w.closed = true);
            let _ = tx.send(Event::Ended(role, number, why));
        })
        .inspect_err(|_| family.kill())?;
        Ok((
            Run {
                number,
                started: Instant::now(),
                family,
                out,
                error,
                kill_at: None,
            },
            pid,
        ))
    }

    fn said(&mut self, role: Role, number: u64, said: FromProgram) {
        let Some(i) = self.of(role, number) else {
            return;
        };
        let address = match said {
            FromProgram::Ready { address } => address,
            FromProgram::Hangs { role: which, pid } => return self.hangs(role, which, pid),
            FromProgram::Covers { places } => return self.cover.at(places),
            FromProgram::Off { roles } if role == Role::Control => return self.switch(&roles),
            FromProgram::Restart { role: which } if role == Role::Control => {
                return self.restart(which);
            }
            FromProgram::Off { .. } | FromProgram::Restart { .. } => return,
        };
        if role == Role::Display && self.cover.child.is_some() {
            self.cover.until = Some(Instant::now() + Cover::LONGEST);
        }
        self.slots[i].entry.address = address;
        self.slots[i].entry.status.text = None;
        // (It may have been told to end meanwhile.)
        if (self.slots[i].run.as_ref()).is_some_and(|r| r.kill_at.is_none()) && !self.stopping {
            self.state(i, ProgramState::Running);
            let up = self.slots[i].run.as_ref().map(|r| r.started.elapsed());
            self.log.say(
                "INFO",
                &format!("{role} is ready after {:.1?}", up.unwrap_or_default()),
            );
        }
        self.tell();
    }

    /// `by` says that run `pid` of `role` hangs.
    fn hangs(&mut self, by: Role, role: Role, pid: u32) {
        let run = (self.slots.iter())
            .find(|s| s.plan.role == role && s.entry.status.pid == Some(pid))
            .and_then(|s| s.run.as_ref());
        // (Gone meanwhile, or already told to stop.)
        let Some(run) = run.filter(|r| !self.stopping && r.kill_at.is_none()) else {
            return;
        };
        let text = format!("{role} (process {pid}) doesn't answer {by} any more: killed");
        self.log.say("ERROR", &text);
        lock(&run.error).text = Some("it didn't answer any more".into());
        run.family.kill();
    }

    /// `off` are turned off, and no others.
    fn switch(&mut self, off: &[Role]) {
        if self.stopping {
            return;
        }
        for i in 0..self.slots.len() {
            let s = &mut self.slots[i];
            // (Control is who turns the others on again.)
            let to = off.contains(&s.plan.role) && s.plan.role != Role::Control;
            if s.off == to {
                continue;
            }
            s.off = to;
            s.failed = 0;
            let what = if to { "off" } else { "on" };
            (self.log).say("INFO", &format!("{} is turned {what}", s.plan.role));
            match (&mut s.run, to) {
                (Some(r), true) => {
                    r.end(Ending::Off, s.plan.time_to_stop);
                    s.entry.status.text = None;
                    self.state(i, ProgramState::Stopping);
                }
                (None, true) => self.parked(i),
                // (One still ending is started once it has.)
                (Some(_), false) => {}
                (None, false) => {
                    s.due = Some(Instant::now());
                    self.state(i, ProgramState::Starting);
                }
            }
        }
        self.tell();
    }

    /// Program `i` is turned off and has ended.
    fn parked(&mut self, i: usize) {
        let s = &mut self.slots[i];
        s.due = None;
        let st = &mut s.entry.status;
        st.starts_again_at = None;
        st.text = None;
        st.ended = None;
        if s.plan.role == Role::Display {
            // Its pictures go, and nothing takes their place.
            self.cover.places.clear();
            self.cover.end();
            #[cfg(unix)]
            if let Some(h) = &self.held {
                h.clear();
            }
        }
        // Nor does its next run go on from this one.
        let kept = format!("{}-", s.plan.role);
        for f in (std::fs::read_dir(self.folder.path()).into_iter().flatten()).flatten() {
            if f.file_name().to_string_lossy().starts_with(&kept) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        self.state(i, ProgramState::Off);
    }

    /// Has `role` stop in order and start again.
    fn restart(&mut self, role: Role) {
        let Some(i) = (self.slots.iter()).position(|s| s.plan.role == role && !s.off) else {
            return;
        };
        if self.stopping {
            return;
        }
        (self.log).say("INFO", &format!("{role} is started again, as asked"));
        let s = &mut self.slots[i];
        match &mut s.run {
            Some(r) => {
                r.end(Ending::Stop, s.plan.time_to_stop);
                self.state(i, ProgramState::Stopping);
            }
            None => s.due = Some(Instant::now()),
        }
        self.tell();
    }

    fn ended(&mut self, role: Role, number: u64, why: String) {
        let Some(i) = self.of(role, number) else {
            return;
        };
        let run = self.slots[i].run.take().expect("its present run");
        self.slots[i].entry.address = None;
        self.slots[i].entry.status.pid = None;
        if self.stopping {
            self.log.say("INFO", &format!("{role} {why}"));
            if self.slots[i].off {
                self.state(i, ProgramState::Off);
            }
        } else if self.slots[i].off {
            self.log.say("INFO", &format!("{role} {why}: it is off"));
            self.parked(i);
        } else {
            if role == Role::Display
                && let Err(e) = self.cover.put(&self.program, self.cover_flag)
            {
                self.log
                    .say("WARN", &format!("no black windows over the desktop: {e}"));
            }
            if run.kill_at.is_some() {
                // Told to, to be started again: no crash.
                self.log.say("INFO", &format!("{role} {why}"));
                let s = &mut self.slots[i];
                s.failed = 0;
                s.due = Some(Instant::now());
                s.entry.status.text = None;
                s.entry.status.ended = None;
                self.state(i, ProgramState::Starting);
            } else {
                let error = lock(&run.error).text.clone();
                self.down(i, run.started.elapsed(), why, error);
            }
        }
        self.tell();
    }

    /// A program is down after a run of `ran`: when it is started again.
    fn down(&mut self, i: usize, ran: Duration, why: String, error: Option<String>) {
        let slot = &mut self.slots[i];
        let (wait, failed) = self.waits.after(ran, slot.failed);
        slot.failed = failed;
        slot.due = Some(Instant::now() + wait);
        let role = slot.plan.role;
        let again = if wait.is_zero() {
            "started again now".to_owned()
        } else {
            format!("started again in {} s", wait.as_secs_f64())
        };
        let said = (error.as_ref()).map_or(String::new(), |e| format!("; its last error: {e}"));
        self.log
            .say("ERROR", &format!("{role} {why}: {again}{said}"));
        let st = &mut slot.entry.status;
        st.restarts += 1;
        st.pid = None;
        st.starts_again_at =
            Some((chrono::Utc::now() + wait).to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
        st.text = Some(meaning(role).to_owned());
        let at = now();
        st.crashes = crashes_lately(&st.crashes).cloned().collect();
        st.crashes.push(ProgramEnd {
            at: at.clone(),
            why: why.clone(),
            error: None,
        });
        let over = st.crashes.len().saturating_sub(CRASHES_KEPT);
        st.crashes.drain(..over);
        st.ended = Some(ProgramEnd { at, why, error });
        self.state(i, ProgramState::Down);
    }

    fn state(&mut self, i: usize, state: ProgramState) {
        let st = &mut self.slots[i].entry.status;
        if st.state != state {
            st.state = state;
            st.since = now();
        }
    }

    /// Tells every program how all of them do.
    fn tell(&self) {
        let all: Vec<Entry> = self.slots.iter().map(|s| s.entry.clone()).collect();
        *lock(&self.seen) = all.clone();
        for r in self.slots.iter().filter_map(|s| s.run.as_ref()) {
            r.out.change(|w| w.programs = Some(all.clone()));
        }
    }

    fn stop(&mut self, why: &str) {
        if self.stopping {
            self.log
                .say("WARN", &format!("{why} again: killing what still runs"));
            for r in self.slots.iter().filter_map(|s| s.run.as_ref()) {
                r.family.kill();
            }
            return;
        }
        self.log.say("INFO", &format!("{why}: stopping"));
        self.stopping = true;
        for i in 0..self.slots.len() {
            self.slots[i].due = None;
            self.slots[i].entry.status.starts_again_at = None;
            self.slots[i].entry.status.text = None;
            if !self.slots[i].off || self.slots[i].run.is_some() {
                self.state(i, ProgramState::Stopping);
            }
        }
        self.tell();
    }

    /// Tells the programs of the lowest step still running to stop.
    fn stop_next(&mut self) {
        let step = (self.slots.iter())
            .filter(|s| s.run.is_some())
            .map(|s| s.plan.step)
            .min();
        for s in self.slots.iter_mut().filter(|s| Some(s.plan.step) == step) {
            if let Some(r) = &mut s.run {
                r.end(Ending::Stop, s.plan.time_to_stop);
            }
        }
    }

    /// Kills a program that was told to stop and hasn't in its time.
    fn kill_when_due(&mut self, i: usize, now: Instant) {
        let s = &mut self.slots[i];
        let Some(r) = &mut s.run else { return };
        if r.kill_at.is_some_and(|t| t <= now) {
            r.family.kill();
            // (Again should it still be there.)
            r.kill_at = Some(now + Duration::from_secs(1));
            self.log.say(
                "WARN",
                &format!(
                    "{} didn't stop within {:?}: killed",
                    s.plan.role, s.plan.time_to_stop
                ),
            );
        }
    }
}

/// What it means that `role` is down.
fn meaning(role: Role) -> &'static str {
    match role {
        Role::Node => {
            "This server's IDN connection stopped and is starting again. Sound, stream and \
             screens go on; new IDN connections wait until it is back."
        }
        Role::Desk => {
            "This server's sound desk stopped and is starting again. The sound mixed in Cantor | Live \
             is silent until it is back, in a few seconds."
        }
        Role::Display => {
            "The screens stopped and are starting again. Pictures and sound come back by \
             themselves in a few seconds. A recording or stream of a screen goes on meanwhile, \
             with the last picture and without sound."
        }
        Role::Switcher => {
            "The livestream switcher, which also records and streams the screens, stopped and is \
             starting again. Streams are cut off for a few seconds; what was live or recording \
             goes on by itself, a recording in a second file. The room's sound and the screens \
             go on."
        }
        Role::Control => "The server's control stopped and is starting again.",
    }
}

/// A line of a program's log.
fn heard(log: &Log, error: &Mutex<LastError>, role: Role, line: &str) {
    if line.is_empty() {
        return;
    }
    lock(error).hear(line);
    log.line(role.as_str(), line);
}

fn thread(
    role: Role,
    what: &str,
    f: impl FnOnce() + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name(format!("{role}-{what}"))
        .spawn(f)
}

/// The longest line taken whole: a longer one comes in pieces.
const LINE: u64 = 64 << 10;

/// Each line of `from` until its end.
fn lines(from: impl Read, mut each: impl FnMut(&str)) {
    let mut from = BufReader::new(from);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match from.by_ref().take(LINE).read_until(b'\n', &mut buf) {
            Ok(0) => return,
            Ok(_) => each(String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r'])),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Stops the starter at SIGTERM or Ctrl-C (Windows: Ctrl-C), from a thread of its own.
pub fn stop_on_signals(handle: Handle) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                // (SIGTERM then ends the starter at once, and its programs themselves.)
                Err(e) => return eprintln!("no signals can be heard: {e}"),
            };
            rt.block_on(async {
                #[cfg(unix)]
                {
                    use tokio::signal::unix::{SignalKind, signal};
                    let (Ok(mut term), Ok(mut int)) = (
                        signal(SignalKind::terminate()),
                        signal(SignalKind::interrupt()),
                    ) else {
                        return eprintln!("no signals can be heard");
                    };
                    loop {
                        tokio::select! {
                            _ = term.recv() => handle.stop("SIGTERM"),
                            _ = int.recv() => handle.stop("Ctrl-C"),
                        }
                    }
                }
                // (Without a console to send it, the handler may not install: the process runs
                // until it is ended.)
                #[cfg(not(unix))]
                while tokio::signal::ctrl_c().await.is_ok() {
                    handle.stop("Ctrl-C");
                }
            });
        })?;
    Ok(())
}

/// The address of `role` in `entries`, while it answers.
pub fn address_of(entries: &[Entry], role: Role) -> Option<Address> {
    entries
        .iter()
        .find(|e| e.status.role == role)
        .and_then(|e| e.address.clone())
}

/// Opens the log file of a new run: the last run's becomes `<file>.old`.
pub fn open_log_file(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        let mut old = path.as_os_str().to_owned();
        old.push(".old");
        let _ = std::fs::rename(path, old);
    }
    std::fs::File::create(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Black windows from the crash until the next run has its pictures in the same places.
    #[cfg(unix)]
    #[test]
    fn the_cover_is_there_until_every_picture_is_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (program, args) = (dir.path().join("cover"), dir.path().join("args"));
        let script = format!(
            "#!/bin/sh\necho \"$@\" > {}\nexec sleep 60\n",
            args.display()
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (a, b) = ([0, 0, 10, 10], [-10, 0, 10, 10]);
        let mut c = Cover::default();
        c.put(&program, Some("--cover")).unwrap();
        assert!(c.child.is_none(), "no pictures on the desktop");
        c.at(vec![a, b]);
        c.put(&program, None).unwrap();
        assert!(c.child.is_none(), "not on this system");
        c.put(&program, Some("--cover")).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !std::fs::read_to_string(&args).is_ok_and(|s| s.ends_with('\n')) {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        let given = std::fs::read_to_string(&args).unwrap();
        assert_eq!(given, "--cover 0,0,10,10 -10,0,10,10\n");
        c.at(vec![a]);
        assert!(c.child.is_some(), "one is missing");
        c.at(vec![b, a]);
        assert!(c.child.is_none());
    }

    #[test]
    fn the_waits_grow_and_start_again_after_a_minute() {
        let w = Waits::default();
        let s = Duration::from_secs;
        let mut failed = 0;
        let mut waited = Vec::new();
        for _ in 0..8 {
            let (wait, f) = w.after(s(3), failed);
            waited.push(wait.as_secs());
            failed = f;
        }
        assert_eq!(waited, [0, 1, 2, 5, 10, 30, 30, 30]);
        assert_eq!(w.after(s(59), failed).0, s(30));
        assert_eq!(w.after(s(60), failed), (s(0), 1), "ran for a minute");
    }

    fn last(lines: &[&str]) -> Option<String> {
        let mut e = LastError::default();
        lines.iter().for_each(|l| e.hear(l));
        e.text
    }

    #[test]
    fn the_last_error_is_found_in_the_log() {
        assert_eq!(last(&["2026-01-01T00:00:00Z  INFO all is well"]), None);
        assert_eq!(
            last(&[
                "2026-01-01T00:00:00Z ERROR vesper: no disk",
                "2026-01-01T00:00:00Z  INFO goes on",
            ])
            .as_deref(),
            Some("2026-01-01T00:00:00Z ERROR vesper: no disk")
        );
        assert_eq!(
            last(&[
                "thread 'main' (7) panicked at src/a.rs:1:2:",
                "it broke",
                "note: run with"
            ])
            .as_deref(),
            Some("thread 'main' (7) panicked at src/a.rs:1:2: it broke")
        );
        assert_eq!(
            last(&["Error: the port is taken"]).as_deref(),
            Some("Error: the port is taken")
        );
        let long = last(&[&format!("Error: {}", "ü".repeat(900))]).unwrap();
        assert!(long.len() <= ERROR_LENGTH + 3 && long.ends_with('…'));
    }

    #[test]
    fn lines_come_whole_and_a_long_one_in_pieces() {
        let mut got = Vec::new();
        lines(&b"one\r\ntwo\n\xff\nlast"[..], |l| got.push(l.to_owned()));
        assert_eq!(got, ["one", "two", "\u{fffd}", "last"]);
        let long = "x".repeat(LINE as usize + 5);
        got.clear();
        lines(long.as_bytes(), |l| got.push(l.to_owned()));
        assert_eq!(
            got.iter().map(String::len).collect::<Vec<_>>(),
            [LINE as usize, 5]
        );
    }
}

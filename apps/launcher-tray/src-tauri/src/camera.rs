//! Vesper Camera in the person's session: runs IDN's `idn-display SOURCE --virtual-camera`, the
//! program that is the webcam while it runs (it belongs in the session of whoever uses the
//! camera, so the tray starts it, never the service).
//!
//! The Launcher service says what to run (`GET /launcher/v1/camera`: `on`, `run`, `keep`), asked
//! every two seconds; the [`Keeper`] makes it so and says how it goes
//! (`POST /launcher/v1/camera/run`), which the Launcher's window puts in words:
//!
//! - one program at a time; another source (or another IDN Node to get it through) ends it and
//!   starts it again;
//! - one that ends by itself is started again after a wait that grows ([`WAITS`]); its last lines
//!   are kept to say why;
//! - while the service doesn't answer (an update of the Launcher), what runs goes on;
//! - it ends with the tray app, however that ends: Windows by a job object, Linux by the
//!   parent-death signal.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The waits before the program is started again: after the first time it ended by itself, the
/// second, … and the last from then on.
const WAITS: [u64; 6] = [1, 2, 5, 10, 30, 60];
/// It ran this long: the next wait is the first again.
const RAN_WELL: Duration = Duration::from_secs(60);
/// It ran this long: it runs (one that can't goes on ending at once).
const STARTED: Duration = Duration::from_secs(3);
/// The lines kept of what it wrote.
const LINES: usize = 12;
/// How often the service is told how it goes, when nothing changed.
const TELL: Duration = Duration::from_secs(5);

/// What to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The IDN source, `HOST (name)`.
    pub source: String,
    /// The IDN Node to use (`None`: the machine's own).
    pub node: Option<String>,
    /// The camera's device (Linux).
    pub device: Option<String>,
}

/// What the service wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// No camera.
    Off,
    /// As it is now.
    Keep,
    /// This one.
    Run(Run),
}

/// What the service's answer (`None`: it gave none) asks for.
pub fn wanted(view: Option<&serde_json::Value>) -> Want {
    let Some(v) = view else { return Want::Keep };
    if v["on"].as_bool() != Some(true) {
        return Want::Off;
    }
    let text = |k: &str| v["run"][k].as_str().map(str::to_string);
    match text("source") {
        // (Never an option of the program's.)
        Some(source) if !source.is_empty() && !source.starts_with('-') => Want::Run(Run {
            source,
            node: text("node"),
            device: text("device"),
        }),
        _ if v["keep"].as_bool() == Some(true) => Want::Keep,
        _ => Want::Off,
    }
}

/// The program's arguments. (The camera's name is built in: `packaging/vesper-camera.env`.)
fn arguments(r: &Run) -> Vec<String> {
    let mut a = vec![r.source.clone(), "--virtual-camera".into()];
    if let Some(d) = &r.device {
        a.extend(["--camera-device".into(), d.clone()]);
    }
    a
}

/// Where the Launcher's installer puts the program.
pub fn program() -> PathBuf {
    if cfg!(windows) {
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
            .unwrap_or_default()
            .join("camera")
            .join("idn-display.exe")
    } else {
        "/usr/lib/vesper-launcher/idn-display".into()
    }
}

/// How the program goes, as the service is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// `off`, `starting`, `running`, `stopped` or `missing`.
    pub state: &'static str,
    /// Its last lines, or why it didn't start.
    pub lines: Vec<String>,
}

impl Report {
    fn json(&self) -> String {
        serde_json::json!({ "state": self.state, "lines": self.lines }).to_string()
    }
}

type Lines = Arc<Mutex<VecDeque<String>>>;

struct Running {
    run: Run,
    child: Child,
    since: Instant,
    lines: Lines,
    /// Reading what it writes.
    readers: Vec<std::thread::JoinHandle<()>>,
    /// Ends the program with this one.
    #[cfg(windows)]
    _job: Option<job::Job>,
}

/// Runs the program and starts it again.
pub struct Keeper {
    program: PathBuf,
    now: Option<Running>,
    /// How often it ended by itself, one after the other.
    ended: usize,
    /// Not started again before.
    not_before: Option<Instant>,
    /// Why it doesn't run.
    why: Option<Report>,
}

impl Keeper {
    pub fn new(program: PathBuf) -> Self {
        Keeper {
            program,
            now: None,
            ended: 0,
            not_before: None,
            why: None,
        }
    }

    /// Makes `want` so; how it goes. Called every little while.
    pub fn tick(&mut self, want: &Want) -> Report {
        let run = match want {
            Want::Off => {
                self.stop();
                return Report {
                    state: "off",
                    lines: Vec::new(),
                };
            }
            Want::Run(r) => Some(r),
            Want::Keep => None,
        };
        if let (Some(run), Some(now)) = (run, &self.now) {
            if now.run != *run {
                self.stop();
            }
        }
        self.look();
        let due = self.not_before.is_none_or(|t| Instant::now() >= t);
        if let (Some(run), None, true) = (run, &self.now, due) {
            self.start(run);
        }
        match (&self.now, &self.why) {
            (Some(n), why) if n.since.elapsed() < STARTED => why.clone().unwrap_or(Report {
                state: "starting",
                lines: Vec::new(),
            }),
            (Some(n), _) => Report {
                state: "running",
                lines: last(&n.lines),
            },
            (None, Some(why)) => why.clone(),
            (None, None) => Report {
                state: "off",
                lines: Vec::new(),
            },
        }
    }

    /// Ends the program; the next start is at once.
    pub fn stop(&mut self) {
        if let Some(mut n) = self.now.take() {
            let _ = n.child.kill();
            let _ = n.child.wait();
        }
        (self.ended, self.not_before, self.why) = (0, None, None);
    }

    /// Notes when it ended by itself.
    fn look(&mut self) {
        let Some(n) = &mut self.now else { return };
        let status = match n.child.try_wait() {
            Ok(None) => return,
            Ok(Some(s)) => s.to_string(),
            Err(e) => e.to_string(),
        };
        let Some(n) = self.now.take() else { return };
        for r in n.readers {
            let _ = r.join();
        }
        let mut lines = last(&n.lines);
        lines.push(format!("(ended: {status})"));
        crate::log(&format!(
            "the camera's program ended: {}",
            lines.join(" / ")
        ));
        if n.since.elapsed() >= RAN_WELL {
            self.ended = 0;
        }
        self.wait_for_next(Report {
            state: "stopped",
            lines,
        });
    }

    fn wait_for_next(&mut self, why: Report) {
        let wait = WAITS[self.ended.min(WAITS.len() - 1)];
        self.ended += 1;
        self.not_before = Some(Instant::now() + Duration::from_secs(wait));
        self.why = Some(why);
    }

    fn start(&mut self, run: &Run) {
        match spawn(&self.program, run) {
            Ok(n) => self.now = Some(n),
            Err(e) => {
                let why = format!("{}: {e}", self.program.display());
                if self.ended == 0 {
                    crate::log(&format!("the camera's program didn't start: {why}"));
                }
                self.wait_for_next(Report {
                    state: "missing",
                    lines: vec![why],
                });
            }
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

fn last(lines: &Lines) -> Vec<String> {
    let l = lines.lock().unwrap_or_else(|e| e.into_inner());
    l.iter().cloned().collect()
}

fn spawn(program: &Path, run: &Run) -> std::io::Result<Running> {
    let mut c = Command::new(program);
    c.args(arguments(run))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(node) = &run.node {
        // (IDN's way to name the Node a program uses: the site's encryption comes from it.)
        c.env("IDN_NODE", node);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: only calls prctl, which is async-signal-safe, between fork and exec.
        unsafe {
            c.pre_exec(|| {
                // (Sent when the thread that started it ends: the camera's own, as long as the
                // tray runs.)
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW.
        c.creation_flags(0x0800_0000);
    }
    let mut child = c.spawn()?;
    #[cfg(windows)]
    let _job = job::Job::with(&child);
    let lines = Lines::default();
    let mut readers = Vec::new();
    readers.extend(child.stdout.take().map(|o| keep_lines(o, &lines)));
    readers.extend(child.stderr.take().map(|o| keep_lines(o, &lines)));
    Ok(Running {
        run: run.clone(),
        child,
        since: Instant::now(),
        lines,
        readers,
        #[cfg(windows)]
        _job,
    })
}

/// Reads what the program writes (it would stop at a full pipe), keeping the last lines.
fn keep_lines(from: impl Read + Send + 'static, to: &Lines) -> std::thread::JoinHandle<()> {
    let to = to.clone();
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line).trim().to_string();
            line.clear();
            if text.is_empty() {
                continue;
            }
            let mut l = to.lock().unwrap_or_else(|e| e.into_inner());
            if l.len() == LINES {
                l.pop_front();
            }
            l.push_back(text);
        }
    })
}

#[cfg(windows)]
mod job {
    //! A job object that ends the processes in it when its last handle is closed: when the tray
    //! app ends, however it does.
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct Job(HANDLE);

    // SAFETY: a kernel handle, used and closed by its one owner.
    unsafe impl Send for Job {}

    impl Job {
        /// A job with `child` in it (`None`: Windows refused, and it is ended by hand only).
        pub fn with(child: &std::process::Child) -> Option<Job> {
            // SAFETY: plain Win32 calls with an owned, correctly sized structure; the job's
            // handle is closed by `Drop`.
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let job = Job(h);
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                );
                (set != 0 && AssignProcessToJobObject(h, child.as_raw_handle()) != 0).then_some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle made in `with`, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// The camera's own thread, as long as the tray runs.
pub fn watch() {
    let addr = crate::api_addr();
    let mut keeper = Keeper::new(program());
    let mut told: Option<(Report, Instant)> = None;
    loop {
        let view = crate::get_json(addr, "/launcher/v1/camera");
        let report = keeper.tick(&wanted(view.as_ref()));
        let same = |(r, at): &(Report, Instant)| *r == report && at.elapsed() < TELL;
        if view.is_some() && !told.as_ref().is_some_and(same) {
            crate::post_json(addr, "/launcher/v1/camera/run", &report.json());
            told = Some((report, Instant::now()));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stand-in for idn-display: notes each start (its arguments and Node) in `starts`, then
    /// does `then`.
    fn fake(dir: &Path, then: &str) -> PathBuf {
        let p = dir.join("idn-display");
        let starts = dir.join("starts");
        // (Written by another process: see `test_program` in the Launcher's crate.)
        let text = format!(
            "#!/bin/sh\necho \"$$|$IDN_NODE|$*\" >> '{}'\n{then}\n",
            starts.display()
        );
        let ok = Command::new("/bin/sh")
            .args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&p)
            .arg(text)
            .status()
            .unwrap();
        assert!(ok.success());
        p
    }

    fn starts(dir: &Path) -> Vec<String> {
        let t = std::fs::read_to_string(dir.join("starts")).unwrap_or_default();
        t.lines().map(str::to_string).collect()
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vesper-camera-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(source: &str) -> Want {
        Want::Run(Run {
            source: source.into(),
            node: Some("/run/test-node.sock".into()),
            device: Some("/dev/video61".into()),
        })
    }

    /// Ticks until `done`, 10 s at most.
    fn until(k: &mut Keeper, want: &Want, what: &str, done: impl Fn(&Report) -> bool) -> Report {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let r = k.tick(want);
            if done(&r) {
                return r;
            }
            assert!(Instant::now() < end, "{what}: {r:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn alive(pid: &str) -> bool {
        // (A zombie has ended.)
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|s| !s.rsplit(')').next().unwrap_or("").trim().starts_with('Z'))
    }

    #[test]
    fn what_the_service_asks_for() {
        assert_eq!(wanted(None), Want::Keep, "no answer: as it is");
        assert_eq!(
            wanted(Some(&json!({"on": false, "run": {"source": "A (B)"}}))),
            Want::Off
        );
        assert_eq!(wanted(Some(&json!({"on": true, "keep": false}))), Want::Off);
        assert_eq!(wanted(Some(&json!({"on": true, "keep": true}))), Want::Keep);
        assert_eq!(
            wanted(Some(&json!({"on": true, "run": {"source": "--service"}}))),
            Want::Off,
            "never an option"
        );
        let Want::Run(r) = wanted(Some(
            &json!({"on": true, "run": {"source": "BOOTH (Main)", "device": "/dev/video61"}}),
        )) else {
            panic!("runs");
        };
        assert_eq!(
            arguments(&r),
            [
                "BOOTH (Main)",
                "--virtual-camera",
                "--camera-device",
                "/dev/video61"
            ]
        );
    }

    #[test]
    fn one_program_runs_and_another_source_starts_it_again() {
        let d = folder("one");
        let mut k = Keeper::new(fake(&d, "echo hello; exec sleep 60"));
        until(&mut k, &run("BOOTH (Main)"), "started", |_| {
            starts(&d).len() == 1
        });
        until(&mut k, &run("BOOTH (Main)"), "runs", |r| {
            r.state == "running" && r.lines == ["hello"]
        });
        // The service doesn't answer: it goes on.
        assert_eq!(k.tick(&Want::Keep).state, "running");
        let first = starts(&d);
        assert_eq!(first.len(), 1, "one only: {first:?}");
        assert!(first[0].ends_with(
            "|/run/test-node.sock|BOOTH (Main) --virtual-camera --camera-device /dev/video61"
        ));
        let pid = first[0].split('|').next().unwrap();
        assert!(alive(pid));
        assert_eq!(k.tick(&run("BOOTH (Stage)")).state, "starting");
        assert!(!alive(pid), "the first one ended");
        until(&mut k, &run("BOOTH (Stage)"), "the other", |_| {
            starts(&d).len() == 2
        });
        // Off: gone.
        assert_eq!(k.tick(&Want::Off).state, "off");
        let second = starts(&d)[1].split('|').next().unwrap().to_string();
        assert!(!alive(&second));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn one_that_ends_is_started_again_after_growing_waits() {
        let d = folder("again");
        let mut k = Keeper::new(fake(&d, "echo starting; echo 'no camera here' >&2; exit 3"));
        let want = run("BOOTH (Main)");
        let r = until(&mut k, &want, "ended", |r| r.state == "stopped");
        assert!(r.lines.iter().any(|l| l == "no camera here"), "{r:?}");
        assert!(r.lines.last().unwrap().contains('3'), "{r:?}");
        let wait = |k: &Keeper| {
            let t = k.not_before.unwrap();
            t.saturating_duration_since(Instant::now()).as_secs_f32()
        };
        assert!(wait(&k) <= 1.0);
        // Said while it is tried again too, so that the words don't change back and forth.
        until(&mut k, &want, "the second", |r| {
            assert_eq!(r.state, "stopped");
            starts(&d).len() == 2
        });
        until(&mut k, &want, "ended again", |_| {
            k_ended(&d) && starts(&d).len() == 2
        });
        k.look();
        while k.now.is_some() {
            k.look();
        }
        assert!(wait(&k) > 1.0 && wait(&k) <= 2.0, "{}", wait(&k));
        assert_eq!(k.ended, 2);
        k.ended = 40;
        k.wait_for_next(r);
        assert!(wait(&k) > 58.0 && wait(&k) <= 60.0, "at most a minute");
        // Switched off and on: at once.
        k.tick(&Want::Off);
        assert!(k.not_before.is_none() && k.ended == 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Every start noted has ended.
    fn k_ended(d: &Path) -> bool {
        starts(d)
            .iter()
            .all(|s| !alive(s.split('|').next().unwrap()))
    }

    #[test]
    fn a_missing_program_is_said_and_looked_for_again() {
        let d = folder("missing");
        let mut k = Keeper::new(d.join("idn-display"));
        let want = run("BOOTH (Main)");
        let r = k.tick(&want);
        assert_eq!(r.state, "missing");
        assert!(r.lines[0].contains("idn-display"), "{r:?}");
        fake(&d, "exec sleep 60");
        until(&mut k, &want, "found", |_| starts(&d).len() == 1);
        drop(k);
        assert!(k_ended(&d), "it ends with the tray app");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

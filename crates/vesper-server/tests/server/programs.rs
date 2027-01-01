//! The server as several programs (`docs/PROGRAMS-PLAN.md`): the real `vesper`, its node or its
//! control program killed (its desk: `programs_desk`), stopped in order, and its starter killed.
//! Each has its own data, ports and Node endpoint, so a machine's real Node and server are never
//! touched. The times are printed (`PROGRAMS …`).
//!
//! ```text
//! cargo test -p vesper-server --test server programs:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::common::*;
use idn_open_protocol::node::Node;
use output::{IdnFinder, IdnReceiver};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) const PROGRAMS: &str = "/api/v1/server/programs";

/// A `vesper` with its programs, killed when dropped.
pub(crate) struct Vesper {
    pub(crate) starter: Child,
    pub(crate) addr: SocketAddr,
    pub(crate) endpoint: String,
    pub(crate) log: PathBuf,
    pub(crate) fx: Fixture,
    /// How long until the API answered with every program running.
    pub(crate) took: Duration,
    more: Vec<String>,
}

impl Drop for Vesper {
    fn drop(&mut self) {
        let _ = self.starter.kill();
        let _ = self.starter.wait();
        if std::thread::panicking() {
            let log = std::fs::read_to_string(&self.log).unwrap_or_default();
            eprintln!("--- the log of {} ---\n{log}", self.log.display());
        }
        let _ = std::fs::remove_file(&self.endpoint);
        let _ = std::fs::remove_dir_all(&self.fx.dir);
    }
}

impl Vesper {
    pub(crate) async fn start(tag: &str) -> Vesper {
        Vesper::start_with(tag, &[]).await
    }

    /// With more arguments.
    pub(crate) async fn start_with(tag: &str, more: &[&str]) -> Vesper {
        Vesper::start_in(fixture(tag), tag, more).await
    }

    /// With the data in `fx`.
    pub(crate) async fn start_in(fx: Fixture, tag: &str, more: &[&str]) -> Vesper {
        // Joins only what it is told to.
        let node = fx.dir.join(vesper_idn_host::STATE_DIR);
        std::fs::create_dir_all(&node).unwrap();
        std::fs::write(node.join("node.toml"), "auto_site = false\n").unwrap();
        let endpoint = std::env::temp_dir()
            .join(format!("vesper-{tag}-{}.sock", std::process::id()))
            .to_string_lossy()
            .into_owned();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let log = fx.dir.join("vesper.log");
        let more: Vec<String> = more.iter().map(|m| (*m).to_owned()).collect();
        let mut v = Vesper {
            starter: spawn(&fx, addr, &endpoint, &log, &more),
            addr,
            endpoint,
            log,
            fx,
            took: Duration::ZERO,
            more,
        };
        v.runs(tag).await;
        v
    }

    /// Started once more, its starter being gone, with the same data and ports.
    pub(crate) async fn start_again(&mut self) {
        self.starter = spawn(&self.fx, self.addr, &self.endpoint, &self.log, &self.more);
        self.runs("again").await;
    }

    /// Waits until everything runs.
    async fn runs(&mut self, tag: &str) {
        let (t0, v) = (Instant::now(), self);
        let addr = v.addr;
        let given = |a: &str| v.more.iter().any(|m| m == a);
        if given("--no-trust-localhost") || given("--one-process") {
            // (Nobody may ask for the programs, or there are none: the server answers, that is
            // all.)
            let end = Instant::now() + Duration::from_secs(60);
            while ask(addr, "/api/v1/server").await.is_none() {
                assert!(Instant::now() < end, "the server answers");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        } else {
            v.until("every program runs", 60, |p| {
                // (Cantor's isn't needed until it is turned on.)
                p.iter()
                    .all(|p| p["state"] == "running" || p["state"] == "off")
            })
            .await;
        }
        v.took = t0.elapsed();
        eprintln!("PROGRAMS {tag}: every program runs after {:.2?}", v.took);
        if v.took > Duration::from_secs(5) {
            eprintln!("--- a slow start ---\n{}", v.log());
        }
    }

    /// The programs, or nothing while control doesn't answer.
    pub(crate) async fn programs(&self) -> Vec<Value> {
        match ask(self.addr, PROGRAMS).await {
            Some(Value::Array(l)) => l,
            _ => Vec::new(),
        }
    }

    pub(crate) async fn until(
        &self,
        what: &str,
        secs: u64,
        ok: impl Fn(&[Value]) -> bool,
    ) -> Vec<Value> {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let now = self.programs().await;
            if !now.is_empty() && ok(&now) {
                return now;
            }
            assert!(Instant::now() < end, "{what}: not in {secs} s: {now:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub(crate) async fn pid(&self, role: &str) -> i32 {
        pid_of(&self.programs().await, role).unwrap_or_else(|| panic!("{role} runs"))
    }

    pub(crate) fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap()
    }
}

fn spawn(fx: &Fixture, addr: SocketAddr, endpoint: &str, log: &Path, more: &[String]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("--data")
        .arg(&fx.dir)
        .arg("--log-file")
        .arg(log)
        .args(["--listen", &addr.to_string(), "--audio-device", ""])
        .args(["--no-mdns", "--no-displays", "--no-site-manager"])
        .args(["--software", "--software-decode"])
        .args(["--idn-node-endpoint", endpoint])
        .args(more)
        .env("IDN_NODE", endpoint)
        // (Not asking the internet for releases.)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("vesper starts")
}

/// `GET path`, or nothing when nobody answers.
pub(crate) async fn ask(addr: SocketAddr, path: &str) -> Option<Value> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let asked = async {
        let mut s = tokio::net::TcpStream::connect(addr).await.ok()?;
        let req = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.ok()?;
        let mut b = Vec::new();
        s.read_to_end(&mut b).await.ok()?;
        let at = b.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        let from = b[at..].iter().position(|c| matches!(c, b'[' | b'{'))? + at;
        let to = b.iter().rposition(|c| matches!(c, b']' | b'}'))?;
        serde_json::from_slice(&b[from..=to]).ok()
    };
    tokio::time::timeout(Duration::from_secs(5), asked)
        .await
        .ok()?
}

pub(crate) fn of<'a>(programs: &'a [Value], role: &str) -> &'a Value {
    (programs.iter().find(|p| p["role"] == role)).unwrap_or_else(|| panic!("{role}: {programs:?}"))
}

pub(crate) fn pid_of(programs: &[Value], role: &str) -> Option<i32> {
    of(programs, role)["pid"].as_i64().map(|p| p as i32)
}

pub(crate) fn signal(pid: i32, signal: i32) {
    // SAFETY: a plain call; `pid` is a program this test started.
    assert_eq!(unsafe { libc::kill(pid, signal) }, 0, "process {pid}");
}

/// Whether process `pid` runs (a zombie doesn't).
pub(crate) fn runs(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| !s.rsplit(") ").next().unwrap_or("").starts_with('Z'))
}

/// Every process whose parent is `pid`, and theirs.
pub(crate) fn below(pid: i32) -> Vec<i32> {
    let mut all = vec![pid];
    let parents: Vec<(i32, i32)> = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(e.path().join("stat")).ok()?;
            let parent = stat.rsplit(") ").next()?.split(' ').nth(1)?.parse().ok()?;
            Some((pid, parent))
        })
        .collect();
    let mut i = 0;
    while i < all.len() {
        let p = all[i];
        all.extend(parents.iter().filter(|(_, q)| *q == p).map(|(c, _)| *c));
        i += 1;
    }
    all.remove(0);
    all
}

async fn node_answers(endpoint: &str) -> bool {
    let ep = endpoint.to_owned();
    tokio::task::spawn_blocking(move || Node::connect_to(&ep, "Vesper test").is_ok())
        .await
        .unwrap()
}

/// Receives source `name` until told to stop: when each picture came.
fn receive(name: String, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<Vec<Instant>> {
    std::thread::spawn(move || {
        let finder = IdnFinder::new().unwrap();
        let src = finder
            .find_by_name(&name, Duration::from_secs(30))
            .expect("the output is on the network");
        let mut rx = IdnReceiver::connect(&src.name).unwrap();
        let mut got = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            if rx
                .capture_video(Duration::from_millis(500))
                .unwrap()
                .is_some()
            {
                got.push(Instant::now());
            }
        }
        got
    })
}

fn longest_gap(at: &[Instant]) -> Duration {
    at.windows(2)
        .map(|w| w[1] - w[0])
        .max()
        .unwrap_or(Duration::MAX)
}

async fn add_output(v: &Vesper, name: &str) {
    let to = json!({"type": "idn", "sourceName": name});
    let r = http(
        v.addr,
        "POST",
        "/api/v1/outputs",
        &[],
        Some(json!({"screen": v.fx.audience.id, "transport": to})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
}

async fn site_node(v: &Vesper) -> Value {
    get_json(v.addr, "/api/v1/site").await["idnNode"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_program_killed_the_rest_goes_on_and_uses_the_new_one() {
    let v = Vesper::start("prog-node").await;
    let (node, control) = (v.pid("node").await, v.pid("control").await);
    assert_eq!(site_node(&v).await["mode"], "hosted");
    assert!(node_answers(&v.endpoint).await);

    // An output running and received, an app connected.
    let name = format!("PROG {}", std::process::id());
    add_output(&v, &name).await;
    let stop = Arc::new(AtomicBool::new(false));
    let pictures = receive(name, stop.clone());
    let mut app = Client::connect(v.addr, "protocolVersion=1").await;
    tokio::time::sleep(Duration::from_secs(4)).await;

    let killed = Instant::now();
    signal(node, libc::SIGKILL);
    let mut slowest = Duration::ZERO;
    let (mut back, mut hosted) = (None, None);
    while hosted.is_none() {
        assert!(
            killed.elapsed() < Duration::from_secs(30),
            "the Node is back"
        );
        let t = Instant::now();
        let p = get_json(v.addr, PROGRAMS).await;
        let mode = site_node(&v).await["mode"].clone();
        slowest = slowest.max(t.elapsed());
        let p = p.as_array().unwrap();
        assert_eq!(pid_of(p, "control"), Some(control), "control goes on");
        if back.is_none() && pid_of(p, "node") != Some(node) && of(p, "node")["state"] == "running"
        {
            back = Some(killed.elapsed());
        }
        if back.is_some() && mode == "hosted" {
            hosted = Some(killed.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    eprintln!(
        "PROGRAMS node killed: running again after {:.0?}, used by control after {:.0?}; \
         the slowest answer of the API meanwhile {:.0?}",
        back.unwrap(),
        hosted.unwrap(),
        slowest
    );
    assert!(slowest < Duration::from_secs(2), "{slowest:?}");
    let p = v.programs().await;
    let n = of(&p, "node");
    assert_eq!(n["restarts"], 1, "{n}");
    assert!(
        n["ended"]["why"].as_str().unwrap().contains("signal 9"),
        "{n}"
    );
    assert!(n.get("text").is_none(), "{n}");
    assert_eq!(of(&p, "control")["restarts"], 0);

    // The app: still connected, told in plain words that it went and that it is back.
    app.ok(json!({"type": "clearAll"})).await;
    let end = Instant::now() + Duration::from_secs(10);
    let said = |app: &Client| -> Vec<String> {
        (app.events.iter())
            .filter(|e| e["key"] == "program-node")
            .map(|e| e["message"].as_str().unwrap().to_owned())
            .collect()
    };
    while said(&app).len() < 2 {
        assert!(Instant::now() < end, "{:?}", app.events);
        app.ok(json!({"type": "clearAll"})).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let said = said(&app);
    assert!(said[0].contains("is starting again"), "{said:?}");
    assert!(said[1].contains("running again"), "{said:?}");

    // Programs find the new Node, and a new output goes on the network.
    assert!(node_answers(&v.endpoint).await);
    let second = format!("PROG AGAIN {}", std::process::id());
    add_output(&v, &second).await;
    let again = Arc::new(AtomicBool::new(false));
    let later = receive(second, again.clone());
    tokio::time::sleep(Duration::from_secs(4)).await;
    again.store(true, Ordering::Relaxed);
    stop.store(true, Ordering::Relaxed);
    let (pictures, later) =
        tokio::task::spawn_blocking(move || (pictures.join().unwrap(), later.join().unwrap()))
            .await
            .unwrap();
    assert!(
        later.len() > 10,
        "a new output is received: {}",
        later.len()
    );
    // The screens' program has the site's time from each of the two.
    let connected = v.log().matches("program connected: Vesper screens").count();
    assert_eq!(connected, 2, "{}", v.log());
    let before: Vec<_> = pictures.iter().copied().filter(|t| *t < killed).collect();
    let after: Vec<_> = (pictures.iter().copied())
        .filter(|t| *t + Duration::from_millis(500) >= killed)
        .collect();
    assert!(before.len() > 10 && after.len() > 10, "pictures both sides");
    eprintln!(
        "PROGRAMS the IDN output's longest gap between pictures: {:.0?} before the kill, {:.0?} \
         through it and after ({} pictures)",
        longest_gap(&before),
        longest_gap(&after),
        after.len()
    );
    assert!(
        longest_gap(&after) < longest_gap(&before).max(Duration::from_millis(200)) * 3,
        "the output goes on"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_control_program_killed_the_node_goes_on_and_is_taken_up_again() {
    let v = Vesper::start("prog-control").await;
    let (node, control) = (v.pid("node").await, v.pid("control").await);
    let killed = Instant::now();
    signal(control, libc::SIGKILL);
    // The Node runs on: the same process, answering all the while.
    let ep = v.endpoint.clone();
    let watch = tokio::spawn(async move {
        let mut asked = 0;
        while killed.elapsed() < Duration::from_secs(3) {
            assert!(node_answers(&ep).await, "the Node answers");
            asked += 1;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        asked
    });
    v.until("control is back", 60, |p| {
        of(p, "control")["state"] == "running" && pid_of(p, "control") != Some(control)
    })
    .await;
    eprintln!(
        "PROGRAMS control killed: every program runs again after {:.2?} (the first start took {:.2?})",
        killed.elapsed(),
        v.took
    );
    assert_eq!(v.pid("node").await, node, "the Node wasn't started again");
    assert!(runs(node));
    assert_eq!(site_node(&v).await["mode"], "hosted", "and is used");
    assert!(watch.await.unwrap() > 5);
    let p = v.programs().await;
    let c = of(&p, "control");
    assert_eq!(c["restarts"], 1, "{c}");
    assert!(
        c["ended"]["why"].as_str().unwrap().contains("signal 9"),
        "{c}"
    );
    assert_eq!(of(&p, "node")["restarts"], 0);
    // An app that connects now is told what happened.
    let mut app = Client::connect(v.addr, "protocolVersion=1").await;
    app.ok(json!({"type": "clearAll"})).await;
    assert!(
        app.events.iter().any(|e| e["key"] == "program-control"
            && e["message"].as_str().unwrap().contains("was started again")),
        "{:?}",
        app.events
    );
}

/// A new server's data with Cantor turned on: it starts with its desk program.
pub(crate) fn with_cantor(tag: &str) -> Fixture {
    let fx = fixture(tag);
    std::fs::create_dir_all(fx.dir.join("machine")).unwrap();
    std::fs::write(fx.dir.join("machine/cantor.json"), r#"{"enabled": true}"#).unwrap();
    fx
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_ends_the_programs_in_order_and_the_log_names_them() {
    let mut v = Vesper::start_in(with_cantor("prog-stop"), "prog-stop", &[]).await;
    let starter = v.starter.id() as i32;
    let all = below(starter);
    let programs = v.programs().await;
    assert!(
        ["node", "desk", "display", "switcher", "control"]
            .iter()
            .all(|r| pid_of(&programs, r).is_some_and(|p| all.contains(&p)))
    );
    // The log the API gives has every program's lines.
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let log = get_json(v.addr, "/api/v1/server/log").await["text"].clone();
        let log = log.as_str().unwrap();
        let missing = [
            "[starter] ",
            "[node] ",
            "[desk] ",
            "[switcher] ",
            "[display] ",
            "[control] ",
        ]
        .into_iter()
        .find(|from| !log.lines().any(|l| l.starts_with(from)));
        let Some(from) = missing else { break };
        assert!(Instant::now() < end, "{from}: {log}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let t0 = Instant::now();
    signal(starter, libc::SIGTERM);
    let end = loop {
        if let Some(st) = v.starter.try_wait().unwrap() {
            break st;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "it stops");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let took = t0.elapsed();
    eprintln!("PROGRAMS stopped in {took:.2?}");
    if took > Duration::from_secs(2) {
        eprintln!("--- a slow stop ---\n{}", v.log());
    }
    assert!(end.success(), "{end}");
    let left: Vec<_> = all.iter().filter(|p| runs(**p)).collect();
    assert!(left.is_empty(), "left behind: {left:?}");
    let log = v.log();
    let at = |what: &str| {
        log.find(what)
            .unwrap_or_else(|| panic!("no `{what}`: {log}"))
    };
    let ended = ["switcher", "desk", "display", "control", "node"]
        .map(|r| at(&format!("{r} ended with exit code 0")));
    assert!(ended.is_sorted(), "{log}");
    assert!(!log.contains("killed"), "nobody had to be killed: {log}");
    assert!(log.lines().all(|l| l.starts_with('[')), "{log}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_left_when_the_starter_is_killed() {
    let mut v = Vesper::start("prog-orphans").await;
    let all = below(v.starter.id() as i32);
    assert!(all.len() >= 3, "{all:?}");
    let t0 = Instant::now();
    v.starter.kill().unwrap();
    v.starter.wait().unwrap();
    while all.iter().any(|p| runs(*p)) {
        let left: Vec<_> = all.iter().filter(|p| runs(**p)).collect();
        assert!(t0.elapsed() < Duration::from_secs(15), "left: {left:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    eprintln!(
        "PROGRAMS starter killed: its {} processes gone after {:.2?}",
        all.len(),
        t0.elapsed()
    );
    assert!(!node_answers(&v.endpoint).await);
}

/// `--one-process`: the whole server in the process started, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_process_is_still_possible() {
    let fx = fixture("prog-one");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let mut c = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("--data")
        .arg(&fx.dir)
        .args(["--listen", &addr.to_string(), "--audio-device", ""])
        .args(["--no-mdns", "--no-displays", "--no-site-manager"])
        .args(["--software", "--idn-node", "client-only", "--one-process"])
        .env("IDN_NODE", "off")
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    let programs = loop {
        if let Some(p) = ask(addr, PROGRAMS).await {
            break p;
        }
        assert!(Instant::now() < end, "it answers");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let children = below(c.id() as i32);
    signal(c.id() as i32, libc::SIGTERM);
    let st = tokio::task::spawn_blocking(move || c.wait()).await.unwrap();
    assert_eq!(programs, json!([]));
    assert!(children.is_empty(), "{children:?}");
    assert!(st.unwrap().success());
    std::fs::remove_dir_all(&fx.dir).ok();
}

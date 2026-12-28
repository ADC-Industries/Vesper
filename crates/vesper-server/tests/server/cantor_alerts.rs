//! Cantor's warnings on IDN's real desk, with failures that need no full disk: the desk's own
//! folder made read-only (its changes not saved: said, and over once it can be written again),
//! and the folder for recordings made read-only (a recording that can't start: a warning kept
//! until it is put aside, and gone once a recording runs; a stop a person asked for is none).
//! On Linux also a recording that really stops by itself: a `vesper` of its own whose files may
//! only grow so far. A healthy recording is never closed; the one that stopped is, with nothing
//! written lost, and the next one runs.
#![cfg(unix)]

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CANTOR: &str = "/api/v1/cantor";

/// A folder made read-only until dropped.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(dir: &Path) -> Self {
        let set = |m| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(m)).unwrap();
        set(0o555);
        ReadOnly(dir.to_path_buf())
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

async fn run(addr: SocketAddr, cmd: &str, body: Value) -> Resp {
    let b = json!({"commands": [{"cmd": cmd, "body": body}]});
    http(addr, "PATCH", CANTOR, &[], Some(b)).await
}

async fn status_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let s = get_json(addr, CANTOR).await["status"].clone();
        if pred(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: {s}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn not_saved(s: &Value) -> bool {
    s["problems"]
        .as_array()
        .is_some_and(|p| p.iter().any(|p| p["kind"] == "notSaved"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_desk_cant_write_is_a_warning() {
    let fx = fixture("cantor-alerts");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let r = http(addr, "PUT", CANTOR, &[], Some(json!({"enabled": true}))).await;
    assert_eq!(r.status, 200);
    // Root writes into a read-only folder all the same: nothing to test then.
    let probe = fx.dir.join("probe");
    std::fs::create_dir(&probe).unwrap();
    {
        let _ro = ReadOnly::new(&probe);
        if std::fs::write(probe.join("x"), b"x").is_ok() {
            eprintln!("skipped: this user writes into read-only folders");
            return;
        }
    }

    // The desk's changes: not saved while its folder can't be written, over by itself after.
    let desk = fx.dir.join("machine/cantor");
    status_until(addr, "the desk saved first", |_| {
        desk.join("desk.json").exists()
    })
    .await;
    let ro = ReadOnly::new(&desk);
    let r = run(addr, "channel", json!({"n": 3, "fader": -12.5})).await;
    assert_eq!(r.status, 200);
    let s = status_until(addr, "said", not_saved).await;
    let version = s["configVersion"].as_u64();
    drop(ro);
    let s = status_until(addr, "over", |s| !not_saved(s)).await;
    assert!(s["configVersion"].as_u64() > version, "a newer read: {s}");

    // A recording, stopped by a person: no warning.
    let r = run(
        addr,
        "record_start",
        json!({"channels": [1], "name": "First"}),
    )
    .await;
    assert_eq!(r.status, 200);
    let state = get_json(addr, CANTOR).await;
    let folder = PathBuf::from(state["desk"]["record"]["path"].as_str().unwrap())
        .parent()
        .unwrap()
        .to_path_buf();
    // Asked again while one runs: refused, and no warning either.
    let r = run(addr, "record_start", json!({"channels": [1]})).await;
    assert_eq!(r.status, 400);
    let r = run(addr, "record_stop", json!({})).await;
    assert_eq!(r.status, 200);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let s = get_json(addr, CANTOR).await["status"].clone();
    assert!(s["recordingStopped"].is_null(), "{s}");

    // One that can't start: a warning, put aside by its number.
    let refused = async || {
        let _ro = ReadOnly::new(&folder);
        let r = run(
            addr,
            "record_start",
            json!({"channels": [1], "name": "Second"}),
        )
        .await;
        assert_eq!(r.status, 400);
        let s = get_json(addr, CANTOR).await["status"]["recordingStopped"].clone();
        assert_eq!(
            (&s["started"], &s["recording"]),
            (&json!(false), &json!("Second"))
        );
        assert!(
            !s["why"].as_str().unwrap().is_empty() && s["freeBytes"].is_u64(),
            "{s}"
        );
        s["id"].as_i64().unwrap()
    };
    let id = refused().await;
    let r = run(addr, "recording_stopped_dismiss", json!({"id": id - 1})).await;
    assert!(r.json()["status"]["recordingStopped"].is_object());
    let r = run(addr, "recording_stopped_dismiss", json!({"id": id})).await;
    assert!(r.json()["status"]["recordingStopped"].is_null());

    // Again, and gone once a recording runs.
    refused().await;
    let r = run(
        addr,
        "record_start",
        json!({"channels": [1], "name": "Third"}),
    )
    .await;
    assert_eq!(r.status, 200);
    assert!(r.json()["status"]["recordingStopped"].is_null());
    run(addr, "record_stop", json!({})).await;
    server.shutdown().await.unwrap();
}

/// A `vesper` of its own, killed when dropped.
#[cfg(target_os = "linux")]
struct Program(std::process::Child);

#[cfg(target_os = "linux")]
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
impl Program {
    /// Its files may grow to `most` bytes (`None`: as they like); a write past it fails.
    fn limit(&self, most: Option<u64>) {
        let l = libc::rlimit {
            rlim_cur: most.unwrap_or(libc::RLIM_INFINITY),
            rlim_max: libc::RLIM_INFINITY,
        };
        // SAFETY: `l` is a valid rlimit, and the old one isn't asked for.
        let r = unsafe {
            libc::prlimit(
                self.0.id() as libc::pid_t,
                libc::RLIMIT_FSIZE,
                &l,
                std::ptr::null_mut(),
            )
        };
        assert_eq!(r, 0, "{}", std::io::Error::last_os_error());
    }
}

/// The WAVs in `dir` with their sound (all after the first 4096 bytes: the header's lengths
/// may change as the files are finished).
#[cfg(target_os = "linux")]
fn sounds(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "wav"))
        .map(|e| {
            let b = std::fs::read(e.path()).unwrap();
            (
                e.file_name().to_string_lossy().to_string(),
                b.get(4096..).unwrap_or_default().to_vec(),
            )
        })
        .collect();
    out.sort();
    out
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recording_that_stops_by_itself_is_told_and_closed_with_what_it_has() {
    use std::os::unix::process::CommandExt;
    let fx = fixture("cantor-alerts-stopped");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_vesper"));
    c.arg("--data")
        .arg(&fx.dir)
        .args(["--listen", &addr.to_string(), "--audio-device", ""])
        .args(["--no-mdns", "--no-displays", "--no-bindings"])
        .args([
            "--no-site-manager",
            "--idn-node",
            "client-only",
            "--software",
            // (The limit below is on this one process.)
            "--one-process",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // SAFETY: only `signal`, which may be called between fork and exec. Ignored, a write past
    // the limit is an error instead of the program's end.
    unsafe {
        c.pre_exec(|| {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            Ok(())
        });
    }
    let program = Program(c.spawn().expect("vesper starts"));
    let end = Instant::now() + Duration::from_secs(60);
    while tokio::net::TcpStream::connect(addr).await.is_err() {
        assert!(Instant::now() < end, "vesper doesn't answer");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let r = http(addr, "PUT", CANTOR, &[], Some(json!({"enabled": true}))).await;
    assert_eq!(r.status, 200);

    let start = |name: &'static str| {
        run(
            addr,
            "record_start",
            json!({"channels": [1, 2], "name": name}),
        )
    };
    assert_eq!(start("Evening").await.status, 200);
    // While it is written nobody closes it, whatever else the desk says.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let st = get_json(addr, CANTOR).await;
    assert_eq!(st["desk"]["record"]["folder"], "Evening");
    assert!(
        st["status"]["recordingStopped"].is_null(),
        "{}",
        st["status"]
    );
    let dir = PathBuf::from(st["desk"]["record"]["path"].as_str().unwrap());

    // The files can't grow any more: it stops by itself.
    let size = std::fs::metadata(dir.join(&sounds(&dir)[0].0))
        .unwrap()
        .len();
    program.limit(Some(size + 200_000));
    let before = loop {
        let now = sounds(&dir);
        if now
            .iter()
            .any(|(_, b)| b.len() as u64 + 4096 >= size + 200_000)
        {
            break now;
        }
        assert!(Instant::now() < end, "the files reach the limit");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let s = status_until(addr, "told, with what was kept", |s| {
        s["recordingStopped"]["keptSeconds"].is_number()
    })
    .await["recordingStopped"]
        .clone();
    program.limit(None);
    assert_eq!(
        (&s["recording"], &s["started"]),
        (&json!("Evening"), &json!(true))
    );
    assert!(!s["why"].as_str().unwrap().is_empty(), "{s}");
    // As the desk lists it once closed: no more than the files hold (32-bit samples at 48 kHz),
    // and all of it.
    let kept = s["keptSeconds"].as_f64().unwrap();
    let list = get_json(addr, "/api/v1/cantor/recordings").await;
    let listed = list["recordings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Evening")
        .unwrap_or_else(|| panic!("listed: {list}"));
    assert_eq!(listed["seconds"].as_f64(), Some(kept), "{listed}");
    let held = sounds(&dir)
        .iter()
        .map(|(_, b)| (b.len() + 4096) as f64 / 192_000.0)
        .fold(f64::MAX, f64::min);
    assert!(kept <= held && kept > held - 0.1, "{kept} s of {held} s");

    // Closed, every byte of sound that was on the disk still there.
    assert!(get_json(addr, CANTOR).await["desk"]["record"].is_null());
    let after = sounds(&dir);
    assert_eq!(before.len(), 2);
    for ((name, b), (_, a)) in before.iter().zip(&after) {
        assert!(
            a.starts_with(b),
            "{name}: {} bytes, then {}",
            b.len(),
            a.len()
        );
    }

    // The next one runs, ends the warning, and isn't closed for the last one's failure.
    let r = start("Late").await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert!(r.json()["status"]["recordingStopped"].is_null());
    tokio::time::sleep(Duration::from_secs(3)).await;
    let st = get_json(addr, CANTOR).await;
    assert_eq!(st["desk"]["record"]["folder"], "Late");
    assert!(st["desk"]["record"]["seconds"].as_f64().unwrap() > 1.0);
    assert!(st["status"]["recordingStopped"].is_null());
    assert_eq!(run(addr, "record_stop", json!({})).await.status, 200);
}

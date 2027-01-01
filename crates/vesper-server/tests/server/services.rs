//! The services (`docs/PROGRAMS-PLAN.md`, "Services"): each turned off and on in the real
//! `vesper` with its programs, over the API and from the command line, and in another server of
//! the site.
//!
//! ```text
//! cargo test -p vesper-server --test server services:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::codex::showbox::{until, wait_client};
use crate::common::*;
use crate::programs::*;
use crate::programs_desk::{cantor_until, commands, turned_on};
use crate::site::keys::two_boxes_with;
use crate::site::{call, ok};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use vesper_server::codex::CodexOptions;

const SERVICES: &str = "/api/v1/server/services";

fn service<'a>(all: &'a Value, id: &str) -> &'a Value {
    let l = all["services"].as_array().expect("services");
    (l.iter().find(|s| s["id"] == id)).unwrap_or_else(|| panic!("{id}: {all}"))
}

fn uses(all: &Value, id: &str) -> Vec<String> {
    let l = service(all, id)["uses"].as_array().unwrap();
    (l.iter().map(|u| u["text"].as_str().unwrap().to_owned())).collect()
}

async fn set(addr: SocketAddr, id: &str, on: bool, confirm: bool) -> Resp {
    let b = json!({"enabled": on, "confirm": confirm});
    http(addr, "PUT", &format!("{SERVICES}/{id}"), &[], Some(b)).await
}

fn text(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// The answer, given at once.
async fn quick(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    let t = Instant::now();
    let r = http(addr, method, path, &[], body).await;
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "{method} {path} took {:?}",
        t.elapsed()
    );
    r
}

/// `vesper services …`, as a person at the server types it.
async fn typed(addr: SocketAddr, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_vesper"));
    c.arg("services").args(args);
    c.args(["--server", &addr.to_string()]);
    tokio::task::spawn_blocking(move || c.output().unwrap())
        .await
        .unwrap()
}

fn printed(o: &Output) -> String {
    let (out, err) = (&o.stdout, &o.stderr);
    format!(
        "{}{}",
        String::from_utf8_lossy(out),
        String::from_utf8_lossy(err)
    )
}

async fn stopped(v: &mut Vesper) {
    signal(v.starter.id() as i32, libc::SIGTERM);
    let end = Instant::now() + Duration::from_secs(30);
    while v.starter.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "it stops");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Nobody was told that program `role` is down.
fn nothing_said(app: &Client, role: &str) {
    let key = format!("program-{role}");
    let said: Vec<_> = app.events.iter().filter(|e| e["key"] == key).collect();
    assert!(said.is_empty(), "{said:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cantor_is_turned_off_while_it_records_and_on_again() {
    let mut v = Vesper::start("svc-cantor").await;
    let addr = v.addr;
    // A new server has it off: its program doesn't run, and it still answers.
    let p = v.programs().await;
    assert_eq!(of(&p, "desk")["state"], "off");
    assert_eq!(pid_of(&p, "desk"), None);
    let all = get_json(addr, SERVICES).await;
    assert_eq!(service(&all, "cantor")["state"], "off", "{all}");
    let c = quick(addr, "GET", "/api/v1/cantor", None).await.json();
    assert_eq!(c["status"]["enabled"], false, "{c}");
    assert!(c["status"]["problem"].is_null(), "{c}");
    let r = quick(
        addr,
        "PATCH",
        "/api/v1/cantor",
        Some(json!({"commands": [{"cmd": "channel", "body": {"n": 1, "name": "Lectern"}}]})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", text(&r));
    let r = quick(addr, "GET", "/api/v1/cantor/recordings", None).await;
    assert_eq!(r.status, 200, "{}", text(&r));

    // On, from the command line.
    let o = typed(addr, &["enable", "cantor"]).await;
    assert!(o.status.success(), "{}", printed(&o));
    let all = get_json(addr, SERVICES).await;
    assert_eq!(service(&all, "cantor")["state"], "running", "{all}");
    let desk = v.pid("desk").await;

    // It records: not turned off without a word, and who uses it is said.
    let mut app = Client::connect(addr, "").await;
    let start = json!([{"cmd": "record_start", "body": {"channels": [1], "name": "Evening"}}]);
    commands(&v, start).await;
    let st = cantor_until(&v, "it records", 10, |s| {
        s["desk"]["record"]["seconds"].as_f64() > Some(1.0)
    })
    .await;
    let folder = PathBuf::from(st["desk"]["record"]["path"].as_str().unwrap());
    let r = set(addr, "cantor", false, false).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    let e = r.json()["error"].clone();
    assert_eq!(e["code"], "liveShow", "{e}");
    let live = e["live"][0].as_str().unwrap();
    assert!(live.starts_with("Recording “Evening”"), "{e}");
    // (The old way to turn it off asks too.)
    let off = Some(json!({"enabled": false}));
    let r = http(addr, "PUT", "/api/v1/cantor", &[], off).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    assert_eq!(r.json()["error"]["code"], "liveShow", "{}", text(&r));
    let o = typed(addr, &["disable", "cantor"]).await;
    assert!(!o.status.success());
    let said = printed(&o);
    assert!(
        said.contains("Recording “Evening”") && said.contains("--force"),
        "{said}"
    );
    assert_eq!(v.pid("desk").await, desk, "it goes on");

    // All the same: the recording is finished first, and nobody is told of a crash.
    let o = typed(addr, &["disable", "cantor", "--force", "--json"]).await;
    assert!(o.status.success(), "{}", printed(&o));
    let all: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(service(&all, "cantor")["state"], "off", "{all}");
    v.until("the desk's program is gone", 10, |p| {
        of(p, "desk")["state"] == "off" && of(p, "desk")["restarts"] == 0
    })
    .await;
    assert!(!runs(desk));
    let mut waves = std::fs::read_dir(&folder).unwrap().flatten();
    let wave = waves.find(|e| e.path().extension().is_some_and(|e| e == "wav"));
    let wave = std::fs::read(wave.expect("a track").path()).unwrap();
    let at = wave.windows(4).position(|w| w == b"data").unwrap() + 4;
    let long = u32::from_le_bytes(wave[at..at + 4].try_into().unwrap());
    assert!(
        long > 0 && long as usize <= wave.len() - at - 4,
        "its length is written: {long} of {}",
        wave.len()
    );
    app.ok(json!({"type": "clearAll"})).await;
    nothing_said(&app, "desk");
    assert!(
        app.events.iter().any(|e| e["type"] == "servicesChanged"
            && service(&e["services"], "cantor")["enabled"] == false),
        "{:?}",
        app.events
    );

    // It stays off when the server is started again, and comes back with what it had.
    stopped(&mut v).await;
    v.start_again().await;
    assert_eq!(pid_of(&v.programs().await, "desk"), None);
    turned_on(&v).await;
    let r = get_json(addr, "/api/v1/cantor/recordings").await;
    assert!(r.to_string().contains("Evening"), "{r}");
    // The old way to turn it off is the same switch.
    let off = Some(json!({"enabled": false}));
    let r = http(addr, "PUT", "/api/v1/cantor", &[], off.clone()).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    v.until("off", 20, |p| of(p, "desk")["state"] == "off")
        .await;
    let r = quick(addr, "PUT", "/api/v1/cantor", off).await;
    assert_eq!(r.status, 200, "off already: {}", text(&r));
    assert_eq!(r.json()["status"]["enabled"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_screens_are_turned_off_and_on() {
    let v = Vesper::start("svc-screens").await;
    let addr = v.addr;
    let mut app = Client::connect(addr, "").await;
    let song = v.fx.song.id.0.to_string();
    app.ok(json!({"type": "triggerSlide", "presentation": song, "index": 0}))
        .await;
    let all = get_json(addr, SERVICES).await;
    assert_eq!(service(&all, "screens")["state"], "running", "{all}");
    let live = uses(&all, "screens");
    assert!(live.iter().any(|u| u.starts_with("A slide of")), "{live:?}");
    let r = set(addr, "screens", false, false).await;
    assert_eq!(r.status, 409, "{}", text(&r));

    let display = v.pid("display").await;
    let r = set(addr, "screens", false, true).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    assert_eq!(service(&r.json(), "screens")["state"], "off");
    // (Nothing is left for the switcher to do either.)
    v.until("off", 20, |p| {
        ["display", "switcher"]
            .iter()
            .all(|r| of(p, r)["state"] == "off")
    })
    .await;
    assert!(!runs(display));
    // Everything still answers, at once.
    for path in [
        "/api/v1/state",
        "/api/v1/sources",
        "/api/v1/audio-devices",
        "/api/v1/server/stats",
        "/api/v1/transept",
        "/api/v1/streaming/status",
        "/api/v1/screens",
    ] {
        let r = quick(addr, "GET", path, None).await;
        assert_eq!(r.status, 200, "{path}: {}", text(&r));
    }
    let start = quick(addr, "POST", "/api/v1/recording/start", Some(json!({}))).await;
    assert_eq!(start.status, 409, "{}", text(&start));
    // The app is connected all along, and a control program started again keeps it so.
    app.ok(json!({"type": "clearAll"})).await;
    nothing_said(&app, "display");
    let (control, node) = (v.pid("control").await, v.pid("node").await);
    let r = quick(
        addr,
        "POST",
        &format!("{SERVICES}/core/restart"),
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", text(&r));
    let t = Instant::now();
    v.until("control is back", 30, |p| {
        ["control", "node"]
            .iter()
            .all(|r| of(p, r)["state"] == "running")
            && pid_of(p, "control") != Some(control)
            && pid_of(p, "node") != Some(node)
    })
    .await;
    assert!(
        t.elapsed() < Duration::from_secs(25),
        "it doesn't wait for a display: {:?}",
        t.elapsed()
    );
    let p = v.programs().await;
    assert_eq!(of(&p, "display")["state"], "off");
    for r in ["control", "node"] {
        assert_eq!(of(&p, r)["restarts"], 0, "a restart is no crash");
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    // (From then on: at the first start control may well be there before the display.)
    let log = v.log();
    let log = &log[log.find("Screens is turned off").expect("said in the log")..];
    let told = |what: &str| log.lines().filter(|l| l.contains(what)).count();
    assert_eq!(told("the display can't be reached"), 0, "{log}");
    assert_eq!(told("no preview"), 0, "{log}");

    // Transept has the switcher without the screens.
    let on = Some(json!({"enabled": true}));
    let r = http(addr, "PUT", "/api/v1/transept", &[], on).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    v.until("the switcher runs", 10, |p| {
        of(p, "switcher")["state"] == "running"
    })
    .await;
    let r = set(addr, "transept", false, true).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    v.until("and stops", 20, |p| of(p, "switcher")["state"] == "off")
        .await;

    // Back, with an empty stage.
    let r = set(addr, "screens", true, false).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    assert_eq!(service(&r.json(), "screens")["state"], "running");
    v.until("the switcher is there for them", 20, |p| {
        of(p, "switcher")["state"] == "running"
    })
    .await;
    let mut app = Client::connect(addr, "").await;
    assert!(app.state["layers"]["slide"].is_null(), "{}", app.state);
    app.ok(json!({"type": "triggerSlide", "presentation": song, "index": 0}))
        .await;

    // Restarted in order: a new program, and no crash counted.
    let display = v.pid("display").await;
    let path = format!("{SERVICES}/screens/restart");
    let r = http(addr, "POST", &path, &[], Some(json!({}))).await;
    assert_eq!(r.status, 409, "a slide is on: {}", text(&r));
    let r = http(addr, "POST", &path, &[], Some(json!({"confirm": true}))).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    let p = v.programs().await;
    assert_ne!(v.pid("display").await, display);
    assert_eq!(of(&p, "display")["restarts"], 0);

    // Transept is turned off as soon as a core that was restarted answers: the switcher, which
    // runs on for the screens, is waited for.
    let r = set(addr, "transept", true, false).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    let control = v.pid("control").await;
    let path = format!("{SERVICES}/core/restart");
    let r = http(addr, "POST", &path, &[], Some(json!({"confirm": true}))).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    let end = Instant::now() + Duration::from_secs(30);
    while runs(control) || tokio::net::TcpStream::connect(addr).await.is_err() {
        assert!(Instant::now() < end, "control is back");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let r = set(addr, "transept", false, true).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    assert_eq!(service(&r.json(), "transept")["state"], "off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_cannot_be_switched_says_why() {
    let v = Vesper::start("svc-locked").await;
    for (id, why) in [("core", "always runs"), ("codex", "another server's site")] {
        let r = set(v.addr, id, false, true).await;
        assert_eq!(r.status, 409, "{}", text(&r));
        let e = r.json()["error"].clone();
        assert_eq!(e["code"], "conflict", "{e}");
        assert!(e["message"].as_str().unwrap().contains(why), "{e}");
    }
    let r = set(v.addr, "desk", false, true).await;
    assert_eq!(r.status, 404, "{}", text(&r));
    let o = typed(v.addr, &[]).await;
    let said = printed(&o);
    assert!(o.status.success(), "{said}");
    for line in ["screens   running", "cantor    off", "core      running"] {
        assert!(said.contains(line), "{said}");
    }
    let nobody = SocketAddr::from(([127, 0, 0, 1], 9));
    let o = typed(nobody, &[]).await;
    assert!(!o.status.success());
    assert!(printed(&o).contains("is it running?"), "{}", printed(&o));

    // All in one process: Cantor and Transept have their switches, the screens don't.
    let one = Vesper::start_with("svc-one", &["--one-process"]).await;
    let r = set(one.addr, "screens", false, true).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    let r = set(one.addr, "transept", true, false).await;
    assert_eq!(r.status, 200, "{}", text(&r));
    assert_eq!(service(&r.json(), "transept")["enabled"], true);
    let r = set(one.addr, "transept", false, true).await;
    assert_eq!(service(&r.json(), "transept")["state"], "off");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_server_of_the_site_is_switched_on_the_site_s_server() {
    let t = two_boxes_with(
        "svc-site",
        codex_options(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..codex_options()
        },
        |_| {},
    )
    .await;
    wait_client(&t).await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let key = key.as_str();
    let boxes = || async { call(a, "GET", "/api/v1/codex/box-codex", Some(key), None).await };
    until("A lists B", 30, || async {
        boxes()
            .await
            .json()
            .as_array()
            .is_some_and(|l| !l.is_empty())
    })
    .await;
    let fp = boxes().await.json()[0]["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    let of_b = format!("/api/v1/site/devices/{fp}/services");
    let to_b = async |path: &str, method: &str, body: Value| {
        call(a, method, &format!("{of_b}{path}"), Some(key), Some(body)).await
    };

    // A by its Node's fingerprint, as its site status gives it: itself.
    let node = "a5".repeat(32);
    let status = protocol::IdnNodeStatus {
        fingerprint: Some(node.clone()),
        ..Default::default()
    };
    (t.a.shared.site).report_idn_node(std::sync::Arc::new(move || status.clone()));
    let st = call(a, "GET", "/api/v1/site", Some(key), None).await;
    assert_eq!(st.json()["idnNode"]["fingerprint"], node, "{}", text(&st));
    let path = format!("/api/v1/site/devices/{node}/services");
    let s = ok(&call(a, "GET", &path, Some(key), None).await, 200, "A's");
    assert!(service(&s, "codex")["locked"].is_string(), "{s}");
    // (`fp` is B's row's in the site's list.)
    let l = call(a, "GET", "/api/v1/site/devices", Some(key), None).await;
    assert!(l.json().to_string().contains(&fp), "{}", text(&l));

    // What B says, asked on A; and only there.
    let s = ok(&call(a, "GET", &of_b, Some(key), None).await, 200, "B's");
    assert_eq!(s["reachable"], true, "{s}");
    assert_eq!(service(&s, "codex")["enabled"], false, "{s}");
    let r = call(
        a,
        "GET",
        "/api/v1/site/devices/nobody/services",
        Some(key),
        None,
    )
    .await;
    assert_eq!(r.status, 404, "{}", text(&r));
    // What is wrong on B, asked on A over the same link; and only there.
    let faults = |fp: &str| format!("/api/v1/site/devices/{fp}/faults");
    let f = call(a, "GET", &faults(&fp), Some(key), None).await;
    let f = ok(&f, 200, "B's faults");
    assert!(f["faults"].is_array() && f["programs"].is_array(), "{f}");
    let f = call(a, "GET", &faults(&node), Some(key), None).await;
    ok(&f, 200, "A's own faults");
    let r = call(a, "GET", &faults("nobody"), Some(key), None).await;
    assert_eq!(r.status, 404, "{}", text(&r));
    let r = call(b, "GET", &faults(&node), Some(key), None).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    // The list has B's counts, which A asks for by itself.
    until("A's list says how much is wrong on B", 30, || async {
        let l = call(a, "GET", "/api/v1/site/devices", Some(key), None).await;
        let l = l.json();
        let row = |d: &&Value| d["fingerprint"] == fp.as_str();
        let b = l.as_array().unwrap().iter().find(row);
        b.is_some_and(|d| d["faults"]["errors"].is_u64() && d["faults"]["warnings"].is_u64())
    })
    .await;
    let own = ok(&call(a, "GET", SERVICES, Some(key), None).await, 200, "A's");
    let locked = service(&own, "codex")["locked"].as_str().unwrap();
    assert!(locked.contains("site's server"), "{own}");

    // A switch of B's.
    let on = json!({"enabled": true});
    let s = ok(&to_b("/transept", "PUT", on.clone()).await, 200, "on");
    assert_eq!(service(&s, "transept")["enabled"], true, "{s}");
    let s = ok(
        &call(b, "GET", SERVICES, Some(key), None).await,
        200,
        "at B",
    );
    assert_eq!(service(&s, "transept")["enabled"], true, "{s}");
    let r = to_b("/screens", "PUT", json!({"enabled": false})).await;
    assert_eq!(r.status, 409, "locked there: {}", text(&r));

    // B's library: its own from A, the site's again at B itself.
    let s = ok(&to_b("/codex", "PUT", on).await, 200, "B's own library");
    assert_eq!(service(&s, "codex")["enabled"], true, "{s}");
    assert!(service(&s, "codex")["locked"].is_null(), "{s}");
    let off = json!({"enabled": false, "confirm": true});
    let path = format!("{SERVICES}/codex");
    let s = call(b, "PUT", &path, Some(key), Some(off)).await;
    let s = ok(&s, 200, "the site's library");
    assert_eq!(service(&s, "codex")["enabled"], false, "{s}");
    assert_eq!(boxes().await.json()[0]["codex"], own_id(a, key).await);

    // The Launcher at B: the site's admin password, which A knows.
    let pw = "synthetic admin";
    let r = call(
        a,
        "PUT",
        "/api/v1/site/admin-password",
        Some(key),
        Some(json!({"password": pw})),
    )
    .await;
    assert_eq!(r.status, 204, "{}", text(&r));
    let path = format!("{SERVICES}/transept");
    for (given, status) in [("", 403), ("wrong one", 403), (pw, 200)] {
        let body = json!({"enabled": false, "confirm": true, "password": given});
        for at in [b, a] {
            let r = call(at, "PUT", &path, Some(key), Some(body.clone())).await;
            assert_eq!(r.status, status, "{given:?}: {}", text(&r));
            assert!(given.is_empty() || !text(&r).contains(given));
        }
    }

    // B gone: what it said last, and nothing to switch.
    t.b.shutdown().await.unwrap();
    let s = ok(&call(a, "GET", &of_b, Some(key), None).await, 200, "last");
    assert_eq!(s["reachable"], false, "{s}");
    let r = call(a, "GET", &faults(&fp), Some(key), None).await;
    assert_eq!(r.status, 503, "{}", text(&r));
    let r = call(
        a,
        "PUT",
        &format!("{of_b}/cantor"),
        Some(key),
        Some(json!({"enabled": true})),
    )
    .await;
    assert_eq!(r.status, 503, "{}", text(&r));
    t.a.shutdown().await.unwrap();
}

async fn own_id(a: SocketAddr, key: &str) -> Value {
    let s = call(a, "GET", "/api/v1/server", Some(key), None).await;
    s.json()["id"].clone()
}

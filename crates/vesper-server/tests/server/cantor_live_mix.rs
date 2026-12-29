//! Cantor Live 2 (lane CANTOR-LIVE-2) on IDN's desk, with synthetic tones on the talkback
//! microphone's input: the auto-mix lowers the quieter of two open channels; a desk or a snapshot
//! saved with a channel following a camera leaves that channel open; a starter keeps the
//! desk as it was as a snapshot first and gives its layout, and a new desk offers the starters;
//! a rising tone on an aux bus raises a feedback warning near its frequency, `notch` places a
//! notch there and `feedback_clear` lifts it. All on synthetic names and sounds.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

const TALK_INPUT: usize = protocol::CANTOR_TALKBACK_INPUT;

fn text(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).to_string()
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(r.status, status, "{what}: {}", text(r));
    r.json()
}

async fn patch(addr: SocketAddr, commands: Value) -> Resp {
    http(
        addr,
        "PATCH",
        "/api/v1/cantor",
        &[],
        Some(json!({ "commands": commands })),
    )
    .await
}

async fn patch_ok(addr: SocketAddr, commands: Value, what: &str) -> Value {
    ok(&patch(addr, commands).await, 200, what)
}

async fn cantor_on(addr: SocketAddr) -> Value {
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/cantor",
            &[],
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Cantor on",
    )
}

/// `GET /api/v1/cantor` until `pred` holds (within `secs`).
async fn cantor_until(
    addr: SocketAddr,
    secs: u64,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < end, "{what}: never ({})", st["status"]);
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

/// A tone of `hz` on the talkback socket, 10 ms a chunk, its amplitude `amp(seconds since
/// the start)`, until `stop`; the socket closed then.
fn feed(
    addr: SocketAddr,
    hz: f32,
    amp: impl Fn(f32) -> f32 + Send + 'static,
    stop: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
                .await
                .expect("the talkback socket");
        let t0 = tokio::time::Instant::now();
        let mut k: u64 = 0;
        let mut phase = 0f32;
        while !stop.load(Ordering::SeqCst) {
            let a = amp(k as f32 * 0.01);
            let l: Vec<f32> = (0..480)
                .map(|_| {
                    phase += 2.0 * std::f32::consts::PI * hz / 48_000.0;
                    if phase > 2.0 * std::f32::consts::PI {
                        phase -= 2.0 * std::f32::consts::PI;
                    }
                    a * phase.sin()
                })
                .collect();
            let chunk = vesper_server::cantor::monitor::chunk(false, 48_000, k, &l, &l);
            if ws.send(Message::Binary(chunk.into())).await.is_err() {
                break;
            }
            k += 1;
            tokio::time::sleep_until(t0 + Duration::from_millis(10 * k)).await;
        }
        let _ = ws.close(None).await;
    })
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn meters(addr: SocketAddr) -> Socket {
    tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
        .await
        .expect("the meters socket")
        .0
}

/// The next meters frame's `auto` row (dB per channel: what the desk's automatics do to each).
async fn auto_row(ws: &mut Socket) -> Vec<f64> {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            let (_, s) = protocol::cantor::decode_meters(&b).expect("a meters frame");
            if let Some(a) = s.iter().find(|x| x.name == "auto") {
                return a.values.iter().map(|v| f64::from(*v) / 10.0).collect();
            }
        }
    }
}

/// Waits (up to `secs`) for the `auto` row to satisfy `pred`; the last one read.
async fn auto_until(
    ws: &mut Socket,
    secs: u64,
    what: &str,
    pred: impl Fn(&[f64]) -> bool,
) -> Vec<f64> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let a = auto_row(ws).await;
        if pred(&a) {
            return a;
        }
        assert!(
            Instant::now() < end,
            "{what}: auto {:?}",
            &a[..a.len().min(4)]
        );
    }
}

/// Channels 1 and 2 open on the talkback input (fader 0 dB, unmuted), channel 2 `trim2` dB
/// trimmed.
async fn two_open_channels(addr: SocketAddr, trim2: f64) {
    patch_ok(
        addr,
        json!([
            {"cmd": "channel", "body": {"n": 1, "name": "Pulpit", "source": TALK_INPUT, "fader": 0.0, "mute": false}},
            {"cmd": "channel", "body": {"n": 2, "name": "Lectern", "source": TALK_INPUT, "fader": 0.0, "mute": false, "trim": trim2}},
        ]),
        "two channels on the tone",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_auto_mix_lowers_the_quieter_of_two_open_channels() {
    let fx = fixture("cantor-live-automix");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    cantor_on(addr).await;
    two_open_channels(addr, -12.0).await;
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed(addr, 1000.0, |_| 0.25, stop.clone());
    let mut ws = meters(addr).await;
    // Not in the auto-mix: neither channel is touched.
    let a = auto_until(&mut ws, 5, "untouched", |a| a[0] > -1.0 && a[1] > -1.0).await;
    assert!(a[0] > -1.0 && a[1] > -1.0, "{a:?}");

    // The auto-mix on (an operator's switch) with both in it: the louder keeps its level, the
    // quieter (12 dB under) goes down.
    let st = patch_ok(
        addr,
        json!([
            {"cmd": "desk", "body": {"automix": true}},
            {"cmd": "channels", "body": {"n": [1, 2], "automix": true}},
        ]),
        "the auto-mix on",
    )
    .await;
    let s = &st["desk"]["settings"];
    assert_eq!(s["automix"], true, "{}", s["automix"]);
    assert_eq!(s["channels"][0]["automix"], true);
    assert_eq!(s["channels"][1]["automix"], true);
    let a = auto_until(&mut ws, 8, "the quieter lowered", |a| {
        a[1] < -6.0 && a[0] - a[1] > 6.0
    })
    .await;
    assert!(a[0] > -3.0, "the louder keeps its level: {a:?}");

    // A weight for the quieter one: it wins more of the share than before.
    patch_ok(
        addr,
        json!([{"cmd": "channel", "body": {"n": 2, "automix_weight": 12.0}}]),
        "a weight",
    )
    .await;
    let before = a[1];
    auto_until(&mut ws, 8, "the weighted one up", |a| a[1] > before + 3.0).await;

    // Off: both back.
    patch_ok(
        addr,
        json!([{"cmd": "desk", "body": {"automix": false}}]),
        "the auto-mix off",
    )
    .await;
    auto_until(&mut ws, 8, "both back", |a| a[0] > -1.0 && a[1] > -1.0).await;
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();
    server.shutdown().await.unwrap();
}

/// The scene ID of camera `camera` (its ID) in Transept's status.
fn scene_of(st: &Value, camera: &str) -> String {
    st["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["camera"] == camera)
        .unwrap_or_else(|| panic!("no scene for {camera}: {st}"))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn add_camera(addr: SocketAddr, name: &str) -> String {
    ok(
        &http(
            addr,
            "POST",
            "/api/v1/transept/cameras",
            &[],
            Some(json!({ "name": name })),
        )
        .await,
        201,
        "a camera",
    )["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn on_program(addr: SocketAddr, scene: &str) {
    ok(
        &http(
            addr,
            "POST",
            "/api/v1/transept/program",
            &[],
            Some(json!({ "scene": scene })),
        )
        .await,
        200,
        "on program",
    );
}

/// Sets audio follows video on, with channel 1 following "Pulpit cam" of `switcher`, in every
/// desk settings of the desk's file `path` (as IDN keeps them); how many it found.
fn follow_in_file(path: &std::path::Path, switcher: &str) -> usize {
    fn walk(v: &mut Value, switcher: &str) -> usize {
        match v {
            Value::Object(m) if m.contains_key("afv") && m.contains_key("channels") => {
                m["afv"] = json!({"on": true, "switcher": switcher, "off": -144.0, "fade": 100.0});
                m["channels"][0]["follows"] = json!("Pulpit cam");
                1
            }
            Value::Object(m) => m.values_mut().map(|v| walk(v, switcher)).sum(),
            Value::Array(a) => a.iter_mut().map(|v| walk(v, switcher)).sum(),
            _ => 0,
        }
    }
    let mut v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let found = walk(&mut v, switcher);
    std::fs::write(path, serde_json::to_vec(&v).unwrap()).unwrap();
    found
}

/// Audio follows video isn't offered: its settings are refused, and a desk or a snapshot saved
/// with a channel following a camera of the server's own Transept has it turned off, so the
/// channel stays open with another camera on air.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_channel_saved_following_a_camera_stays_open() {
    let fx = fixture("cantor-live-afv");
    let server = start_server(&fx, true, true).await;
    let addr = server.addr;
    cantor_on(addr).await;
    two_open_channels(addr, 0.0).await;
    for (cmd, body) in [
        ("channel", json!({"n": 1, "follows": "Pulpit cam"})),
        ("desk", json!({"afv": {"on": true}})),
    ] {
        let r = patch(addr, json!([{"cmd": cmd, "body": body}])).await;
        assert_eq!(r.status, 400, "{cmd}: {}", text(&r));
    }
    patch_ok(
        addr,
        json!([{"cmd": "snapshot_save", "body": {"name": "Followed"}}]),
        "a snapshot",
    )
    .await;
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/transept",
            &[],
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "Transept on",
    );
    let pulpit = add_camera(addr, "Pulpit cam").await;
    let wide = add_camera(addr, "Wide cam").await;
    server.shutdown().await.unwrap();

    // The desk and its snapshot as saved while a channel could follow a camera.
    let switcher = output::idn::full_name(vesper_server::switcher::transept::PROGRAM_NAME).unwrap();
    let dir = fx.dir.join("machine/cantor");
    for file in ["desk.json", "snapshots.json"] {
        assert_eq!(follow_in_file(&dir.join(file), &switcher), 1, "{file}");
    }

    let server = start_server(&fx, true, true).await;
    let addr = server.addr;
    let st = cantor_until(addr, 20, "the desk", |st| st["status"]["running"] == true).await;
    let s = &st["desk"]["settings"];
    assert_eq!(s["channels"][0]["follows"], "Pulpit cam", "read as saved");
    assert_eq!(s["afv"]["switcher"], switcher.as_str(), "read as saved");
    assert_eq!(
        s["afv"]["on"], false,
        "off once the desk runs: {}",
        s["afv"]
    );

    // The tone on both channels: neither is touched, whichever camera is on air.
    // (`running` comes before the engine has the scenes; the program is announced once they are
    // all set up and the buses are back on them.)
    let end = Instant::now() + Duration::from_secs(20);
    let t = loop {
        let t = get_json(addr, "/api/v1/transept").await;
        if t["running"] == true && t["programPublished"] == true {
            break t;
        }
        assert!(Instant::now() < end, "Transept never had its scenes: {t}");
        tokio::time::sleep(Duration::from_millis(150)).await;
    };
    let (on_pulpit, on_wide) = (scene_of(&t, &pulpit), scene_of(&t, &wide));
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed(addr, 1000.0, |_| 0.25, stop.clone());
    let mut ws = meters(addr).await;
    on_program(addr, &on_pulpit).await;
    on_program(addr, &on_wide).await;
    stays_open(&mut ws, "the saved desk").await;

    // A recall brings audio follows video back with the snapshot: turned off again.
    patch_ok(
        addr,
        json!([{"cmd": "snapshot_recall", "body": {"name": "Followed", "fade_s": 0}}]),
        "the snapshot",
    )
    .await;
    cantor_until(addr, 5, "off after the recall", |st| {
        st["desk"]["settings"]["afv"]["on"] == false
    })
    .await;
    on_program(addr, &on_pulpit).await;
    on_program(addr, &on_wide).await;
    stays_open(&mut ws, "the recalled snapshot").await;
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();
    server.shutdown().await.unwrap();
}

/// Channel 1 is untouched by the desk's automatics for 4 s (IDN's desk hears a switcher within
/// that).
async fn stays_open(ws: &mut Socket, what: &str) {
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        let a = auto_row(ws).await;
        assert!(a[0] > -1.0, "{what}: channel 1 stays open: {:?}", &a[..2]);
    }
}

fn starter_names(desk: &Value) -> Vec<String> {
    desk["starters"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s["name"].as_str().or(s.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn snapshots(desk: &Value) -> Vec<String> {
    desk["snapshots"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_starter_keeps_the_desk_first_and_gives_its_layout() {
    let fx = fixture("cantor-live-starters");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_on(addr).await;
    // A new desk: the starters offered, IDN's two among them.
    assert_eq!(st["status"]["offerStarters"], true, "{}", st["status"]);
    let names = starter_names(&st["desk"]);
    let band = names
        .iter()
        .find(|n| n.to_lowercase().contains("worship"))
        .unwrap_or_else(|| panic!("the starters: {}", st["desk"]["starters"]))
        .clone();
    assert!(
        names.iter().any(|n| n.to_lowercase().contains("spoken")),
        "{names:?}"
    );
    let before_names: Vec<Value> = st["desk"]["settings"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].clone())
        .collect();

    // One the desk doesn't know: refused, nothing kept.
    let r = patch(
        addr,
        json!([{"cmd": "starter", "body": {"name": "Jazz trio"}}]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", text(&r));
    assert!(text(&r).contains("no starter named"), "{}", text(&r));
    assert!(snapshots(&get_json(addr, "/api/v1/cantor").await["desk"]).is_empty());

    // The band starter: the desk as it was kept first, then its layout; the offer is over.
    let st = patch_ok(
        addr,
        json!([{"cmd": "starter", "body": {"name": band}}]),
        "the band starter",
    )
    .await;
    let kept = format!("Before {band}");
    assert_eq!(
        snapshots(&st["desk"]),
        std::slice::from_ref(&kept),
        "{}",
        st["desk"]["snapshots"]
    );
    assert_eq!(st["status"]["offerStarters"], false);
    let after_names: Vec<Value> = st["desk"]["settings"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].clone())
        .collect();
    assert_ne!(before_names, after_names, "the starter's channel names");
    // Again: a second snapshot beside the first.
    let st = patch_ok(
        addr,
        json!([{"cmd": "starter", "body": {"name": band}}]),
        "the band starter again",
    )
    .await;
    let snaps = snapshots(&st["desk"]);
    assert!(snaps.contains(&format!("{kept} (2)")), "{snaps:?}");
    // The kept desk recalls to the layout before.
    let st = patch_ok(
        addr,
        json!([{"cmd": "snapshot_recall", "body": {"name": kept, "fade_s": 0}}]),
        "the desk before",
    )
    .await;
    let recalled: Vec<Value> = st["desk"]["settings"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].clone())
        .collect();
    assert_eq!(recalled, before_names);
    server.shutdown().await.unwrap();

    // A desk that isn't new offers nothing; putting the offer aside is kept.
    let fx = fixture("cantor-live-starters-dismiss");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(cantor_on(addr).await["status"]["offerStarters"], true);
    let st = patch_ok(
        addr,
        json!([{"cmd": "starters_dismiss", "body": {}}]),
        "set up by hand",
    )
    .await;
    assert_eq!(st["status"]["offerStarters"], false);
    assert!(snapshots(&st["desk"]).is_empty());
    server.shutdown().await.unwrap();
}

/// The status's feedback entry for bus `bus` (`aux 1`).
fn feedback_on(st: &Value, bus: &str) -> Option<Value> {
    st["status"]["feedback"]
        .as_array()?
        .iter()
        .find(|f| f["bus"] == bus)
        .cloned()
}

fn near(v: &Value, hz: f64) -> bool {
    v.as_f64().is_some_and(|f| (f - hz).abs() <= 60.0)
}

/// A tone rising 15 dB a second (about 4 dB a quarter second, over the detector's 3 dB rise)
/// from −54 dBFS to −6 dBFS, then held: feedback grows like this.
fn rising(t: f32) -> f32 {
    let db = (-54.0 + 15.0 * t).min(-6.0);
    10f32.powf(db / 20.0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ringing_aux_bus_is_warned_of_notched_and_cleared() {
    const HZ: f32 = 2470.0;
    let fx = fixture("cantor-live-feedback");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_on(addr).await;
    // IDN's default: the aux buses detect.
    assert_eq!(st["desk"]["settings"]["aux"][0]["feedback"], "detect");
    patch_ok(
        addr,
        json!([
            {"cmd": "channel", "body": {"n": 1, "name": "Wedge mic", "source": TALK_INPUT, "fader": 0.0, "mute": false,
             "sends": [{"on": true, "level": 0.0}]}},
            {"cmd": "bus", "body": {"bus": 1, "name": "Wedge 1", "fader": 0.0, "mute": false}},
        ]),
        "a channel into aux 1",
    )
    .await;

    // Detect: a warning near the tone's frequency, nothing notched; gone when it stops.
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed(addr, HZ, rising, stop.clone());
    let st = cantor_until(addr, 20, "a ring on aux 1", |st| {
        feedback_on(st, "aux 1")
            .is_some_and(|f| f["rings"].as_array().is_some_and(|r| !r.is_empty()))
    })
    .await;
    let f = feedback_on(&st, "aux 1").unwrap();
    assert!(near(&f["rings"][0], f64::from(HZ)), "{f}");
    assert_eq!(f["mode"], "detect", "{f}");
    assert_eq!(f["name"], "Wedge 1", "{f}");
    assert!(f["notches"].as_array().unwrap().is_empty(), "{f}");
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();
    cantor_until(addr, 10, "the ring over", |st| {
        feedback_on(st, "aux 1").is_none()
    })
    .await;

    // Notch: a notch placed near it, kept after the tone stops; cleared on asking.
    patch_ok(
        addr,
        json!([{"cmd": "bus", "body": {"bus": 1, "feedback": "notch"}}]),
        "notch mode",
    )
    .await;
    let stop = Arc::new(AtomicBool::new(false));
    let feeder = feed(addr, HZ, rising, stop.clone());
    let st = cantor_until(addr, 20, "a notch on aux 1", |st| {
        feedback_on(st, "aux 1")
            .is_some_and(|f| f["notches"].as_array().is_some_and(|n| !n.is_empty()))
    })
    .await;
    let f = feedback_on(&st, "aux 1").unwrap();
    assert!(near(&f["notches"][0]["hz"], f64::from(HZ)), "{f}");
    assert!(f["notches"][0]["depthDb"].as_f64().unwrap() >= 3.0, "{f}");
    assert_eq!(f["mode"], "notch", "{f}");
    stop.store(true, Ordering::SeqCst);
    feeder.await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let st = get_json(addr, "/api/v1/cantor").await;
    let f = feedback_on(&st, "aux 1").expect("the notch stays (hold 0: until cleared)");
    assert!(!f["notches"].as_array().unwrap().is_empty(), "{f}");
    patch_ok(
        addr,
        json!([{"cmd": "feedback_clear", "body": {"bus": 1}}]),
        "clear the notches",
    )
    .await;
    cantor_until(addr, 10, "the notches lifted", |st| {
        feedback_on(st, "aux 1").is_none()
    })
    .await;
    server.shutdown().await.unwrap();
}

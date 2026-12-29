//! Vesper Transept's PTZ cameras (`/api/v1/transept`): the switcher engine started and stopped
//! by the setting, cameras added, changed and removed, moves, zoom, focus, home, preset recall
//! and store reaching fake VISCA cameras on loopback (a raw UDP one, a Sony VISCA-over-IP one
//! with its 8-byte header, a PTZOptics one over TCP), checked against the VISCA command bytes
//! Sony publishes; the cameras answer ACK and completion as real ones do, so they read
//! `online` and a recalled preset's `movingTo` clears on `done`; a camera that doesn't answer
//! reads `unreachable` within its reply timeout; `transeptChanged` on the WebSocket; an
//! unreachable camera's status; who may do what; everything kept across a restart. The
//! switcher core: a scene per camera, preview, program, cut, take, the T-bar, fade to black and
//! transitions, on the engine's synthetic black inputs; the program announced while there is a
//! scene; the program format applied by a restart; the buses, scenes and transition kept
//! across a server restart; who may switch and who may set the format.

use crate::common::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_core::passed::{CALLER_HEADER, Caller};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

/// VISCA messages a fake camera received (each ends with `FF`).
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<Vec<Vec<u8>>>>);

impl Heard {
    fn all(&self) -> Vec<Vec<u8>> {
        self.0.lock().unwrap().clone()
    }

    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// Waits until a message matches `pred`.
    async fn wait(&self, what: &str, pred: impl Fn(&[u8]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if self.all().iter().any(|m| pred(m)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: never heard; got {:02x?}",
                self.all()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// How a fake camera takes VISCA.
#[derive(Clone, Copy, PartialEq)]
enum Fake {
    /// Plain VISCA bytes in UDP datagrams.
    Udp,
    /// Sony's VISCA over IP: `01 00`, the payload length (2 bytes), a sequence number (4
    /// bytes), then the VISCA bytes.
    SonyIp,
    /// Plain VISCA bytes over TCP.
    Tcp,
}

/// VISCA's ACK and completion from camera 1 (socket 1): `90 41 FF`, `90 51 FF`.
const ACK: [u8; 3] = [0x90, 0x41, 0xFF];
const DONE: [u8; 3] = [0x90, 0x51, 0xFF];

/// A fake camera on loopback that answers every command with an ACK and a completion: its
/// port and what it hears.
fn fake_camera(kind: Fake) -> (u16, Heard) {
    camera(kind, true)
}

/// A fake camera that hears but never answers (switched off behind a UDP port).
fn silent_camera(kind: Fake) -> (u16, Heard) {
    camera(kind, false)
}

fn camera(kind: Fake, answers: bool) -> (u16, Heard) {
    let heard = Heard::default();
    let h = heard.clone();
    match kind {
        Fake::Udp | Fake::SonyIp => {
            let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
            let port = sock.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while let Ok((n, from)) = sock.recv_from(&mut buf) {
                    let d = &buf[..n];
                    let msg = if kind == Fake::SonyIp {
                        assert!(n > 8, "a VISCA-over-IP datagram has its header: {d:02x?}");
                        assert_eq!(&d[..2], &[0x01, 0x00], "a VISCA command: {d:02x?}");
                        let len = usize::from(u16::from_be_bytes([d[2], d[3]]));
                        assert_eq!(len, n - 8, "the payload length: {d:02x?}");
                        d[8..].to_vec()
                    } else {
                        d.to_vec()
                    };
                    let seq = if n >= 8 {
                        [d[4], d[5], d[6], d[7]]
                    } else {
                        [0; 4]
                    };
                    h.0.lock().unwrap().push(msg);
                    if !answers {
                        continue;
                    }
                    for reply in [ACK, DONE] {
                        let packet = if kind == Fake::SonyIp {
                            // A VISCA reply: payload type 01 11, its length, the command's
                            // sequence number.
                            let mut p = vec![0x01, 0x11, 0x00, reply.len() as u8];
                            p.extend_from_slice(&seq);
                            p.extend_from_slice(&reply);
                            p
                        } else {
                            reply.to_vec()
                        };
                        let _ = sock.send_to(&packet, from);
                    }
                }
            });
            (port, heard)
        }
        Fake::Tcp => {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for conn in l.incoming() {
                    let Ok(mut conn) = conn else { return };
                    let h = h.clone();
                    std::thread::spawn(move || {
                        let mut pending = Vec::new();
                        let mut buf = [0u8; 1024];
                        while let Ok(n) = conn.read(&mut buf) {
                            if n == 0 {
                                return;
                            }
                            for &b in &buf[..n] {
                                pending.push(b);
                                if b == 0xFF {
                                    h.0.lock().unwrap().push(std::mem::take(&mut pending));
                                    if answers {
                                        let _ = conn.write_all(&ACK);
                                        let _ = conn.write_all(&DONE);
                                    }
                                }
                            }
                        }
                    });
                }
            });
            (port, heard)
        }
    }
}

// The VISCA commands (camera address 1), from Sony's published VISCA command list.

/// Pan-tilt drive right, tilt stopped: `81 01 06 01 VV WW 02 03 FF`.
fn drive_right(m: &[u8]) -> bool {
    m.len() == 9 && m[..4] == [0x81, 0x01, 0x06, 0x01] && m[6..] == [0x02, 0x03, 0xFF]
}

/// Pan-tilt drive up-left: `… 01 01 FF`.
fn drive_up_left(m: &[u8]) -> bool {
    m.len() == 9 && m[..4] == [0x81, 0x01, 0x06, 0x01] && m[6..] == [0x01, 0x01, 0xFF]
}

/// Pan-tilt stop: `81 01 06 01 VV WW 03 03 FF`.
fn drive_stop(m: &[u8]) -> bool {
    m.len() == 9 && m[..4] == [0x81, 0x01, 0x06, 0x01] && m[6..] == [0x03, 0x03, 0xFF]
}

/// Zoom tele, variable: `81 01 04 07 2p FF`.
fn zoom_tele(m: &[u8]) -> bool {
    m.len() == 6 && m[..4] == [0x81, 0x01, 0x04, 0x07] && m[4] & 0xF0 == 0x20 && m[5] == 0xFF
}

/// Zoom wide, variable: `81 01 04 07 3p FF`.
fn zoom_wide(m: &[u8]) -> bool {
    m.len() == 6 && m[..4] == [0x81, 0x01, 0x04, 0x07] && m[4] & 0xF0 == 0x30 && m[5] == 0xFF
}

const ZOOM_STOP: [u8; 6] = [0x81, 0x01, 0x04, 0x07, 0x00, 0xFF];
const HOME: [u8; 5] = [0x81, 0x01, 0x06, 0x04, 0xFF];
const AUTO_FOCUS: [u8; 6] = [0x81, 0x01, 0x04, 0x38, 0x02, 0xFF];
/// Focus mode manual: `81 01 04 38 03 FF`.
const MANUAL_FOCUS: [u8; 6] = [0x81, 0x01, 0x04, 0x38, 0x03, 0xFF];
/// Focus stop: `81 01 04 08 00 FF`.
const FOCUS_STOP: [u8; 6] = [0x81, 0x01, 0x04, 0x08, 0x00, 0xFF];

/// Focus far, variable: `81 01 04 08 2p FF`.
fn focus_far(m: &[u8]) -> bool {
    m.len() == 6 && m[..4] == [0x81, 0x01, 0x04, 0x08] && m[4] & 0xF0 == 0x20 && m[5] == 0xFF
}

/// Focus near, variable: `81 01 04 08 3p FF`.
fn focus_near(m: &[u8]) -> bool {
    m.len() == 6 && m[..4] == [0x81, 0x01, 0x04, 0x08] && m[4] & 0xF0 == 0x30 && m[5] == 0xFF
}

/// Waits for the camera's status to match `pred` (within `secs`); the camera then.
async fn camera_until(
    addr: SocketAddr,
    id: &str,
    secs: u64,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let c = get_json(addr, &format!("/api/v1/transept/cameras/{id}")).await;
        if pred(&c["status"]) {
            return c;
        }
        assert!(Instant::now() < deadline, "{what}: {c}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Memory recall of preset `n` (1-based here, 0-based on the wire): `81 01 04 3F 02 pp FF`.
fn recall(n: u8) -> [u8; 7] {
    [0x81, 0x01, 0x04, 0x3F, 0x02, n - 1, 0xFF]
}

/// Memory set of preset `n`: `81 01 04 3F 01 pp FF`.
fn store(n: u8) -> [u8; 7] {
    [0x81, 0x01, 0x04, 0x3F, 0x01, n - 1, 0xFF]
}

fn visca(transport: &str, port: u16) -> Value {
    json!({"kind": "visca", "transport": transport, "address": "127.0.0.1", "port": port})
}

async fn post(addr: SocketAddr, path: &str, body: Value) -> Resp {
    http(addr, "POST", path, &[], Some(body)).await
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn enable(addr: SocketAddr, on: bool) -> Value {
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/transept",
            &[],
            Some(json!({"enabled": on})),
        )
        .await,
        200,
        "the setting",
    )
}

async fn add(addr: SocketAddr, body: Value) -> String {
    let c = ok(
        &post(addr, "/api/v1/transept/cameras", body).await,
        201,
        "add a camera",
    );
    c["id"].as_str().unwrap().to_string()
}

async fn moved(addr: SocketAddr, id: &str, m: Value) -> Value {
    ok(
        &post(
            addr,
            &format!("/api/v1/transept/cameras/{id}/move"),
            m.clone(),
        )
        .await,
        200,
        &m.to_string(),
    )
}

/// Waits for a `transeptChanged` whose status matches `pred`.
async fn transept_event(c: &mut Client, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(e) = c
            .events
            .iter()
            .find(|m| m["type"] == "transeptChanged" && pred(&m["transept"]))
        {
            return e["transept"].clone();
        }
        assert!(Instant::now() < deadline, "{what}: no such transeptChanged");
        let m = c.next_any().await;
        c.absorb(&m);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cameras_reach_fake_visca_cameras() {
    let fx = fixture("transept-visca");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;

    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["enabled"], false, "{st}");
    assert_eq!(st["running"], false);

    let (udp_port, udp) = fake_camera(Fake::Udp);
    let (sony_port, sony) = fake_camera(Fake::SonyIp);
    let (ptz_port, ptz) = fake_camera(Fake::Tcp);

    let cam = add(
        addr,
        json!({"name": "Pulpit", "control": visca("udp", udp_port),
               "presets": [{"number": 3, "name": "Pulpit close"}]}),
    )
    .await;
    // Off: kept, but nothing moves.
    let r = post(
        addr,
        &format!("/api/v1/transept/cameras/{cam}/move"),
        json!({"move": "home"}),
    )
    .await;
    ok(&r, 409, "a move while Transept is off");
    // Manual focus gets the same checks as every move (bug run 11, finding 5).
    let r = post(
        addr,
        &format!("/api/v1/transept/cameras/{cam}/move"),
        json!({"move": "focus", "focus": "near"}),
    )
    .await;
    ok(&r, 409, "focus near while Transept is off");
    let c = get_json(addr, &format!("/api/v1/transept/cameras/{cam}")).await;
    assert_eq!(c["status"]["state"], "off", "{c}");
    assert_eq!(c["presets"].as_array().unwrap().len(), 16, "{c}");
    assert_eq!(c["presets"][2]["name"], "Pulpit close");

    let st = enable(addr, true).await;
    assert_eq!(st["running"], true, "the engine runs: {st}");
    assert_eq!(st["programName"], "Transept");
    // The camera's scene is there to put on program: the program is announced.
    assert_eq!(st["scenes"][0]["camera"], cam.as_str(), "{st}");
    status_until(addr, "the program announced", |t| {
        t["programPublished"] == true
    })
    .await;
    assert_eq!(st["cameras"][0]["status"]["state"], "idle", "{st}");
    transept_event(&mut ws, "running", |t| t["running"] == true).await;

    // The pan pad, zoom, stop, home and auto focus.
    let c = moved(
        addr,
        &cam,
        json!({"move": "drive", "pan": 1, "tilt": 0, "speed": 0.5}),
    )
    .await;
    assert_eq!(c["status"]["state"], "online", "{c}");
    udp.wait("drive right", drive_right).await;
    moved(addr, &cam, json!({"move": "drive", "pan": -1, "tilt": 1})).await;
    udp.wait("drive up-left", drive_up_left).await;
    moved(addr, &cam, json!({"move": "zoom", "speed": 1})).await;
    udp.wait("zoom tele", zoom_tele).await;
    moved(addr, &cam, json!({"move": "zoom", "speed": -0.5})).await;
    udp.wait("zoom wide", zoom_wide).await;
    moved(addr, &cam, json!({"move": "stop"})).await;
    udp.wait("pan-tilt stop", drive_stop).await;
    udp.wait("zoom stop", |m| m == ZOOM_STOP).await;
    moved(addr, &cam, json!({"move": "home"})).await;
    udp.wait("home", |m| m == HOME).await;
    moved(addr, &cam, json!({"move": "focus", "focus": "auto"})).await;
    udp.wait("auto focus", |m| m == AUTO_FOCUS).await;
    // The camera answers: online from its replies, the last one `done`.
    let c = camera_until(addr, &cam, 5, "replies read", |s| s["reply"] == "done").await;
    assert_eq!(c["status"]["state"], "online", "{c}");
    // Manual focus: the camera put in manual focus, then near, far and stop.
    udp.clear();
    moved(
        addr,
        &cam,
        json!({"move": "focus", "focus": "far", "speed": 0.5}),
    )
    .await;
    udp.wait("manual focus", |m| m == MANUAL_FOCUS).await;
    udp.wait("focus far", focus_far).await;
    moved(addr, &cam, json!({"move": "focus", "focus": "near"})).await;
    udp.wait("focus near", focus_near).await;
    moved(addr, &cam, json!({"move": "focus", "focus": "stop"})).await;
    udp.wait("focus stop", |m| m == FOCUS_STOP).await;
    let heard = udp.all();
    let manual = heard.iter().position(|m| m == &MANUAL_FOCUS).unwrap();
    let far = heard.iter().position(|m| focus_far(m)).unwrap();
    assert!(manual < far, "manual focus first: {heard:02x?}");

    // Presets: recall (moving to it, on the WebSocket too), store, rename.
    let c = ok(
        &post(
            addr,
            &format!("/api/v1/transept/cameras/{cam}/presets/3/recall"),
            json!({}),
        )
        .await,
        200,
        "recall",
    );
    assert_eq!(c["status"]["movingTo"], 3, "{c}");
    assert_eq!(c["status"]["lastPreset"], 3);
    let recalled = Instant::now();
    udp.wait("recall 3", |m| m == recall(3)).await;
    transept_event(&mut ws, "moving to 3", |t| {
        t["cameras"][0]["status"]["movingTo"] == 3
    })
    .await;
    // The camera's completion clears it, well before the 5 s backstop.
    let c = camera_until(addr, &cam, 4, "movingTo cleared on done", |s| {
        s.get("movingTo").is_none()
    })
    .await;
    assert!(recalled.elapsed() < Duration::from_secs(4), "{c}");
    assert_eq!(c["status"]["lastPreset"], 3, "{c}");
    let c = ok(
        &http(
            addr,
            "POST",
            &format!("/api/v1/transept/cameras/{cam}/presets/5/store"),
            &[],
            None,
        )
        .await,
        200,
        "store",
    );
    assert_eq!(c["status"]["lastPreset"], 5, "{c}");
    assert!(c["status"].get("movingTo").is_none(), "{c}");
    udp.wait("store 5", |m| m == store(5)).await;
    let c = ok(
        &http(
            addr,
            "PUT",
            &format!("/api/v1/transept/cameras/{cam}/presets/5"),
            &[],
            Some(json!({"name": "Choir"})),
        )
        .await,
        200,
        "rename",
    );
    assert_eq!(c["presets"][4]["name"], "Choir");
    for bad in ["0", "17"] {
        let r = post(
            addr,
            &format!("/api/v1/transept/cameras/{cam}/presets/{bad}/recall"),
            json!({}),
        )
        .await;
        ok(&r, 400, "a preset outside 1–16");
    }

    // A Sony camera over VISCA over IP: the same bytes behind the header.
    let sony_cam = add(
        addr,
        json!({"name": "Balcony", "control": visca("ip", sony_port)}),
    )
    .await;
    moved(addr, &sony_cam, json!({"move": "home"})).await;
    sony.wait("home over VISCA over IP", |m| m == HOME).await;
    ok(
        &post(
            addr,
            &format!("/api/v1/transept/cameras/{sony_cam}/presets/2/recall"),
            json!({"speed": 0.5}),
        )
        .await,
        200,
        "recall over VISCA over IP",
    );
    sony.wait("recall 2", |m| m == recall(2)).await;

    // A PTZOptics camera: plain VISCA over TCP (its default), no header.
    let r = post(
        addr,
        "/api/v1/transept/cameras",
        json!({"name": "Side", "model": "ptzOptics",
               "control": {"kind": "visca", "transport": "ip", "address": "127.0.0.1"}}),
    )
    .await;
    assert_eq!(
        ok(&r, 400, "Sony framing for a PTZOptics camera")["error"]["field"],
        "control.transport"
    );
    let side = add(
        addr,
        json!({"name": "Side", "model": "ptzOptics", "control": visca("tcp", ptz_port)}),
    )
    .await;
    let c = get_json(addr, &format!("/api/v1/transept/cameras/{side}")).await;
    assert_eq!(c["model"], "ptzOptics", "{c}");
    moved(addr, &side, json!({"move": "drive", "pan": 1, "tilt": 0})).await;
    ptz.wait("PTZOptics drive right", drive_right).await;
    moved(addr, &side, json!({"move": "zoom", "speed": 0.8})).await;
    ptz.wait("PTZOptics zoom tele", zoom_tele).await;
    moved(addr, &side, json!({"move": "stop"})).await;
    ptz.wait("PTZOptics stop", drive_stop).await;
    ok(
        &post(
            addr,
            &format!("/api/v1/transept/cameras/{side}/presets/9/recall"),
            json!({}),
        )
        .await,
        200,
        "PTZOptics recall",
    );
    ptz.wait("PTZOptics recall 9", |m| m == recall(9)).await;
    ok(
        &post(
            addr,
            &format!("/api/v1/transept/cameras/{side}/presets/10/store"),
            json!({}),
        )
        .await,
        200,
        "PTZOptics store",
    );
    ptz.wait("PTZOptics store 10", |m| m == store(10)).await;
    // A PTZOptics port left out is written in as its transport's default.
    let c = ok(
        &http(
            addr,
            "PUT",
            &format!("/api/v1/transept/cameras/{side}"),
            &[],
            Some(json!({"name": "Side", "model": "ptzOptics",
                        "control": {"kind": "visca", "transport": "udp", "address": "127.0.0.1"}})),
        )
        .await,
        200,
        "PTZOptics over UDP",
    );
    assert_eq!(c["control"]["port"], 1259, "{c}");

    // Checks: a bad address, a name taken, network control without a source.
    let r = post(
        addr,
        "/api/v1/transept/cameras",
        json!({"name": "X", "control": {"kind": "visca", "transport": "udp", "address": "10.0.0.5:1259"}}),
    )
    .await;
    assert_eq!(
        ok(&r, 400, "a port in the address")["error"]["field"],
        "control.address"
    );
    let r = post(
        addr,
        "/api/v1/transept/cameras",
        json!({"name": "pulpit", "control": {"kind": "none"}}),
    )
    .await;
    ok(&r, 409, "a name taken, ignoring case");
    for bad in [49, 60_001] {
        let r = post(
            addr,
            "/api/v1/transept/cameras",
            json!({"name": "T", "control": {"kind": "visca", "transport": "udp",
                   "address": "127.0.0.1", "replyTimeoutMs": bad}}),
        )
        .await;
        assert_eq!(
            ok(&r, 400, "a reply timeout out of range")["error"]["field"],
            "control.replyTimeoutMs"
        );
    }
    let r = post(
        addr,
        "/api/v1/transept/cameras",
        json!({"name": "Net", "control": {"kind": "network"}}),
    )
    .await;
    assert_eq!(
        ok(&r, 400, "network control without a source")["error"]["field"],
        "control"
    );

    // Restart: the cameras come back, idle; then the camera removed.
    udp.clear();
    let st = ok(
        &post(addr, "/api/v1/transept/restart", json!({})).await,
        200,
        "restart",
    );
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["cameras"].as_array().unwrap().len(), 3);
    assert_eq!(st["cameras"][0]["status"]["state"], "idle", "{st}");
    moved(addr, &cam, json!({"move": "home"})).await;
    udp.wait("home after the restart", |m| m == HOME).await;
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/transept/cameras/{cam}"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 204);
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/transept/cameras/{cam}"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 404);

    // Off: the engine stops.
    let st = enable(addr, false).await;
    assert_eq!(st["running"], false, "{st}");
    assert_eq!(st["cameras"][0]["status"]["state"], "off", "{st}");
    let r = post(addr, "/api/v1/transept/restart", json!({})).await;
    ok(&r, 409, "restart while off");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_camera_says_so() {
    let fx = fixture("transept-unreachable");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    // A TCP port nothing listens on.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cam = add(
        addr,
        json!({"name": "Gone", "control": visca("tcp", closed)}),
    )
    .await;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let r = post(
        addr,
        &format!("/api/v1/transept/cameras/{cam}/move"),
        json!({"move": "home"}),
    )
    .await;
    assert_eq!(
        ok(&r, 503, "a move to a camera that isn't there")["error"]["code"],
        "unavailable"
    );
    let c = get_json(addr, &format!("/api/v1/transept/cameras/{cam}")).await;
    assert_eq!(c["status"]["state"], "unreachable", "{c}");
    assert!(
        c["status"]["lastError"]
            .as_str()
            .is_some_and(|e| !e.is_empty()),
        "{c}"
    );
    transept_event(&mut ws, "unreachable", |t| {
        t["cameras"][0]["status"]["state"] == "unreachable"
    })
    .await;

    // A camera over UDP that doesn't answer: unreachable within its reply timeout, though
    // the command went out.
    let (silent_port, silent) = silent_camera(Fake::Udp);
    let quiet = add(
        addr,
        json!({"name": "Off", "control": {"kind": "visca", "transport": "udp",
               "address": "127.0.0.1", "port": silent_port, "replyTimeoutMs": 200}}),
    )
    .await;
    let c = get_json(addr, &format!("/api/v1/transept/cameras/{quiet}")).await;
    assert_eq!(c["control"]["replyTimeoutMs"], 200, "{c}");
    let sent = Instant::now();
    let c = moved(addr, &quiet, json!({"move": "home"})).await;
    assert_ne!(c["status"]["state"], "idle", "{c}");
    silent
        .wait("home to the silent camera", |m| m == HOME)
        .await;
    let c = camera_until(addr, &quiet, 5, "a silent UDP camera", |s| {
        s["state"] == "unreachable"
    })
    .await;
    assert!(sent.elapsed() < Duration::from_secs(3), "{c}");
    assert!(
        c["status"]["lastError"]
            .as_str()
            .is_some_and(|e| e.contains("200 ms")),
        "{c}"
    );

    // A camera with no control isn't moved from here.
    let fixed = add(addr, json!({"name": "Wide", "control": {"kind": "none"}})).await;
    let c = get_json(addr, &format!("/api/v1/transept/cameras/{fixed}")).await;
    assert_eq!(c["status"]["state"], "noControl", "{c}");
    let r = post(
        addr,
        &format!("/api/v1/transept/cameras/{fixed}/move"),
        json!({"move": "stop"}),
    )
    .await;
    ok(&r, 409, "a camera without control");
    let r = post(
        addr,
        &format!("/api/v1/transept/cameras/{fixed}/move"),
        json!({"move": "focus", "focus": "far", "speed": 0.3}),
    )
    .await;
    ok(&r, 409, "manual focus on a camera without control");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cameras_and_the_setting_are_kept_across_a_restart() {
    let fx = fixture("transept-kept");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    let (port, heard) = fake_camera(Fake::Udp);
    let id = add(
        addr,
        json!({"name": "Center", "source": "BOOTH (Center)", "control": visca("udp", port),
               "presets": [{"number": 1, "name": "Wide"}, {"number": 12, "name": "Baptism"}]}),
    )
    .await;
    // Kept connected only when asked.
    let path = format!("/api/v1/transept/cameras/{id}");
    assert_eq!(get_json(addr, &path).await["keepConnected"], false);
    let body = json!({"name": "Center", "source": "BOOTH (Center)", "keepConnected": true,
                      "control": visca("udp", port)});
    let r = http(addr, "PUT", &path, &[], Some(body)).await;
    assert_eq!(ok(&r, 200, "keep it connected")["keepConnected"], true);
    server.shutdown().await.unwrap();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // The engine starts by itself with the setting on.
    let deadline = Instant::now() + Duration::from_secs(20);
    let st = loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if st["running"] == true {
            break st;
        }
        assert!(Instant::now() < deadline, "the engine never started: {st}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(st["enabled"], true);
    let c = &st["cameras"][0];
    assert_eq!(c["id"], id.as_str(), "{st}");
    assert_eq!(c["name"], "Center");
    assert_eq!(c["source"], "BOOTH (Center)");
    assert_eq!(c["keepConnected"], true);
    assert_eq!(c["control"]["transport"], "udp");
    assert_eq!(c["control"]["port"], port);
    assert_eq!(c["presets"][0]["name"], "Wide");
    assert_eq!(c["presets"][11]["name"], "Baptism");
    moved(addr, &id, json!({"move": "home"})).await;
    heard
        .wait("home after a server restart", |m| m == HOME)
        .await;
    server.shutdown().await.unwrap();
}

/// A server with Transept on, stopped right after its start: no engine is left running (the
/// engine's start, on its own thread, finds the server stopped).
#[tokio::test(flavor = "multi_thread")]
async fn a_server_stopped_at_once_leaves_no_engine_running() {
    for round in 0..3 {
        let fx = fixture(&format!("transept-quick-stop-{round}"));
        let file = fx
            .dir
            .join(vesper_server::switcher::transept::SETTINGS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, br#"{"enabled": true, "cameras": []}"#).unwrap();
        let server = start_server(&fx, true, false).await;
        let transept = server.shared.switcher.here().unwrap().transept.clone();
        server.shutdown().await.unwrap();
        // Long enough for a start still on its way to have run.
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let st = transept.status();
            assert!(!st.running, "an engine runs after the stop: {st:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// Pairs a client with the server's pairing code; its key.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = post(
        server.addr,
        "/api/v1/pair",
        json!({"code": server.pairing_code(), "clientName": name}),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_move_cameras_and_admins_set_them_up() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-roles");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a_key, b) = (a.as_str(), Some(b.as_str()));
    let (port, heard) = fake_camera(Fake::Udp);

    // Unpaired: nothing.
    assert_eq!(
        call(addr, "GET", "/api/v1/transept", None, None)
            .await
            .status,
        401
    );
    // Access "open": a paired PC is the site's admin and sets Transept up.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept",
            Some(a_key),
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "turn it on",
    );
    // (Who asks, and the new camera's ID, are the server's to say, whatever the app sends.)
    let forged = Caller {
        by: "Somebody else".into(),
        client: "Somebody else".into(),
        address: "192.0.2.1".parse().unwrap(),
        server: "forged.example".into(),
        socket: None,
        new_id: Some("forged".into()),
        titles_only: true,
    }
    .header();
    let forged = forged.to_str().unwrap();
    let path = "/api/v1/transept/cameras";
    let body = Some(json!({"name": "Cam 1", "control": visca("udp", port)}));
    let r = http(addr, "POST", path, &[(CALLER_HEADER, forged)], body.clone()).await;
    assert_eq!(r.status, 401, "no key");
    let bearer = format!("Bearer {a_key}");
    let headers = [(CALLER_HEADER, forged), ("Authorization", bearer.as_str())];
    let r = http(addr, "POST", path, &headers, body).await;
    let cam = ok(&r, 201, "add")["id"].as_str().unwrap().to_string();
    assert_ne!(cam, "forged");

    // Every PC an operator: moves, recalls, stores and names, but no setup.
    operator_pcs(addr, Some(a_key)).await;
    let mv = format!("/api/v1/transept/cameras/{cam}/move");
    ok(
        &call(addr, "POST", &mv, b, Some(json!({"move": "home"}))).await,
        200,
        "an operator moves",
    );
    heard.wait("home", |m| m == HOME).await;
    let rc = format!("/api/v1/transept/cameras/{cam}/presets/4/recall");
    ok(
        &call(addr, "POST", &rc, b, Some(json!({}))).await,
        200,
        "an operator recalls",
    );
    let st = format!("/api/v1/transept/cameras/{cam}/presets/4/store");
    ok(
        &call(addr, "POST", &st, b, None).await,
        200,
        "an operator stores",
    );
    let nm = format!("/api/v1/transept/cameras/{cam}/presets/4");
    ok(
        &call(addr, "PUT", &nm, b, Some(json!({"name": "Altar"}))).await,
        200,
        "an operator names a preset",
    );
    // A preset's name is one line.
    let r = call(addr, "PUT", &nm, b, Some(json!({"name": "Pulpit\nWide"}))).await;
    assert_eq!(r.status, 400, "a preset name with a line break");
    let one = format!("/api/v1/transept/cameras/{cam}");
    for (method, path, body) in [
        (
            "POST",
            "/api/v1/transept/cameras",
            Some(json!({"name": "Cam 2"})),
        ),
        ("PUT", one.as_str(), Some(json!({"name": "Renamed"}))),
        ("DELETE", one.as_str(), None),
        ("PUT", "/api/v1/transept", Some(json!({"enabled": false}))),
        ("POST", "/api/v1/transept/restart", None),
    ] {
        let r = call(addr, method, path, b, body).await;
        assert_eq!(r.status, 403, "an operator may not {method} {path}");
    }
    // Reads stay open to every paired client.
    let c = ok(&call(addr, "GET", &one, b, None).await, 200, "read");
    assert_eq!(c["presets"][3]["name"], "Altar", "{c}");

    // An unlocked session is an admin.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            &one,
            Some(&admin),
            Some(json!({"name": "Renamed", "control": visca("udp", port)})),
        )
        .await,
        200,
        "an admin changes the camera",
    );

    // The audit has the changes and the refusals.
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(text.contains("transept.camera.add"), "{text}");
    assert!(text.contains("transept.camera.update"), "{text}");
    assert!(text.contains("transept.preset.store"), "{text}");
    // The add's entry carries the new camera's ID, as its later changes do.
    let added = audit
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "transept.camera.add" && e["ok"] == true)
        .unwrap_or_else(|| panic!("no add: {text}"));
    assert_eq!(added["detail"]["camera"], cam.as_str(), "{added}");
    server.shutdown().await.unwrap();
}

/// Waits for the Transept status to match `pred` (within 20 s); the status then.
async fn status_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A switcher command answered `200`: the switcher then.
async fn switched(addr: SocketAddr, path: &str, body: Value) -> Value {
    ok(
        &post(addr, &format!("/api/v1/transept/{path}"), body.clone()).await,
        200,
        &format!("{path} {body}"),
    )
}

/// The scene ID of the camera `camera`.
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

#[tokio::test(flavor = "multi_thread")]
async fn the_switcher_cuts_takes_and_fades_between_camera_scenes() {
    let fx = fixture("transept-switcher");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut ws = Client::connect(addr, "protocolVersion=1").await;

    // Off: no switcher, and no switching.
    let st = get_json(addr, "/api/v1/transept").await;
    assert!(st.get("switcher").is_none(), "{st}");
    assert_eq!(st["scenes"], json!([]));
    ok(
        &post(addr, "/api/v1/transept/cut", json!({})).await,
        409,
        "cut while off",
    );

    // Cameras without a picture (black inputs): a scene each, named as the camera.
    let a = add(addr, json!({"name": "Cam A"})).await;
    let b = add(addr, json!({"name": "Cam B"})).await;
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["scenes"].as_array().unwrap().len(), 2, "{st}");
    assert_eq!(st["scenes"][0]["name"], "Cam A");
    assert_eq!(st["scenes"][0]["layers"][0]["source"]["camera"], a.as_str());
    let (sa, sb) = (scene_of(&st, &a), scene_of(&st, &b));
    let scenes = get_json(addr, "/api/v1/transept/scenes").await;
    assert_eq!(scenes, st["scenes"]);

    let st = enable(addr, true).await;
    assert!(st["switcher"].is_object(), "{st}");
    assert_eq!(st["format"], st["runningFormat"], "{st}");
    let st = status_until(addr, "announced, the compositor known", |t| {
        t["programPublished"] == true && t["compositor"].is_string()
    })
    .await;
    assert_eq!(
        st["switcher"]["transition"]["kind"], "mix",
        "the default: {st}"
    );
    assert_eq!(st["switcher"]["transition"]["durationMs"], 1000);

    // Preview, program, cut.
    let sw = switched(addr, "program", json!({"scene": sa})).await;
    assert_eq!(sw["program"], sa.as_str(), "{sw}");
    let sw = switched(addr, "preview", json!({"scene": sb})).await;
    assert_eq!(sw["preview"], sb.as_str(), "{sw}");
    assert_eq!(sw["program"], sa.as_str(), "{sw}");
    let sw = switched(addr, "cut", json!({})).await;
    assert_eq!(sw["program"], sb.as_str(), "a cut swaps: {sw}");
    assert_eq!(sw["preview"], sa.as_str(), "{sw}");
    transept_event(&mut ws, "program B", |t| {
        t["switcher"]["program"] == sb.as_str()
    })
    .await;

    // A take runs the transition (a short mix): under way, then swapped.
    let t = ok(
        &http(
            addr,
            "PUT",
            "/api/v1/transept/transition",
            &[],
            Some(json!({"kind": "mix", "durationMs": 600})),
        )
        .await,
        200,
        "the transition",
    );
    assert_eq!(t["durationMs"], 600, "{t}");
    switched(addr, "take", json!({})).await;
    transept_event(&mut ws, "a take under way", |t| {
        t["switcher"]["inTransition"] == true
    })
    .await;
    let st = status_until(addr, "the take done", |t| {
        t["switcher"]["program"] == sa.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;
    assert_eq!(st["switcher"]["preview"], sb.as_str(), "{st}");

    // The T-bar: part way is a transition under way; let go short of halfway, it goes
    // back (program unchanged); let go past halfway, it completes.
    let sw = switched(addr, "tbar", json!({"position": 0.3})).await;
    assert_eq!(sw["inTransition"], true, "{sw}");
    assert!(
        (sw["position"].as_f64().unwrap() - 0.3).abs() < 0.05,
        "{sw}"
    );
    switched(addr, "tbar", json!({"position": 0.3, "release": true})).await;
    let st = status_until(addr, "back at 0", |t| {
        t["switcher"]["inTransition"] == false
    })
    .await;
    assert_eq!(st["switcher"]["program"], sa.as_str(), "unchanged: {st}");
    switched(addr, "tbar", json!({"position": 0.7})).await;
    switched(addr, "tbar", json!({"position": 0.7, "release": true})).await;
    let st = status_until(addr, "the T-bar's transition done", |t| {
        t["switcher"]["program"] == sb.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;
    assert_eq!(st["switcher"]["preview"], sa.as_str(), "{st}");

    // A drag that reaches the end completes the transition; letting go there afterwards
    // runs no second one (the scene that just went to air stays on program).
    switched(addr, "tbar", json!({"position": 1.0})).await;
    status_until(addr, "the drag's transition done", |t| {
        t["switcher"]["program"] == sa.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;
    switched(addr, "tbar", json!({"position": 1.0, "release": true})).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let st = status_until(addr, "settled", |t| t["switcher"]["inTransition"] == false).await;
    assert_eq!(
        st["switcher"]["program"],
        sa.as_str(),
        "no second take: {st}"
    );
    assert_eq!(st["switcher"]["preview"], sb.as_str(), "{st}");
    // Back as the steps below expect it (B on program).
    switched(addr, "cut", json!({})).await;
    status_until(addr, "B back on program", |t| {
        t["switcher"]["program"] == sb.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;
    // A control surface's single post, a release at the end from a resting bar, still takes.
    switched(addr, "tbar", json!({"position": 1.0, "release": true})).await;
    status_until(addr, "the single-post take done", |t| {
        t["switcher"]["program"] == sa.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;
    switched(addr, "cut", json!({})).await;
    status_until(addr, "B back on program again", |t| {
        t["switcher"]["program"] == sb.as_str() && t["switcher"]["inTransition"] == false
    })
    .await;

    // Fade to black: toggled, set, and set to what it is (nothing changes).
    let sw = switched(addr, "ftb", json!({})).await;
    assert_eq!(sw["ftb"], true, "{sw}");
    let sw = switched(addr, "ftb", json!({"on": true})).await;
    assert_eq!(sw["ftb"], true, "still on: {sw}");
    status_until(addr, "faded to black", |t| t["switcher"]["ftbLevel"] == 1.0).await;
    let sw = switched(addr, "ftb", json!({"on": false})).await;
    assert_eq!(sw["ftb"], false, "{sw}");

    // Every kind of transition is taken; bad lengths and soft edges aren't.
    for kind in [
        "cut",
        "mix",
        "fade",
        "wipeLeft",
        "wipeRight",
        "wipeUp",
        "wipeDown",
        "wipeCircle",
    ] {
        let r = http(
            addr,
            "PUT",
            "/api/v1/transept/transition",
            &[],
            Some(json!({"kind": kind, "durationMs": 500, "soft": 0.05})),
        )
        .await;
        ok(&r, 200, kind);
    }
    for (body, field) in [
        (json!({"kind": "mix", "durationMs": 50}), "durationMs"),
        (json!({"kind": "mix", "durationMs": 10001}), "durationMs"),
        (
            json!({"kind": "wipeLeft", "durationMs": 500, "soft": 0.5}),
            "soft",
        ),
    ] {
        let r = http(addr, "PUT", "/api/v1/transept/transition", &[], Some(body)).await;
        assert_eq!(ok(&r, 400, field)["error"]["field"], field);
    }
    let r = http(
        addr,
        "PUT",
        "/api/v1/transept/transition",
        &[],
        Some(json!({"kind": "stinger", "durationMs": 500})),
    )
    .await;
    assert_eq!(r.status, 400, "no stingers yet");

    // Unknown scenes; a bad T-bar.
    ok(
        &post(addr, "/api/v1/transept/preview", json!({"scene": "nope"})).await,
        404,
        "no scene",
    );
    let r = post(addr, "/api/v1/transept/tbar", json!({"position": "half"})).await;
    assert_eq!(r.status, 400);

    // A camera renamed: its scene follows (same ID, still on program). Removed: its scene
    // goes.
    ok(
        &http(
            addr,
            "PUT",
            &format!("/api/v1/transept/cameras/{b}"),
            &[],
            Some(json!({"name": "Pulpit"})),
        )
        .await,
        200,
        "rename",
    );
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(scene_of(&st, &b), sb, "{st}");
    assert_eq!(st["scenes"][1]["name"], "Pulpit", "{st}");
    let st = status_until(addr, "still on program", |t| {
        t["switcher"]["program"] == sb.as_str()
    })
    .await;
    assert_eq!(st["switcher"]["preview"], sa.as_str());
    ok(
        &http(
            addr,
            "DELETE",
            &format!("/api/v1/transept/cameras/{a}"),
            &[],
            None,
        )
        .await,
        204,
        "remove",
    );
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["scenes"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(st["scenes"][0]["id"], sb.as_str());
    ok(
        &post(addr, "/api/v1/transept/preview", json!({"scene": sa})).await,
        404,
        "gone",
    );
    // The last camera gone: no scene, the program out of the source lists.
    ok(
        &http(
            addr,
            "DELETE",
            &format!("/api/v1/transept/cameras/{b}"),
            &[],
            None,
        )
        .await,
        204,
        "remove the last",
    );
    status_until(addr, "not announced", |t| t["programPublished"] == false).await;
    server.shutdown().await.unwrap();
}

/// `id` is in the switcher's tally for `bus` (`program` or `preview`).
fn tallied(st: &Value, bus: &str, id: &str) -> bool {
    st["switcher"]["tally"][bus]
        .as_array()
        .is_some_and(|l| l.iter().any(|x| x == id))
}

#[tokio::test(flavor = "multi_thread")]
async fn tally_says_what_is_on_program_and_preview_through_scenes() {
    let fx = fixture("transept-tally");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let a = add(addr, json!({"name": "Cam A"})).await;
    let b = add(addr, json!({"name": "Cam B"})).await;
    let c = add(addr, json!({"name": "Cam C"})).await;
    let st = enable(addr, true).await;
    let (sa, sb, sc) = (scene_of(&st, &a), scene_of(&st, &b), scene_of(&st, &c));
    // A scene made here with two cameras as layers: both on air through it.
    let two = ok(
        &post(
            addr,
            "/api/v1/transept/scenes",
            json!({"name": "Two shot", "layers": [
                {"source": {"kind": "camera", "camera": a}, "rect": [0.0, 0.0, 0.5, 1.0]},
                {"source": {"kind": "camera", "camera": b}, "rect": [0.5, 0.0, 0.5, 1.0]},
            ]}),
        )
        .await,
        201,
        "the two-shot",
    );
    let two = two["id"].as_str().unwrap().to_string();
    status_until(addr, "running", |t| t["running"] == true).await;

    switched(addr, "program", json!({"scene": two})).await;
    switched(addr, "preview", json!({"scene": sc})).await;
    let st = status_until(addr, "tally: the two-shot on program, C on preview", |t| {
        tallied(t, "program", &two)
            && tallied(t, "program", &a)
            && tallied(t, "program", &b)
            && tallied(t, "preview", &c)
            && tallied(t, "preview", &sc)
    })
    .await;
    for (bus, id) in [
        ("program", &c),
        ("program", &sc),
        ("preview", &a),
        ("preview", &b),
    ] {
        assert!(!tallied(&st, bus, id), "{id} not on {bus}: {st}");
    }
    // A's own scene isn't on a bus; its camera is (through the two-shot).
    assert!(!tallied(&st, "program", &sa), "{st}");
    let program = st["switcher"]["tally"]["program"].as_array().unwrap();
    let mut sorted = program.clone();
    sorted.sort_by(|x, y| x.as_str().cmp(&y.as_str()));
    assert_eq!(*program, sorted, "sorted: {st}");

    // Cut: C on air, the two-shot and its cameras on preview.
    switched(addr, "cut", json!({})).await;
    let st = status_until(addr, "tally after the cut", |t| {
        tallied(t, "program", &c)
            && tallied(t, "preview", &two)
            && tallied(t, "preview", &a)
            && tallied(t, "preview", &b)
    })
    .await;
    assert!(!tallied(&st, "program", &a), "{st}");
    assert!(!tallied(&st, "program", &sb), "{st}");

    // Off: no switcher, no tally.
    let st = enable(addr, false).await;
    assert!(st.get("switcher").is_none(), "{st}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn buses_scenes_transition_and_format_are_kept_across_a_restart() {
    let fx = fixture("transept-switcher-kept");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    let a = add(addr, json!({"name": "Wide"})).await;
    let b = add(addr, json!({"name": "Close"})).await;
    let st = get_json(addr, "/api/v1/transept").await;
    let (sa, sb) = (scene_of(&st, &a), scene_of(&st, &b));
    switched(addr, "program", json!({"scene": sb})).await;
    switched(addr, "preview", json!({"scene": sa})).await;
    ok(
        &http(
            addr,
            "PUT",
            "/api/v1/transept/transition",
            &[],
            Some(json!({"kind": "wipeCircle", "durationMs": 750, "soft": 0.1})),
        )
        .await,
        200,
        "the transition",
    );

    // The format: applied by restarting the engine.
    let before = server.shared.switcher.here().unwrap().transept.generation();
    let st = ok(
        &http(
            addr,
            "PUT",
            "/api/v1/transept/format",
            &[],
            Some(json!({"format": {"resolution": "1920x1080", "fps": "25"}})),
        )
        .await,
        200,
        "the format",
    );
    let want = json!({"resolution": "1920x1080", "fps": "25"});
    assert_eq!(st["format"], want, "{st}");
    assert_eq!(st["runningFormat"], want, "{st}");
    assert_eq!(st["running"], true);
    assert!(
        server.shared.switcher.here().unwrap().transept.generation() > before,
        "restarted"
    );
    // The buses came back on the new engine.
    status_until(addr, "the buses back after the format change", |t| {
        t["switcher"]["program"] == sb.as_str() && t["switcher"]["preview"] == sa.as_str()
    })
    .await;
    // The same format again: no restart.
    let same = server.shared.switcher.here().unwrap().transept.generation();
    http(
        addr,
        "PUT",
        "/api/v1/transept/format",
        &[],
        Some(json!({"format": want})),
    )
    .await;
    assert_eq!(
        server.shared.switcher.here().unwrap().transept.generation(),
        same,
        "not restarted"
    );
    // Bad formats.
    for f in [
        json!({"format": {"resolution": "1920x1200", "fps": "30"}}),
        json!({"format": {"resolution": "1920x1080", "fps": "24"}}),
    ] {
        let r = http(addr, "PUT", "/api/v1/transept/format", &[], Some(f.clone())).await;
        assert_eq!(r.status, 400, "{f}");
    }
    server.shutdown().await.unwrap();

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "the buses back after a server restart", |t| {
        t["switcher"]["program"] == sb.as_str() && t["switcher"]["preview"] == sa.as_str()
    })
    .await;
    assert_eq!(scene_of(&st, &a), sa, "scene IDs kept: {st}");
    assert_eq!(scene_of(&st, &b), sb);
    assert_eq!(
        st["switcher"]["transition"],
        json!({"kind": "wipeCircle", "durationMs": 750, "soft": 0.1})
    );
    assert_eq!(st["runningFormat"], want, "{st}");
    // Back to the default.
    let st = ok(
        &http(addr, "PUT", "/api/v1/transept/format", &[], Some(json!({}))).await,
        200,
        "the default format",
    );
    assert_eq!(st["format"], st["runningFormat"], "{st}");
    assert_eq!(st["format"]["fps"], "30", "{st}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_switch_and_admins_set_the_format() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-switcher-roles");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a_key, b) = (a.as_str(), Some(b.as_str()));
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept",
            Some(a_key),
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "turn it on",
    );
    for name in ["Cam 1", "Cam 2"] {
        ok(
            &call(
                addr,
                "POST",
                "/api/v1/transept/cameras",
                Some(a_key),
                Some(json!({"name": name})),
            )
            .await,
            201,
            "add",
        );
    }
    let st = ok(
        &call(addr, "GET", "/api/v1/transept", b, None).await,
        200,
        "read",
    );
    let scene = st["scenes"][1]["id"].as_str().unwrap().to_string();

    // Unpaired: nothing.
    assert_eq!(
        call(addr, "POST", "/api/v1/transept/cut", None, Some(json!({})))
            .await
            .status,
        401
    );
    // Every PC an operator: switching and the transition, but not the format.
    operator_pcs(addr, Some(a_key)).await;
    for (method, path, body) in [
        ("POST", "/api/v1/transept/preview", json!({"scene": scene})),
        ("POST", "/api/v1/transept/program", json!({"scene": scene})),
        ("POST", "/api/v1/transept/cut", json!({})),
        ("POST", "/api/v1/transept/take", json!({})),
        ("POST", "/api/v1/transept/tbar", json!({"position": 0.2})),
        (
            "POST",
            "/api/v1/transept/tbar",
            json!({"position": 0.2, "release": true}),
        ),
        ("POST", "/api/v1/transept/ftb", json!({"on": false})),
        (
            "PUT",
            "/api/v1/transept/transition",
            json!({"kind": "fade", "durationMs": 400}),
        ),
    ] {
        let r = call(addr, method, path, b, Some(body)).await;
        ok(&r, 200, &format!("an operator {method} {path}"));
    }
    let f = json!({"format": {"resolution": "1280x720", "fps": "50"}});
    let r = call(addr, "PUT", "/api/v1/transept/format", b, Some(f.clone())).await;
    assert_eq!(r.status, 403, "an operator may not set the format");
    // An admin may.
    let admin = unlocked(addr, a_key).await;
    let st = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/format",
            Some(&admin),
            Some(f),
        )
        .await,
        200,
        "an admin sets the format",
    );
    assert_eq!(st["runningFormat"]["fps"], "50", "{st}");
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(text.contains("transept.format"), "{text}");
    assert!(text.contains("transept.transition"), "{text}");
    server.shutdown().await.unwrap();
}

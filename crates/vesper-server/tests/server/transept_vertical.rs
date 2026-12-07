//! Transept's vertical version over REST (`/api/v1/transept/vertical…`, capability
//! `transeptVertical`): turned on, made beside the program on the engine's synthetic black
//! inputs, its own preview, program, cut, take and transition; a scene's vertical framing
//! placed by hand, checked and reset; a vertical or square program making none; a stream
//! destination sending it refused while it is off; its setting, transition, buses and framing
//! kept across a server restart; who may do what. Synthetic inputs only.

use crate::audio::pitch;
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    if r.body.is_empty() {
        Value::Null
    } else {
        r.json()
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, &format!("/api/v1/transept{path}"), &[], body).await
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

/// An error body's `message` or `field` (`{"error": {...}}`).
fn err(v: &Value, key: &str) -> Value {
    let e = if v["error"].is_object() {
        &v["error"]
    } else {
        v
    };
    e[key].clone()
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_vertical_version_over_rest() {
    let fx = fixture("transept-vertical");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await.to_string();
    assert!(caps.contains("transeptVertical"), "{caps}");
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn it on",
    );
    let wide = ok(
        &call(addr, "POST", "/cameras", Some(json!({"name": "Wide"}))).await,
        201,
        "a camera",
    );
    ok(
        &call(addr, "POST", "/cameras", Some(json!({"name": "Close"}))).await,
        201,
        "another camera",
    );
    let st = status_until(addr, "two scenes", |s| {
        s["running"] == true && s["scenes"].as_array().is_some_and(|a| a.len() == 2)
    })
    .await;
    let (s1, s2) = (id(&st["scenes"][0]), id(&st["scenes"][1]));
    assert_eq!(st["scenes"][0]["camera"], id(&wide));
    // Off by default: nothing to switch.
    assert_eq!(st["vertical"]["enabled"], false);
    assert_eq!(st["vertical"]["width"], 1080);
    assert_eq!(st["vertical"]["height"], 1920);
    assert_eq!(call(addr, "POST", "/vertical/cut", None).await.status, 409);

    // On, following program (the default mode): program's buses, none of its own.
    let v = ok(
        &call(addr, "PUT", "/vertical", Some(json!({"enabled": true}))).await,
        200,
        "the vertical version on",
    );
    assert_eq!(
        (v["enabled"].clone(), v["mode"].clone()),
        (json!(true), json!("follow"))
    );
    let st = status_until(addr, "made, following", |s| {
        s["vertical"]["running"] == true && s["vertical"]["switcher"]["program"].is_string()
    })
    .await;
    assert_eq!(
        st["vertical"]["switcher"]["program"],
        st["switcher"]["program"]
    );
    let e = ok(
        &call(addr, "POST", "/vertical/cut", None).await,
        409,
        "its own cut",
    );
    assert!(
        err(&e, "message")
            .as_str()
            .unwrap()
            .contains("follows program"),
        "{e}"
    );
    ok(&call(addr, "POST", "/cut", None).await, 200, "program cut");
    status_until(addr, "following the cut", |s| {
        s["vertical"]["switcher"]["program"] == s["switcher"]["program"]
            && s["switcher"]["program"] != st["switcher"]["program"]
    })
    .await;

    // Separate: made again with its own buses, on the program's scenes.
    let v = ok(
        &call(
            addr,
            "PUT",
            "/vertical",
            Some(json!({"enabled": true, "mode": "separate"})),
        )
        .await,
        200,
        "the separate mode",
    );
    assert_eq!(v["mode"], "separate");
    let st = status_until(addr, "made", |s| {
        s["vertical"]["running"] == true && s["vertical"]["switcher"]["program"].is_string()
    })
    .await;
    assert!(st["vertical"].get("problem").is_none(), "{st}");

    // Its own buses.
    let v = ok(
        &call(
            addr,
            "POST",
            "/vertical/preview",
            Some(json!({"scene": s2})),
        )
        .await,
        200,
        "vertical preview",
    );
    assert_eq!(v["switcher"]["preview"], s2.as_str());
    let v = ok(
        &call(
            addr,
            "POST",
            "/vertical/program",
            Some(json!({"scene": s1})),
        )
        .await,
        200,
        "vertical program",
    );
    assert_eq!(v["switcher"]["program"], s1.as_str());
    let v = ok(&call(addr, "POST", "/vertical/cut", None).await, 200, "cut");
    assert_eq!(v["switcher"]["program"], s2.as_str());
    assert_eq!(v["switcher"]["preview"], s1.as_str());
    // The program's buses stay where they were.
    let main = get_json(addr, "/api/v1/transept").await["switcher"].clone();
    assert_ne!(main["program"], json!(null));
    let r = call(
        addr,
        "POST",
        "/vertical/preview",
        Some(json!({"scene": "00000000-0000-4000-8000-000000000000"})),
    )
    .await;
    assert_eq!(r.status, 404);

    // Its own transition, checked as the program's.
    let t = ok(
        &call(
            addr,
            "PUT",
            "/vertical/transition",
            Some(json!({"kind": "wipeLeft", "durationMs": 400})),
        )
        .await,
        200,
        "the vertical transition",
    );
    assert_eq!(t["kind"], "wipeLeft");
    let e = ok(
        &call(
            addr,
            "PUT",
            "/vertical/transition",
            Some(json!({"kind": "mix", "durationMs": 20})),
        )
        .await,
        400,
        "too short",
    );
    assert_eq!(err(&e, "field"), "durationMs");
    ok(
        &call(addr, "POST", "/vertical/take", None).await,
        200,
        "take",
    );
    status_until(addr, "taken", |s| {
        s["vertical"]["switcher"]["program"] == s1.as_str()
            && s["vertical"]["switcher"]["inTransition"] == false
    })
    .await;

    // A scene's framing by hand: its camera layer moved left.
    let layer = st["scenes"][0]["layers"][0]["id"].as_u64().unwrap();
    let s = ok(
        &call(
            addr,
            "PUT",
            &format!("/scenes/{s1}/vertical"),
            Some(json!({"layers": [{"layer": layer, "rect": [0, 0, 1, 1], "crop": [0.1, 0, 0.42, 1]}]})),
        )
        .await,
        200,
        "framing",
    );
    assert_eq!(s["vertical"][0]["crop"][0].as_f64().unwrap() as f32, 0.1);
    for (body, field) in [
        (
            json!({"layers": [{"layer": 99, "rect": [0, 0, 1, 1], "crop": [0, 0, 1, 1]}]}),
            "layers[0].layer",
        ),
        (
            json!({"layers": [{"layer": layer, "rect": [0, 0, 0, 1], "crop": [0, 0, 1, 1]}]}),
            "layers[0].rect",
        ),
        (
            json!({"layers": [{"layer": layer, "rect": [0, 0, 1, 1], "crop": [0.6, 0, 0.4, 1]}]}),
            "layers[0].crop",
        ),
    ] {
        let r = call(
            addr,
            "PUT",
            &format!("/scenes/{s2}/vertical"),
            Some(body.clone()),
        )
        .await;
        assert_eq!(
            err(&ok(&r, 400, &body.to_string()), "field"),
            field,
            "{body}"
        );
    }
    // Reset: back to the centre crop.
    let s = ok(
        &call(
            addr,
            "PUT",
            &format!("/scenes/{s2}/vertical"),
            Some(json!({})),
        )
        .await,
        200,
        "reset",
    );
    assert!(s.get("vertical").is_none(), "{s}");

    // A destination sending the vertical version keeps its mix.
    let d = ok(
        &http(
            addr,
            "POST",
            "/api/v1/transept/streams/destinations",
            &[],
            Some(json!({"name": "Shorts", "service": "custom", "url": "rtmp://127.0.0.1:1/live", "mix": "vertical"})),
        )
        .await,
        201,
        "a vertical destination",
    );
    assert_eq!(d["mix"], "vertical");
    let dest = id(&d);

    // Kept across a restart: the setting, transition, buses and framing.
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "made again", |s| {
        s["vertical"]["running"] == true && s["vertical"]["switcher"]["program"].is_string()
    })
    .await;
    assert_eq!(st["vertical"]["transition"]["kind"], "wipeLeft");
    assert_eq!(st["vertical"]["switcher"]["program"], s1.as_str());
    assert_eq!(st["scenes"][0]["vertical"][0]["layer"], layer);

    // A vertical program has no vertical version; a stream of it is refused meanwhile.
    ok(
        &call(
            addr,
            "PUT",
            "/format",
            Some(json!({"format": {"resolution": "1080x1920", "fps": "30"}})),
        )
        .await,
        200,
        "a vertical program",
    );
    let st = status_until(addr, "none for a vertical program", |s| {
        s["running"] == true && s["vertical"]["running"] == false
    })
    .await;
    assert_eq!(st["vertical"]["enabled"], true);
    assert!(
        st["vertical"]["problem"]
            .as_str()
            .is_some_and(|p| p.contains("vertical or square")),
        "{st}"
    );
    let r = http(
        addr,
        "POST",
        "/api/v1/transept/streams/live",
        &[],
        Some(json!({"destinations": [dest]})),
    )
    .await;
    let e = ok(&r, 409, "a vertical stream while it is off");
    assert!(
        err(&e, "message")
            .as_str()
            .unwrap()
            .contains("vertical version is off"),
        "{e}"
    );
    ok(
        &call(
            addr,
            "PUT",
            "/format",
            Some(json!({"format": {"resolution": "1920x1080", "fps": "30"}})),
        )
        .await,
        200,
        "landscape again",
    );
    status_until(addr, "made once more", |s| s["vertical"]["running"] == true).await;

    // Off: ended.
    ok(
        &call(addr, "PUT", "/vertical", Some(json!({"enabled": false}))).await,
        200,
        "off",
    );
    let st = status_until(addr, "ended", |s| s["vertical"]["running"] == false).await;
    assert!(st["vertical"].get("switcher").is_none(), "{st}");
    server.shutdown().await.unwrap();
}

/// Pairs a client with the server's pairing code; its key.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_switch_the_vertical_version_and_admins_set_it_up() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-vertical-roles");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..ServerConfig::new(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a_key, b) = (a.as_str(), Some(b.as_str()));
    let t = |p: &str| format!("/api/v1/transept{p}");
    for (path, body) in [
        ("", json!({"enabled": true})),
        ("/vertical", json!({"enabled": true, "mode": "separate"})),
    ] {
        ok(
            &call(addr, "PUT", &t(path), Some(a_key), Some(body)).await,
            200,
            "an admin sets it up",
        );
    }
    ok(
        &call(
            addr,
            "POST",
            &t("/cameras"),
            Some(a_key),
            Some(json!({"name": "Wide"})),
        )
        .await,
        201,
        "a camera",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let st = loop {
        let r = call(addr, "GET", &t(""), Some(a_key), None).await;
        let st = ok(&r, 200, "status");
        if st["vertical"]["running"] == true && st["scenes"][0]["id"].is_string() {
            break st;
        }
        assert!(Instant::now() < deadline, "made: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let scene = id(&st["scenes"][0]);
    let layer = st["scenes"][0]["layers"][0]["id"].as_u64().unwrap();

    operator_pcs(addr, Some(a_key)).await;
    for (method, path, body) in [
        (
            "POST",
            t("/vertical/preview"),
            Some(json!({"scene": scene})),
        ),
        ("POST", t("/vertical/cut"), None),
        ("POST", t("/vertical/take"), None),
        (
            "PUT",
            t("/vertical/transition"),
            Some(json!({"kind": "mix", "durationMs": 500})),
        ),
    ] {
        let r = call(addr, method, &path, b, body).await;
        ok(&r, 200, &format!("an operator {method} {path}"));
    }
    let framing =
        json!({"layers": [{"layer": layer, "rect": [0, 0, 1, 1], "crop": [0.2, 0, 0.5, 1]}]});
    for (method, path, body) in [
        ("PUT", t("/vertical"), json!({"enabled": false})),
        (
            "PUT",
            t("/vertical"),
            json!({"enabled": true, "mode": "follow"}),
        ),
        (
            "PUT",
            t(&format!("/scenes/{scene}/vertical")),
            framing.clone(),
        ),
    ] {
        let r = call(addr, method, &path, b, Some(body)).await;
        assert_eq!(r.status, 403, "an operator may not {method} {path}");
    }
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            &t(&format!("/scenes/{scene}/vertical")),
            Some(&admin),
            Some(framing),
        )
        .await,
        200,
        "an admin frames the scene",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    for action in [
        "transept.vertical",
        "transept.vertical.transition",
        "transept.scene.vertical",
    ] {
        assert!(text.contains(action), "{action}: {text}");
    }
    server.shutdown().await.unwrap();
}

/// A device name of its own across the test binary (devices are process-wide).
const VERTICAL_SINE: &str = "test-sine:740";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_vertical_recording_carries_the_stream_mix() {
    let fx = fixture("transept-vertical-sound");
    // Vesper's show sound (the stream mix's default source): a sine at −6 dBFS.
    let input = model::AudioInput {
        name: "Stream mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device {
            name: VERTICAL_SINE.into(),
        },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, &input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn it on",
    );
    ok(
        &call(addr, "POST", "/cameras", Some(json!({"name": "Wide"}))).await,
        201,
        "a camera",
    );
    ok(
        &call(addr, "PUT", "/vertical", Some(json!({"enabled": true}))).await,
        200,
        "the vertical version on",
    );
    status_until(addr, "made", |s| s["vertical"]["running"] == true).await;
    if get_json(addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        return;
    }
    let folder = fx.dir.join("transept-recordings");
    ok(
        &call(
            addr,
            "PUT",
            "/recording/settings",
            Some(json!({
                "folder": folder.display().to_string(),
                "name": "Vertical test",
                "minFreeGb": 0.0,
                "quality": "low",
                "vertical": true,
            })),
        )
        .await,
        200,
        "settings",
    );
    let st = ok(
        &call(addr, "POST", "/recording/start", None).await,
        200,
        "start",
    );
    assert!(st["recording"]["vertical"]["file"].is_string(), "{st}");
    tokio::time::sleep(Duration::from_secs(4)).await;
    ok(
        &call(addr, "POST", "/recording/stop", None).await,
        200,
        "stop",
    );
    let file: PathBuf = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(" - Vertical.mp4"))
        })
        .expect("the vertical recording");
    let mut r = idn_ffmpeg::media::AudioReader::open(
        &file,
        idn_ffmpeg::media::AudioReaderConfig::default(),
    )
    .expect("the vertical recording has a sound track");
    let mut sound = vec![0f32; 48_000 * 2];
    let n = r.read(48_000, &mut sound).expect("its sound reads");
    sound.truncate(n * 2);
    let peak = sound.iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(
        peak > 0.25 && peak < 0.9,
        "the stream mix's sine at −6 dBFS in the vertical recording, peak {peak}"
    );
    let hz = pitch(&sound, 2);
    assert!((hz - 740.0).abs() < 15.0, "the sine's pitch: {hz} Hz");
    server.shutdown().await.unwrap();
}

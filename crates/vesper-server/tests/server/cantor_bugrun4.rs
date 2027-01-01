//! Vesper Cantor, bug run 4 (IDN Beta63, lane U7) on the engine itself: with a synthetic sine
//! as Vesper's sound (desk channels 31/32), an FX return's send into an aux is heard there
//! and each metered bus has its loudness in its own `bus_lufs` place (others off); Transept's
//! stream strip shows the desk's channels; the new commands' bodies are checked (places,
//! `loudness` on the always-metered buses); a desk and snapshots saved before Beta63 take the
//! new settings as off. All on synthetic names.

use crate::common::*;
use protocol::cantor::{CANTOR_METERS_OFF, CantorMeterSection};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::RunningServer;

/// A device name of its own across the test binary (devices are process-wide).
const SINE: &str = "test-sine:620";

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn text(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).to_string()
}

async fn enable(addr: SocketAddr, on: bool) -> Value {
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": on})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", text(&r));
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
    let r = patch(addr, commands).await;
    assert_eq!(r.status, 200, "{what}: {}", text(&r));
    r.json()
}

async fn settings(addr: SocketAddr) -> Value {
    get_json(addr, "/api/v1/cantor").await["desk"]["settings"].clone()
}

/// The next meters frame's sections.
async fn frame(ws: &mut Socket) -> Vec<CantorMeterSection> {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            return protocol::cantor::decode_meters(&b)
                .expect("a meters frame")
                .1;
        }
    }
}

fn section<'a>(s: &'a [CantorMeterSection], name: &str) -> &'a CantorMeterSection {
    s.iter()
        .find(|x| x.name == name)
        .unwrap_or_else(|| panic!("no {name} section"))
}

/// A server with the sine `device` on an audio input: Vesper's sound, so the desk's pair "Vesper".
pub(crate) async fn server_with_sine(tag: &str, device: &str) -> (Fixture, RunningServer) {
    let fx = fixture(tag);
    let input = model::AudioInput {
        name: "Probe mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device {
            name: device.into(),
        },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, &input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
    let server = start_server(&fx, true, false).await;
    (fx, server)
}

/// Bus place `place`'s loudness in a `bus_lufs` section (`[M, S, I]`, tenths).
fn lufs_at(s: &CantorMeterSection, place: usize) -> [i16; 3] {
    [
        s.values[place * 3],
        s.values[place * 3 + 1],
        s.values[place * 3 + 2],
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_fx_return_is_heard_in_an_aux_and_metered_buses_have_their_loudness() {
    let (_fx, server) = server_with_sine("cantor-br4-sound", SINE).await;
    let addr = server.addr;
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let ch = protocol::CANTOR_VESPER_CHANNEL;

    // Vesper's pair into aux 3 (a channel send) and into FX 1; FX 1's return into aux 5 (its
    // `aux_sends`), which nothing else feeds; aux 3 and aux 5 metered, aux 4 not.
    patch_ok(
        addr,
        json!([
            {"cmd": "channel", "body": {"n": ch, "sends": [null, null, {"on": true, "level": 0.0}]}},
            {"cmd": "channel", "body": {"n": ch, "fx_sends": [{"on": true, "level": 0.0}]}},
            {"cmd": "bus", "body": {"bus": 3, "loudness": true, "fader": 0.0}},
            {"cmd": "bus", "body": {"bus": 5, "loudness": true, "fader": 0.0}},
            {"cmd": "fx", "body": {"fx": 1, "aux_sends": [null, null, null, null, {"on": true, "level": 0.0}]}},
        ]),
        "sends and loudness",
    )
    .await;

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
        .await
        .expect("the meters socket");
    // Within 10 s: main (place 0), the stream bus (41), aux 3 and aux 5 have a loudness; aux 4,
    // FX 1 and the headphones none (off: −1440 three times).
    let end = Instant::now() + Duration::from_secs(10);
    let lufs = loop {
        let s = frame(&mut ws).await;
        let l = section(&s, "bus_lufs").clone();
        assert_eq!((l.cols, l.values.len()), (3, 43 * 3));
        let heard = |p: usize| lufs_at(&l, p)[0] != CANTOR_METERS_OFF;
        if [0, 3, 5, 41].into_iter().all(heard) {
            break l;
        }
        assert!(
            Instant::now() < end,
            "places 0, 3, 5, 41 never metered: {:?}",
            [0, 3, 5, 41].map(|p| lufs_at(&l, p))
        );
    };
    for p in [4, 33, 42] {
        assert_eq!(
            lufs_at(&lufs, p),
            [CANTOR_METERS_OFF; 3],
            "place {p} is not metered"
        );
    }
    drop(ws);

    // Transept's stream strip shows the desk's channels (`desk:N`): Vesper's pair with the
    // sine, a silent channel at the bottom.
    crate::transept_sound::transept_on(addr).await;
    let mut c = Client::connect(addr, "").await;
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let m = tokio::time::timeout(Duration::from_secs(1), c.next_any())
            .await
            .unwrap_or(Value::Null);
        let level = |id: &str| {
            m["levels"]
                .as_array()
                .and_then(|a| a.iter().find(|l| l["id"] == id))
                .and_then(|l| l["peak"].as_f64())
        };
        if m["type"] == "transeptSoundLevels"
            && level(&format!("desk:{ch}")).is_some_and(|p| p > -20.0)
        {
            assert!(
                level("desk:1").is_some_and(|p| p < -40.0),
                "a silent channel: {m}"
            );
            break;
        }
        assert!(
            Instant::now() < end,
            "the desk's channels never on the strip"
        );
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_new_commands_bodies_are_checked() {
    let fx = fixture("cantor-br4-checks");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    let mut seventeen = vec![Value::Null; 16];
    seventeen.push(json!({"on": true, "level": -3.0}));
    for (what, cmd, why) in [
        (
            "17 places",
            json!({"cmd": "fx", "body": {"fx": 1, "aux_sends": seventeen}}),
            "aux_sends: 16 places",
        ),
        (
            "a level in words",
            json!({"cmd": "fx", "body": {"fx": 1, "aux_sends": [{"on": true, "level": "loud"}]}}),
            "",
        ),
        (
            "an object",
            json!({"cmd": "fx", "body": {"fx": 1, "aux_sends": {"a": 1}}}),
            "",
        ),
        (
            "FX 9",
            json!({"cmd": "fx", "body": {"fx": 9, "loudness": true}}),
            "",
        ),
        (
            "loudness in words",
            json!({"cmd": "bus", "body": {"bus": 3, "loudness": "yes"}}),
            "",
        ),
        (
            "main's loudness",
            json!({"cmd": "bus", "body": {"bus": "main", "loudness": false}}),
            "always metered",
        ),
        (
            "the stream bus's loudness",
            json!({"cmd": "bus", "body": {"bus": "stream", "loudness": false}}),
            "always metered",
        ),
    ] {
        let r = patch(addr, json!([cmd])).await;
        assert_eq!(r.status, 400, "{what}: {}", text(&r));
        assert!(text(&r).contains(why), "{what}: {}", text(&r));
    }
    // Levels out of range are kept within the desk's; the headphones and a matrix mix take
    // `loudness`.
    patch_ok(
        addr,
        json!([
            {"cmd": "fx", "body": {"fx": 1, "aux_sends": [{"on": true, "level": 50.0}, {"on": true, "level": -1000.0}]}},
            {"cmd": "bus", "body": {"bus": "headphones", "loudness": true}},
            {"cmd": "matrix", "body": {"matrix": 2, "loudness": true}},
        ]),
        "in range, and loudness",
    )
    .await;
    let s = settings(addr).await;
    let sends = &s["fx"][0]["aux_sends"];
    assert_eq!(sends.as_array().map(Vec::len), Some(16), "{sends}");
    assert_eq!(sends[0]["level"].as_f64(), Some(10.0), "{sends}");
    assert_eq!(sends[1]["level"].as_f64(), Some(-144.0), "{sends}");
    assert_eq!(s["monitor"]["loudness"], true, "{}", s["monitor"]);
    assert_eq!(s["matrix"][1]["loudness"], true);
    // An untouched send is off at 0 dB: the engine's default (the app brings it up at −10).
    assert_eq!(sends[2]["on"], false, "{sends}");
    assert_eq!(sends[2]["level"].as_f64(), Some(0.0), "{sends}");
    server.shutdown().await.unwrap();
}

/// Drops `keys` everywhere in `v`; how many.
fn strip_keys(v: &mut Value, keys: &[&str]) -> usize {
    match v {
        Value::Object(m) => {
            let mut n = keys.iter().filter(|k| m.remove(**k).is_some()).count();
            for x in m.values_mut() {
                n += strip_keys(x, keys);
            }
            n
        }
        Value::Array(a) => a.iter_mut().map(|x| strip_keys(x, keys)).sum(),
        _ => 0,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_desk_and_snapshots_from_before_beta63_take_the_new_settings_as_off() {
    let fx = fixture("cantor-br4-old");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    let send_on =
        json!({"cmd": "fx", "body": {"fx": 1, "aux_sends": [{"on": true, "level": -6.0}]}});
    let first = |s: &Value| s["fx"][0]["aux_sends"][0]["on"].clone();

    // A snapshot from before any send was set takes them off again, and loudness too; a recall
    // of the channels alone leaves the FX returns' sends.
    patch_ok(
        addr,
        json!([
            {"cmd": "snapshot_save", "body": {"name": "Before"}},
            send_on,
            {"cmd": "bus", "body": {"bus": 2, "loudness": true}},
            {"cmd": "snapshot_recall", "body": {"name": "Before", "fade_s": 0.0}},
        ]),
        "save, set, recall",
    )
    .await;
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let s = settings(addr).await;
        if first(&s) == false && s["aux"][1]["loudness"] != true {
            break;
        }
        assert!(
            Instant::now() < end,
            "the recall never took the sends off: {}",
            s["fx"][0]
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    patch_ok(
        addr,
        json!([
            send_on,
            {"cmd": "snapshot_recall", "body": {"name": "Before", "fade_s": 0.0, "scope": {"channels": true, "buses": false, "outputs": false}}},
        ]),
        "a channels-only recall",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(first(&settings(addr).await), true, "the FX sends stay");

    // An old desk: its files without the Beta63 settings.
    patch_ok(
        addr,
        json!([{"cmd": "snapshot_save", "body": {"name": "Old"}}]),
        "save",
    )
    .await;
    enable(addr, false).await;
    let dir = fx.dir.join("machine").join("cantor");
    let mut stripped = 0;
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json")
            && let Ok(mut v) = serde_json::from_slice::<Value>(&std::fs::read(&p).unwrap())
        {
            stripped += strip_keys(&mut v, &["aux_sends", "loudness"]);
            std::fs::write(&p, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        }
    }
    assert!(stripped > 0, "the desk's files had the new settings");
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let s = settings(addr).await;
    let sends = s["fx"][0]["aux_sends"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(sends.len(), 16, "{}", s["fx"][0]);
    assert!(sends.iter().all(|x| x["on"] == false), "{sends:?}");
    assert_ne!(s["aux"][1]["loudness"], true);
    // An old snapshot recalled later turns the sends off.
    patch_ok(
        addr,
        json!([
            {"cmd": "fx", "body": {"fx": 1, "aux_sends": [null, {"on": true, "level": -3.0}]}},
            {"cmd": "snapshot_recall", "body": {"name": "Old", "fade_s": 0.0}},
        ]),
        "set, recall the old snapshot",
    )
    .await;
    let end = Instant::now() + Duration::from_secs(10);
    while settings(addr).await["fx"][0]["aux_sends"][1]["on"] != false {
        assert!(
            Instant::now() < end,
            "the old snapshot never took the send off"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    server.shutdown().await.unwrap();
}

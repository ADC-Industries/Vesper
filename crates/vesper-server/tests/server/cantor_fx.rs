//! Vesper Cantor's effects (lane U4): a new desk's FX buses as the plan has them (FX 1 "Vocal
//! reverb", 2 "Delay", 3 "Chorus", 4 "Room reverb", 5–8 off), kept as the engineer changes
//! them across a restart; an FX bus's effect changed by its `fx` command;
//! a channel's FX send with its tap point; and a plugin's parameters asked for on an FX bus
//! (`plugin-params?fx=K`). Lane U7 (IDN Beta63): an FX return's sends into the aux buses and
//! loudness per bus, kept and recalled by a snapshot, and the meters socket's `bus_lufs`
//! (43 places, main's and the stream bus's among them). All on synthetic names.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;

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
            "/api/v1/cantor",
            &[],
            Some(json!({"enabled": on})),
        )
        .await,
        200,
        "the setting",
    )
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

/// FX bus `k`'s (from 1) settings in a `CantorState`.
fn fx_bus(st: &Value, k: usize) -> &Value {
    &st["desk"]["settings"]["fx"][k - 1]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_desk_has_the_plans_effects_and_they_change_and_stay() {
    let fx = fixture("cantor-fx");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let want = [
        (1, "Vocal reverb", "reverb"),
        (2, "Delay", "delay"),
        (3, "Chorus", "chorus"),
        (4, "Room reverb", "reverb"),
    ];
    for (k, name, kind) in want {
        let b = fx_bus(&st, k);
        assert_eq!(b["name"], name, "FX {k}: {b}");
        assert_eq!(b["effect"]["kind"], kind, "FX {k}: {b}");
    }
    let room = &fx_bus(&st, 4)["effect"];
    assert!(
        room["size"].as_f64().is_some_and(|s| s < 0.5),
        "FX 4 is a short room: {room}"
    );
    for k in 5..=8 {
        let b = fx_bus(&st, k);
        assert_eq!(b["effect"]["kind"], "none", "FX {k} is off: {b}");
    }

    // The engineer changes them: FX 2 a ping-pong delay, FX 4 renamed, FX 5 a chorus.
    let st = ok(
        &patch(
            addr,
            json!([
                {"cmd": "fx", "body": {"fx": 2, "effect": {"time": 375.0, "feedback": 0.4, "pingpong": true}}},
                {"cmd": "fx", "body": {"fx": 4, "name": "Short room"}},
                {"cmd": "fx", "body": {"fx": 5, "effect": {"kind": "chorus", "rate": 0.8, "depth": 3.0}}},
                {"cmd": "channel", "body": {"n": 5, "fx_sends": [null, {"on": true, "level": -12.0, "tap": "pre_fader"}]}},
            ]),
        )
        .await,
        200,
        "effects and a send",
    );
    let delay = &fx_bus(&st, 2)["effect"];
    assert_eq!(delay["kind"], "delay", "{delay}");
    assert_eq!(delay["pingpong"], true, "{delay}");
    assert_eq!(delay["time"].as_f64(), Some(375.0), "{delay}");
    assert_eq!(fx_bus(&st, 5)["effect"]["kind"], "chorus");
    let send = &st["desk"]["settings"]["channels"][4]["fx_sends"][1];
    assert_eq!(send["on"], true, "{send}");
    assert_eq!(send["level"].as_f64(), Some(-12.0), "{send}");
    assert_eq!(send["tap"], "pre_fader", "{send}");

    // A plugin's parameters on an FX bus: the route takes `fx=K` (no plugin there: the
    // engine says so, not the route), and refuses two strips at once.
    let r = http(
        addr,
        "GET",
        "/api/v1/cantor/plugin-params?fx=1&index=0",
        &[],
        None,
    )
    .await;
    assert_ne!(r.status, 200, "no plugin on FX 1");
    assert!(
        !String::from_utf8_lossy(&r.body).contains("one of them"),
        "the route took fx=1: {}",
        String::from_utf8_lossy(&r.body)
    );
    let r = http(
        addr,
        "GET",
        "/api/v1/cantor/plugin-params?fx=1&channel=2&index=0",
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // Kept across a restart; Vesper's names don't come back over the engineer's.
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut st = get_json(server.addr, "/api/v1/cantor").await;
    while st["status"]["running"] != true {
        assert!(
            std::time::Instant::now() < deadline,
            "the desk runs again: {st}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        st = get_json(server.addr, "/api/v1/cantor").await;
    }
    assert_eq!(fx_bus(&st, 4)["name"], "Short room", "{}", fx_bus(&st, 4));
    assert_eq!(fx_bus(&st, 2)["effect"]["pingpong"], true);
    assert_eq!(fx_bus(&st, 5)["effect"]["kind"], "chorus");
    server.shutdown().await.unwrap();
}

/// Polls `GET /cantor` until `pred` holds (20 s).
async fn cantor_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        if pred(&st) {
            return st;
        }
        assert!(std::time::Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn fx_returns_go_into_auxes_and_any_bus_is_metered() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let fx = fixture("cantor-fx-sends");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");

    // FX 1 into aux 1 at −6 dB and aux 3 at −10 dB; aux 3 and FX 2 metered.
    let st = ok(
        &patch(
            addr,
            json!([
                {"cmd": "fx", "body": {"fx": 1, "aux_sends": [{"on": true, "level": -6.0}, null, {"on": true, "level": -10.0}]}},
                {"cmd": "bus", "body": {"bus": 3, "loudness": true}},
                {"cmd": "fx", "body": {"fx": 2, "loudness": true}},
            ]),
        )
        .await,
        200,
        "sends into the auxes and loudness",
    );
    let sends = &fx_bus(&st, 1)["aux_sends"];
    assert_eq!(sends[0]["on"], true, "{sends}");
    assert_eq!(sends[0]["level"].as_f64(), Some(-6.0), "{sends}");
    assert_eq!(sends[1]["on"], false, "aux 2 untouched: {sends}");
    assert_eq!(sends[2]["level"].as_f64(), Some(-10.0), "{sends}");
    assert_eq!(st["desk"]["settings"]["aux"][2]["loudness"], true, "{st}");
    assert_eq!(fx_bus(&st, 2)["loudness"], true);
    assert_ne!(
        st["desk"]["settings"]["aux"][3]["loudness"], true,
        "off until asked for"
    );

    // A snapshot carries both, as the other bus settings.
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "snapshot_save", "body": {"name": "Sends"}},
                {"cmd": "fx", "body": {"fx": 1, "aux_sends": [{"on": false}]}},
                {"cmd": "bus", "body": {"bus": 3, "loudness": false}},
            ]),
        )
        .await,
        200,
        "save, then change",
    );
    ok(
        &patch(
            addr,
            json!([{"cmd": "snapshot_recall", "body": {"name": "Sends", "fade_s": 0.0}}]),
        )
        .await,
        200,
        "recall",
    );
    let st = cantor_until(addr, "the snapshot's sends and loudness back", |s| {
        fx_bus(s, 1)["aux_sends"][0]["on"] == true
            && s["desk"]["settings"]["aux"][2]["loudness"] == true
    })
    .await;
    assert_eq!(
        fx_bus(&st, 1)["aux_sends"][2]["level"].as_f64(),
        Some(-10.0)
    );

    // The loudness reset is an operator's command the engine takes.
    ok(
        &patch(addr, json!([{"cmd": "loudness_reset", "body": {}}])).await,
        200,
        "loudness reset",
    );

    // The meters: one `bus_lufs` section, three values for each of the 43 bus places; no
    // sections of the main mix's and the stream bus's own.
    let (mut meters, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/meters"))
            .await
            .expect("the meters socket");
    let sections = loop {
        let m = tokio::time::timeout(std::time::Duration::from_secs(5), meters.next())
            .await
            .expect("a meters frame within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Binary(b) = m {
            break protocol::cantor::decode_meters(&b)
                .expect("a meters frame")
                .1;
        }
    };
    let names: Vec<&str> = sections.iter().map(|x| x.name.as_str()).collect();
    let lufs = sections
        .iter()
        .find(|x| x.name == "bus_lufs")
        .unwrap_or_else(|| panic!("no bus_lufs in {names:?}"));
    assert_eq!(lufs.cols, 3, "{names:?}");
    assert_eq!(lufs.values.len(), 43 * 3, "{names:?}");
    assert!(
        !names.contains(&"lufs") && !names.contains(&"stream_lufs"),
        "{names:?}"
    );
    for want in ["ch", "out", "late", "bus_late", "bus_gr"] {
        assert!(names.contains(&want), "{want} in {names:?}");
    }
    drop(meters);
    server.shutdown().await.unwrap();
}

/// A strip's entry in the desk's `strips`.
fn strip<'a>(st: &'a Value, kind: &str, index: u64) -> &'a Value {
    st["desk"]["strips"]
        .as_array()
        .and_then(|l| l.iter().find(|s| s["kind"] == kind && s["index"] == index))
        .unwrap_or(&Value::Null)
}

/// Low-delay noise suppression learns the room on a channel and on the stream bus, an operator's
/// command: the strips say so, and what was learned is kept with the settings until forgotten.
/// A channel without sound learns nothing, and its listening can be stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_strip_learns_its_room_for_low_delay_noise_suppression() {
    let (_fx, server) =
        crate::cantor_bugrun4::server_with_sine("cantor-noise", "test-sine:330").await;
    let addr = server.addr;
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let vesper = protocol::CANTOR_VESPER_CHANNEL as u64;
    for (kind, index, on, at, sound) in [
        (
            "channel",
            3,
            ("channel", json!({"n": 3})),
            json!({"channel": 3}),
            false,
        ),
        (
            "channel",
            vesper,
            ("channel", json!({"n": vesper})),
            json!({"channel": vesper}),
            true,
        ),
        (
            "stream",
            1,
            ("bus", json!({"bus": "stream"})),
            json!({"bus": "stream"}),
            true,
        ),
    ] {
        let learn = |step: &str| {
            let mut b = at.clone();
            b["step"] = json!(step);
            json!([{"cmd": "denoise_learn", "body": b}])
        };
        let mut body = on.1.clone();
        body["denoise"] = json!(true);
        body["denoise_kind"] = json!("low_delay");
        ok(
            &patch(addr, json!([{"cmd": on.0, "body": body}])).await,
            200,
            "low delay on",
        );
        let st = cantor_until(addr, "a strip not learned", |s| {
            strip(s, kind, index)["learned"] == false
        })
        .await;
        assert_eq!(strip(&st, kind, index)["learning"], false, "{kind}");
        ok(&patch(addr, learn("start")).await, 200, "start");
        cantor_until(addr, "learning", |s| {
            strip(s, kind, index)["learning"] == true
        })
        .await;
        if !sound {
            // Nothing to learn from: refused, still listening, until it is told to give up.
            ok(&patch(addr, learn("stop")).await, 400, "stop in silence");
            ok(&patch(addr, learn("clear")).await, 200, "give up");
            cantor_until(addr, "not listening", |s| {
                let x = strip(s, kind, index);
                x["learning"] == false && x["learned"] == false
            })
            .await;
            continue;
        }
        // The engine wants half a second of sound; a busy machine may take longer to hear it.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
            let r = patch(addr, learn("stop")).await;
            if r.status == 200 {
                break;
            }
            assert!(
                std::time::Instant::now() < end,
                "{kind} never learned: {}",
                String::from_utf8_lossy(&r.body)
            );
        }
        cantor_until(addr, "learned", |s| {
            let x = strip(s, kind, index);
            x["learned"] == true && x["learning"] == false
        })
        .await;
        ok(&patch(addr, learn("clear")).await, 200, "clear");
        cantor_until(addr, "forgotten", |s| {
            strip(s, kind, index)["learned"] == false
        })
        .await;
    }
    server.shutdown().await.unwrap();
}

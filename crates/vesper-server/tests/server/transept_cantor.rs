//! Vesper Transept on Cantor's desk: while Cantor runs, the stream's sound is the desk's
//! stream bus and Transept's stream mix strip moves it (`streamMix.cantor`); when Cantor stops,
//! Transept's own mix is back at once. Vesper's show sound (a synthetic sine on an audio input)
//! reaches the desk as its "Vesper" pair; Transept's own master is muted throughout, so a
//! recording with the sine in it carries the desk's mix, and a silent one Transept's own.

use crate::audio::pitch;
use crate::common::*;
use crate::transept_sound::{call, ok, record, sound_of, transept_on};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// A device name of its own across the test binary (devices are process-wide).
const SINE: &str = "test-sine:740";

/// `GET /api/v1/transept/sound` until `pred` holds (within 20 s).
pub(crate) async fn mix_until(
    addr: SocketAddr,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let m = get_json(addr, "/api/v1/transept/sound").await;
        if pred(&m) {
            return m;
        }
        assert!(Instant::now() < end, "{what}: never ({m})");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The desk's stream bus in its state (its settings at the top or one level down).
fn stream_bus(desk: &Value) -> Value {
    let is = |v: &Value| v["channels"].is_array() && v["stream"].is_object();
    let settings = if is(desk) {
        desk
    } else {
        desk.as_object()
            .and_then(|m| m.values().find(|v| is(v)))
            .unwrap_or(&Value::Null)
    };
    settings["stream"].clone()
}

/// The desk's output patch (the stream bus is put on it as Transept takes it: within 5 s).
async fn output_patch(addr: SocketAddr) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        let desk = &st["desk"];
        let is = |v: &Value| v["channels"].is_array() && v["outputs"].is_array();
        let settings = if is(desk) {
            desk.clone()
        } else {
            desk.as_object()
                .and_then(|m| m.values().find(|v| is(v)).cloned())
                .unwrap_or(Value::Null)
        };
        let outs: Vec<String> = settings["outputs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|v| v.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        if outs.iter().any(|o| o == "bus:84") || Instant::now() > end {
            return outs;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// An audio input of Vesper's that hears the sine device `name`, always on.
pub(crate) fn sine_input(fx: &Fixture, name: &str) {
    let input = model::AudioInput {
        name: "Stream mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device { name: name.into() },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, &input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
}

async fn cantor(addr: SocketAddr, on: bool) {
    ok(
        &call(addr, "PUT", "/api/v1/cantor", Some(json!({"enabled": on}))).await,
        200,
        "Cantor's setting",
    );
}

async fn level(addr: SocketAddr, id: Option<&str>, body: Value) -> Resp {
    let path = match id {
        Some(id) => format!("/api/v1/transept/sound/sources/{id}"),
        None => "/api/v1/transept/sound/master".into(),
    };
    call(addr, "PATCH", &path, Some(body)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stream_is_mixed_in_cantor_while_it_runs() {
    let fx = fixture("transept-cantor");
    sine_input(&fx, SINE);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    transept_on(addr).await;

    // Transept's own mix, its master muted: no Cantor in the status.
    let m = ok(
        &level(addr, None, json!({"muted": true})).await,
        200,
        "own master muted",
    );
    assert!(m.get("cantor").is_none(), "{m}");

    // Cantor on: the strip shows the desk (Vesper's pair once, by channel 31) and its stream bus.
    cantor(addr, true).await;
    let m = mix_until(addr, "mixed in Cantor", |m| m["cantor"].is_object()).await;
    let c = &m["cantor"];
    let vesper = c["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ch| ch["name"] == "Vesper")
        .unwrap_or_else(|| panic!("Vesper's pair on the strip: {c}"));
    assert_eq!(vesper["id"], "desk:31", "{c}");
    assert_eq!(c["verticalBus"], "stream", "{c}");
    assert_eq!(m["masterMuted"], true, "the kept own mix is untouched: {m}");
    // The stream bus and the headphone bus (the engineer's PC) are on different desk outputs.
    let outputs = output_patch(addr).await;
    let (hl, hr) = vesper_server::cantor::monitor::monitor_sources();
    let [sl, sr] = vesper_server::cantor::stream::bus_pair("stream").unwrap();
    let at = |l: &str| outputs.iter().position(|o| o == l);
    let (h, s) = ([at(&hl), at(&hr)], [at(&sl), at(&sr)]);
    assert!(
        h.iter().chain(&s).all(Option::is_some),
        "both on the patch: {outputs:?}"
    );
    assert!(h.iter().all(|o| !s.contains(o)), "{outputs:?}");
    // The pair is up on the desk (its fader and the stream bus at 0 dB, unmuted).
    ok(
        &call(
            addr,
            "PATCH",
            "/api/v1/cantor",
            Some(json!({"commands": [
                {"cmd": "channel", "body": {"n": 31, "fader": 0.0, "mute": false}}
            ]})),
        )
        .await,
        200,
        "Vesper's pair up",
    );
    let m = ok(
        &level(addr, None, json!({"levelDb": 0.0, "muted": false})).await,
        200,
        "the stream bus at 0 dB",
    );
    assert_eq!(m["cantor"]["masterMuted"], false, "{m}");
    assert_eq!(
        m["masterMuted"], true,
        "Transept's own master stays muted: {m}"
    );

    // The strip's moves are the desk's: a send's level, the floor (off on the desk), a solo
    // refused, a source that isn't the desk's unknown.
    let m = ok(
        &level(addr, Some("desk:31"), json!({"levelDb": -6.0})).await,
        200,
        "a send",
    );
    let ch = m["cantor"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ch| ch["id"] == "desk:31")
        .cloned()
        .unwrap();
    assert_eq!(ch["levelDb"], -6.0, "{ch}");
    ok(
        &level(addr, Some("desk:31"), json!({"levelDb": -60.0})).await,
        200,
        "a send at the floor",
    );
    let m = ok(
        &level(addr, Some("desk:31"), json!({"levelDb": 0.0})).await,
        200,
        "the send back at 0 dB",
    );
    assert!(m["cantor"].is_object(), "{m}");
    assert_eq!(
        level(addr, Some("desk:31"), json!({"solo": true}))
            .await
            .status,
        409
    );
    assert_eq!(
        level(addr, Some("vesper"), json!({"levelDb": 0.0}))
            .await
            .status,
        404
    );
    // The vertical version's desk bus (admins): a desk bus, kept; anything else refused.
    let m = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/transept/sound/cantor-vertical-bus",
            Some(json!({"bus": "matrix:2"})),
        )
        .await,
        200,
        "the vertical version's bus",
    );
    assert_eq!(m["cantorVerticalBus"], "matrix:2", "{m}");
    assert_eq!(
        call(
            addr,
            "PUT",
            "/api/v1/transept/sound/cantor-vertical-bus",
            Some(json!({"bus": "stream"})),
        )
        .await
        .status,
        400
    );
    // The limiter on the engine's own outputs (admins): off until turned on, taken by the
    // running engine and kept; a ceiling out of range refused.
    let mix = get_json(addr, "/api/v1/transept/sound").await;
    assert_eq!(
        mix["outputLimiter"],
        json!({"on": false, "ceilingDb": -1.0})
    );
    let limiter = async |ceiling: f64| {
        let body = json!({"on": true, "ceilingDb": ceiling});
        call(
            addr,
            "PUT",
            "/api/v1/transept/sound/output-limiter",
            Some(body),
        )
        .await
    };
    let m = ok(&limiter(-3.0).await, 200, "the output limiter");
    assert_eq!(m["outputLimiter"], json!({"on": true, "ceilingDb": -3.0}));
    assert_eq!(limiter(2.0).await.status, 400);
    let mix = get_json(addr, "/api/v1/transept/sound").await;
    assert_eq!(mix["outputLimiter"]["ceilingDb"], -3.0, "{mix}");

    if get_json(addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED (the recordings): no H.264 encoder on this machine");
        return;
    }
    let folder = fx.dir.join("transept-recordings");
    // Mixed in Cantor: the recording carries the desk's stream bus (the sine), though
    // Transept's own master is muted.
    let file = record(addr, &folder, "Cantor", 3).await;
    let (sound, peak) = sound_of(&file);
    assert!(
        peak > 0.1,
        "the desk's stream bus in the recording, peak {peak} ({})",
        file.display()
    );
    let hz = pitch(&sound, 2);
    assert!((hz - 740.0).abs() < 15.0, "the sine's pitch: {hz} Hz");

    // The stream bus muted from Transept's strip: the desk's stream is silent.
    ok(
        &level(addr, None, json!({"muted": true})).await,
        200,
        "the stream bus muted",
    );
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(
        stream_bus(&st["desk"])["mute"],
        true,
        "the desk's stream bus muted: {}",
        st["desk"]
    );
    let file = record(addr, &folder, "Desk muted", 3).await;
    let (_, peak) = sound_of(&file);
    assert!(peak < 0.01, "a muted stream bus is silent, peak {peak}");
    ok(
        &level(addr, None, json!({"muted": false})).await,
        200,
        "the stream bus back",
    );

    // Cantor off: Transept's own mix again (its master muted: silent), with no restart.
    cantor(addr, false).await;
    mix_until(addr, "Transept's own mix", |m| m.get("cantor").is_none()).await;
    let file = record(addr, &folder, "Off muted", 3).await;
    let (_, peak) = sound_of(&file);
    assert!(peak < 0.01, "Transept's own muted mix, peak {peak}");
    // Its master up: the sine again, through Transept's own mix.
    ok(
        &level(addr, None, json!({"muted": false})).await,
        200,
        "own master up",
    );
    let file = record(addr, &folder, "Unmuted", 3).await;
    let (sound, peak) = sound_of(&file);
    assert!(peak > 0.1, "Transept's own mix, peak {peak}");
    let hz = pitch(&sound, 2);
    assert!((hz - 740.0).abs() < 15.0, "the sine's pitch: {hz} Hz");

    // And Cantor on again: mixed in Cantor once more.
    cantor(addr, true).await;
    mix_until(addr, "mixed in Cantor again", |m| m["cantor"].is_object()).await;
}

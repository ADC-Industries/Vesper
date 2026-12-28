//! Audio inputs through the real server, with a synthetic capture device (`test-sine:<Hz>`, a
//! sine at −6 dBFS in real time) on the null audio output: the REST documents and the device
//! list, the device's state and meter, on / off / level from the `audioInput` command, macro
//! and slide actions (delays, what cancels them), the clears that turn inputs off and those
//! that don't (inputs in mode On are skipped by clears), the inputs' fader, the latency from turning one on to hearing it, and a device
//! unplugged and plugged back in.

use crate::audio::{frequency, record};
use crate::common::*;
use model::{
    ActionKind, AudioInputId, ClearGroup, ClearLayer, ClearTarget, Link, Macro, SlideAction,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A device name of its own for each test, across the whole test binary (other modules too):
/// unplugging and the one-open-at-a-time rule are per name and process-wide.
const SINE: &str = "test-sine:440";

fn input_action(id: AudioInputId, on: Option<bool>, level_db: Option<f64>) -> SlideAction {
    SlideAction::new(ActionKind::AudioInput {
        input: Link::to(id),
        on,
        level_db,
    })
}

fn input_state(s: &Value) -> &Value {
    &s["audio"]["inputs"][0]
}

/// The master bus's peak over 300 ms, dBFS (after the fade).
async fn bus_db(server: &vesper_server::RunningServer) -> f64 {
    tokio::time::sleep(Duration::from_millis(250)).await;
    server.display.sound.engine.levels()[0]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn audio_inputs_play_from_actions_until_turned_off_or_cleared() {
    let fx = fixture("audio-inputs");
    let id = AudioInputId::new();
    // A macro turns it on at −12 dB; another turns it off after 0.3 s.
    let on_quiet = Macro {
        name: "Mic on".into(),
        sort_key: "a".into(),
        actions: vec![input_action(id, Some(true), Some(-12.0))],
        ..Macro::default()
    };
    let mut late_off = input_action(id, Some(false), None);
    late_off.delay = 0.3;
    let off_later = Macro {
        name: "Mic off later".into(),
        sort_key: "b".into(),
        actions: vec![late_off],
        ..Macro::default()
    };
    for m in [&on_quiet, &off_later] {
        write_doc(&fx.dir, "portable", "macro", &m.id.0.to_string(), m);
    }
    let audio_clear = ClearGroup {
        name: "Sound off".into(),
        sort_key: "b".into(),
        targets: vec![ClearTarget {
            layer: ClearLayer::Audio,
            destination: None,
        }],
        ..ClearGroup::default()
    };
    write_doc(
        &fx.dir,
        "portable",
        "clearGroup",
        &audio_clear.id.0.to_string(),
        &audio_clear,
    );
    // The second song's first slide turns it on (at its own level).
    let mut song = fx.second.clone();
    song.sections[0].slides[0]
        .actions
        .push(input_action(id, Some(true), None));
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &song.id.0.to_string(),
        &song,
    );
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;

    // The machine's capture devices: the system default first.
    let devs = get_json(addr, "/api/v1/audio-input-devices").await;
    assert_eq!(devs[0]["name"], "default", "{devs}");

    // An input takes a capture device only.
    let r = http(
        addr,
        "POST",
        "/api/v1/audio-inputs",
        &[],
        Some(json!({"source": {"type": "idn", "sourceName": "HOST (Cam)"}})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    // Created (mono channel 1 on both sides), named by the server.
    let r = http(
        addr,
        "POST",
        "/api/v1/audio-inputs",
        &[],
        Some(json!({
            "id": id.0.to_string(),
            "source": {"type": "device", "name": SINE},
            "audio": {"channels": [{"source": 0, "dest": 0}, {"source": 0, "dest": 1}]},
        })),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let created = r.json();
    assert_eq!(created["name"], "Microphone 1");
    assert_eq!(created["source"]["name"], SINE);
    let list = get_json(addr, "/api/v1/audio-inputs").await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");

    // Its device runs (off: the bus stays silent), and its meter shows the sine.
    // (Meters are sent only when a level changes: a steady sine's comes once, maybe before the
    // state says running, so both are watched in one loop.)
    let t = Instant::now();
    let mut meter = None;
    while meter.is_none() || input_state(&a.state)["device"] != "running" {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "no input meter: {meter:?}"
        );
        let m = a.next_any().await;
        if m["type"] == "audioLevels"
            && let Some(l) = m["inputs"][0]["levels"][0].as_f64()
            && l > -10.0
        {
            meter = Some(l);
        }
        a.absorb(&m);
    }
    let l = meter.unwrap();
    assert!((l + 6.0).abs() <= 1.0, "{l} dB");
    assert_eq!(input_state(&a.state)["on"], false);
    assert_eq!(bus_db(&server).await, -60.0, "off: not in the mix");

    // On: heard on the bus, the sine at −6 dBFS; the time from the command to hearing it.
    let tap = server.display.sound.engine.tap();
    let sent = Instant::now();
    a.ok(json!({"type": "audioInput", "input": id.0.to_string(), "on": true}))
        .await;
    assert_eq!(input_state(&a.state)["on"], true);
    let heard = loop {
        let b = tap
            .recv_timeout(Duration::from_secs(2))
            .expect("bus blocks");
        if let Some(i) = b.data.iter().position(|v| v.abs() > 0.01) {
            break b.heard_at + Duration::from_secs_f64((i / b.channels) as f64 / 48_000.0);
        }
    };
    drop(tap);
    let latency = heard.saturating_duration_since(sent);
    println!("audio input: heard {latency:?} after the command (null output)");
    assert!(latency < Duration::from_millis(150), "{latency:?}");
    // Counted over every crossing: a gap in the sound (the capture held up on a busy machine
    // and the cushion run dry) reads low, as it should.
    let x = record(&server, Duration::from_millis(400));
    let f = frequency(&x[x.len() / 2..], 2);
    let silent = x[x.len() / 2..]
        .iter()
        .step_by(2)
        .filter(|v| v.abs() < 1e-4)
        .count();
    assert!(
        (f - 440.0).abs() < 2.0,
        "{f} Hz ({silent} silent of {} frames)",
        x.len() / 4
    );
    assert!((bus_db(&server).await + 6.0).abs() <= 1.0);

    // Level: −12 dB from now on.
    a.ok(json!({"type": "audioInput", "input": id.0.to_string(), "levelDb": -12}))
        .await;
    assert_eq!(input_state(&a.state)["levelDb"], -12.0);
    assert!((bus_db(&server).await + 18.0).abs() <= 1.0);
    // The inputs' fader: −10 dB more; muted: silent.
    a.ok(json!({"type": "setVolume", "target": "audioInputs", "db": -10}))
        .await;
    assert_eq!(a.state["audio"]["layers"]["audioInputs"]["db"], -10.0);
    assert!((bus_db(&server).await + 28.0).abs() <= 1.0);
    a.ok(json!({"type": "setMute", "target": "audioInputs", "muted": true}))
        .await;
    assert_eq!(bus_db(&server).await, -60.0);
    a.ok(json!({"type": "setMute", "target": "audioInputs", "muted": false}))
        .await;
    a.ok(json!({"type": "setVolume", "target": "audioInputs", "db": 0}))
        .await;

    // Off by command.
    a.ok(json!({"type": "audioInput", "input": id.0.to_string(), "on": false}))
        .await;
    assert_eq!(bus_db(&server).await, -60.0);

    // A macro's action: on at −12 dB; a delayed off runs after its delay.
    a.ok(json!({"type": "triggerMacro", "macro": on_quiet.id.0.to_string()}))
        .await;
    assert_eq!(input_state(&a.state)["on"], true);
    assert!((bus_db(&server).await + 18.0).abs() <= 1.0);
    a.ok(json!({"type": "triggerMacro", "macro": off_later.id.0.to_string()}))
        .await;
    assert_eq!(input_state(&a.state)["on"], true, "not before its delay");
    a.wait_state("the delayed off", |_, s| input_state(s)["on"] == false)
        .await;
    // Clear All cancels a delayed off (and turns the input off itself).
    a.ok(json!({"type": "triggerMacro", "macro": on_quiet.id.0.to_string()}))
        .await;
    a.ok(json!({"type": "triggerMacro", "macro": off_later.id.0.to_string()}))
        .await;
    a.ok(json!({"type": "clearAll"})).await;
    assert_eq!(input_state(&a.state)["on"], false, "Clear All turns it off");
    // Cleared: back at its document's level.
    assert_eq!(input_state(&a.state)["levelDb"], 0.0);
    a.ok(json!({"type": "audioInput", "input": id.0.to_string(), "on": true}))
        .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        input_state(&a.state)["on"],
        true,
        "the cancelled off never ran"
    );

    // A slide's action turns it on; the next slide (no action) and clearing the slide layer
    // leave it on; clearing the audio layer turns it off.
    a.ok(json!({"type": "audioInput", "input": id.0.to_string(), "on": false}))
        .await;
    let slide =
        |i: u32| json!({"type": "triggerSlide", "presentation": song.id.0.to_string(), "index": i});
    a.ok(slide(0)).await;
    assert_eq!(input_state(&a.state)["on"], true);
    a.ok(slide(1)).await;
    a.ok(json!({"type": "clearLayer", "layer": "slide"})).await;
    a.ok(json!({"type": "clearGroup", "id": fx.clear_slide.id.0.to_string()}))
        .await;
    assert_eq!(
        input_state(&a.state)["on"],
        true,
        "a slide clear leaves it on"
    );
    a.ok(json!({"type": "clearLayer", "layer": "audio"})).await;
    assert_eq!(
        input_state(&a.state)["on"],
        false,
        "the audio layer's clear"
    );
    // A clear group that clears the audio layer.
    a.ok(slide(0)).await;
    assert_eq!(input_state(&a.state)["on"], true);
    a.ok(json!({"type": "clearGroup", "id": audio_clear.id.0.to_string()}))
        .await;
    assert_eq!(input_state(&a.state)["on"], false, "an audio clear group");

    // Unknown inputs are refused by the command.
    let r = a
        .command(
            json!({"type": "audioInput", "input": AudioInputId::new().0.to_string(), "on": true}),
        )
        .await;
    assert_eq!(r["error"]["code"], "notFound", "{r}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unplugged_audio_input_comes_back() {
    let device = "test-sine:550";
    let fx = fixture("audio-input-unplug");
    let input = model::AudioInput {
        name: "Lectern".into(),
        sort_key: "a".into(),
        ..model::AudioInput::default()
    };
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device {
            name: device.into(),
        },
        ..model::AudioInputBinding::default()
    };
    // Loaded from the data folder at start.
    write_doc(
        &fx.dir,
        "portable",
        "audioInput",
        &input.id.0.to_string(),
        &input,
    );
    write_doc(
        &fx.dir,
        "machine",
        "audioInputBinding",
        &input.id.0.to_string(),
        &binding,
    );
    let server = start_server(&fx, true, false).await;
    let mut a = Client::connect(server.addr, "").await;
    a.wait_state("running", |_, s| input_state(s)["device"] == "running")
        .await;
    a.ok(json!({"type": "audioInput", "input": input.id.0.to_string(), "on": true}))
        .await;
    assert!((bus_db(&server).await + 6.0).abs() <= 1.0);

    // Unplugged: missing, with why, and silent; still on (nothing crashed).
    audio::capture::test_unplug(device, true);
    a.wait_state("missing", |_, s| input_state(s)["device"] == "missing")
        .await;
    assert!(
        input_state(&a.state)["detail"]
            .as_str()
            .is_some_and(|d| !d.is_empty()),
        "{}",
        a.state["audio"]
    );
    assert_eq!(input_state(&a.state)["on"], true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.display.sound.engine.levels()[0], -60.0);

    // Plugged back in: running again on its own, and heard.
    audio::capture::test_unplug(device, false);
    a.wait_state("back", |_, s| input_state(s)["device"] == "running")
        .await;
    assert!((bus_db(&server).await + 6.0).abs() <= 1.0);
    // A loaded test host can glitch one window (an underrun's gap skews the count): three tries.
    let mut f = 0.0;
    for _ in 0..3 {
        let x = record(&server, Duration::from_millis(300));
        f = frequency(&x[x.len() / 2..], 2);
        if (f - 550.0).abs() < 2.0 {
            break;
        }
    }
    assert!((f - 550.0).abs() < 2.0, "{f} Hz");

    // Deleted: its device closes and it leaves the state.
    let e = get_json(server.addr, "/api/v1/audio-inputs").await[0].clone();
    let rev = e["revision"].as_str().unwrap().to_string();
    let r = http(
        server.addr,
        "DELETE",
        &format!("/api/v1/audio-inputs/{}", input.id.0),
        &[("If-Match", &rev)],
        None,
    )
    .await;
    assert_eq!(r.status, 204, "{}", String::from_utf8_lossy(&r.body));
    a.wait_state("gone", |_, s| {
        s["audio"]["inputs"]
            .as_array()
            .is_some_and(|l| l.is_empty())
    })
    .await;
    assert_eq!(bus_db(&server).await, -60.0);
    server.shutdown().await.unwrap();
}

/// Writes an input bound to `device` into the data folder (loaded at start).
fn write_input(fx: &Fixture, input: &model::AudioInput, device: &str) {
    let binding = model::AudioInputBinding {
        input: input.id,
        source: model::InputSource::Device {
            name: device.into(),
        },
        ..model::AudioInputBinding::default()
    };
    let id = input.id.0.to_string();
    write_doc(&fx.dir, "portable", "audioInput", &id, input);
    write_doc(&fx.dir, "machine", "audioInputBinding", &id, &binding);
}

/// `PUT /audio-inputs/{id}` of the input as listed, changed by `edit`; the time it took.
async fn put_input(
    addr: std::net::SocketAddr,
    id: AudioInputId,
    edit: impl FnOnce(&mut Value),
) -> Duration {
    let list = get_json(addr, "/api/v1/audio-inputs").await;
    let mut e = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id.0.to_string())
        .expect("listed")
        .clone();
    let rev = e["revision"].as_str().unwrap().to_string();
    edit(&mut e);
    let t = Instant::now();
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/audio-inputs/{}", id.0),
        &[("If-Match", &rev)],
        Some(e),
    )
    .await;
    let took = t.elapsed();
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    took
}

fn input_by_id(s: &Value, id: AudioInputId) -> Value {
    s["audio"]["inputs"]
        .as_array()
        .and_then(|l| l.iter().find(|i| i["id"] == id.0.to_string()))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Mode On: an input starts with the server, and when created or changed to On, and clears
/// skip it; Off and the Auto modes (not supported yet, stored) turn nothing on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn audio_inputs_in_mode_on_start_by_themselves() {
    let fx = fixture("audio-input-mode");
    let always = model::AudioInput {
        name: "Stream mic".into(),
        sort_key: "a".into(),
        mode: model::AudioInputMode::On,
        ..model::AudioInput::default()
    };
    write_input(&fx, &always, "test-sine:770");
    // Mode Off: only actions and commands turn it on, and clears turn it off.
    let by_action = model::AudioInput {
        name: "Pulpit".into(),
        sort_key: "b".into(),
        mode: model::AudioInputMode::Off,
        ..model::AudioInput::default()
    };
    write_input(&fx, &by_action, "test-sine:772");
    let audio_clear = ClearGroup {
        name: "Sound off".into(),
        sort_key: "b".into(),
        targets: vec![ClearTarget {
            layer: ClearLayer::Audio,
            destination: None,
        }],
        ..ClearGroup::default()
    };
    write_doc(
        &fx.dir,
        "portable",
        "clearGroup",
        &audio_clear.id.0.to_string(),
        &audio_clear,
    );
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;
    assert_eq!(
        input_by_id(&a.state, always.id)["on"],
        true,
        "on at start: {}",
        a.state["audio"]
    );
    a.wait_state("running", |_, s| {
        input_by_id(s, always.id)["device"] == "running"
    })
    .await;
    assert!((bus_db(&server).await + 6.0).abs() <= 1.0, "heard");

    // Created Off: off; changed to On: on.
    let later = AudioInputId::new();
    let r = http(
        addr,
        "POST",
        "/api/v1/audio-inputs",
        &[],
        Some(json!({
            "id": later.0.to_string(),
            "name": "Lectern",
            "mode": "off",
            "source": {"type": "device", "name": "test-sine:771"},
        })),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    a.wait_state("listed", |_, s| !input_by_id(s, later).is_null())
        .await;
    assert_eq!(input_by_id(&a.state, later)["on"], false);
    put_input(addr, later, |e| e["mode"] = json!("on")).await;
    a.wait_state("changed to On", |_, s| input_by_id(s, later)["on"] == true)
        .await;
    // Created On: on.
    let third = AudioInputId::new();
    let r = http(
        addr,
        "POST",
        "/api/v1/audio-inputs",
        &[],
        Some(json!({"id": third.0.to_string(), "name": "Choir", "mode": "on"})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    a.wait_state("created On", |_, s| input_by_id(s, third)["on"] == true)
        .await;
    assert_eq!(input_by_id(&a.state, by_action.id)["on"], false);

    // Clears skip the inputs in mode On (at the level a command gave); an input in mode Off
    // that a command turned on stops.
    a.ok(json!({"type": "audioInput", "input": always.id.0.to_string(), "levelDb": -9.0}))
        .await;
    for clear in [
        json!({"type": "clearAll"}),
        json!({"type": "clearLayer", "layer": "audio"}),
        json!({"type": "clearGroup", "id": audio_clear.id.0.to_string()}),
    ] {
        a.ok(json!({"type": "audioInput", "input": by_action.id.0.to_string(), "on": true}))
            .await;
        assert_eq!(input_by_id(&a.state, by_action.id)["on"], true);
        a.ok(clear.clone()).await;
        assert_eq!(
            input_by_id(&a.state, by_action.id)["on"],
            false,
            "mode Off stops: {clear}"
        );
        for id in [always.id, later, third] {
            assert_eq!(
                input_by_id(&a.state, id)["on"],
                true,
                "mode On skipped: {clear}"
            );
        }
        assert_eq!(input_by_id(&a.state, always.id)["levelDb"], -9.0, "{clear}");
    }

    // Turned off by command, it stays off; changed to an Auto mode: stored, nothing turns on.
    a.ok(json!({"type": "audioInput", "input": always.id.0.to_string(), "on": false}))
        .await;
    put_input(addr, always.id, |e| e["mode"] = json!("autoOn")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(input_by_id(&a.state, always.id)["on"], false);
    let list = get_json(addr, "/api/v1/audio-inputs").await;
    let listed = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == always.id.0.to_string())
        .unwrap();
    assert_eq!(listed["mode"], "autoOn", "{list}");
    // Back to On: on again.
    put_input(addr, always.id, |e| e["mode"] = json!("on")).await;
    a.wait_state("On again", |_, s| input_by_id(s, always.id)["on"] == true)
        .await;
    server.shutdown().await.unwrap();
}

/// A device slow to close (an input moved to other channels opens it again) holds up
/// neither the change nor the commands after it; the device runs again once closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_device_close_does_not_block_the_show() {
    let device = "test-sine:880";
    let fx = fixture("audio-input-slow-close");
    let input = model::AudioInput {
        name: "Lectern".into(),
        sort_key: "a".into(),
        ..model::AudioInput::default()
    };
    write_input(&fx, &input, device);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let mut a = Client::connect(addr, "").await;
    a.wait_state("running", |_, s| input_state(s)["device"] == "running")
        .await;
    audio::capture::test_slow_close(device, Some(Duration::from_millis(1500)));

    // Three channels now: the device closes (slowly) and opens again.
    let took = put_input(addr, input.id, |e| {
        e["audio"] = json!({"channels": [{"source": 2, "dest": 0}]});
    })
    .await;
    assert!(
        took < Duration::from_millis(700),
        "the change took {took:?}"
    );
    let t = Instant::now();
    a.ok(json!({"type": "audioInput", "input": input.id.0.to_string(), "levelDb": -3}))
        .await;
    let took = t.elapsed();
    assert!(took < Duration::from_millis(500), "a command took {took:?}");
    assert_eq!(input_state(&a.state)["levelDb"], -3.0);
    assert_eq!(
        input_state(&a.state)["device"],
        "starting",
        "waits for the close"
    );
    // Opened once closed (never busy: it waited for the close).
    let t = Instant::now();
    a.wait_state("running again", |_, s| {
        assert_ne!(input_state(s)["device"], "missing", "{}", s["audio"]);
        input_state(s)["device"] == "running"
    })
    .await;
    assert!(
        t.elapsed() >= Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    audio::capture::test_slow_close(device, None);
    server.shutdown().await.unwrap();
}

//! Every field the Cantor app sends to the desk is one the desk has: IDN's engine refuses a
//! command with a field, or a setting in a merge patch, that it doesn't know. One body for each
//! kind of control in the app (`apps/cantor/src/lib`: `channel.ts`, `bus.ts`, `fx.ts`,
//! `live.ts`, `recordings.ts`, `routing.ts` and the windows), run against a desk.

use crate::common::*;
use serde_json::{Value, json};

/// An array patch setting element `i` (from 0) alone, as the app sends it.
fn at(i: usize, v: Value) -> Value {
    let mut out = vec![Value::Null; i];
    out.push(v);
    Value::Array(out)
}

fn bodies() -> Vec<(&'static str, Value)> {
    let mut l: Vec<(&'static str, Value)> = Vec::new();
    // The channel window and strip.
    for p in [
        json!({"name": "Lead", "color": "#c0392b"}),
        json!({"trim": 3.0, "polarity": true, "delay": 1.5}),
        json!({"hpf": 90, "lpf": 12000}),
        json!({"hpf_on": false}),
        json!({"lpf_on": false}),
        json!({"gate": {"on": true, "mode": "expander", "threshold": -45, "range": 30, "attack": 2,
                        "hold": 40, "release": 150, "ratio": 2, "key": 3, "key_hpf": 100, "key_lpf": 8000}}),
        json!({"eq_on": true}),
        json!({"eq": at(1, json!({"on": true, "shape": "peak", "freq": 800, "gain": 3, "q": 1.2}))}),
        json!({"comp": {"on": true, "threshold": -18, "ratio": 3, "attack": 8, "release": 90, "knee": 3,
                        "makeup": 2, "mix": 90, "detect": "rms", "auto_release": true, "key": 0, "key_hpf": 80}}),
        json!({"limiter": {"on": true, "ceiling": -6, "release": 60}}),
        json!({"deesser": {"on": true, "threshold": -20, "freq": 6000}}),
        json!({"denoise": true, "denoise_amount": 60}),
        json!({"denoise_kind": "low_delay"}),
        json!({"sends": at(1, json!({"on": true, "level": -12}))}),
        json!({"sends": at(1, json!({"tap": "pre_fader"}))}),
        json!({"sends": at(1, json!({"pan": 0.25}))}),
        json!({"stream": {"on": true, "level": -3, "tap": "post_fader"}}),
        json!({"fx_sends": at(0, json!({"on": true, "level": -10, "tap": "post_fader"}))}),
        json!({"pan": -0.2, "mute": true, "fader": -8.0}),
        json!({"solo": true}),
        json!({"main": true}),
        json!({"groups": at(0, json!(true))}),
        json!({"dca": at(2, json!(true))}),
        json!({"mute_groups": at(1, json!(true))}),
        json!({"automix": true, "automix_weight": 3}),
        json!({"iem": true}),
        json!({"safe": true}),
        json!({"shown": true}),
        json!({"source": 5}),
        json!({"link": true}),
    ] {
        let mut b = p;
        b["n"] = json!(5);
        l.push(("channel", b));
    }
    l.push(("send", json!({"n": 5, "bus": 2, "on": true, "level": -6})));
    // Every kind of bus.
    for (cmd, key, which) in [
        ("bus", "bus", json!("main")),
        ("bus", "bus", json!(2)),
        ("bus", "bus", json!("headphones")),
        ("group", "group", json!(1)),
        ("matrix", "matrix", json!(1)),
        ("fx", "fx", json!(1)),
    ] {
        for p in [
            json!({"name": "Bus", "color": "#1f7f7b"}),
            json!({"mute": true, "fader": -4.0}),
            json!({"eq_on": true, "eq": at(2, json!({"on": true, "shape": "peak", "freq": 2000, "gain": -2, "q": 1}))}),
            json!({"comp": {"on": true, "threshold": -12, "ratio": 2, "attack": 10, "release": 120, "knee": 2, "makeup": 1}}),
            json!({"limiter": {"on": true, "ceiling": -2, "release": 60}}),
            json!({"geq": {"on": true, "gains": at(4, json!(-3))}}),
            json!({"denoise": true, "denoise_kind": "low_delay", "denoise_amount": 80}),
        ] {
            let mut b = p;
            b[key] = which.clone();
            l.push((cmd, b));
        }
    }
    l.extend([
        ("bus", json!({"bus": 2, "loudness": true})),
        ("bus", json!({"bus": 2, "feedback": "notch"})),
        ("bus", json!({"bus": 2, "safe": true})),
        ("group", json!({"group": 1, "to_main": true})),
        (
            "matrix",
            json!({"matrix": 1, "sources": at(0, json!({"on": true, "level": -6}))}),
        ),
        ("fx", json!({"fx": 2, "to_main": false})),
        (
            "fx",
            json!({"fx": 2, "aux_sends": at(0, json!({"on": true, "level": -9}))}),
        ),
        ("fx", json!({"fx": 2, "effect": {"time": 250}})),
        (
            "fx",
            json!({"fx": 2, "effect": {"feedback": 30, "pingpong": true}}),
        ),
        ("fx", json!({"fx": 2, "effect": {"kind": "reverb"}})),
        (
            "fx",
            json!({"fx": 2, "effect": {"size": 0.4, "damping": 0.5, "predelay": 20}}),
        ),
        ("fx", json!({"fx": 3, "effect": {"rate": 0.8, "depth": 3}})),
        ("feedback_clear", json!({"bus": 2})),
        (
            "dca",
            json!({"dca": 1, "name": "Band", "color": "#2f7d6b", "fader": -2, "mute": false}),
        ),
        (
            "mute_group",
            json!({"group": 1, "name": "Band", "color": "#2f7d6b", "on": true}),
        ),
        ("clear_solo", json!({})),
        ("loudness_reset", json!({})),
        ("copy_channel", json!({"from": 5, "n": 7})),
        ("preset_save", json!({"name": "Speech", "n": 5})),
        ("preset_load", json!({"name": "Speech", "n": 7})),
        ("preset_delete", json!({"name": "Speech"})),
        ("channel_reset", json!({"n": 7})),
        ("talk", json!({"on": false})),
        ("talkback_channel", json!({"n": 30})),
        ("wedges", json!({"aux": [1, 2]})),
        // Config.
        ("desk", json!({"solo_afl": true})),
        ("desk", json!({"automix": true})),
        ("desk", json!({"net_wait": "auto"})),
        ("desk", json!({"net_wait": "ceiling", "net_wait_ms": 20})),
        ("output_limiter", json!({"on": true, "ceiling_db": -2})),
        ("desk", json!({"feedback": {"rise_db": 9}})),
        ("snapshot_save", json!({"name": "Sunday", "fade_s": 2.0})),
        ("snapshot_recall", json!({"name": "Sunday"})),
        (
            "recall_defaults",
            json!({"scope": {"channels": true, "buses": false, "outputs": false}, "fade_s": 1.0}),
        ),
        ("snapshot_recall", json!({"name": "Sunday"})),
        (
            "snapshot_recall",
            json!({"name": "Sunday", "fade_s": 0, "scope": {"channels": [1, 2]}}),
        ),
        ("snapshot_delete", json!({"name": "Sunday"})),
        (
            "output",
            json!({"out": 9, "source": "bus:0", "delay": 5.0}),
        ),
        ("endpoint_add", json!({"name": "Lobby", "outputs": [9, 10]})),
        ("iem_mix_add", json!({"id": "drums", "name": "Drums"})),
        (
            "iem_mix",
            json!({"id": "drums", "channels": {"5": {"level_db": -6.0, "mute": false, "pan": 0.1}}}),
        ),
        ("iem_mix", json!({"id": "drums", "master_db": -3})),
        ("iem_mix", json!({"id": "drums", "channels": {"5": null}})),
        ("iem_mix_delete", json!({"id": "drums"})),
        // Recordings.
        (
            "record_start",
            json!({"channels": [1, 2], "name": "Evening"}),
        ),
        ("record_stop", json!({})),
        ("starter", json!({"name": "Worship band"})),
    ]);
    l
}

/// Commands for what this machine may not have (a plugin, a stage box, a receiver): the desk may
/// refuse them for that, never for a field.
fn hardware() -> Vec<(&'static str, Value)> {
    vec![
        ("endpoint", json!({"id": "none", "name": "Foyer"})),
        ("endpoint", json!({"id": "none", "outputs": [9]})),
        ("endpoint_remove", json!({"id": "none"})),
        ("identify_input", json!({"input": 3})),
        ("identify_receiver", json!({"output": "none"})),
        (
            "identify_receiver",
            json!({"output": "none", "receiver": "HOST (Desk)"}),
        ),
        (
            "insert",
            json!({"channel": 5, "op": "add", "key": "clap:none", "name": "None"}),
        ),
        ("insert", json!({"fx": 1, "op": "remove", "index": 0})),
        (
            "insert",
            json!({"channel": 5, "op": "move", "index": 0, "to": 1}),
        ),
        (
            "insert",
            json!({"channel": 5, "op": "bypass", "index": 0, "on": true}),
        ),
        (
            "plugin_set",
            json!({"channel": 5, "index": 0, "param": 1, "value": 0.5}),
        ),
        ("preamp", json!({"n": 5, "gain_db": 20})),
        ("preamp", json!({"n": 5, "phantom": true})),
        (
            "route",
            json!({"receiver": "HOST (Desk)", "changes": [{"ch": 0, "tx": "HOST (Mic)", "tx_ch": 0}]}),
        ),
        (
            "route",
            json!({"receiver": "HOST (Desk)", "changes": [{"ch": 0}]}),
        ),
    ]
}

/// A refusal of the command's shape: a field, a setting or a value's type.
fn of_shape(message: &str) -> bool {
    [
        "no such field",
        "no such setting",
        "bad settings",
        "unknown field",
        "unknown variant",
        "invalid type",
        "missing field",
    ]
    .iter()
    .any(|t| message.contains(t))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_has_every_field_the_app_sends() {
    let fx = fixture("cantor-fields");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let send = |method: &'static str, body: Value| async move {
        http(addr, method, "/api/v1/cantor", &[], Some(body)).await
    };
    let r = send("PUT", json!({"enabled": true})).await;
    assert_eq!(r.json()["status"]["running"], true, "{}", r.json());

    let mut refused = Vec::new();
    for (cmd, body) in bodies() {
        let r = send("PATCH", json!({"commands": [{"cmd": cmd, "body": body}]})).await;
        if r.status != 200 {
            refused.push(format!(
                "{cmd} {body}: {} {}",
                r.status,
                String::from_utf8_lossy(&r.body)
            ));
        }
    }
    for (cmd, mut body) in hardware() {
        for extra in [false, true] {
            if extra {
                body["zzz"] = json!(1);
            }
            let r = send("PATCH", json!({"commands": [{"cmd": cmd, "body": body}]})).await;
            let text = String::from_utf8_lossy(&r.body).into_owned();
            if extra && !(r.status == 400 && text.contains("zzz")) {
                refused.push(format!(
                    "{cmd} {body}: a made-up field: {} {text}",
                    r.status
                ));
            }
            if !extra && r.status != 200 && of_shape(&text) {
                refused.push(format!("{cmd} {body}: {} {text}", r.status));
            }
        }
    }
    assert!(refused.is_empty(), "refused:\n{}", refused.join("\n"));

    // A field the desk doesn't have is refused and says which, a snapshot it doesn't have too.
    let r = send(
        "PATCH",
        json!({"commands": [{"cmd": "channel", "body": {"n": 1, "eq": [null, {"gian": 3}]}}]}),
    )
    .await;
    assert_eq!(r.status, 400);
    assert!(String::from_utf8_lossy(&r.body).contains("gian"));
    server.shutdown().await.unwrap();
}

//! Vesper Cantor, bug run 1's regressions: talk turned off when the talking PC's socket goes;
//! talk on/off over the talkback socket, in order; a talk to the stage alone never dimmed by a
//! room talk before it; concurrent changes of `cantor.json` all kept (and a fade racing Cantor
//! turned off never turning it back on); a refused command in a batch not dropping the rest;
//! fades only for the desk's snapshots; and an operator's `copy_channel` carrying processing,
//! never the routing or the recall safe. All on synthetic names.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(m) => m
            .get(key)
            .or_else(|| m.values().find_map(|x| find_key(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
        _ => None,
    }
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

async fn set_on(addr: SocketAddr, on: bool) -> Resp {
    http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": on})),
    )
    .await
}

/// `GET /api/v1/cantor` until `pred` holds (within 20 s).
async fn cantor_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The desk's talkback settings.
fn talkback(st: &Value) -> Value {
    find_key(&st["desk"], "talkback")
        .unwrap_or_else(|| panic!("the talkback settings: {}", st["desk"]))
        .clone()
}

async fn mic(addr: SocketAddr) -> Ws {
    tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
        .await
        .expect("the talkback socket")
        .0
}

/// The next text answer on the talkback socket (within 5 s).
async fn reply(ws: &mut Ws) -> Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("an answer within 5 s")
            .expect("the socket is open")
            .expect("a message");
        if let Message::Text(t) = m {
            return serde_json::from_str(t.as_str()).expect("a CantorTalkReply");
        }
    }
}

/// Items 1 and 2: talk goes over the talkback socket in order (a quick tap's on and off never
/// pass each other), refusals answered there; the talker gone, talk is off, whether it was
/// turned on over the socket or by `PATCH`.
#[tokio::test(flavor = "multi_thread")]
async fn talk_rides_the_talkback_socket_and_ends_with_it() {
    let fx = fixture("cantor-br1-talk");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);

    let mut ws = mic(addr).await;
    // Quick taps, sent without waiting: each answered, in order, and the last one wins.
    for _ in 0..20 {
        for on in [true, false] {
            let body = json!({"on": on, "wedges": true, "room": false});
            ws.send(Message::Text(body.to_string().into()))
                .await
                .unwrap();
        }
    }
    for i in 0..40 {
        assert_eq!(reply(&mut ws).await, json!({}), "answer {i}");
    }
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["on"], false, "{}", talkback(&st));

    // Refusals are answered on the socket, which stays open.
    ws.send(Message::Text(r#"{"on": true, "loud": 1}"#.into()))
        .await
        .unwrap();
    assert!(reply(&mut ws).await["error"].is_string());
    ws.send(Message::Text("not json".into())).await.unwrap();
    assert!(reply(&mut ws).await["error"].is_string());

    // On over the socket, then the PC drops off: talk is off.
    ws.send(Message::Text(
        json!({"on": true, "room": true, "dim_db": -20})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(reply(&mut ws).await, json!({}));
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["on"], true, "{}", talkback(&st));
    drop(ws);
    let st = cantor_until(addr, "talk off once the talker went", |s| {
        s["status"]["talker"] == false && talkback(s)["on"] == false
    })
    .await;
    assert_eq!(st["status"]["talker"], false);

    // On by PATCH (admins' tools), the talker gone: off too.
    let ws = mic(addr).await;
    cantor_until(addr, "the talker shows", |s| s["status"]["talker"] == true).await;
    let r = patch(
        addr,
        json!([{"cmd": "talk", "body": {"on": true, "wedges": true}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    drop(ws);
    cantor_until(addr, "talk off once the talker went (PATCH)", |s| {
        s["status"]["talker"] == false && talkback(s)["on"] == false
    })
    .await;
    server.shutdown().await.unwrap();
}

/// Item 4: a room talk's PA dim doesn't carry into a later talk to the wedges alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_talk_to_the_stage_never_dims_the_pa() {
    let fx = fixture("cantor-br1-dim");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    for cmds in [
        json!([{"cmd": "talk", "body": {"on": true, "wedges": false, "in_ears": false, "room": true, "dim_db": -10}}]),
        json!([{"cmd": "talk", "body": {"on": false}}]),
        json!([{"cmd": "talk", "body": {"on": true, "wedges": true, "in_ears": false, "room": false}}]),
    ] {
        let r = patch(addr, cmds).await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    }
    let tb = talkback(&get_json(addr, "/api/v1/cantor").await);
    assert_eq!(tb["main"], false, "{tb}");
    assert_eq!(tb["dim_main"].as_f64(), Some(0.0), "{tb}");
    server.shutdown().await.unwrap();
}

/// Item 3: changes of `cantor.json` at once are all kept (on disk too), none refused; a fade
/// racing Cantor turned off never turns it on again.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn concurrent_changes_of_the_kept_settings_are_all_kept() {
    let fx = fixture("cantor-br1-fades");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let saves: Vec<Value> = (0..40)
        .map(|i| json!({"cmd": "snapshot_save", "body": {"name": format!("S{i}")}}))
        .collect();
    let r = patch(addr, Value::Array(saves)).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));

    let tasks: Vec<_> = (0..40)
        .map(|i| {
            tokio::spawn(async move {
                let r = patch(
                    addr,
                    json!([{"cmd": "snapshot_fade", "body": {"name": format!("S{i}"), "fade_s": 1.5}}]),
                )
                .await;
                (r.status, String::from_utf8_lossy(&r.body).to_string())
            })
        })
        .collect();
    for t in tasks {
        let (status, body) = t.await.unwrap();
        assert_eq!(status, 200, "{body}");
    }
    let st = get_json(addr, "/api/v1/cantor").await;
    let kept = st["status"]["snapshotFades"]
        .as_object()
        .map_or(0, |m| m.len());
    assert_eq!(kept, 40, "{}", st["status"]);
    let file = || -> Value {
        serde_json::from_slice(&std::fs::read(fx.dir.join("machine/cantor.json")).unwrap()).unwrap()
    };
    let in_file = file()["snapshotFades"].as_object().map_or(0, |m| m.len());
    assert_eq!(in_file, 40, "{}", file());

    // Fades racing Cantor turned off: off stays off (in the file and the status).
    let fades: Vec<_> = (0..20)
        .map(|i| {
            tokio::spawn(async move {
                patch(
                    addr,
                    json!([{"cmd": "snapshot_fade", "body": {"name": format!("S{i}"), "fade_s": 2.5}}]),
                )
                .await
                .status
            })
        })
        .collect();
    let off = set_on(addr, false).await;
    assert_eq!(off.status, 200, "{}", String::from_utf8_lossy(&off.body));
    for t in fades {
        let s = t.await.unwrap();
        assert!([200, 409, 503].contains(&s), "a fade: {s}");
    }
    assert_eq!(file()["enabled"], false, "{}", file());
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(st["status"]["enabled"], false, "{}", st["status"]);
    let temps: Vec<_> = std::fs::read_dir(fx.dir.join("machine"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".tmp"))
        .collect();
    assert!(temps.is_empty(), "{temps:?}");
    server.shutdown().await.unwrap();
}

/// Items 5 and 7: a refused command is skipped and the rest of the batch still runs, each
/// refusal said; a fade for a name the desk doesn't keep is refused (and kept nowhere).
#[tokio::test(flavor = "multi_thread")]
async fn a_refused_command_never_drops_the_rest_of_its_batch() {
    let fx = fixture("cantor-br1-batch");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let r = patch(
        addr,
        json!([
            {"cmd": "channel", "body": {"n": 3, "name": "Alpha"}},
            {"cmd": "snapshot_fade", "body": {"name": "Nowhere", "fade_s": 1.0}},
            {"cmd": "channel", "body": {"n": 4, "name": "Bravo"}},
            {"cmd": "snapshot_fade", "body": {"name": "Elsewhere", "fade_s": 2.0}}
        ]),
    )
    .await;
    assert_eq!(r.status, 400);
    let text = String::from_utf8_lossy(&r.body).to_string();
    assert!(text.contains("command 2 (snapshot_fade)"), "{text}");
    assert!(text.contains("command 4 (snapshot_fade)"), "{text}");
    assert!(text.contains("no snapshot named"), "{text}");
    let st = get_json(addr, "/api/v1/cantor").await;
    let names = st["desk"].to_string();
    assert!(
        names.contains("\"Alpha\"") && names.contains("\"Bravo\""),
        "{names}"
    );
    assert_eq!(st["status"]["snapshotFades"], json!({}), "{}", st["status"]);

    // A kept snapshot takes its fade.
    let r = patch(
        addr,
        json!([
            {"cmd": "snapshot_save", "body": {"name": "Morning"}},
            {"cmd": "snapshot_fade", "body": {"name": "Morning", "fade_s": 1.0}}
        ]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["status"]["snapshotFades"], json!({"Morning": 1.0}));
    server.shutdown().await.unwrap();
}

/// The open question: an operator's `copy_channel` copies a channel's processing (as a preset
/// does), never its input or its recall safe (both admins' setup).
#[tokio::test(flavor = "multi_thread")]
async fn copy_channel_never_carries_routing_or_the_safe() {
    let fx = fixture("cantor-br1-copy");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    assert_eq!(
        vesper_server::cantor::commands::needed("copy_channel", &json!({"from": 5, "n": 6}))
            .unwrap(),
        protocol::SiteRole::Operator
    );
    let r = patch(
        addr,
        json!([{"cmd": "channel", "body": {"n": 5, "source": 12, "safe": true, "hpf": 140.0, "hpf_on": true}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let r = patch(
        addr,
        json!([{"cmd": "copy_channel", "body": {"from": 5, "n": 6}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let st = get_json(addr, "/api/v1/cantor").await;
    // The desk's settings' channel list (its state also has a `channels` count, in
    // `desk_sizes`, and the IEM flow's `channels`).
    let chans = st["desk"]["settings"]["channels"]
        .as_array()
        .unwrap_or_else(|| panic!("the channels: {}", st["desk"]));
    let (five, six) = (&chans[4], &chans[5]);
    // The read sees what was set on channel 5 …
    assert_eq!(five["source"], 12, "{five}");
    assert_eq!(five["safe"], true, "{five}");
    // … and channel 6 got its processing, not its input or safe.
    assert_eq!(six["hpf"].as_f64(), Some(140.0), "{six}");
    assert_ne!(six["source"], 12, "{six}");
    assert_ne!(six["safe"], true, "{six}");
    server.shutdown().await.unwrap();
}

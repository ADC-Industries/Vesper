//! Vesper Cantor, bug run 2's regressions: talk never comes back with a desk (a server stopped,
//! or Cantor turned off, while a PC talked); the talkback channel moved puts the one before
//! back, and never takes Vesper's pair or a linked pair's second channel; lists of ids in a
//! command bounded and given once. All on synthetic names.

use crate::common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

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

fn talkback(st: &Value) -> Value {
    st["desk"]["settings"]["talkback"].clone()
}

fn chans(st: &Value) -> Vec<Value> {
    st["desk"]["settings"]["channels"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn body(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).chars().take(600).collect()
}

async fn mic(addr: SocketAddr) -> Ws {
    tokio_tungstenite::connect_async(format!("ws://{addr}/api/v1/cantor/talkback"))
        .await
        .expect("the talkback socket")
        .0
}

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

/// Talk on (the PA dimmed) when the server stops: off after the start, no one talking.
#[tokio::test(flavor = "multi_thread")]
async fn talk_on_at_a_stop_is_off_after_the_start() {
    let fx = fixture("cantor-br2-talkstop");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let mut ws = mic(addr).await;
    ws.send(Message::Text(
        json!({"on": true, "room": true, "wedges": true, "dim_db": -20})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(reply(&mut ws).await, json!({}));
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["on"], true);
    server.shutdown().await.unwrap();
    drop(ws);

    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_until(addr, "running again", |s| s["status"]["running"] == true).await;
    assert_eq!(st["status"]["talker"], false);
    assert_eq!(
        talkback(&st)["on"],
        false,
        "talk still on after a restart with no one talking: {}",
        talkback(&st)
    );
    server.shutdown().await.unwrap();
}

/// The same through Cantor turned off and on: the PC talking lets go while it is off.
#[tokio::test(flavor = "multi_thread")]
async fn talk_on_through_an_off_and_on_is_off() {
    let fx = fixture("cantor-br2-talkoffon");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let mut ws = mic(addr).await;
    ws.send(Message::Text(
        json!({"on": true, "room": true, "dim_db": -20})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(reply(&mut ws).await, json!({}));
    assert_eq!(set_on(addr, false).await.status, 200);
    // The PC lets go while the desk is off.
    drop(ws);
    cantor_until(addr, "talker gone", |s| s["status"]["talker"] == false).await;
    assert_eq!(set_on(addr, true).await.status, 200);
    let st = cantor_until(addr, "running", |s| s["status"]["running"] == true).await;
    assert_eq!(talkback(&st)["on"], false, "{}", talkback(&st));
    assert_eq!(
        talkback(&st)["dim_main"].as_f64(),
        Some(0.0),
        "{}",
        talkback(&st)
    );
    server.shutdown().await.unwrap();
}

/// The talkback channel moved: the one before put back (its name and input cleared, muted);
/// Vesper's pair and a linked pair's second channel refused.
#[tokio::test(flavor = "multi_thread")]
async fn the_talkback_channel_moves_and_puts_the_one_before_back() {
    let fx = fixture("cantor-br2-tbmove");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let st = get_json(addr, "/api/v1/cantor").await;
    let old = talkback(&st)["channel"].as_u64().unwrap() as usize;
    assert!(old > 0 && old != 12, "{}", talkback(&st));
    assert_eq!(chans(&st)[old - 1]["name"], "Talkback");
    let r = patch(
        addr,
        json!([{"cmd": "talkback_channel", "body": {"n": 12}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["channel"], 12, "{}", talkback(&st));
    let c = chans(&st);
    assert_eq!(c[11]["name"], "Talkback", "{}", c[11]);
    assert_eq!(c[11]["source"], 62, "{}", c[11]);
    let o = &c[old - 1];
    assert_ne!(o["name"], "Talkback", "the one before: {o}");
    assert_ne!(o["source"], 62, "the one before keeps the microphone: {o}");
    assert_eq!(o["mute"], true, "{o}");

    // Vesper's pair (31, 32) and a linked pair's second channel: refused, nothing changed.
    for n in [31, 32] {
        let r = patch(addr, json!([{"cmd": "talkback_channel", "body": {"n": n}}])).await;
        assert_eq!(r.status, 400, "channel {n}: {}", body(&r));
    }
    let r = patch(
        addr,
        json!([{"cmd": "channel", "body": {"n": 5, "link": true}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let r = patch(addr, json!([{"cmd": "talkback_channel", "body": {"n": 6}}])).await;
    assert_eq!(r.status, 400, "a linked pair's second: {}", body(&r));
    assert!(body(&r).contains("linked pair"), "{}", body(&r));
    let st = get_json(addr, "/api/v1/cantor").await;
    assert_eq!(talkback(&st)["channel"], 12, "{}", talkback(&st));
    assert_eq!(chans(&st)[31]["name"], "Vesper", "{}", chans(&st)[31]);
    server.shutdown().await.unwrap();
}

/// A `channels` command with a huge or repeating `n` is refused at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_huge_channel_list_is_refused_at_once() {
    let fx = fixture("cantor-br2-big");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    assert_eq!(set_on(addr, true).await.status, 200);
    let many: Vec<usize> = std::iter::repeat_n(1, 100_000).collect();
    let t = Instant::now();
    let r = patch(
        addr,
        json!([{"cmd": "channels", "body": {"n": many, "fader": -3.0}}]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", body(&r));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    let r = patch(
        addr,
        json!([{"cmd": "endpoint_add", "body": {"name": "Lobby", "outputs": [3, 3]}}]),
    )
    .await;
    assert_eq!(r.status, 400, "{}", body(&r));
    let r = patch(
        addr,
        json!([{"cmd": "channels", "body": {"n": [1, 2], "fader": -3.0}}]),
    )
    .await;
    assert_eq!(r.status, 200, "{}", body(&r));

    // Vesper's own settings move `configVersion`, not the desk's `version`.
    let before = get_json(addr, "/api/v1/cantor").await["status"].clone();
    let r = patch(addr, json!([{"cmd": "wedges", "body": {"aux": [2]}}])).await;
    assert_eq!(r.status, 200, "{}", body(&r));
    let after = r.json()["status"].clone();
    assert!(
        after["configVersion"].as_u64() > before["configVersion"].as_u64(),
        "{before} → {after}"
    );
    server.shutdown().await.unwrap();
}

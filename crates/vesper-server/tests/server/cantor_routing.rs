//! Vesper Cantor's Routing and Config (`/api/v1/cantor`): each bus's place in the output
//! patch in the state; an output endpoint added with a delay on its outputs; Config's custom
//! layers and recall defaults kept in `cantor.json` (in the status, across a restart), the
//! recall scope and fade put on a recall that names none; the block size changed with a
//! restart of the desk; the site's sources (none without a site). Synthetic names only.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn put(addr: SocketAddr, body: Value) -> Resp {
    http(addr, "PUT", "/api/v1/cantor", &[], Some(body)).await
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

/// The desk's settings in its state.
fn settings(st: &Value) -> &Value {
    &st["desk"]["settings"]
}

#[tokio::test(flavor = "multi_thread")]
async fn routing_and_config_are_kept_and_taken() {
    let fx = fixture("cantor-routing");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = ok(&put(addr, json!({"enabled": true})).await, 200, "on");
    assert_eq!(st["status"]["running"], true, "{st}");

    // Each bus's two patch sources, the defaults of Config's settings.
    let buses = &st["busSources"];
    for bus in [
        "main",
        "aux:1",
        "aux:16",
        "group:8",
        "matrix:1",
        "fx:8",
        "stream",
        "headphones",
    ] {
        assert_eq!(
            buses[bus].as_array().map(Vec::len),
            Some(2),
            "{bus}: {buses}"
        );
    }
    assert_eq!(st["status"]["block"], 64, "{st}");
    assert_eq!(st["status"]["defaultFadeS"], 0.2, "{st}");
    assert_eq!(
        st["status"]["recallScope"],
        json!({"channels": true, "buses": true, "outputs": true})
    );
    assert_eq!(st["status"]["layers"], json!([]));

    // An endpoint carrying aux 1 on two free outputs, delayed 120 ms.
    let aux1 = buses["aux:1"].clone();
    let st = ok(
        &patch(
            addr,
            json!([
                {"cmd": "output", "body": {"out": 61, "source": aux1[0], "delay": 120}},
                {"cmd": "output", "body": {"out": 62, "source": aux1[1], "delay": 120}},
                {"cmd": "endpoint_add", "body": {"name": "Lobby", "outputs": [61, 62]}}
            ]),
        )
        .await,
        200,
        "an endpoint",
    );
    let s = settings(&st);
    assert_eq!(s["outputs"][60], aux1[0], "{s}");
    assert_eq!(s["output_delay"][61].as_f64(), Some(120.0), "{s}");
    let ep = s["endpoints"]
        .as_array()
        .and_then(|a| a.iter().find(|e| e["name"] == "Lobby"))
        .unwrap_or_else(|| panic!("the endpoint: {s}"));
    assert_eq!(ep["outputs"], json!([61, 62]), "{ep}");
    // The output delay's limit is the engine's.
    ok(
        &patch(
            addr,
            json!([{"cmd": "output", "body": {"out": 61, "delay": 900}}]),
        )
        .await,
        400,
        "a delay over 500 ms",
    );

    // Config: layers, recall defaults.
    let st = ok(
        &patch(
            addr,
            json!([
                {"cmd": "layers", "body": {"layers": [{"name": "Band", "strips": [8, 9, "dca:2"]}]}},
                {"cmd": "recall_defaults", "body": {"scope": {"channels": true, "buses": false, "outputs": false}, "fade_s": 0}}
            ]),
        )
        .await,
        200,
        "config",
    );
    assert_eq!(
        st["status"]["layers"],
        json!([{"name": "Band", "strips": [8, 9, "dca:2"]}])
    );
    assert_eq!(st["status"]["defaultFadeS"], 0.0, "{st}");
    assert_eq!(st["status"]["recallScope"]["buses"], false, "{st}");
    ok(
        &patch(
            addr,
            json!([{"cmd": "layers", "body": {"layers": [{"name": "X", "strips": [99]}]}}]),
        )
        .await,
        400,
        "a strip that isn't on the desk",
    );

    // A recall naming no scope takes the channels only.
    ok(
        &patch(
            addr,
            json!([
                {"cmd": "channel", "body": {"n": 2, "fader": -10.0}},
                {"cmd": "bus", "body": {"bus": 1, "fader": -10.0}},
                {"cmd": "snapshot_save", "body": {"name": "Base"}},
                {"cmd": "channel", "body": {"n": 2, "fader": -20.0}},
                {"cmd": "bus", "body": {"bus": 1, "fader": -20.0}},
                {"cmd": "snapshot_recall", "body": {"name": "Base"}}
            ]),
        )
        .await,
        200,
        "save and recall",
    );
    let st = cantor_until(addr, "channel 2 recalled", |s| {
        settings(s)["channels"][1]["fader"].as_f64() == Some(-10.0)
    })
    .await;
    assert_eq!(
        settings(&st)["aux"][0]["fader"].as_f64(),
        Some(-20.0),
        "the buses are out of the recall's scope: {}",
        settings(&st)["aux"][0]
    );

    // The block size: a wrong one refused, a new one restarts the desk with it.
    ok(
        &put(addr, json!({"enabled": true, "block": 100})).await,
        400,
        "block 100",
    );
    let st = ok(
        &put(addr, json!({"enabled": true, "block": 128})).await,
        200,
        "block 128",
    );
    assert_eq!(st["status"]["block"], 128, "{st}");
    let st = cantor_until(addr, "the desk runs 128", |s| {
        s["status"]["running"] == true && s["desk"]["block"] == 128
    })
    .await;
    assert!(
        settings(&st)["endpoints"]
            .as_array()
            .is_some_and(|a| a.iter().any(|e| e["name"] == "Lobby")),
        "the endpoint kept through the restart: {st}"
    );

    // No site and no IDN Node here: no sources, and the reason given.
    let src = get_json(addr, "/api/v1/cantor/sources").await;
    assert_eq!(src["site"], false, "{src}");
    assert_eq!(src["sources"], json!([]), "{src}");
    assert_eq!(src["routes"], json!([]), "{src}");
    assert!(
        src["problem"].as_str().is_some_and(|p| !p.is_empty()),
        "{src}"
    );
    server.shutdown().await.unwrap();

    // Kept in cantor.json.
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = cantor_until(addr, "the desk starts by itself", |s| {
        s["status"]["running"] == true
    })
    .await;
    assert_eq!(st["status"]["block"], 128, "{st}");
    assert_eq!(st["desk"]["block"], 128, "{st}");
    assert_eq!(st["status"]["layers"][0]["name"], "Band", "{st}");
    assert_eq!(st["status"]["recallScope"]["outputs"], false, "{st}");
    server.shutdown().await.unwrap();
}

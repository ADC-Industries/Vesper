//! Vesper Cantor, Config ▸ Engine's sound settings on the engine itself: the output limiter is
//! off on every desk until an admin turns it on (`output_limiter`, never the engine's own
//! `last_stage`), and stays as they set it over a restart, a recall and a desk whose files lost
//! it or are gone; a recording may wait 15 s for its disk on every desk; the wait for the
//! network.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};

async fn enable(addr: SocketAddr, on: bool) -> Value {
    let r = http(
        addr,
        "PUT",
        "/api/v1/cantor",
        &[],
        Some(json!({"enabled": on})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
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

async fn patch_ok(addr: SocketAddr, commands: Value, what: &str) {
    let r = patch(addr, commands).await;
    assert_eq!(
        r.status,
        200,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
}

/// Waits until the desk's own limiter is as given (its ceiling only while on) and a recording
/// may wait 15 s; Vesper's setting says the same.
async fn limiter_is(addr: SocketAddr, on: bool, ceiling: f64, what: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let st = get_json(addr, "/api/v1/cantor").await;
        let s = &st["desk"]["settings"];
        let near = |v: &Value| v.as_f64().is_some_and(|c| (c - ceiling).abs() < 0.05);
        let engine = s["last_stage"]["on"] == on && (!on || near(&s["last_stage"]["ceiling"]));
        let ours = &st["status"]["outputLimiter"];
        if engine && s["record_buffer_s"] == 15 && ours["on"] == on && near(&ours["ceilingDb"]) {
            return;
        }
        assert!(
            Instant::now() < end,
            "{what}: the desk has {} and {}, Vesper {ours}",
            s["last_stage"],
            s["record_buffer_s"]
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Drops `keys` everywhere in `v`; how many.
fn strip_keys(v: &mut Value, keys: &[&str]) -> usize {
    match v {
        Value::Object(m) => {
            let n = keys.iter().filter(|k| m.remove(**k).is_some()).count();
            n + m.values_mut().map(|x| strip_keys(x, keys)).sum::<usize>()
        }
        Value::Array(a) => a.iter_mut().map(|x| strip_keys(x, keys)).sum(),
        _ => 0,
    }
}

/// Takes the two settings out of the desk's files, as a desk from before the engine had them.
fn make_old(dir: &Path) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "json")
            && let Ok(mut v) = serde_json::from_slice::<Value>(&std::fs::read(&p).unwrap())
            && strip_keys(&mut v, &["last_stage", "record_buffer_s"]) > 0
        {
            std::fs::write(&p, serde_json::to_vec_pretty(&v).unwrap()).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_output_limiter_is_off_until_turned_on_and_stays_as_set() {
    let fx = fixture("cantor-engine-limiter");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = enable(addr, true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let desk = fx.dir.join("machine/cantor");
    limiter_is(addr, false, -1.0, "a new desk").await;

    // Only by Vesper's own command, in range.
    for (cmd, body) in [
        ("desk", json!({"last_stage": {"on": true}})),
        ("desk", json!({"record_buffer_s": 4})),
        ("output_limiter", json!({"ceiling_db": 3.0})),
        ("output_limiter", json!({})),
    ] {
        let r = patch(addr, json!([{"cmd": cmd, "body": body}])).await;
        assert_eq!(r.status, 400, "{cmd} {body}");
    }
    limiter_is(addr, false, -1.0, "refused: as it was").await;

    // A desk from before the engine had a limiter: off too.
    enable(addr, false).await;
    make_old(&desk);
    enable(addr, true).await;
    limiter_is(addr, false, -1.0, "an old desk").await;
    patch_ok(
        addr,
        json!([{"cmd": "snapshot_save", "body": {"name": "Off"}}]),
        "a snapshot while it is off",
    )
    .await;

    // Turned on, then its ceiling: the desk follows, and a recall leaves it.
    patch_ok(
        addr,
        json!([{"cmd": "output_limiter", "body": {"on": true}}]),
        "on",
    )
    .await;
    limiter_is(addr, true, -1.0, "turned on").await;
    patch_ok(
        addr,
        json!([{"cmd": "output_limiter", "body": {"ceiling_db": -3.0}}]),
        "its ceiling",
    )
    .await;
    limiter_is(addr, true, -3.0, "at −3 dBFS").await;
    patch_ok(
        addr,
        json!([{"cmd": "snapshot_recall", "body": {"name": "Off", "fade_s": 0.0}}]),
        "a recall",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    limiter_is(addr, true, -3.0, "after a recall").await;

    // Another start of the server; the desk's files without it, then gone (a desk from new).
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    limiter_is(addr, true, -3.0, "after a server restart").await;
    enable(addr, false).await;
    make_old(&desk);
    enable(addr, true).await;
    limiter_is(addr, true, -3.0, "the desk's files lost it").await;
    enable(addr, false).await;
    std::fs::remove_dir_all(&desk).unwrap();
    enable(addr, true).await;
    limiter_is(addr, true, -3.0, "a desk from new").await;

    // Off again, its ceiling kept for the next time.
    patch_ok(
        addr,
        json!([{"cmd": "output_limiter", "body": {"on": false}}]),
        "off",
    )
    .await;
    limiter_is(addr, false, -3.0, "off again").await;
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wait_for_the_network_is_kept_with_the_desk() {
    let fx = fixture("cantor-engine-wait");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    enable(addr, true).await;
    let wait = async |addr| {
        let s = get_json(addr, "/api/v1/cantor").await["desk"]["settings"].clone();
        (s["net_wait"].clone(), s["net_wait_ms"].as_f64())
    };
    assert_eq!(wait(addr).await.0, "auto", "never lose sound, by default");
    patch_ok(
        addr,
        json!([{"cmd": "desk", "body": {"net_wait": "ceiling", "net_wait_ms": 20}}]),
        "never later than 20 ms",
    )
    .await;
    assert_eq!(wait(addr).await, (json!("ceiling"), Some(20.0)));
    enable(addr, false).await;
    enable(addr, true).await;
    assert_eq!(wait(addr).await, (json!("ceiling"), Some(20.0)));
    server.shutdown().await.unwrap();
}

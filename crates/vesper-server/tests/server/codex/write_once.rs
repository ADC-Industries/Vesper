//! A show box's forwarded write is applied once (bug run 4, X2-4): the Codex answers a repeat
//! of a write's id with its first answer, and refuses a write whose validity (how long the box
//! still waits, relative: no clock is compared) is used up or under the answer's margin.
//! Sent to the site's Codex as a box's request over the link would arrive. Synthetic names.

use super::showbox::codex_status;
use crate::site::keys::two_boxes_with;
use crate::site::{call, ok};
use idn_open_protocol::channel::{Handler, Peer, Reply};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use vesper_server::codex::write_through::{self, WriteAnswer};
use vesper_server::codex::{CodexOptions, Server as _};

fn write(collection: &str, library: &str, name: &str, id: &str, valid_ms: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "v": 1,
        "collection": collection,
        "machine": "6d6f636b-0000-4000-8000-0000000000e1",
        "client": {"access": "local"},
        "method": "POST",
        "path": "/presentations",
        "headers": [["content-type", "application/json"]],
        "body": json!({"name": name, "library": library}).to_string(),
        "id": id,
        "validMs": valid_ms,
    }))
    .unwrap()
}

async fn named(addr: std::net::SocketAddr, key: &str, name: &str) -> usize {
    let all = ok(
        &call(addr, "GET", "/api/v1/presentations", Some(key), None).await,
        200,
        "presentations",
    );
    all.as_array()
        .unwrap()
        .iter()
        .filter(|p| p["name"] == name)
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_write_is_applied_once_and_a_late_one_not_at_all() {
    let t = two_boxes_with(
        "write-once",
        CodexOptions::default(),
        CodexOptions::default(),
        |_| {},
    )
    .await;
    let col = codex_status(t.a.addr, &t.key_a).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let libs = ok(
        &call(t.a.addr, "GET", "/api/v1/libraries", Some(&t.key_a), None).await,
        200,
        "libraries",
    );
    let lib = libs[0]["id"].as_str().unwrap().to_string();
    let sh = t.a.shared.codex_server();
    let handler: Arc<dyn Handler> = Arc::new(vesper_server::codex::link::CodexHandler::new(
        &sh,
        sh.codex_link(),
    ));
    let from = Peer {
        fingerprint: "ab".repeat(32),
        name: "Box".into(),
        kind: vesper_server::codex::link_stream::LINK_PEER_KIND.into(),
    };
    let ask = |payload: Vec<u8>| {
        let (h, f) = (handler.clone(), from.clone());
        tokio::task::spawn_blocking(move || h.on_request(&f, write_through::WRITE, payload))
    };
    let soon = write_through::valid_for(Duration::from_secs(30));
    // The same write twice (its first answer lost on the way), and once more at the same time.
    let id = "6d6f636b-0000-4000-8000-0000000000e2";
    let first = ask(write(&col, &lib, "Once Only", id, soon)).await.unwrap();
    let (again, third) = tokio::join!(
        ask(write(&col, &lib, "Once Only", id, soon)),
        ask(write(&col, &lib, "Once Only", id, soon))
    );
    let body = |r: Reply| -> WriteAnswer {
        match r {
            Reply::Ok(b) => serde_json::from_slice(&b).unwrap(),
            other => panic!("the write's answer: {other:?}"),
        }
    };
    let (a1, a2, a3) = (body(first), body(again.unwrap()), body(third.unwrap()));
    assert_eq!(a1.status, 201, "created: {}", a1.body);
    assert_eq!(
        (a2.status, &a2.body),
        (a1.status, &a1.body),
        "the first answer"
    );
    assert_eq!(
        (a3.status, &a3.body),
        (a1.status, &a1.body),
        "the first answer"
    );
    assert_eq!(
        named(t.a.addr, &t.key_a, "Once Only").await,
        1,
        "applied once"
    );
    // Another write (another id) is applied.
    let other = ask(write(
        &col,
        &lib,
        "Once Only",
        "6d6f636b-0000-4000-8000-0000000000e3",
        soon,
    ))
    .await
    .unwrap();
    assert_eq!(body(other).status, 201);
    assert_eq!(named(t.a.addr, &t.key_a, "Once Only").await, 2);

    // A write whose validity is used up (and one with less left than the answer's margin):
    // refused.
    let used_up = 0;
    let nearly = write_through::valid_for(Duration::from_secs(2));
    for (valid, what) in [(used_up, "used up"), (nearly, "under the answer's margin")] {
        let r = ask(write(
            &col,
            &lib,
            "Too Late",
            &format!("late-{valid}"),
            valid,
        ))
        .await
        .unwrap();
        match r {
            Reply::Error(e) => {
                let v: Value = serde_json::from_str(&e).unwrap_or(Value::String(e.clone()));
                assert!(
                    e.contains("stopped waiting"),
                    "a write with its validity {what} is refused with the reason: {v}"
                );
            }
            other => panic!("a write with its validity {what} is refused, not {other:?}"),
        }
    }
    assert_eq!(
        named(t.a.addr, &t.key_a, "Too Late").await,
        0,
        "nothing late applied"
    );
    // (A refused id isn't kept: a try in time with it runs.)
    let r = ask(write(
        &col,
        &lib,
        "Too Late",
        &format!("late-{used_up}"),
        soon,
    ))
    .await
    .unwrap();
    assert_eq!(body(r).status, 201);
}

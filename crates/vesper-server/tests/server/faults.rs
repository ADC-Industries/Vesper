//! What is wrong on this machine, and which of its programs crashed (`GET /server/faults`): in
//! the real `vesper` with its programs, one of them killed. (Another server of the site is asked
//! in `services::another_server_of_the_site_is_switched_on_the_site_s_server`.)
//!
//! ```text
//! cargo test -p vesper-server --test server faults:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::common::*;
use crate::programs::*;
use crate::programs_desk::turned_on;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const FAULTS: &str = "/api/v1/server/faults";

/// The faults of program `name`.
fn faults_of<'a>(all: &'a Value, name: &str) -> Vec<&'a Value> {
    let l = all["faults"].as_array().expect("faults");
    l.iter().filter(|f| f["program"] == name).collect()
}

/// Its entry among the programs that crashed and run again.
fn crashed<'a>(all: &'a Value, name: &str) -> Option<&'a Value> {
    let l = all["programs"].as_array().expect("programs");
    l.iter().find(|p| p["name"] == name)
}

/// Asks until `ok` (a control that was killed doesn't answer meanwhile).
async fn faults_until(v: &Vesper, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let now = ask(v.addr, FAULTS).await;
        if let Some(now) = now.as_ref().filter(|n| n["faults"].is_array() && ok(n)) {
            return now.clone();
        }
        assert!(Instant::now() < end, "{what}: not in {secs} s: {now:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_killed_program_is_listed_while_it_is_down_and_once_it_is_back() {
    let v = Vesper::start("faults").await;
    turned_on(&v).await;
    let all = get_json(v.addr, FAULTS).await;
    assert_eq!(all["programs"], json!([]), "{all}");

    // Killed once: it is back at once, and its crash is counted.
    let desk = "Sound desk";
    signal(v.pid("desk").await, libc::SIGKILL);
    let all = faults_until(&v, "it is back", 30, |a| crashed(a, desk).is_some()).await;
    let p = crashed(&all, desk).unwrap();
    assert_eq!((&p["crashes"], &p["restarts"]), (&json!(1), &json!(1)));
    assert_eq!(p["windowSecs"], 3600, "{all}");
    assert_eq!(p["lastCrash"]["why"], "ended by signal 9 (killed)");
    assert!(p["lastCrash"]["at"].is_string(), "{all}");

    // Killed again, it waits a second: one fault until it is back, and nothing else for it.
    signal(v.pid("desk").await, libc::SIGKILL);
    // (For a moment its link is known to be gone before its crash is.)
    let counted = |a: &Value| {
        let l = faults_of(a, desk);
        l.iter()
            .any(|f| f["text"].as_str().is_some_and(|t| t.contains("crashed")))
    };
    let all = faults_until(&v, "it is down", 10, counted).await;
    let down = faults_of(&all, desk);
    assert_eq!(down.len(), 1, "{all}");
    assert_eq!(down[0]["level"], "error", "{all}");
    assert_eq!(
        down[0]["text"],
        "It crashed 2 times in the last hour and is starting again."
    );
    assert!(down[0]["since"].is_string(), "{all}");
    assert_eq!(crashed(&all, desk), None, "said once: {all}");
    let twice = |a: &Value| crashed(a, desk).is_some_and(|p| p["crashes"] == 2);
    let all = faults_until(&v, "it is back again", 30, twice).await;
    let said = faults_of(&all, desk);
    let still = |f: &&Value| f["text"].as_str().unwrap().contains("crashed");
    assert!(!said.iter().any(still), "{all}");

    // A restart that is asked for is no crash.
    let r = http(
        v.addr,
        "POST",
        "/api/v1/server/services/cantor/restart",
        &[],
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    faults_until(&v, "started anew", 30, twice).await;

    // Control's own crash is counted, and what was counted before is still known.
    signal(v.pid("control").await, libc::SIGKILL);
    let own = |a: &Value| crashed(a, "Server control").is_some_and(|p| p["crashes"] == 1);
    let all = faults_until(&v, "control is back", 60, own).await;
    assert!(twice(&all), "{all}");
}

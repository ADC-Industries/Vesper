//! "Keep in step" (lane screens): IDN outputs of different screens with the same `stepGroup`
//! are sent by their group's sender, each tick's frames back to back (IDN: one sender per
//! group); the show state names the group; only IDN outputs can be kept in step.
//!
//! ```text
//! sg render -c "cargo test -p vesper-server --test server screens_in_step:: -- --nocapture"
//! ```

use crate::common::*;
use output::{IdnFinder, IdnReceiver};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

async fn create(addr: std::net::SocketAddr, body: Value) -> Resp {
    http(addr, "POST", "/api/v1/outputs", &[], Some(body)).await
}

/// The output of binding `id` in the show state.
async fn output_state(addr: std::net::SocketAddr, id: &str) -> Value {
    let state = get_json(addr, "/api/v1/state").await;
    state["state"]["screens"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["outputs"].as_array().unwrap().iter())
        .find(|o| o["binding"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

/// The timecodes of the frames received from `source` over `for_`.
fn timecodes(finder: &IdnFinder, source: &str, for_: Duration) -> BTreeSet<i64> {
    let src = finder
        .find_by_name(source, Duration::from_secs(20))
        .unwrap_or_else(|| panic!("{source} is listed"));
    let mut rx = IdnReceiver::connect(&src.name).unwrap();
    let end = Instant::now() + for_;
    let mut out = BTreeSet::new();
    while Instant::now() < end {
        if let Ok(Some(f)) = rx.capture_video(Duration::from_millis(500)) {
            out.insert(f.timecode);
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn idn_outputs_kept_in_step_go_out_from_their_groups_sender() {
    let fx = fixture("screens-in-step");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let tag = std::process::id();
    let (left, right) = (format!("Step L {tag}"), format!("Step R {tag}"));

    // Only IDN outputs, and a name that fits.
    let r = create(
        addr,
        json!({"screen": fx.audience.id, "transport": {"type": "omt", "name": format!("Step O {tag}")},
               "stepGroup": "Front"}),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["field"], "stepGroup", "{}", r.json());
    let r = create(
        addr,
        json!({"screen": fx.audience.id, "transport": {"type": "idn", "sourceName": left},
               "stepGroup": "x".repeat(49)}),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // Two screens' outputs in "Front".
    let r = create(
        addr,
        json!({"screen": fx.audience.id, "transport": {"type": "idn", "sourceName": left},
               "stepGroup": " Front "}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let l_doc = r.json();
    let l_id = l_doc["id"].as_str().unwrap().to_string();
    let r = create(
        addr,
        json!({"screen": fx.key.id, "transport": {"type": "idn", "sourceName": right},
               "stepGroup": "Front"}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let r_id = r.json()["id"].as_str().unwrap().to_string();

    let o = output_state(addr, &l_id).await;
    assert_eq!(o["stepGroup"], "Front", "{o}");
    assert_eq!(o["status"], "ok", "{o}");
    assert_eq!(output_state(addr, &r_id).await["stepGroup"], "Front");
    let groups = server.display.step_groups.list();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!(groups[0].0, "Front");
    assert_eq!(
        groups[0].1,
        [format!("IDN: {left}"), format!("IDN: {right}")],
        "sent in the order they joined"
    );

    // Both send pictures, stamped with the group's ticks.
    let finder = IdnFinder::new().unwrap();
    // Both received at once (one after the other, their ticks could never meet).
    let (a, b) = tokio::task::block_in_place(|| {
        std::thread::scope(|s| {
            let a = s.spawn(|| {
                let finder = IdnFinder::new().unwrap();
                timecodes(&finder, &left, Duration::from_secs(3))
            });
            let b = timecodes(&finder, &right, Duration::from_secs(3));
            (a.join().unwrap(), b)
        })
    });
    assert!(!a.is_empty() && !b.is_empty(), "video from both");
    assert!(
        a.intersection(&b).next().is_some(),
        "frames of the same ticks from both: {a:?} / {b:?}"
    );
    let sent = output_state(addr, &l_id).await["framesSent"]
        .as_u64()
        .unwrap();
    assert!(sent > 0);

    // Out of the group: it runs on its own again; the group keeps the other.
    let mut doc = l_doc.clone();
    doc.as_object_mut().unwrap().remove("stepGroup");
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/outputs/{l_id}"),
        &[],
        Some(doc),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(output_state(addr, &l_id).await.get("stepGroup"), None);
    let groups = server.display.step_groups.list();
    assert_eq!(groups[0].1, [format!("IDN: {right}")], "{groups:?}");

    // The group's last output gone: the group's sender stops.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/outputs/{r_id}"),
        &[],
        None,
    )
    .await;
    assert!(r.status == 200 || r.status == 204, "{}", r.status);
    assert!(server.display.step_groups.list().is_empty());
    drop(server);
}

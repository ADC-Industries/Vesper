//! The machine's IDN Node comes after the server: nothing of Transept's switcher or Cantor's
//! desk goes out unencrypted meanwhile, and once the Node is there both are on the network as
//! they run, nothing of them started again. The Node is a real one on an endpoint of the
//! test's own.

use crate::common::*;
use idn_open_protocol::node::Node;
use serde_json::{Map, Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vesper_server::{ServerConfig, start};

/// A machine that is to have a Node: there once a test puts it.
#[derive(Default)]
struct LateNodes(Mutex<Option<Arc<Node>>>);

impl std::fmt::Debug for LateNodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LateNodes")
    }
}

impl LateNodes {
    fn put(&self, n: Option<Arc<Node>>) {
        *self.0.lock().unwrap() = n;
    }
}

impl vesper_server::mosaic::Nodes for LateNodes {
    fn own(&self) -> Option<String> {
        None
    }
    fn source_name(&self, name: &str) -> String {
        format!("LATEHOST ({name})")
    }
    fn apply(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
        _: Map<String, Value>,
    ) -> Result<(), String> {
        Err("no Node in this test".into())
    }
    fn report(
        &self,
        _: &vesper_server::site::Site,
        _: &str,
    ) -> Option<idn_open_protocol::xml::Element> {
        None
    }
    fn doctor_node(&self) -> Option<Arc<Node>> {
        self.0.lock().unwrap().clone()
    }
    fn awaited(&self) -> bool {
        true
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Value {
    let r = http(addr, method, path, &[], body).await;
    assert_eq!(
        r.status,
        200,
        "{method} {path}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// `GET path` until `pred` (at most 40 s: the server looks every 5).
async fn until(addr: SocketAddr, path: &str, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let t0 = std::time::Instant::now();
    loop {
        let st = call(addr, "GET", path, None).await;
        if pred(&st) {
            return st;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn waiting(st: &Value) -> Option<bool> {
    st["status"]["problems"]
        .as_array()
        .and_then(|l| l.iter().find(|p| p["kind"] == "waitingForNode"))
        .map(|p| p["nodeHere"] == true)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_started_before_the_node_waits_for_it_and_then_goes_out() {
    const CANTOR: &str = "/api/v1/cantor";
    const TRANSEPT: &str = "/api/v1/transept";
    let fx = fixture("late-node");
    let nodes = Arc::new(LateNodes::default());
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::loopback(),
        mosaic_nodes: Some(nodes.clone()),
        cantor_phone_port: 0,
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let cantor = |on: bool| call(addr, "PUT", CANTOR, Some(json!({"enabled": on})));

    // No Node yet: both run and say that nothing goes out.
    let t = call(addr, "PUT", TRANSEPT, Some(json!({"enabled": true}))).await;
    assert_eq!(
        (&t["running"], &t["waitingForNode"]),
        (&json!(true), &json!(true)),
        "{t}"
    );
    let st = cantor(true).await;
    assert_eq!(st["status"]["running"], true, "{st}");
    let st = until(addr, CANTOR, "the desk says it waits", |s| {
        waiting(s) == Some(false)
    })
    .await;
    assert_eq!(st["desk"]["waiting_for_node"], true, "{st}");
    // (A look or two without a Node changes nothing.)
    tokio::time::sleep(Duration::from_secs(6)).await;
    let before = call(addr, "GET", CANTOR, None).await;
    assert_eq!(waiting(&before), Some(false));

    // The Node comes.
    let state = fx.dir.join("late-node-state");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(state.join("node.toml"), "auto_site = false\n").unwrap();
    let endpoint = std::env::temp_dir()
        .join(format!("vesper-late-{}.sock", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let (hosted, node) = tokio::task::spawn_blocking(move || {
        let idn = vesper_idn_host::Idn {
            carrier: None,
            auto_switch: Some(false),
            link_api: None,
            endpoint: None,
        };
        let h = idn.start_at(&state, &endpoint).expect("a Node starts");
        let n = Node::connect_to(&endpoint, "Vesper test").expect("connects to it");
        (h, Arc::new(n))
    })
    .await
    .unwrap();
    nodes.put(Some(node.clone()));

    // Transept's outputs open as they are, and so do the desk's: its clock ran on.
    until(addr, TRANSEPT, "Transept's outputs open", |s| {
        s["waitingForNode"] == false && s["running"] == true
    })
    .await;
    let st = until(addr, CANTOR, "the desk has the Node", |s| {
        waiting(s).is_none()
            && s["status"]["running"] == true
            && s["desk"]["waiting_for_node"] == false
    })
    .await;
    let frames = |s: &Value| s["deskFrames"].as_u64().unwrap();
    assert!(frames(&before) > 5 * 48_000, "{before}");
    assert!(frames(&st) > frames(&before), "the desk started again");

    // So it is for a desk somebody uses, what they set kept.
    cantor(false).await;
    nodes.put(None);
    cantor(true).await;
    let mute = json!({"commands": [{"cmd": "channel", "body": {"n": 1, "mute": true}}]});
    call(addr, "PATCH", CANTOR, Some(mute)).await;
    let st = until(addr, CANTOR, "the desk says it waits", |s| {
        waiting(s) == Some(false)
    })
    .await;
    assert_eq!(st["desk"]["waiting_for_node"], true, "{st}");
    nodes.put(Some(node.clone()));
    let st = until(addr, CANTOR, "the desk in use takes the Node", |s| {
        waiting(s).is_none() && s["desk"]["waiting_for_node"] == false
    })
    .await;
    assert_eq!(st["status"]["running"], true, "{st}");
    assert_eq!(
        st["desk"]["settings"]["channels"][0]["mute"], true,
        "the desk is kept"
    );

    server.shutdown().await.unwrap();
    nodes.put(None);
    drop(node);
    tokio::task::spawn_blocking(move || hosted.stop())
        .await
        .unwrap()
        .unwrap();
}

//! What Vesper Site Manager reads about the server and its machine (README, "The server's
//! machine (for Vesper Site Manager)"):
//!
//! - `GET /outputs/status`: every output binding (switched off too) and command-line output,
//!   with its screen and live status; any client;
//! - `GET /server/machine` (GPU, network, volumes), `GET /server/log` and its download, and the
//!   Launcher's log through `GET /server-machine/log`: admins only;
//! - the events-only WebSocket (`?stream=events`): no show state, the events still come.

use super::*;
use axum::Router;
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

/// A fake Launcher answering its own log.
async fn fake_log() -> axum::Json<Value> {
    axum::Json(json!({
        "text": "2026-12-02T09:00:00 INFO launcher: synthetic line\n",
        "truncated": false, "size": 49, "source": "file", "path": "/tmp/launcher.log"
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn outputs_machine_details_and_logs_for_admins() {
    let fx = fixture("site-admin-status");
    let app = Router::new().route("/launcher/v1/log", get(fake_log));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let launcher_addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        launcher_api: format!("http://{launcher_addr}"),
        dev: vesper_server::outputs::DevOutputs {
            png_dir: Some(fx.dir.join("png")),
            png_every: 100_000,
            ..Default::default()
        },
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let key = pair(&server, "Booth").await;
    let admin = Some(key.as_str());

    // A binding switched off is listed, not running; the command-line outputs run.
    let made = ok(
        &call(
            addr,
            "POST",
            "/api/v1/outputs",
            admin,
            Some(json!({
                "screen": fx.audience.id, "name": "Lobby Feed", "enabled": false,
                "transport": {"type": "idn", "sourceName": "Lobby Feed"}
            })),
        )
        .await,
        201,
        "an output switched off",
    );
    let outs = get_json_auth(addr, "/api/v1/outputs/status", admin).await;
    let list = outs.as_array().expect("a list");
    let lobby = list
        .iter()
        .find(|o| o["binding"] == made["id"])
        .unwrap_or_else(|| panic!("the binding is listed: {outs}"));
    assert_eq!(lobby["transport"], "idn");
    assert_eq!(lobby["enabled"], false);
    assert_eq!(lobby["live"], Value::Null, "{lobby}");
    assert_eq!(lobby["screenName"], fx.audience.name.as_str());
    let png = list
        .iter()
        .find(|o| o["binding"].is_null() && o["screen"] == json!(fx.audience.id))
        .unwrap_or_else(|| panic!("the command-line output: {outs}"));
    assert_eq!(png["transport"], "png");
    assert_eq!(png["enabled"], true);
    assert_eq!(png["live"]["kind"], "png", "{png}");
    assert!(png["live"]["framesSent"].is_u64());

    // The machine: the renderer's GPU, the interfaces and ports, the data folder's volume.
    let m = get_json_auth(addr, "/api/v1/server/machine", admin).await;
    assert!(m["gpu"]["name"].is_string(), "{m}");
    assert!(m["gpu"]["software"].is_boolean());
    assert_eq!(m["network"]["mdns"], false);
    let ports = m["network"]["ports"].as_array().unwrap();
    assert!(
        ports
            .iter()
            .any(|p| p["what"] == "api" && p["port"] == addr.port()),
        "{m}"
    );
    assert!(
        ports
            .iter()
            .any(|p| p["what"] == "launcher" && p["port"] == launcher_addr.port()),
        "{m}"
    );
    assert!(ports.iter().any(|p| p["what"] == "siteDiscovery"), "{m}");
    let ifs = m["network"]["interfaces"].as_array().unwrap();
    assert!(
        ifs.iter()
            .any(|i| i["loopback"] == true && i["ipv4"] == json!(["127.0.0.1"])),
        "{m}"
    );
    assert!(ifs.iter().all(|i| i["mdns"] == false), "mDNS is off: {m}");
    let vols = m["volumes"].as_array().unwrap();
    assert!(!vols.is_empty(), "{m}");
    assert!(
        vols.iter()
            .flat_map(|v| v["folders"].as_array().unwrap())
            .any(|f| f["what"] == "data"),
        "{m}"
    );
    assert!(
        vols.iter()
            .all(|v| v["total"].as_u64() >= v["available"].as_u64())
    );

    // The server's log, as kept in memory (the binary writes it there; here: a line).
    vesper_server::log_tail::global().push(b"2026-12-02T09:00:01 INFO admin-status-test line\n");
    let log = get_json_auth(addr, "/api/v1/server/log?maxBytes=65536", admin).await;
    assert_eq!(log["source"], "memory");
    assert!(
        log["text"]
            .as_str()
            .unwrap()
            .contains("admin-status-test line"),
        "{log}"
    );
    let r = call(addr, "GET", "/api/v1/server/log?maxBytes=lots", admin, None).await;
    assert_eq!(r.status, 400);
    let r = call(addr, "GET", "/api/v1/server/log/download", admin, None).await;
    assert_eq!(r.status, 200);
    assert!(
        r.header("content-disposition")
            .is_some_and(|d| d.starts_with("attachment") && d.contains(".log")),
        "{:?}",
        r.header("content-disposition")
    );
    assert!(String::from_utf8_lossy(&r.body).contains("admin-status-test line"));
    // The Launcher's, passed on.
    let l = get_json_auth(addr, "/api/v1/server-machine/log", admin).await;
    assert_eq!(l["source"], "file", "{l}");
    assert!(l["text"].as_str().unwrap().contains("synthetic line"));

    // Admins only; the outputs stay readable.
    operator_pcs(addr, None).await;
    for path in [
        "/api/v1/server/machine",
        "/api/v1/server/log",
        "/api/v1/server/log/download",
        "/api/v1/server-machine/log",
    ] {
        let r = call(addr, "GET", path, admin, None).await;
        assert_eq!(
            r.status,
            403,
            "{path}: {}",
            String::from_utf8_lossy(&r.body)
        );
    }
    let r = call(addr, "GET", "/api/v1/outputs/status", admin, None).await;
    assert_eq!(r.status, 200);
    let audit = get_json_auth(addr, "/api/v1/site/audit?n=200", None).await;
    assert!(audit_has(&audit, "server/machine", |e| e["ok"] == false));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_launchers_log_unavailable_is_a_503() {
    let fx = fixture("site-admin-status-down");
    // Nothing listens there.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = l.local_addr().unwrap();
    drop(l);
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: SiteConfig::loopback(),
        launcher_api: format!("http://{nowhere}"),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let r = call(server.addr, "GET", "/api/v1/server-machine/log", None, None).await;
    assert_eq!(r.status, 503, "{}", String::from_utf8_lossy(&r.body));
    assert!(String::from_utf8_lossy(&r.body).contains("Launcher"));
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

/// The next text message as JSON (within 20 s).
async fn next_json(ws: &mut Ws) -> Value {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(20), ws.next())
            .await
            .expect("a message in time")
            .expect("open")
            .expect("a message");
        if let Message::Text(t) = m {
            return serde_json::from_str(t.as_str()).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_events_only_websocket_has_no_show_state() {
    let fx = fixture("site-admin-events");
    let server = start_site(&fx, true).await;
    let addr = server.addr;
    let key = pair(&server, "Office").await;
    let url = format!("ws://{addr}/api/v1/ws?protocolVersion=1&stream=events&token={key}");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "hello");

    // A site change and a configuration change come as events; the state never comes.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/name",
            Some(&key),
            Some(json!({"name": "Hillside Site"})),
        )
        .await,
        200,
        "rename the site",
    );
    ok(
        &call(
            addr,
            "POST",
            "/api/v1/outputs",
            Some(&key),
            Some(json!({
                "screen": fx.audience.id, "enabled": false,
                "transport": {"type": "idn", "sourceName": "Events Feed"}
            })),
        )
        .await,
        201,
        "an output",
    );
    let (mut site, mut doc) = (false, false);
    while !(site && doc) {
        let m = next_json(&mut ws).await;
        assert_ne!(m["type"], "state", "no show state: {m}");
        site |= m["type"] == "siteChanged";
        doc |= m["type"] == "documentChanged" && m["kind"] == "outputBinding";
    }
    // A command still gets its result (and no state before it).
    ws.send(Message::Text(
        json!({"type": "command", "id": 7, "command": {"type": "next"}})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    loop {
        let m = next_json(&mut ws).await;
        assert_ne!(m["type"], "state", "no show state: {m}");
        if m["type"] == "result" {
            assert_eq!(m["id"], 7);
            break;
        }
    }
    server.shutdown().await.unwrap();
    std::fs::remove_dir_all(&fx.dir).ok();
}

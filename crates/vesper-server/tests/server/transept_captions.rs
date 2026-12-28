//! Transept's captions over REST (`/api/v1/transept/captions…`, capability `transeptCaptions`):
//! the setup checked and kept; turning them on refused until they are set up; lines typed and
//! Vesper's live captions' final lines (from an external captioner) in the status, rolled up
//! to the lines set; a manual source ignoring Vesper's lines; cleared after the quiet seconds,
//! the last line kept; on and the setup kept across a restart; who may do what. Synthetic data
//! only (a camera without a picture). The closed captions in the encoded stream aren't read
//! back here (that needs a destination and an H.264 decoder that reads A/53).

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::site::SiteConfig;
use vesper_server::{RunningServer, ServerConfig, start};

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    if r.body.is_empty() {
        Value::Null
    } else {
        r.json()
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, &format!("/api/v1/transept{path}"), &[], body).await
}

/// Waits for the captions' status to match `pred` (within 20 s); the status then.
async fn captions_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if pred(&st) {
            return st["captions"].clone();
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn typed(addr: SocketAddr, text: &str) -> Resp {
    call(addr, "POST", "/captions/line", Some(json!({"text": text}))).await
}

/// A final line of Vesper's live captions, from an external captioner.
async fn vesper_line(addr: SocketAddr, text: &str) {
    let r = http(
        addr,
        "POST",
        "/api/v1/captions/lines",
        &[],
        Some(json!({"text": text, "final": true})),
    )
    .await;
    ok(&r, 204, "a Vesper caption line");
}

fn lines(c: &Value) -> Vec<String> {
    c["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn captions_are_set_up_turned_on_and_take_lines() {
    let fx = fixture("transept-captions");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await.to_string();
    assert!(caps.contains("transeptCaptions"), "{caps}");

    // Off and not set up by default.
    let c = get_json(addr, "/api/v1/transept/captions").await;
    assert_eq!(c["settings"]["mode"], "off");
    assert_eq!(c["settings"]["source"], "vesper");
    assert_eq!(c["settings"]["lines"], 2);
    assert_eq!(c["on"], false);
    assert_eq!(c["lines"], json!([]));
    assert!(c.get("lastLine").is_none());

    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn Transept on",
    );
    ok(
        &call(addr, "POST", "/cameras", Some(json!({"name": "Wide"}))).await,
        201,
        "a camera",
    );
    captions_until(addr, "running", |s| s["running"] == true).await;

    // Not set up: can't be turned on, nor typed into.
    let r = call(addr, "PUT", "/captions/on", Some(json!({"on": true}))).await;
    ok(&r, 409, "on while not set up");
    ok(&typed(addr, "Welcome").await, 409, "typed while not set up");

    // The setup checked: the field named.
    for (body, field) in [
        (
            json!({"mode": "both", "source": "vesper", "lines": 0, "clearAfterS": 6}),
            "lines",
        ),
        (
            json!({"mode": "both", "source": "vesper", "lines": 4, "clearAfterS": 6}),
            "lines",
        ),
        (
            json!({"mode": "both", "source": "vesper", "lines": 2, "clearAfterS": 61}),
            "clearAfterS",
        ),
    ] {
        let r = call(addr, "PUT", "/captions", Some(body.clone())).await;
        assert_eq!(ok(&r, 400, &body.to_string())["error"]["field"], field);
    }
    let setup = json!({"mode": "both", "source": "vesper", "lines": 2, "clearAfterS": 0});
    let c = ok(
        &call(addr, "PUT", "/captions", Some(setup.clone())).await,
        200,
        "set up",
    );
    assert_eq!(c["settings"], setup);
    assert_eq!(c["on"], false);
    // Set up but off: a typed line is refused.
    ok(&typed(addr, "Welcome").await, 409, "typed while off");

    let c = ok(
        &call(addr, "PUT", "/captions/on", Some(json!({"on": true}))).await,
        200,
        "on",
    );
    assert_eq!(c["on"], true);

    // Typed lines: checked, then shown, rolled up to two.
    for bad in ["", "   ", "a\u{7}b", &"x".repeat(201)] {
        let r = typed(addr, bad).await;
        assert_eq!(ok(&r, 400, bad)["error"]["field"], "text");
    }
    let c = ok(
        &typed(addr, "  Welcome   to the service ").await,
        200,
        "typed",
    );
    assert_eq!(lines(&c), ["Welcome to the service"]);
    assert_eq!(c["lastLine"], "Welcome to the service");
    ok(&typed(addr, "Please stand").await, 200, "typed");
    let c = ok(&typed(addr, "and sing").await, 200, "typed");
    assert_eq!(lines(&c), ["Please stand", "and sing"]);

    // Vesper's live captions (an external captioner's final lines) go to the stream too.
    let cfg = json!({"enabled": true, "source": {"type": "external"}, "maxLines": 2});
    let r = http(addr, "PUT", "/api/v1/captions/config", &[], Some(cfg)).await;
    ok(&r, 200, "Vesper's captions on");
    vesper_line(addr, "Grace and peace to you").await;
    let c = captions_until(addr, "Vesper's line", |s| {
        s["captions"]["lastLine"] == "Grace and peace to you"
    })
    .await;
    assert_eq!(lines(&c), ["and sing", "Grace and peace to you"]);
    // A draft never goes to the stream.
    let r = http(
        addr,
        "POST",
        "/api/v1/captions/lines",
        &[],
        Some(json!({"text": "Grace and pe", "final": false})),
    )
    .await;
    ok(&r, 204, "a draft");

    // A manual source: Vesper's lines are dropped, typed ones still go.
    let manual = json!({"mode": "both", "source": "manual", "lines": 3, "clearAfterS": 1});
    ok(
        &call(addr, "PUT", "/captions", Some(manual.clone())).await,
        200,
        "manual",
    );
    vesper_line(addr, "Not for the stream").await;
    let c = ok(&typed(addr, "Typed by hand").await, 200, "typed");
    assert_eq!(c["lastLine"], "Typed by hand");
    assert!(
        !lines(&c).contains(&"Not for the stream".to_string()),
        "{c}"
    );
    // Cleared after a quiet second; the last line stays.
    let c = captions_until(addr, "cleared", |s| s["captions"]["lines"] == json!([])).await;
    assert_eq!(c["lastLine"], "Typed by hand");

    // Kept across a restart: the setup and on.
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let c = captions_until(addr, "back", |s| s["running"] == true).await;
    assert_eq!(c["settings"], manual);
    assert_eq!(c["on"], true);
    assert_eq!(c["lines"], json!([]));

    // Off: lines refused; the mode off turns nothing on.
    let c = ok(
        &call(addr, "PUT", "/captions/on", Some(json!({"on": false}))).await,
        200,
        "off",
    );
    assert_eq!(c["on"], false);
    ok(&typed(addr, "Hello").await, 409, "typed while off");

    // Transept off: typed lines refused even with captions on.
    ok(
        &call(addr, "PUT", "/captions/on", Some(json!({"on": true}))).await,
        200,
        "on",
    );
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": false}))).await,
        200,
        "Transept off",
    );
    ok(
        &typed(addr, "Hello").await,
        409,
        "typed while Transept is off",
    );
    server.shutdown().await.unwrap();
}

/// Pairs a client with the server's pairing code; its key.
async fn pair(server: &RunningServer, name: &str) -> String {
    let r = http(
        server.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": server.pairing_code(), "clientName": name})),
    )
    .await;
    ok(&r, 200, "pair")["token"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn operators_turn_captions_on_and_type_admins_set_them_up() {
    use crate::site::{call, operator_pcs};
    let fx = fixture("transept-captions-roles");
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: false,
        mdns: false,
        site: SiteConfig::loopback(),
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts");
    let addr = server.addr;
    let a = pair(&server, "Booth").await;
    let b = pair(&server, "Tablet").await;
    let (a_key, b) = (a.as_str(), Some(b.as_str()));
    let t = |p: &str| format!("/api/v1/transept{p}");
    ok(
        &call(
            addr,
            "PUT",
            &t(""),
            Some(a_key),
            Some(json!({"enabled": true})),
        )
        .await,
        200,
        "turn it on",
    );
    ok(
        &call(
            addr,
            "POST",
            &t("/cameras"),
            Some(a_key),
            Some(json!({"name": "Wide"})),
        )
        .await,
        201,
        "a camera",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = ok(
            &call(addr, "GET", &t(""), Some(a_key), None).await,
            200,
            "status",
        );
        if st["running"] == true {
            break;
        }
        assert!(Instant::now() < deadline, "the engine starts: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let setup = json!({"mode": "closed", "source": "manual", "lines": 2, "clearAfterS": 6});
    // Access "open": a paired PC is the site's admin and sets them up.
    ok(
        &call(
            addr,
            "PUT",
            &t("/captions"),
            Some(a_key),
            Some(setup.clone()),
        )
        .await,
        200,
        "set up",
    );
    assert_eq!(
        call(addr, "GET", &t("/captions"), None, None).await.status,
        401
    );
    // Every PC an operator: on, off and typing, not the setup.
    operator_pcs(addr, Some(a_key)).await;
    for (method, path, body) in [
        ("PUT", t("/captions/on"), Some(json!({"on": true}))),
        (
            "POST",
            t("/captions/line"),
            Some(json!({"text": "Welcome"})),
        ),
        ("GET", t("/captions"), None),
        ("PUT", t("/captions/on"), Some(json!({"on": false}))),
    ] {
        let r = call(addr, method, &path, b, body).await;
        ok(&r, 200, &format!("an operator {method} {path}"));
    }
    let r = call(addr, "PUT", &t("/captions"), b, Some(setup)).await;
    assert_eq!(r.status, 403, "an operator may not set captions up");
    server.shutdown().await.unwrap();
}

//! Transept's rundowns over REST (`/api/v1/transept/rundowns…`, `/api/v1/transept/rundown…`,
//! capability `transeptRundowns`): made, checked, changed, reordered, duplicated and removed;
//! the active rundown stepped through (an item's scene on preview, never program), an item on
//! air when its scene goes to program (a take, a cut, two items on one scene), held when a
//! scene picked by hand goes to program; an item's own transition set and the one from before
//! put back; a scene and a camera a rundown uses refused; kept across a server restart; who
//! may do what. Synthetic data only (cameras without pictures).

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

async fn made(addr: SocketAddr, path: &str, body: Value) -> Value {
    ok(
        &call(addr, "POST", path, Some(body.clone())).await,
        201,
        &format!("POST {path} {body}"),
    )
}

/// Waits for the Transept status to match `pred` (within 20 s); the status then.
async fn status_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, "/api/v1/transept").await;
        if pred(&st) {
            return st;
        }
        assert!(Instant::now() < deadline, "{what}: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

/// The scene made for camera `cam`.
fn scene_of(st: &Value, cam: &str) -> String {
    st["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["camera"] == cam)
        .map(id)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn rundowns_are_kept_and_stepped_through() {
    let fx = fixture("transept-rundowns");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await.to_string();
    assert!(caps.contains("transeptRundowns"), "{caps}");
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn it on",
    );
    let wide = id(&made(addr, "/cameras", json!({"name": "Wide"})).await);
    let pulpit = id(&made(addr, "/cameras", json!({"name": "Pulpit"})).await);
    let st = status_until(addr, "running", |s| s["running"] == true).await;
    let (s_wide, s_pulpit) = (scene_of(&st, &wide), scene_of(&st, &pulpit));
    assert_eq!(st["rundowns"], json!([]));
    assert_eq!(st["rundown"], json!({}));
    let mix = st["switcher"]["transition"].clone();
    assert_eq!(mix["kind"], "mix");

    // Checked: the field named.
    for (body, field) in [
        (json!({"name": "", "items": []}), "name"),
        (json!({"name": "A", "date": "12/06/2026"}), "date"),
        (
            json!({"name": "A", "items": [{"title": "Hi", "scene": "nope"}]}),
            "items[0].scene",
        ),
        (
            json!({"name": "A", "items": [{"title": "Hi", "scene": s_wide}, {"title": " ", "scene": s_wide}]}),
            "items[1].title",
        ),
        (
            json!({"name": "A", "items": [{"title": "Hi", "scene": s_wide, "length": 0}]}),
            "items[0].length",
        ),
        (
            json!({"name": "A", "items": [{"title": "Hi", "scene": s_wide,
                "transition": {"kind": "mix", "durationMs": 20}}]}),
            "items[0].transition.durationMs",
        ),
    ] {
        let r = call(addr, "POST", "/rundowns", Some(body.clone())).await;
        assert_eq!(ok(&r, 400, &body.to_string())["error"]["field"], field);
    }

    // A rundown: welcome on the wide shot, then two items on the pulpit (the second with its
    // own wipe).
    let wipe = json!({"kind": "wipeLeft", "durationMs": 800});
    let r = made(
        addr,
        "/rundowns",
        json!({"name": "Morning", "date": "2026-12-06", "items": [
            {"title": "Welcome", "scene": s_wide, "length": 120, "notes": "Lights up first"},
            {"title": "Reading", "scene": s_pulpit, "length": 300},
            {"title": "Talk", "scene": s_pulpit, "transition": wipe},
        ]}),
    )
    .await;
    let rid = id(&r);
    assert_eq!(r["date"], "2026-12-06");
    let items: Vec<String> = r["items"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(items.len(), 3);
    assert_eq!(r["items"][0]["notes"], "Lights up first");
    assert_eq!(r["items"][2]["notes"], "");

    // Steps without an active rundown: 409.
    ok(
        &call(addr, "POST", "/rundown/next", None).await,
        409,
        "none active",
    );
    let s = ok(
        &call(addr, "PUT", "/rundown", Some(json!({"rundown": rid}))).await,
        200,
        "active",
    );
    assert_eq!(s, json!({"rundown": rid, "next": items[0]}));
    ok(
        &call(addr, "POST", "/rundown/previous", None).await,
        409,
        "nothing before the first",
    );

    // The engine starts with a scene on program (the first camera's): the pulpit there, so
    // Welcome's scene going to preview is seen not to reach program.
    ok(
        &call(addr, "POST", "/program", Some(json!({"scene": s_pulpit}))).await,
        200,
        "pulpit on program",
    );
    status_until(addr, "pulpit on program", |s| {
        s["switcher"]["program"] == s_pulpit.as_str()
    })
    .await;

    // Next: Welcome's scene on preview, not program.
    let s = ok(
        &call(addr, "POST", "/rundown/next", None).await,
        200,
        "next",
    );
    assert_eq!(s["cued"], items[0].as_str());
    assert_eq!(s["next"], items[1].as_str());
    assert!(s.get("onAir").is_none(), "{s}");
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["switcher"]["preview"], s_wide.as_str());
    assert_ne!(st["switcher"]["program"], s_wide.as_str());

    // Take: on air, with the time it went.
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    ok(&call(addr, "POST", "/take", None).await, 200, "take");
    let st = status_until(addr, "Welcome on air", |s| {
        s["switcher"]["program"] == s_wide.as_str() && s["rundown"]["onAir"] == items[0].as_str()
    })
    .await;
    let since = st["rundown"]["onAirSince"].as_u64().unwrap();
    assert!(since + 1000 >= before, "{since} {before}");
    assert!(st["rundown"].get("held").is_none());

    // Next and a cut: Reading on air.
    ok(
        &call(addr, "POST", "/rundown/next", None).await,
        200,
        "next",
    );
    ok(&call(addr, "POST", "/cut", None).await, 200, "cut");
    status_until(addr, "Reading on air", |s| {
        s["rundown"]["onAir"] == items[1].as_str()
    })
    .await;

    // Talk is on the same scene: going to it sets its wipe; a cut puts it on air though the
    // program bus doesn't change.
    let s = ok(
        &call(addr, "POST", "/rundown/next", None).await,
        200,
        "next",
    );
    assert!(s.get("next").is_none(), "the end: {s}");
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["switcher"]["transition"], wipe);
    ok(&call(addr, "POST", "/cut", None).await, 200, "cut");
    let st = status_until(addr, "Talk on air", |s| {
        s["rundown"]["onAir"] == items[2].as_str()
    })
    .await;
    assert_eq!(st["switcher"]["program"], s_pulpit.as_str());
    ok(
        &call(addr, "POST", "/rundown/next", None).await,
        409,
        "past the last item",
    );

    // A scene picked by hand to program: held, the item and its time kept.
    ok(
        &call(addr, "POST", "/program", Some(json!({"scene": s_wide}))).await,
        200,
        "program by hand",
    );
    let st = status_until(addr, "held", |s| s["rundown"]["held"] == true).await;
    assert_eq!(st["rundown"]["onAir"], items[2].as_str());

    // Back to Reading: the transition from before the wipe put back.
    let s = ok(
        &call(addr, "POST", "/rundown/previous", None).await,
        200,
        "previous",
    );
    assert_eq!(s["cued"], items[1].as_str());
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["switcher"]["transition"], mix);
    assert_eq!(st["switcher"]["preview"], s_pulpit.as_str());
    // Go to an item by its ID; one not in the rundown is 404.
    let s = ok(
        &call(addr, "POST", "/rundown/go", Some(json!({"item": items[0]}))).await,
        200,
        "go",
    );
    assert_eq!(s["cued"], items[0].as_str());
    ok(
        &call(addr, "POST", "/rundown/go", Some(json!({"item": "nope"}))).await,
        404,
        "no such item",
    );

    // In use: the pulpit camera (its scene) and the wide scene can't go.
    let r = call(addr, "DELETE", &format!("/cameras/{pulpit}"), None).await;
    let e = ok(&r, 409, "the camera's scene is in a rundown");
    assert!(
        e["error"]["message"].as_str().unwrap().contains("Morning"),
        "{e}"
    );

    // Changed whole: the items' IDs kept; reordered; duplicated.
    let mut body = json!({"name": "Morning service", "date": "2026-12-06", "items": r_items(&get_json(addr, &format!("/api/v1/transept/rundowns/{rid}")).await)});
    body["items"][1]["title"] = json!("Bible reading");
    let r = ok(
        &call(addr, "PUT", &format!("/rundowns/{rid}"), Some(body)).await,
        200,
        "update",
    );
    assert_eq!(r["name"], "Morning service");
    assert_eq!(r["items"][1]["id"], items[1].as_str());
    assert_eq!(r["items"][1]["title"], "Bible reading");
    let order = json!({"items": [items[2], items[0], items[1]]});
    let r = ok(
        &call(
            addr,
            "PUT",
            &format!("/rundowns/{rid}/item-order"),
            Some(order),
        )
        .await,
        200,
        "item order",
    );
    assert_eq!(r["items"][0]["id"], items[2].as_str());
    ok(
        &call(
            addr,
            "PUT",
            &format!("/rundowns/{rid}/item-order"),
            Some(json!({"items": [items[0]]})),
        )
        .await,
        400,
        "every item once",
    );
    let copy = made(addr, &format!("/rundowns/{rid}/duplicate"), json!(null)).await;
    assert_eq!(copy["name"], "Morning service copy");
    assert_eq!(copy["items"].as_array().unwrap().len(), 3);
    assert_ne!(copy["items"][0]["id"], items[2].as_str());
    assert_eq!(
        call(addr, "DELETE", &format!("/rundowns/{}", id(&copy)), None)
            .await
            .status,
        204
    );
    let list = get_json(addr, "/api/v1/transept/rundowns").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    server.shutdown().await.unwrap();

    // Kept across a restart; no rundown active then.
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "back", |s| s["running"] == true).await;
    assert_eq!(st["rundowns"][0]["name"], "Morning service");
    assert_eq!(st["rundowns"][0]["items"][0]["id"], items[2].as_str());
    assert_eq!(st["rundown"], json!({}));
    // Removing the active rundown lets it go.
    ok(
        &call(addr, "PUT", "/rundown", Some(json!({"rundown": rid}))).await,
        200,
        "active",
    );
    assert_eq!(
        call(addr, "DELETE", &format!("/rundowns/{rid}"), None)
            .await
            .status,
        204
    );
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(st["rundown"], json!({}));
    // Now the camera may go.
    assert_eq!(
        call(addr, "DELETE", &format!("/cameras/{pulpit}"), None)
            .await
            .status,
        204
    );
    server.shutdown().await.unwrap();
}

/// A rundown's items as a request's.
fn r_items(r: &Value) -> Value {
    r["items"].clone()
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
async fn operators_step_and_admins_write_rundowns() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-rundowns-roles");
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
    // The engine running (going to an item puts its scene on its preview).
    let deadline = Instant::now() + Duration::from_secs(20);
    let st = loop {
        let st = ok(
            &call(addr, "GET", &t(""), Some(a_key), None).await,
            200,
            "status",
        );
        if st["running"] == true {
            break st;
        }
        assert!(Instant::now() < deadline, "the engine starts: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let scene = id(&st["scenes"][0]);
    // Access "open": a paired PC is the site's admin and writes rundowns.
    let r = ok(
        &call(
            addr,
            "POST",
            &t("/rundowns"),
            Some(a_key),
            Some(json!({"name": "Evening", "items": [{"title": "Open", "scene": scene}]})),
        )
        .await,
        201,
        "a rundown",
    );
    let rid = id(&r);
    let item = id(&r["items"][0]);

    assert_eq!(
        call(addr, "GET", &t("/rundowns"), None, None).await.status,
        401
    );
    // Every PC an operator: the show, not the rundowns.
    operator_pcs(addr, Some(a_key)).await;
    for (method, path, body) in [
        ("PUT", t("/rundown"), Some(json!({"rundown": rid}))),
        ("POST", t("/rundown/go"), Some(json!({"item": item}))),
        ("POST", t("/rundown/previous"), None),
        ("GET", t("/rundown"), None),
        ("GET", t("/rundowns"), None),
    ] {
        let r = call(addr, method, &path, b, body).await;
        // `previous` from the first item: refused as a step, not for the role.
        let want = if path.ends_with("/previous") {
            409
        } else {
            200
        };
        ok(&r, want, &format!("an operator {method} {path}"));
    }
    for (method, path, body) in [
        (
            "POST",
            t("/rundowns"),
            Some(json!({"name": "X", "items": []})),
        ),
        (
            "PUT",
            t(&format!("/rundowns/{rid}")),
            Some(json!({"name": "X", "items": []})),
        ),
        ("DELETE", t(&format!("/rundowns/{rid}")), None),
        ("POST", t(&format!("/rundowns/{rid}/duplicate")), None),
        (
            "PUT",
            t(&format!("/rundowns/{rid}/item-order")),
            Some(json!({"items": [item]})),
        ),
    ] {
        let r = call(addr, method, &path, b, body).await;
        assert_eq!(r.status, 403, "an operator may not {method} {path}");
    }
    // An admin may, and it's audited.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            &t(&format!("/rundowns/{rid}")),
            Some(&admin),
            Some(json!({"name": "Evening 2", "items": [{"id": item, "title": "Open", "scene": scene}]})),
        )
        .await,
        200,
        "an admin changes the rundown",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    for action in ["transept.rundown.add", "transept.rundown.update"] {
        assert!(text.contains(action), "{action}: {text}");
    }
    assert!(
        !text.contains("transept.rundown.go"),
        "steps aren't audited"
    );
    server.shutdown().await.unwrap();
}

//! Transept's scene thumbnails and the multiview's layout (capability `transeptThumbs`): a
//! scene's picture drawn by the engine, kept (the same picture, `304` on its tag) until it is
//! drawn again after the refresh time; `404`/`409` for no such scene and the engine off; the
//! layouts `scenes`, `cameras`, `buses` and `all` as the status's `multiview`, following scenes
//! added and reordered and kept across a server restart; who may do what. Synthetic inputs only.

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
    if r.body.is_empty() || r.header("content-type") == Some("image/jpeg") {
        Value::Null
    } else {
        r.json()
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, &format!("/api/v1/transept{path}"), &[], body).await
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

/// The multiview's tiles below preview and program, as `kind:id`.
fn below(st: &Value) -> Vec<String> {
    st["multiview"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["kind"] != "program" && t["kind"] != "preview")
        .map(|t| {
            format!(
                "{}:{}",
                t["kind"].as_str().unwrap(),
                t["id"].as_str().unwrap_or("")
            )
        })
        .collect()
}

fn has_buses(st: &Value) -> bool {
    let kinds: Vec<&str> = st["multiview"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["kind"].as_str())
        .collect();
    kinds.contains(&"program") && kinds.contains(&"preview")
}

fn ids(st: &Value, list: &str) -> Vec<String> {
    st[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect()
}

async fn layout(addr: SocketAddr, layout: &str) -> Value {
    ok(
        &call(addr, "PUT", "/multiview", Some(json!({ "layout": layout }))).await,
        200,
        layout,
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn scene_thumbnails_and_the_multiview_layout() {
    let fx = fixture("transept-thumbs");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await.to_string();
    assert!(caps.contains("transeptThumbs"), "{caps}");
    assert_eq!(
        call(addr, "GET", "/scenes/nope/thumbnail", None)
            .await
            .status,
        404,
        "no such scene"
    );
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn it on",
    );
    for name in ["Wide", "Close"] {
        ok(
            &call(addr, "POST", "/cameras", Some(json!({ "name": name }))).await,
            201,
            name,
        );
    }
    let st = status_until(addr, "two scenes on the multiview", |s| {
        s["running"] == true
            && s["scenes"].as_array().is_some_and(|a| a.len() == 2)
            && below(s).iter().filter(|t| t.starts_with("scene:")).count() == 2
    })
    .await;
    assert_eq!(st["multiviewLayout"], "all", "the default");
    let scenes = ids(&st, "scenes");
    let cameras = ids(&st, "cameras");

    // A thumbnail: a JPEG, kept (the same tag, 304) until the refresh time has passed.
    let path = format!("/scenes/{}/thumbnail", scenes[0]);
    let r = call(addr, "GET", &path, None).await;
    ok(&r, 200, "a thumbnail");
    assert_eq!(r.header("content-type"), Some("image/jpeg"));
    assert_eq!(&r.body[..2], &[0xFF, 0xD8], "a JPEG");
    let tag = r.header("etag").expect("a tag").to_string();
    let again = call(addr, "GET", &path, None).await;
    assert_eq!(again.header("etag"), Some(tag.as_str()), "kept");
    let same = http(
        addr,
        "GET",
        &format!("/api/v1/transept{path}"),
        &[("If-None-Match", tag.as_str())],
        None,
    )
    .await;
    assert_eq!(same.status, 304, "the same picture");
    tokio::time::sleep(
        vesper_server::switcher::transept::THUMB_REFRESH + Duration::from_millis(100),
    )
    .await;
    let later = call(addr, "GET", &path, None).await;
    ok(&later, 200, "drawn again");
    assert_ne!(later.header("etag"), Some(tag.as_str()), "a new drawing");
    assert_eq!(
        call(addr, "GET", "/scenes/nope/thumbnail", None)
            .await
            .status,
        404
    );

    // The scenes only, in their order; a scene added and the order changed follow.
    let st = layout(addr, "scenes").await;
    assert_eq!(st["multiviewLayout"], "scenes");
    assert!(has_buses(&st), "{st}");
    let want: Vec<String> = scenes.iter().map(|s| format!("scene:{s}")).collect();
    assert_eq!(below(&st), want);
    ok(
        &call(addr, "POST", "/cameras", Some(json!({"name": "Side"}))).await,
        201,
        "a third camera",
    );
    let st = status_until(addr, "its scene on the multiview", |s| {
        below(s).len() == 3 && below(s).iter().all(|t| t.starts_with("scene:"))
    })
    .await;
    let mut order = ids(&st, "scenes");
    order.reverse();
    ok(
        &call(
            addr,
            "PUT",
            "/scene-order",
            Some(json!({ "scenes": order })),
        )
        .await,
        200,
        "reordered",
    );
    let want: Vec<String> = order.iter().map(|s| format!("scene:{s}")).collect();
    status_until(addr, "the new order", |s| below(s) == want).await;

    // The cameras only.
    let st = layout(addr, "cameras").await;
    let cams = ids(&st, "cameras");
    assert_eq!(cams[..2], cameras[..]);
    let want: Vec<String> = cams.iter().map(|c| format!("camera:{c}")).collect();
    assert_eq!(below(&st), want);

    // Preview and program alone.
    let st = layout(addr, "buses").await;
    assert_eq!(st["multiview"].as_array().unwrap().len(), 2, "{st}");
    assert!(has_buses(&st));
    // Kept across a restart.
    server.shutdown().await.unwrap();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "running again", |s| {
        s["running"] == true && !s["multiview"].as_array().unwrap().is_empty()
    })
    .await;
    assert_eq!(st["multiviewLayout"], "buses");
    assert_eq!(st["multiview"].as_array().unwrap().len(), 2, "{st}");

    // The engine's own again: every camera and scene.
    let st = layout(addr, "all").await;
    assert_eq!(st["multiviewLayout"], "all");
    let b = below(&st);
    assert!(
        b.iter().filter(|t| t.starts_with("scene:")).count() == 3,
        "{b:?}"
    );
    assert!(
        b.iter().filter(|t| t.starts_with("camera:")).count() == 3,
        "{b:?}"
    );
    assert_eq!(
        call(addr, "PUT", "/multiview", Some(json!({"layout": "grid"})))
            .await
            .status,
        400,
        "no such layout"
    );

    // Off: no pictures.
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": false}))).await,
        200,
        "off",
    );
    let r = call(
        addr,
        "GET",
        &format!("/scenes/{}/thumbnail", scenes[0]),
        None,
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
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
async fn operators_see_thumbnails_and_admins_choose_the_layout() {
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-thumbs-roles");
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
        "on",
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
    let scene = loop {
        let st = ok(
            &call(addr, "GET", &t(""), Some(a_key), None).await,
            200,
            "status",
        );
        if st["running"] == true && st["scenes"][0]["id"].is_string() {
            break st["scenes"][0]["id"].as_str().unwrap().to_string();
        }
        assert!(Instant::now() < deadline, "running: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    operator_pcs(addr, Some(a_key)).await;
    let r = call(
        addr,
        "GET",
        &t(&format!("/scenes/{scene}/thumbnail")),
        b,
        None,
    )
    .await;
    assert_eq!(r.status, 200, "an operator sees a thumbnail");
    // A key in the query, as an <img> sends it.
    let r = http(
        addr,
        "GET",
        &format!(
            "/api/v1/transept/scenes/{scene}/thumbnail?token={}",
            b.unwrap()
        ),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "with the key in the query");
    let r = call(
        addr,
        "PUT",
        &t("/multiview"),
        b,
        Some(json!({"layout": "scenes"})),
    )
    .await;
    assert_eq!(r.status, 403, "an operator may not choose the layout");
    // With operator PCs set up, the admin unlocks first.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            &t("/multiview"),
            Some(&admin),
            Some(json!({"layout": "scenes"})),
        )
        .await,
        200,
        "an admin chooses it",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    assert!(text.contains("transept.multiview"), "{text}");
    server.shutdown().await.unwrap();
}

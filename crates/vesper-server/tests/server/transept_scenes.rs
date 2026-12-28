//! Transept's library over REST (`/api/v1/transept/…`, capability `transeptLibrary`): inputs
//! (colours, titles, a network source that isn't there, a camera's preset), scenes made here
//! with placed layers, a camera's scene duplicated, layers and global layers shown and
//! hidden, a title's text changed live, the scene order, the luma wipe on a pattern input,
//! what is in use refused, the multiview's tiles in the status, everything kept across a
//! server restart, and who may do what. Synthetic inputs only (colours, titles, a camera
//! without a picture).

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

/// Ends the test process if the test is still running after `secs` (a deadlocked request
/// would otherwise hang it, and the runtime waits for its blocking threads): drop the guard
/// when done.
struct Watchdog(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Watchdog {
    fn new(what: &'static str, secs: u64) -> Self {
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d = done.clone();
        std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < until {
                if d.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            eprintln!("{what}: still running after {secs} s (a deadlock?): failing");
            std::process::exit(101);
        });
        Watchdog(done)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn inputs_scenes_layers_and_titles_over_rest() {
    let _watchdog = Watchdog::new("inputs_scenes_layers_and_titles_over_rest", 240);
    let fx = fixture("transept-library");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await.to_string();
    assert!(caps.contains("transeptLibrary"), "{caps}");
    ok(
        &call(addr, "PUT", "", Some(json!({"enabled": true}))).await,
        200,
        "turn it on",
    );
    let cam = id(&made(addr, "/cameras", json!({"name": "Wide"})).await);

    // Inputs.
    let colour = made(
        addr,
        "/inputs",
        json!({"name": "Backdrop", "source": {"kind": "colour", "colour": "#204060"}}),
    )
    .await;
    assert_eq!(colour["source"]["colour"], "#204060");
    let backdrop = id(&colour);
    let title = made(
        addr,
        "/inputs",
        json!({"name": "Lower third", "source": {"kind": "title", "title":
            {"style": "lowerThird", "text": "A Speaker", "subtext": "Guest"}}}),
    )
    .await;
    let lower = id(&title);
    let logo = id(&made(
        addr,
        "/inputs",
        json!({"name": "Logo", "source": {"kind": "title", "title": {"style": "top", "text": "Logo"}}}),
    )
    .await);
    made(
        addr,
        "/inputs",
        json!({"name": "Away", "source": {"kind": "network", "source": "HOST (Not here)"}}),
    )
    .await;
    let preset = id(&made(
        addr,
        "/inputs",
        json!({"name": "Wide pulpit", "source": {"kind": "preset", "camera": cam, "preset": 3}}),
    )
    .await);
    for (body, status, field) in [
        (
            json!({"name": "backdrop", "source": {"kind": "colour", "colour": "#000000"}}),
            409,
            "name",
        ),
        (
            json!({"name": "X", "source": {"kind": "colour", "colour": "blue"}}),
            400,
            "source.colour",
        ),
        (
            json!({"name": "X", "source": {"kind": "preset", "camera": cam, "preset": 17}}),
            400,
            "source.preset",
        ),
        (
            json!({"name": "X", "source": {"kind": "screen", "screen": "00000000-0000-4000-8000-000000000000"}}),
            400,
            "source.screen",
        ),
        (
            json!({"name": "X", "source": {"kind": "still", "media": "00000000-0000-4000-8000-000000000000"}}),
            400,
            "source.media",
        ),
    ] {
        let r = call(addr, "POST", "/inputs", Some(body.clone())).await;
        let e = ok(&r, status, &body.to_string());
        assert_eq!(e["error"]["field"], field, "{body}: {e}");
    }
    let list = get_json(addr, "/api/v1/transept/inputs").await;
    assert_eq!(list.as_array().unwrap().len(), 5, "{list}");
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|i| i.get("problem").is_none()),
        "{list}"
    );

    // A scene made here: the backdrop, the camera's preset in a box, the lower third.
    let scene = made(
        addr,
        "/scenes",
        json!({"name": "Talk", "layers": [
            {"source": {"kind": "input", "input": backdrop}},
            {"source": {"kind": "input", "input": preset}, "rect": [0.05, 0.05, 0.6, 0.6],
             "crop": [0.1, 0.1, 0.9, 0.9], "opacity": 0.9, "name": "Pulpit"},
            {"source": {"kind": "input", "input": lower}, "fade": 1.0},
        ]}),
    )
    .await;
    let talk = id(&scene);
    let layers = scene["layers"].as_array().unwrap();
    let ids: Vec<u64> = layers.iter().map(|l| l["id"].as_u64().unwrap()).collect();
    assert!(ids.iter().all(|i| *i > 0), "{scene}");
    assert_eq!(layers[0]["rect"], json!([0.0, 0.0, 1.0, 1.0]), "defaults");
    assert_eq!(layers[0]["visible"], true);
    // Bad scenes.
    for (body, field) in [
        (json!({"name": "", "layers": []}), "name"),
        (
            json!({"name": "Bad", "layers": [{"source": {"kind": "input", "input": "nope"}}]}),
            "layers[0].source",
        ),
        (
            json!({"name": "Bad", "layers": [{"source": {"kind": "colour", "colour": "#000000"}, "rect": [0, 0, -1, 1]}]}),
            "layers[0].rect",
        ),
    ] {
        let e = ok(
            &call(addr, "POST", "/scenes", Some(body.clone())).await,
            400,
            &body.to_string(),
        );
        assert_eq!(e["error"]["field"], field, "{body}: {e}");
    }
    // Changed whole: the layers' numbers kept.
    let mut layers2: Vec<Value> = layers.to_vec();
    layers2[1]["opacity"] = json!(0.5);
    layers2.push(
        json!({"source": {"kind": "colour", "colour": "#ff0000"}, "rect": [0.9, 0.9, 0.05, 0.05]}),
    );
    let changed = ok(
        &call(
            addr,
            "PUT",
            &format!("/scenes/{talk}"),
            Some(json!({"name": "Talk", "layers": layers2})),
        )
        .await,
        200,
        "scene changed",
    );
    assert_eq!(changed["layers"][1]["id"], ids[1]);
    assert_eq!(changed["layers"][1]["opacity"], 0.5);
    let new_layer = changed["layers"][3]["id"].as_u64().unwrap();
    assert!(!ids.contains(&new_layer), "a new number: {changed}");

    // A camera's scene isn't edited; duplicated, it is.
    let st = get_json(addr, "/api/v1/transept").await;
    let cam_scene = st["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["camera"] == cam.as_str())
        .map(id)
        .unwrap();
    let r = call(
        addr,
        "PUT",
        &format!("/scenes/{cam_scene}"),
        Some(json!({"name": "Mine", "layers": []})),
    )
    .await;
    ok(&r, 409, "a camera's scene");
    assert_eq!(
        call(addr, "DELETE", &format!("/scenes/{cam_scene}"), None)
            .await
            .status,
        409
    );
    let copy = made(addr, &format!("/scenes/{cam_scene}/duplicate"), json!({})).await;
    assert_eq!(copy["name"], "Wide copy");
    assert!(copy.get("camera").is_none(), "{copy}");
    assert_eq!(copy["layers"][0]["source"]["camera"], cam.as_str());
    let copy_id = id(&copy);

    // On the buses.
    ok(
        &call(addr, "POST", "/preview", Some(json!({"scene": talk}))).await,
        200,
        "preview",
    );
    ok(
        &call(addr, "POST", "/cut", Some(json!({}))).await,
        200,
        "cut",
    );
    status_until(addr, "Talk on program", |s| {
        s["switcher"]["program"] == talk.as_str()
    })
    .await;

    // A layer shown and hidden by an operator (with its fade); kept.
    let lower_layer = ids[2];
    let s = ok(
        &call(
            addr,
            "POST",
            &format!("/scenes/{talk}/layers/{lower_layer}/visible"),
            Some(json!({"on": false})),
        )
        .await,
        200,
        "hide the lower third",
    );
    assert_eq!(s["layers"][2]["visible"], false);
    ok(
        &call(
            addr,
            "POST",
            &format!("/scenes/{talk}/layers/999/visible"),
            Some(json!({"on": true})),
        )
        .await,
        404,
        "no such layer",
    );

    // A title's text, live.
    let t = ok(
        &call(
            addr,
            "PUT",
            &format!("/inputs/{lower}/text"),
            Some(json!({"text": "Another Speaker"})),
        )
        .await,
        200,
        "title text",
    );
    assert_eq!(t["source"]["title"]["text"], "Another Speaker");
    assert_eq!(t["source"]["title"]["subtext"], "Guest");
    ok(
        &call(
            addr,
            "PUT",
            &format!("/inputs/{backdrop}/text"),
            Some(json!({"text": "x"})),
        )
        .await,
        409,
        "not a title",
    );

    // A global layer: over every scene, hidden and shown by operators.
    let g = made(
        addr,
        "/global-layers",
        json!({"source": {"kind": "input", "input": logo}, "rect": [0.0, 0.0, 1.0, 0.15], "name": "Logo"}),
    )
    .await;
    let gid = g["id"].as_u64().unwrap();
    let g2 = ok(
        &call(
            addr,
            "POST",
            &format!("/global-layers/{gid}/visible"),
            Some(json!({"on": false})),
        )
        .await,
        200,
        "hide the logo",
    );
    assert_eq!(g2["visible"], false);
    let e = ok(
        &call(
            addr,
            "POST",
            "/global-layers",
            Some(json!({"source": {"kind": "scene", "scene": talk}})),
        )
        .await,
        400,
        "a global layer showing a scene",
    );
    assert_eq!(e["error"]["field"], "layer.source");

    // In use: refused, naming the user.
    let e = ok(
        &call(addr, "DELETE", &format!("/inputs/{logo}"), None).await,
        409,
        "the logo is in use",
    );
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("global layer"),
        "{e}"
    );
    let e = ok(
        &call(addr, "DELETE", &format!("/cameras/{cam}"), None).await,
        409,
        "the camera is in use",
    );
    assert!(
        e["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Wide pulpit"),
        "{e}"
    );

    // The luma wipe on a pattern input.
    let e = ok(
        &call(
            addr,
            "PUT",
            "/transition",
            Some(json!({"kind": "luma", "durationMs": 800})),
        )
        .await,
        400,
        "a luma wipe without its pattern",
    );
    assert_eq!(e["error"]["field"], "pattern");
    let luma = json!({"kind": "luma", "durationMs": 800, "soft": 0.5, "pattern": backdrop, "invert": true});
    ok(
        &call(addr, "PUT", "/transition", Some(luma.clone())).await,
        200,
        "a luma wipe",
    );

    // The scene order.
    let st = get_json(addr, "/api/v1/transept").await;
    let mut order: Vec<String> = st["scenes"].as_array().unwrap().iter().map(id).collect();
    order.reverse();
    let scenes = ok(
        &call(addr, "PUT", "/scene-order", Some(json!({"scenes": order}))).await,
        200,
        "reorder",
    );
    let got: Vec<String> = scenes.as_array().unwrap().iter().map(id).collect();
    assert_eq!(got, order);
    ok(
        &call(
            addr,
            "PUT",
            "/scene-order",
            Some(json!({"scenes": [order[0]]})),
        )
        .await,
        400,
        "a partial order",
    );

    // The multiview's tiles name the scenes and inputs on it.
    let st = status_until(addr, "the multiview's layout", |s| {
        s["multiview"].as_array().is_some_and(|m| {
            m.iter()
                .any(|t| t["kind"] == "scene" && t["id"] == talk.as_str())
        })
    })
    .await;
    let tiles = st["multiview"].as_array().unwrap();
    assert!(tiles.iter().any(|t| t["kind"] == "program"), "{st}");
    assert!(
        tiles
            .iter()
            .all(|t| t["rect"].as_array().is_some_and(|r| r.len() == 4)),
        "{st}"
    );

    // Removing: the copy, then (out of use) an input.
    assert_eq!(
        call(addr, "DELETE", &format!("/scenes/{copy_id}"), None)
            .await
            .status,
        204
    );
    let away = get_json(addr, "/api/v1/transept/inputs").await;
    let away = away
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Away")
        .map(id)
        .unwrap();
    assert_eq!(
        call(addr, "DELETE", &format!("/inputs/{away}"), None)
            .await
            .status,
        204
    );
    server.shutdown().await.unwrap();

    // Kept: everything back after a server restart, the hidden layers too.
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "Talk back on program", |s| {
        s["switcher"]["program"] == talk.as_str()
    })
    .await;
    assert_eq!(st["inputs"].as_array().unwrap().len(), 4, "{st}");
    let talk_now = st["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == talk.as_str())
        .unwrap();
    assert_eq!(talk_now["layers"][2]["visible"], false);
    assert_eq!(talk_now["layers"][1]["id"], ids[1]);
    assert_eq!(st["globalLayers"][0]["visible"], false);
    assert_eq!(st["switcher"]["transition"], luma);
    let got: Vec<String> = st["scenes"].as_array().unwrap().iter().map(id).collect();
    assert_eq!(
        got,
        order
            .into_iter()
            .filter(|s| s != &copy_id)
            .collect::<Vec<_>>()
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
async fn operators_make_scenes_and_titles_and_admins_set_up_the_rest() {
    let _watchdog = Watchdog::new(
        "operators_make_scenes_and_titles_and_admins_set_up_the_rest",
        240,
    );
    use crate::site::{call, operator_pcs, unlocked};
    let fx = fixture("transept-library-roles");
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
    // Access "open": a paired PC is the site's admin and builds the library.
    let input = ok(
        &call(
            addr,
            "POST",
            &t("/inputs"),
            Some(a_key),
            Some(json!({"name": "Name", "source": {"kind": "title", "title": {"text": "A"}}})),
        )
        .await,
        201,
        "an input",
    );
    let input = id(&input);
    let scene = ok(
        &call(
            addr,
            "POST",
            &t("/scenes"),
            Some(a_key),
            Some(json!({"name": "S", "layers": [{"source": {"kind": "input", "input": input}}]})),
        )
        .await,
        201,
        "a scene",
    );
    let (scene, layer) = (id(&scene), scene["layers"][0]["id"].as_u64().unwrap());
    let g = ok(
        &call(
            addr,
            "POST",
            &t("/global-layers"),
            Some(a_key),
            Some(json!({"source": {"kind": "colour", "colour": "#ffffff"}, "rect": [0.9, 0.9, 0.05, 0.05]})),
        )
        .await,
        201,
        "a global layer",
    );
    let gid = g["id"].as_u64().unwrap();

    // Unpaired: nothing.
    assert_eq!(
        call(addr, "GET", &t("/inputs"), None, None).await.status,
        401
    );
    let colour = ok(
        &call(
            addr,
            "POST",
            &t("/inputs"),
            Some(a_key),
            Some(json!({"name": "Black", "source": {"kind": "colour", "colour": "#000000"}})),
        )
        .await,
        201,
        "a colour input",
    );
    let colour = id(&colour);
    // Every PC an operator: show-time changes, scenes and titles (the collection's
    // documents), not the other inputs or the global layers.
    operator_pcs(addr, Some(a_key)).await;
    for (method, path, body) in [
        (
            "POST",
            t(&format!("/scenes/{scene}/layers/{layer}/visible")),
            json!({"on": false}),
        ),
        (
            "POST",
            t(&format!("/global-layers/{gid}/visible")),
            json!({"on": false}),
        ),
        (
            "PUT",
            t(&format!("/inputs/{input}/text")),
            json!({"text": "B"}),
        ),
        (
            "PUT",
            t(&format!("/inputs/{input}")),
            json!({"name": "Name 2", "source": {"kind": "title", "title": {"text": "A"}}}),
        ),
    ] {
        let r = call(addr, method, &path, b, Some(body)).await;
        ok(&r, 200, &format!("an operator {method} {path}"));
    }
    let copy = ok(
        &call(
            addr,
            "POST",
            &t(&format!("/scenes/{scene}/duplicate")),
            b,
            None,
        )
        .await,
        201,
        "an operator duplicates a scene",
    );
    ok(
        &call(
            addr,
            "PUT",
            &t(&format!("/scenes/{}", id(&copy))),
            b,
            Some(json!({"name": "S3", "layers": []})),
        )
        .await,
        200,
        "an operator changes a scene",
    );
    ok(
        &call(
            addr,
            "DELETE",
            &t(&format!("/scenes/{}", id(&copy))),
            b,
            None,
        )
        .await,
        204,
        "an operator deletes a scene",
    );
    let title = ok(
        &call(
            addr,
            "POST",
            &t("/inputs"),
            b,
            Some(json!({"name": "T", "source": {"kind": "title", "title": {"text": "T"}}})),
        )
        .await,
        201,
        "an operator makes a title",
    );
    ok(
        &call(
            addr,
            "DELETE",
            &t(&format!("/inputs/{}", id(&title))),
            b,
            None,
        )
        .await,
        204,
        "an operator deletes a title",
    );
    for (method, path, body) in [
        (
            "POST",
            t("/inputs"),
            Some(json!({"name": "C", "source": {"kind": "colour", "colour": "#000000"}})),
        ),
        (
            "PUT",
            t(&format!("/inputs/{input}")),
            Some(json!({"name": "C", "source": {"kind": "colour", "colour": "#000000"}})),
        ),
        (
            "PUT",
            t(&format!("/inputs/{colour}")),
            Some(json!({"name": "C", "source": {"kind": "title", "title": {"text": "C"}}})),
        ),
        ("DELETE", t(&format!("/inputs/{colour}")), None),
        (
            "POST",
            t("/global-layers"),
            Some(json!({"source": {"kind": "colour", "colour": "#000000"}})),
        ),
    ] {
        let r = call(addr, method, &path, b, body).await;
        assert_eq!(r.status, 403, "an operator may not {method} {path}");
    }
    // Reads for anyone paired.
    let r = call(addr, "GET", &t("/global-layers"), b, None).await;
    assert_eq!(ok(&r, 200, "read")[0]["visible"], false);
    // An admin may, and it's audited.
    let admin = unlocked(addr, a_key).await;
    ok(
        &call(
            addr,
            "PUT",
            &t(&format!("/scenes/{scene}")),
            Some(&admin),
            Some(json!({"name": "S2", "layers": []})),
        )
        .await,
        200,
        "an admin changes the scene",
    );
    let audit = ok(
        &call(addr, "GET", "/api/v1/site/audit", Some(&admin), None).await,
        200,
        "audit",
    );
    let text = audit.to_string();
    for action in [
        "transept.input.add",
        "transept.scene.add",
        "transept.scene.update",
        "transept.global.add",
        "transept.title.text",
    ] {
        assert!(text.contains(action), "{action}: {text}");
    }
    // A viewer reads scenes and titles but changes neither (access "users": a PC nobody
    // signed in on is a viewer; it needs an admin user).
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/site/users/ada",
            Some(&admin),
            Some(json!({"role": "admin", "password": "ada-password"})),
        )
        .await,
        200,
        "an admin user",
    );
    ok(
        &crate::site::set_access(addr, Some(&admin), "users").await,
        200,
        "users",
    );
    ok(
        &call(addr, "GET", "/api/v1/transept-scenes", b, None).await,
        200,
        "a viewer reads the scenes",
    );
    for (method, path, body) in [
        (
            "POST",
            t("/scenes"),
            Some(json!({"name": "V", "layers": []})),
        ),
        (
            "PUT",
            t(&format!("/scenes/{scene}")),
            Some(json!({"name": "V", "layers": []})),
        ),
        (
            "POST",
            "/api/v1/transept-scenes".to_string(),
            Some(json!({"name": "V", "layers": []})),
        ),
        (
            "POST",
            "/api/v1/transept-titles".to_string(),
            Some(json!({"name": "V", "title": {"text": "V"}})),
        ),
    ] {
        let r = call(addr, method, &path, b, body).await;
        assert_eq!(r.status, 403, "a viewer may not {method} {path}");
    }
    server.shutdown().await.unwrap();
}

//! Transept's scenes made here and its titles as documents of the collection
//! (`/api/v1/transept-scenes`, `/api/v1/transept-titles`): made through Transept's own
//! routes they are collection documents and leave the settings file; a title's live text and
//! a layer shown or hidden stay the box's; a scene written as a document from elsewhere that
//! names an input this box doesn't have is kept with its problem ("input missing"); a
//! document deleted leaves the library; a settings file from before has its scenes and titles
//! moved into the collection at the start. Synthetic data only.

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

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
    http(addr, method, &format!("/api/v1{path}"), &[], body).await
}

/// Waits for the Transept status to match `pred` (within 20 s); the status then.
async fn status_until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    get_until(addr, "/api/v1/transept", what, pred).await
}

/// `GET path` until `pred` holds (up to 20 s).
async fn get_until(
    addr: SocketAddr,
    path: &str,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let st = get_json(addr, path).await;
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

fn scene_of<'a>(st: &'a Value, id: &str) -> Option<&'a Value> {
    st["scenes"].as_array()?.iter().find(|s| s["id"] == id)
}

fn settings_file(fx: &Fixture) -> String {
    std::fs::read_to_string(fx.dir.join("machine").join("transept.json")).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn scenes_and_titles_are_collection_documents() {
    let fx = fixture("transept-documents");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let cam = id(&ok(
        &call(
            addr,
            "POST",
            "/transept/cameras",
            Some(json!({"name": "Wide"})),
        )
        .await,
        201,
        "a camera",
    ));

    // Made through Transept: documents of the collection.
    let title = id(&ok(
        &call(
            addr,
            "POST",
            "/transept/inputs",
            Some(
                json!({"name": "Lower third", "source": {"kind": "title", "title":
                {"style": "lowerThird", "text": "A Speaker", "subtext": "Guest"}}}),
            ),
        )
        .await,
        201,
        "a title",
    ));
    let scene = id(&ok(
        &call(
            addr,
            "POST",
            "/transept/scenes",
            Some(json!({"name": "Talk", "layers": [
                {"source": {"kind": "camera", "camera": cam}},
                {"name": "Name", "source": {"kind": "input", "input": title}}
            ]})),
        )
        .await,
        201,
        "a scene",
    ));
    let scenes = get_json(addr, "/api/v1/transept-scenes").await;
    let doc = scenes
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == scene.as_str())
        .unwrap_or_else(|| panic!("the scene is a document: {scenes}"));
    assert_eq!(doc["name"], "Talk");
    assert_eq!(doc["layers"].as_array().unwrap().len(), 2);
    assert!(doc["revision"].is_string());
    let titles = get_json(addr, "/api/v1/transept-titles").await;
    assert!(
        titles
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == title.as_str() && t["title"]["text"] == "A Speaker"),
        "{titles}"
    );
    let file = settings_file(&fx);
    let saved: serde_json::Value = serde_json::from_str(&file).unwrap();
    // Only its place in the box's order stays (`sceneOrder`): the scene itself is a document.
    assert!(
        !saved["scenes"].to_string().contains(&scene),
        "the scene left the settings file: {file}"
    );
    assert!(saved["sceneOrder"].to_string().contains(&scene), "{file}");
    assert!(!file.contains("A Speaker"), "the title too: {file}");
    let counts = get_json(addr, "/api/v1/codex/collections")
        .await
        .to_string();
    assert!(counts.contains("\"transeptScenes\":1"), "{counts}");

    // The live text and a hidden layer stay the box's: no document change.
    ok(
        &call(
            addr,
            "PUT",
            &format!("/transept/inputs/{title}/text"),
            Some(json!({"text": "Another Speaker"})),
        )
        .await,
        200,
        "live text",
    );
    ok(
        &call(
            addr,
            "POST",
            &format!("/transept/scenes/{scene}/layers/2/visible"),
            Some(json!({"on": false})),
        )
        .await,
        200,
        "hide the name",
    );
    let t = get_json(addr, &format!("/api/v1/transept-titles/{title}")).await;
    assert_eq!(t["title"]["text"], "A Speaker", "{t}");
    let s = get_json(addr, &format!("/api/v1/transept-scenes/{scene}")).await;
    assert_eq!(s["layers"][1]["visible"], true, "{s}");
    let st = get_json(addr, "/api/v1/transept").await;
    assert_eq!(
        scene_of(&st, &scene).unwrap()["layers"][1]["visible"],
        false
    );
    assert!(settings_file(&fx).contains("Another Speaker"));

    // A scene from elsewhere naming an input this box doesn't have: kept, its problem said.
    let elsewhere = uuid::Uuid::new_v4().to_string();
    let from = id(&ok(
        &call(
            addr,
            "POST",
            "/transept-scenes",
            Some(json!({"name": "From elsewhere", "layers": [
                {"name": "Remote", "source": {"kind": "input", "input": elsewhere}},
                {"source": {"kind": "colour", "colour": "#203040"}}
            ]})),
        )
        .await,
        201,
        "a scene document",
    ));
    let st = status_until(addr, "the document's scene in the library", |s| {
        scene_of(s, &from).is_some()
    })
    .await;
    let problem = scene_of(&st, &from).unwrap()["problem"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(problem.starts_with("input missing"), "{st}");
    assert!(problem.contains("Remote"), "{problem}");
    // One whose document names that input: this box's of the same name is shown.
    let named = id(&ok(
        &call(
            addr,
            "POST",
            "/transept-scenes",
            Some(json!({"name": "Named elsewhere", "layers": [
                {"source": {"kind": "camera", "camera": uuid::Uuid::new_v4().to_string()}}
            ], "names": {}})),
        )
        .await,
        201,
        "a scene document without names",
    ));
    let other_cam = uuid::Uuid::new_v4().to_string();
    let found = id(&ok(
        &call(
            addr,
            "POST",
            "/transept-scenes",
            Some(json!({"name": "Found by name", "layers": [
                {"source": {"kind": "camera", "camera": other_cam}}
            ], "names": {other_cam.clone(): "WIDE"}})),
        )
        .await,
        201,
        "a scene document with names",
    ));
    let st = status_until(addr, "both in the library", |s| {
        scene_of(s, &named).is_some() && scene_of(s, &found).is_some()
    })
    .await;
    assert!(
        scene_of(&st, &named).unwrap()["problem"].is_string(),
        "{st}"
    );
    let f = scene_of(&st, &found).unwrap();
    assert!(f["problem"].is_null(), "{st}");
    assert_eq!(f["layers"][0]["source"]["camera"], cam.as_str(), "{st}");

    // A document that can't be one is refused.
    ok(
        &call(
            addr,
            "POST",
            "/transept-scenes",
            Some(json!({"name": "", "layers": []})),
        )
        .await,
        400,
        "no name",
    );

    // Deleted as a document: it leaves the library.
    ok(
        &call(addr, "DELETE", &format!("/transept-scenes/{from}"), None).await,
        204,
        "delete the document",
    );
    status_until(addr, "the scene gone", |s| scene_of(s, &from).is_none()).await;
    server.shutdown().await.unwrap();

    // Kept: the scene and title back after a restart, the box's live state too.
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "the scene back", |s| scene_of(s, &scene).is_some()).await;
    assert_eq!(
        scene_of(&st, &scene).unwrap()["layers"][1]["visible"],
        false
    );
    let live = st["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == title.as_str())
        .unwrap();
    assert_eq!(live["source"]["title"]["text"], "Another Speaker", "{st}");
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_settings_file_s_scenes_and_titles_move_into_the_collection() {
    let fx = fixture("transept-documents-move");
    let (scene, title) = (
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    );
    let file = json!({
        "enabled": false,
        "inputs": [{"id": title, "name": "Welcome", "source": {"kind": "title",
            "title": {"style": "centre", "text": "Welcome"}}}],
        "scenes": [{"id": scene, "name": "Welcome card", "layers": [
            {"id": 1, "source": {"kind": "input", "input": title}}
        ]}],
        "preview": scene,
    });
    std::fs::create_dir_all(fx.dir.join("machine")).unwrap();
    std::fs::write(
        fx.dir.join("machine").join("transept.json"),
        serde_json::to_vec_pretty(&file).unwrap(),
    )
    .unwrap();
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let st = status_until(addr, "the scene in the library", |s| {
        scene_of(s, &scene).is_some()
    })
    .await;
    assert!(scene_of(&st, &scene).unwrap()["problem"].is_null(), "{st}");
    // The library shows the file's scenes at once; the move into the collection follows (the
    // server's start doesn't wait for Transept).
    get_until(addr, "/api/v1/transept-scenes", "the scene moved", |v| {
        v.to_string().contains(&scene)
    })
    .await;
    // One write per document: the title may land a moment after the scene.
    get_until(addr, "/api/v1/transept-titles", "the title moved", |v| {
        v.to_string().contains(&title)
    })
    .await;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut after = settings_file(&fx);
    while after.contains("Welcome card") {
        assert!(Instant::now() < deadline, "moved out: {after}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        after = settings_file(&fx);
    }
    assert!(
        after.contains(&scene),
        "its place kept in the order: {after}"
    );
    server.shutdown().await.unwrap();
}

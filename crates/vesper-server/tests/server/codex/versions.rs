//! Per-document version history (`/api/v1/codex/history/...`), synthetic fixtures only:
//! versions kept once per interval when a presentation changes, listed newest first with who
//! replaced them, read back, restored as a new change (keeping what it replaced: the undo),
//! the settings (admin, bounds), and the refusals (a kind without a history, a deleted
//! document, an unknown version).

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

async fn event(c: &mut Client, pred: impl Fn(&Value) -> bool) -> Value {
    if let Some(i) = c.events.iter().position(&pred) {
        return c.events.remove(i);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "no such event");
        let m = c.next_any().await;
        if pred(&m) {
            return m;
        }
        c.absorb(&m);
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, path, &[], body).await
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn rename(addr: SocketAddr, pid: &str, name: &str) -> Value {
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/presentations/{pid}/edits"),
        Some(json!({"ops": [{"type": "setPresentation", "name": name}]})),
    )
    .await;
    ok(&r, 200, "rename")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn versions_are_kept_listed_and_restored() {
    let fx = fixture("codex-versions");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    // The defaults; then every change keeps a version (interval 0) and at most 3.
    let s = ok(
        &call(addr, "GET", "/api/v1/codex/history/settings", None).await,
        200,
        "settings",
    );
    assert_eq!(
        s,
        json!({"keep": 20, "maxAgeDays": 90, "minIntervalMinutes": 10})
    );
    let r = call(
        addr,
        "PUT",
        "/api/v1/codex/history/settings",
        Some(json!({"keep": 0})),
    )
    .await;
    assert_eq!(ok(&r, 400, "keep 0")["error"]["field"], "keep");
    let s = ok(
        &call(
            addr,
            "PUT",
            "/api/v1/codex/history/settings",
            Some(json!({"keep": 3, "minIntervalMinutes": 0})),
        )
        .await,
        200,
        "put settings",
    );
    assert_eq!(s["keep"], 3);
    assert!(fx.dir.join("codex/history.json").is_file());

    let r = call(
        addr,
        "POST",
        "/api/v1/presentations",
        Some(json!({"name": "Draft 1"})),
    )
    .await;
    let created = ok(&r, 201, "create");
    let pid = created["id"].as_str().unwrap().to_string();
    let path = format!("/api/v1/codex/history/presentation/{pid}");
    // A new document has no history.
    let v = ok(&call(addr, "GET", &path, None).await, 200, "empty");
    assert_eq!(v["versions"], json!([]));
    assert_eq!(v["current"], created["revision"]);

    let e2 = rename(addr, &pid, "Draft 2").await;
    rename(addr, &pid, "Draft 3").await;
    let v = ok(&call(addr, "GET", &path, None).await, 200, "two");
    let names: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Draft 2", "Draft 1"], "{v}");
    let first = &v["versions"][1];
    assert_eq!(first["revision"], created["revision"], "{v}");
    assert_eq!(v["versions"][0]["revision"], e2["revision"]);
    assert_eq!(first["replacedBy"]["client"], "server machine");
    assert!(first["savedAt"].as_str().unwrap().ends_with('Z'));
    let ver = first["id"].as_str().unwrap().to_string();

    // One version with its document.
    let one = ok(
        &call(addr, "GET", &format!("{path}/{ver}"), None).await,
        200,
        "one",
    );
    assert_eq!(one["document"]["name"], "Draft 1");
    assert_eq!(one["version"]["id"], ver.as_str());
    let r = call(addr, "GET", &format!("{path}/0000000000001"), None).await;
    ok(&r, 404, "unknown version");

    // Restore: the presentation is "Draft 1" again, as a new change; "Draft 3" kept.
    let mut ws = Client::connect(addr, "protocolVersion=1").await;
    let r = ok(
        &call(addr, "POST", &format!("{path}/{ver}/restore"), None).await,
        200,
        "restore",
    );
    assert_eq!(r["revision"], created["revision"], "{r}");
    let kept = r["kept"].as_str().unwrap().to_string();
    let p = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    assert_eq!(p["name"], "Draft 1", "{p}");
    event(&mut ws, |m| {
        m["type"] == "documentChanged" && m["id"] == pid.as_str() && m["change"] == "changed"
    })
    .await;
    let v = ok(&call(addr, "GET", &path, None).await, 200, "after");
    assert_eq!(v["versions"][0]["id"], kept.as_str());
    assert_eq!(v["versions"][0]["name"], "Draft 3");
    // `keep: 3` bounds the list.
    assert_eq!(v["versions"].as_array().unwrap().len(), 3, "{v}");
    // Restoring what it is already changes nothing.
    let ver1 = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "Draft 1")
        .map(|x| x["id"].as_str().unwrap().to_string());
    if let Some(ver1) = ver1 {
        let r = ok(
            &call(addr, "POST", &format!("{path}/{ver1}/restore"), None).await,
            200,
            "same",
        );
        assert!(r.get("kept").is_none(), "{r}");
    }
    // The change log has the restore.
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let c = get_json(
        addr,
        &format!("/api/v1/codex/collections/{main}/changes?since=0"),
    )
    .await;
    let last = c["changes"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (last["id"].as_str(), last["change"].as_str()),
        (Some(pid.as_str()), Some("changed"))
    );

    // Refusals: a kind without a history; a deleted document (restore it from the trash).
    let r = call(
        addr,
        "GET",
        &format!("/api/v1/codex/history/theme/{pid}"),
        None,
    )
    .await;
    ok(&r, 400, "theme");
    ok(
        &call(
            addr,
            "DELETE",
            &format!("/api/v1/presentations/{pid}"),
            None,
        )
        .await,
        200,
        "delete",
    );
    let v = ok(&call(addr, "GET", &path, None).await, 200, "deleted");
    assert!(v.get("current").is_none(), "{v}");
    assert!(!v["versions"].as_array().unwrap().is_empty());
    let r = call(addr, "POST", &format!("{path}/{kept}/restore"), None).await;
    ok(&r, 409, "deleted restore");
}

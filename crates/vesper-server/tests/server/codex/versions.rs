//! Per-document version history (`/api/v1/codex/history/...`), synthetic fixtures only:
//! versions kept once per interval when a presentation changes, listed newest first with who
//! replaced them, read back, restored as a new change (keeping what it replaced: the undo),
//! the settings (admin, bounds), and the refusals (a kind without a history, a deleted
//! document, an unknown version). Themes, macros and libraries keep their last 20 copies on
//! disk whatever the settings; themes' and libraries' are listed and restored as versions,
//! macros' are for undo only.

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
        &format!("/api/v1/codex/history/macro/{pid}"),
        None,
    )
    .await;
    ok(&r, 400, "macro");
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

/// The names in the copies kept on disk for document `id` of `kind` (`theme`, `macro`) in the
/// collection `main`, oldest first.
fn copies_on_disk(fx: &Fixture, main: &str, kind: &str, id: &str) -> Vec<String> {
    let dir = fx
        .dir
        .join(format!("codex/collections/{main}/history/{kind}/{id}"));
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            v["document"]["name"].as_str().unwrap().to_string()
        })
        .collect()
}

/// Themes, macros and libraries keep the copies their edits replace: every edit counts (the
/// settings' interval and `keep` are not theirs), the last 20 stay (21+ edits prune the
/// oldest). Themes' and libraries' copies are listed and restored as versions (the undo of a
/// choice between campuses); macros' are for undo only (`400` listing, reading and restoring).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn theme_macro_and_library_copies_are_kept_and_themes_and_libraries_restored() {
    let fx = fixture("codex-copies");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // Settings that would keep one version per sitting, at most 2: not for copies.
    ok(
        &call(
            addr,
            "PUT",
            "/api/v1/codex/history/settings",
            Some(json!({"keep": 2, "minIntervalMinutes": 60})),
        )
        .await,
        200,
        "settings",
    );
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(addr, "POST", "/api/v1/themes", Some(json!({"name": "T0"}))).await;
    let tid = ok(&r, 201, "theme")["id"].as_str().unwrap().to_string();
    let r = call(addr, "POST", "/api/v1/macros", Some(json!({"name": "M0"}))).await;
    let mid = ok(&r, 201, "macro")["id"].as_str().unwrap().to_string();
    let r = call(
        addr,
        "POST",
        "/api/v1/libraries",
        Some(json!({"name": "L0"})),
    )
    .await;
    let lid = ok(&r, 201, "library")["id"].as_str().unwrap().to_string();
    let (tpath, mpath, lpath) = (
        format!("/api/v1/themes/{tid}"),
        format!("/api/v1/macros/{mid}"),
        format!("/api/v1/libraries/{lid}"),
    );
    for i in 1..=22 {
        let r = call(
            addr,
            "PUT",
            &tpath,
            Some(json!({ "name": format!("T{i}") })),
        )
        .await;
        ok(&r, 200, "theme edit");
        let mut m = get_json(addr, &mpath).await;
        m["name"] = json!(format!("M{i}"));
        ok(&call(addr, "PUT", &mpath, Some(m)).await, 200, "macro edit");
        let r = call(
            addr,
            "PUT",
            &lpath,
            Some(json!({ "name": format!("L{i}") })),
        )
        .await;
        ok(&r, 200, "library edit");
    }
    // 22 copies replaced (T0 to T21): the oldest two pruned.
    let want = |p: &str| -> Vec<String> { (2..=21).map(|i| format!("{p}{i}")).collect() };
    assert_eq!(copies_on_disk(&fx, &main, "theme", &tid), want("T"));
    assert_eq!(copies_on_disk(&fx, &main, "macro", &mid), want("M"));
    assert_eq!(copies_on_disk(&fx, &main, "library", &lid), want("L"));

    // Macros: no versions to list, read or restore.
    let path = format!("/api/v1/codex/history/macro/{mid}");
    let r = call(addr, "GET", &path, None).await;
    assert!(
        ok(&r, 400, "macro")["error"]["message"]
            .as_str()
            .unwrap()
            .contains("themes and libraries"),
        "{}",
        String::from_utf8_lossy(&r.body)
    );
    ok(
        &call(addr, "GET", &format!("{path}/0000000000001"), None).await,
        400,
        "read",
    );
    ok(
        &call(addr, "POST", &format!("{path}/0000000000001/restore"), None).await,
        400,
        "restore",
    );

    // Themes and libraries: listed newest first, read, restored as a new change.
    for (kind, id, doc, p) in [("theme", &tid, &tpath, "T"), ("library", &lid, &lpath, "L")] {
        let path = format!("/api/v1/codex/history/{kind}/{id}");
        let v = ok(&call(addr, "GET", &path, None).await, 200, kind);
        let versions = v["versions"].as_array().unwrap();
        assert_eq!(versions.len(), 20, "{v}");
        assert_eq!(versions[0]["name"], format!("{p}21"), "{v}");
        assert!(v["current"].is_string(), "{v}");
        let pick = versions
            .iter()
            .find(|x| x["name"] == format!("{p}5"))
            .unwrap_or_else(|| panic!("{p}5 kept: {v}"))["id"]
            .as_str()
            .unwrap()
            .to_string();
        let r = call(addr, "GET", &format!("{path}/{pick}"), None).await;
        assert!(ok(&r, 200, "read").to_string().contains(&format!("{p}5")));
        let r = call(addr, "POST", &format!("{path}/{pick}/restore"), None).await;
        ok(&r, 200, "restore");
        let now = if kind == "theme" {
            get_json(addr, doc).await["theme"]["name"].clone()
        } else {
            get_json(addr, "/api/v1/libraries")
                .await
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["id"] == **id)
                .unwrap()["name"]
                .clone()
        };
        assert_eq!(now, format!("{p}5"), "{kind}");
        // The version it replaced is kept too.
        let after = ok(&call(addr, "GET", &path, None).await, 200, kind);
        assert_eq!(after["versions"][0]["name"], format!("{p}22"), "{after}");
    }
    server.shutdown().await.unwrap();
}

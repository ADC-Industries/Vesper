//! Several Codexes in one site (owner, 2026-12-05): every Vesper server keeps its own Codex;
//! each box is set on the site's server (Site ▸ Devices) to show any Codex of the site: the
//! site server's (the default for a newly joined box), its own, or another box's own; the
//! site's Codexes are listed for Oriel; Open from copies picked items from one Codex into
//! another with the package import's rules. Two or three servers in this test process (A, the
//! site's server; B, "BOX-B", and C, "BOX-C", machines of A's site), on loopback ports, with
//! synthetic fixtures.

use super::showbox::{codex_status, create_presentation, until, wait_client};
use crate::common::*;
use crate::site::keys::{TwoBoxes, two_boxes_with};
use crate::site::{call, ok};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::Duration;
use vesper_server::codex::CodexOptions;

const B_ID: &str = "6a1d1c8e-0000-4000-8000-0000000000b0";

async fn get(addr: SocketAddr, key: &str, path: &str) -> Value {
    ok(&call(addr, "GET", path, Some(key), None).await, 200, path)
}

/// B's fingerprint in the site, as A lists it in `GET /codex/box-codex` (once B said hello).
async fn b_fingerprint(t: &TwoBoxes) -> String {
    let (a, key) = (t.a.addr, t.key_a.clone());
    until("A lists B among its boxes", 30, || {
        let key = key.clone();
        async move {
            get(a, &key, "/api/v1/codex/box-codex")
                .await
                .as_array()
                .is_some_and(|l| !l.is_empty())
        }
    })
    .await;
    let list = get(a, &t.key_a, "/api/v1/codex/box-codex").await;
    list[0]["fingerprint"].as_str().unwrap().to_string()
}

/// Sets the Codex the box `fp` shows to the one of the server `codex` (on A).
async fn set_codex(t: &TwoBoxes, fp: &str, codex: &str) -> Value {
    ok(
        &call(
            t.a.addr,
            "PUT",
            &format!("/api/v1/codex/box-codex/{fp}"),
            Some(&t.key_a),
            Some(json!({ "codex": codex })),
        )
        .await,
        200,
        "PUT /codex/box-codex",
    )
}

/// A's server ID.
async fn a_id(t: &TwoBoxes) -> String {
    get(t.a.addr, &t.key_a, "/api/v1/server").await["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn entry<'a>(list: &'a Value, fp: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|b| b["fingerprint"] == fp)
        .unwrap_or_else(|| panic!("{fp} listed: {list}"))
}

/// B shows its own Codex (set on A; B takes it).
async fn b_shows_its_own(t: &TwoBoxes) {
    let fp = b_fingerprint(t).await;
    let list = set_codex(t, &fp, B_ID).await;
    assert_eq!(entry(&list, &fp)["codex"], B_ID, "{list}");
    let (b, key) = (t.b.addr, t.key_a.clone());
    until("B shows its own Codex", 60, || {
        let key = key.clone();
        async move {
            let s = codex_status(b, &key).await;
            s["role"] == "host" && s["follow"] == "own"
        }
    })
    .await;
}

fn two_boxes_fast(tag: &str) -> impl std::future::Future<Output = TwoBoxes> + '_ {
    two_boxes_with(
        tag,
        CodexOptions::default(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..CodexOptions::default()
        },
        |_| {},
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_box_is_set_to_a_codex_and_the_site_lists_its_codexes() {
    let t = two_boxes_fast("cx-multi").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    // A newly joined box shows the site server's Codex.
    let s = wait_client(&t).await;
    assert_eq!(s["follow"], "site", "{s}");
    let fp = b_fingerprint(&t).await;
    let boxes = get(a, &key, "/api/v1/codex/box-codex").await;
    assert!(
        boxes[0]["name"].as_str().unwrap().starts_with("BOX-B"),
        "{boxes}"
    );
    let site_id = a_id(&t).await;
    assert_eq!(boxes[0]["codex"], site_id.as_str(), "{boxes}");
    assert_eq!(boxes[0]["serverId"], B_ID, "{boxes}");
    until("B says it shows A's Codex", 30, || {
        let key = key.clone();
        let site_id = site_id.clone();
        async move { get(a, &key, "/api/v1/codex/box-codex").await[0]["shows"] == site_id.as_str() }
    })
    .await;
    assert_eq!(boxes[0]["online"], true, "{boxes}");
    // The site has one Codex so far: A's.
    let site = get(a, &key, "/api/v1/codex/site").await;
    let codexes = site["codexes"].as_array().unwrap();
    assert_eq!(codexes.len(), 1, "{site}");
    assert_eq!(codexes[0]["siteServer"], true, "{site}");
    assert_eq!(codexes[0]["thisServer"], true, "{site}");
    assert_eq!(site["shown"], codexes[0]["serverId"], "{site}");
    // B asks A for the list; it shows A's.
    let from_b = get(b, &key, "/api/v1/codex/site").await;
    assert_eq!(from_b["codexes"].as_array().unwrap().len(), 1, "{from_b}");
    assert_eq!(from_b["codexes"][0]["thisServer"], false, "{from_b}");
    assert_eq!(from_b["shown"], codexes[0]["serverId"], "{from_b}");
    // The boxes' Codex is set on the site's server only.
    let r = call(b, "GET", "/api/v1/codex/box-codex", Some(&key), None).await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    let r = call(
        a,
        "PUT",
        "/api/v1/codex/box-codex/not-a-box",
        Some(&key),
        Some(json!({"codex": B_ID})),
    )
    .await;
    assert_eq!(r.status, 404, "{}", String::from_utf8_lossy(&r.body));
    // Only a Codex of the site.
    let r = call(
        a,
        "PUT",
        &format!("/api/v1/codex/box-codex/{fp}"),
        Some(&key),
        Some(json!({"codex": "00000000-0000-4000-8000-0000000000ff"})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // Set to its own: B wakes its own Codex (kept intact meanwhile) and offers it to the site.
    let list = set_codex(&t, &fp, B_ID).await;
    assert_eq!(list[0]["codex"], B_ID, "{list}");
    until("B shows its own Codex", 60, || {
        let key = key.clone();
        async move {
            let s = codex_status(b, &key).await;
            s["role"] == "host" && s["follow"] == "own"
        }
    })
    .await;
    let s = codex_status(b, &key).await;
    assert!(
        s.get("sync").is_none(),
        "a box showing its own follows nothing: {s}"
    );
    until("A lists B's Codex", 30, || {
        let key = key.clone();
        async move {
            get(a, &key, "/api/v1/codex/site").await["codexes"]
                .as_array()
                .is_some_and(|l| l.len() == 2)
        }
    })
    .await;
    let site = get(a, &key, "/api/v1/codex/site").await;
    let bx = site["codexes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["serverId"] == B_ID)
        .cloned()
        .unwrap_or_else(|| panic!("B's Codex listed: {site}"));
    assert_eq!(bx["name"], "BOX-B", "{bx}");
    assert_eq!(bx["siteServer"], false, "{bx}");
    assert_eq!(bx["online"], true, "{bx}");
    assert!(
        bx["addresses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x.as_str() == Some(&format!("http://{b}"))),
        "B's REST address: {bx}"
    );
    let from_b = get(b, &key, "/api/v1/codex/site").await;
    assert_eq!(from_b["shown"], B_ID, "{from_b}");
    let mine = from_b["codexes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["thisServer"] == true)
        .cloned()
        .unwrap();
    assert_eq!(mine["serverId"], B_ID, "{from_b}");
    let boxes = get(a, &key, "/api/v1/codex/box-codex").await;
    assert_eq!(boxes[0]["shows"], B_ID, "{boxes}");

    // B's own Codex takes edits itself: nothing goes to A.
    let p = create_presentation(b, &key, "Laptop Only Song").await;
    assert!(super::showbox::has_presentation(&t.b, &p));
    assert!(!super::showbox::has_presentation(&t.a, &p));

    // Back to the site server's Codex: B shows a copy of A's collection again.
    set_codex(&t, &fp, &site_id).await;
    until("B shows the site server's Codex again", 60, || {
        let key = key.clone();
        async move { codex_status(b, &key).await["role"] == "client" }
    })
    .await;
    assert!(!super::showbox::has_presentation(&t.b, &p));
    t.end().await;
}

/// Makes a package on `addr` with `body` and downloads it: its info and bytes.
async fn package(addr: SocketAddr, key: &str, body: Value) -> (Value, Vec<u8>) {
    let info = ok(
        &call(
            addr,
            "POST",
            "/api/v1/codex/packages",
            Some(key),
            Some(body),
        )
        .await,
        201,
        "package",
    );
    let id = info["id"].as_str().unwrap();
    let bearer = format!("Bearer {key}");
    let r = http_bytes(
        addr,
        "GET",
        &format!("/api/v1/codex/packages/{id}/file"),
        &[("Authorization", &bearer)],
        &[],
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    (info, r.body)
}

/// Uploads a package to `addr`, previews it against `collection` and applies it with `apply`.
async fn import(
    addr: SocketAddr,
    key: &str,
    file: &[u8],
    collection: &str,
    apply: Value,
) -> (Value, Value) {
    let bearer = format!("Bearer {key}");
    let r = http_bytes(
        addr,
        "POST",
        "/api/v1/codex/package-imports",
        &[("Authorization", &bearer)],
        file,
    )
    .await;
    let up = ok(&r, 201, "upload the package");
    let id = up["id"].as_str().unwrap().to_string();
    let preview = get(
        addr,
        key,
        &format!("/api/v1/codex/package-imports/{id}?collection={collection}"),
    )
    .await;
    let mut body = apply;
    body["collection"] = json!(collection);
    let done = ok(
        &call(
            addr,
            "POST",
            &format!("/api/v1/codex/package-imports/{id}/apply"),
            Some(key),
            Some(body),
        )
        .await,
        200,
        "apply",
    );
    (preview, done)
}

fn class_of(preview: &Value, name: &str) -> String {
    preview["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "presentation" && i["name"] == name)
        .map(|i| i["class"].as_str().unwrap().to_string())
        .unwrap_or_else(|| panic!("{name} in the preview: {preview}"))
}

fn names(server: &vesper_server::RunningServer) -> Vec<String> {
    server
        .shared
        .data()
        .content
        .presentations
        .iter()
        .map(|p| p.name.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_from_copies_picked_items_from_another_codex_of_the_site() {
    let t = two_boxes_fast("cx-openfrom").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    wait_client(&t).await;
    b_shows_its_own(&t).await;
    // On B's own Codex: two songs; one also on A by name (another ID).
    let river = create_presentation(b, &key, "River Song").await;
    create_presentation(b, &key, "Not Picked").await;
    let shared_b = create_presentation(b, &key, "Shared Hymn").await;
    create_presentation(a, &key, "Shared Hymn").await;
    let b_col = codex_status(b, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let a_col = codex_status(a, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();

    // Open from's picker: B's collection's items.
    let items = get(b, &key, &format!("/api/v1/codex/collections/{b_col}/items")).await;
    let picked: Vec<&str> = items["presentations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert!(
        picked.contains(&"River Song") && picked.contains(&"Not Picked"),
        "{items}"
    );
    let r = call(
        b,
        "GET",
        "/api/v1/codex/collections/00000000-0000-4000-8000-000000000000/items",
        Some(&key),
        None,
    )
    .await;
    assert_eq!(r.status, 404);

    // The picked songs packaged on B (a selection), imported into A's collection.
    let pick = json!({"collection": b_col, "items": [
        {"kind": "presentation", "id": river},
        {"kind": "presentation", "id": shared_b},
    ]});
    let (info, file) = package(b, &key, pick.clone()).await;
    assert_eq!(info["manifest"]["kind"], "selection", "{info}");
    let docs: Vec<&str> = info["manifest"]["documents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"] == "presentation")
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(docs.len(), 2, "only the picked songs: {info}");
    assert!(!docs.contains(&"Not Picked"), "{info}");
    let (preview, done) = import(a, &key, &file, &a_col, json!({})).await;
    assert_eq!(class_of(&preview, "River Song"), "new");
    // The same name defaults to keep both, with " (imported)".
    assert_eq!(class_of(&preview, "Shared Hymn"), "sameName");
    assert_eq!(done["keptBoth"], 1, "{done}");
    let on_a = names(&t.a);
    assert!(on_a.contains(&"River Song".to_string()), "{on_a:?}");
    assert!(
        on_a.contains(&"Shared Hymn (imported)".to_string()),
        "{on_a:?}"
    );
    assert!(!on_a.contains(&"Not Picked".to_string()), "{on_a:?}");
    // B's Codex stays as it is (a copy, not a move).
    assert!(super::showbox::has_presentation(&t.b, &river));

    // Again, unchanged: the same. Changed on B: a conflict, kept by default, replaced when asked.
    let (_, file) = package(b, &key, pick.clone()).await;
    let (preview, _) = import(a, &key, &file, &a_col, json!({})).await;
    assert_eq!(class_of(&preview, "River Song"), "identical");
    let r = call(
        b,
        "POST",
        &format!("/api/v1/presentations/{river}/edits"),
        Some(&key),
        Some(json!({"ops": [{"type": "setPresentation", "name": "River Song (key of D)"}]})),
    )
    .await;
    assert!(
        r.status < 300,
        "rename on B: {}",
        String::from_utf8_lossy(&r.body)
    );
    let (_, file) = package(b, &key, pick.clone()).await;
    let (preview, done) = import(a, &key, &file, &a_col, json!({})).await;
    assert_eq!(class_of(&preview, "River Song (key of D)"), "conflict");
    assert!(done["kept"].as_u64().unwrap() >= 1, "{done}");
    assert!(names(&t.a).contains(&"River Song".to_string()));
    let (_, file) = package(b, &key, pick).await;
    let (_, done) = import(a, &key, &file, &a_col, json!({"conflicts": "replace"})).await;
    assert!(done["replaced"].as_u64().unwrap() >= 1, "{done}");
    until("A has B's edit", 10, || async {
        names(&t.a).contains(&"River Song (key of D)".to_string())
    })
    .await;
    t.end().await;
}

const C_ID: &str = "6a1d1c8e-0000-4000-8000-0000000000c0";

/// A third server C ("BOX-C") joined to A's site (its Codex options `codex`); its fixture and
/// its fingerprint in the site.
async fn third_box(
    t: &TwoBoxes,
    tag: &str,
    codex: CodexOptions,
) -> (Fixture, vesper_server::RunningServer, String) {
    let fc = fixture(&format!("{tag}-c"));
    std::fs::create_dir_all(fc.dir.join("machine")).unwrap();
    std::fs::write(
        fc.dir.join("machine/server.json"),
        json!({"id": C_ID, "name": "BOX-C"}).to_string(),
    )
    .unwrap();
    let c = crate::site::start_with_codex(
        &fc,
        false,
        vesper_server::site::SiteConfig::loopback(),
        codex,
    )
    .await;
    let r = http(
        c.addr,
        "POST",
        "/api/v1/pair",
        &[],
        Some(json!({"code": c.pairing_code(), "clientName": "Tablet"})),
    )
    .await;
    let key_c = ok(&r, 200, "pair at C")["token"]
        .as_str()
        .unwrap()
        .to_string();
    let code = ok(
        &call(
            t.a.addr,
            "POST",
            "/api/v1/site/join-code",
            Some(&t.key_a),
            None,
        )
        .await,
        201,
        "join code",
    );
    let m = ok(
        &call(
            c.addr,
            "POST",
            "/api/v1/site/join",
            Some(&key_c),
            Some(json!({"server": format!("127.0.0.1:{}", t.ds), "code": code["code"]})),
        )
        .await,
        200,
        "C joins A's site",
    );
    let fp = m["fingerprint"].as_str().unwrap().to_string();
    (fc, c, fp)
}

fn has_named(server: &vesper_server::RunningServer, name: &str) -> bool {
    names(server).iter().any(|n| n == name)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_box_shows_another_boxs_codex_and_keeps_its_copy_while_that_one_is_away() {
    let t = two_boxes_fast("cx-any").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    wait_client(&t).await;
    b_shows_its_own(&t).await;
    let chapel = create_presentation(b, &key, "Chapel Only Song").await;
    let (fc, c, fp_c) = third_box(
        &t,
        "cx-any",
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..CodexOptions::default()
        },
    )
    .await;
    let cx = c.addr;
    // (A's key works on C once C has the site's keys.)
    until("C shows A's Codex", 60, || {
        let key = key.clone();
        async move {
            let r = call(cx, "GET", "/api/v1/codex", Some(&key), None).await;
            r.status == 200
                && serde_json::from_slice::<Value>(&r.body).is_ok_and(|s| s["role"] == "client")
        }
    })
    .await;
    until("A lists C", 30, || {
        let key = key.clone();
        let fp_c = fp_c.clone();
        async move {
            get(a, &key, "/api/v1/codex/box-codex")
                .await
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["fingerprint"] == fp_c.as_str())
        }
    })
    .await;
    // B's Codex is among the site's; C is set to show it.
    let site = get(a, &key, "/api/v1/codex/site").await;
    assert!(
        site["codexes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["serverId"] == B_ID && x["online"] == true),
        "{site}"
    );
    let list = set_codex(&t, &fp_c, B_ID).await;
    assert_eq!(entry(&list, &fp_c)["codex"], B_ID, "{list}");
    until("C shows a copy of B's Codex", 90, || {
        let key = key.clone();
        async move {
            let s = codex_status(cx, &key).await;
            s["role"] == "client"
                && s["follow"] == "other"
                && s["sync"]["serverId"] == B_ID
                && s["sync"]["reachable"] == true
        }
    })
    .await;
    until("C has B's song", 60, || {
        let c = &c;
        let chapel = chapel.clone();
        async move { super::showbox::has_presentation(c, &chapel) }
    })
    .await;
    assert!(!has_named(&c, "Laptop Only Song"));
    // The site's list, asked on C: it shows B's.
    let from_c = get(cx, &key, "/api/v1/codex/site").await;
    assert_eq!(from_c["shown"], B_ID, "{from_c}");
    // A says C shows B's.
    until("A hears C shows B's Codex", 30, || {
        let key = key.clone();
        let fp_c = fp_c.clone();
        async move { entry(&get(a, &key, "/api/v1/codex/box-codex").await, &fp_c)["shows"] == B_ID }
    })
    .await;

    // An edit on B reaches C; an edit on C goes through to B (not A).
    create_presentation(b, &key, "Second Chapel Song").await;
    until("C has B's new song", 30, || async {
        has_named(&c, "Second Chapel Song")
    })
    .await;
    let from_c = create_presentation(cx, &key, "Written On C").await;
    assert!(
        super::showbox::has_presentation(&t.b, &from_c),
        "written through to B"
    );
    assert!(!super::showbox::has_presentation(&t.a, &from_c));

    // B goes away: C keeps its copy and says so.
    let TwoBoxes {
        fa,
        a: sa,
        fb,
        b: sb,
        ..
    } = t;
    sb.shutdown().await.unwrap();
    until("C says B's Codex is away", 60, || {
        let key = key.clone();
        async move {
            let s = codex_status(cx, &key).await;
            s["sync"]["reachable"] == false
                && s["sync"]["problem"]
                    .as_str()
                    .is_some_and(|p| p.contains("away"))
        }
    })
    .await;
    assert!(
        super::showbox::has_presentation(&c, &chapel),
        "the copy stays"
    );
    assert_eq!(codex_status(cx, &key).await["role"], "client");

    c.shutdown().await.unwrap();
    sa.shutdown().await.unwrap();
    for d in [&fa.dir, &fb.dir, &fc.dir] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// The active collection's ID on `addr`.
async fn active_collection(addr: SocketAddr, key: &str) -> String {
    let list = get(addr, key, "/api/v1/codex/collections").await;
    list.as_array()
        .unwrap()
        .iter()
        .find(|c| c["active"] == true)
        .unwrap_or_else(|| panic!("an active collection: {list}"))["collection"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn rename_presentation(addr: SocketAddr, key: &str, id: &str, name: &str) {
    let r = call(
        addr,
        "POST",
        &format!("/api/v1/presentations/{id}/edits"),
        Some(key),
        Some(json!({"ops": [{"type": "setPresentation", "name": name}]})),
    )
    .await;
    ok(&r, 200, "rename");
}

/// Waits until `ms` milliseconds into a second (both servers share this clock). A sync
/// conflict's newer edit is told by the change logs' times, which have whole seconds.
async fn at_ms_of_second(ms: u64) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        % 1000;
    tokio::time::sleep(Duration::from_millis((ms + 1000 - now) % 1000)).await;
}

fn theme_names(server: &vesper_server::RunningServer) -> Vec<String> {
    server
        .shared
        .data()
        .content
        .themes
        .values()
        .map(|t| t.name.clone())
        .collect()
}

async fn rename_theme(addr: SocketAddr, key: &str, id: &str, name: &str) {
    let r = call(
        addr,
        "PUT",
        &format!("/api/v1/themes/{id}"),
        Some(key),
        Some(json!({ "name": name })),
    )
    .await;
    ok(&r, 200, "rename the theme");
}

async fn sync_run(b: SocketAddr, key: &str, link: &str) -> Value {
    ok(
        &call(
            b,
            "POST",
            &format!("/api/v1/codex/sync-links/{link}/run"),
            Some(key),
            None,
        )
        .await,
        200,
        "run the sync",
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_boxs_own_collection_syncs_both_ways_with_the_site_servers() {
    let t = two_boxes_fast("cx-sync").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    wait_client(&t).await;
    let on_a = create_presentation(a, &key, "Laptop Song").await;
    b_shows_its_own(&t).await;
    let on_b = create_presentation(b, &key, "Chapel Song").await;
    assert!(!has_named(&t.a, "Chapel Song"));

    // Linking is for a box showing its own Codex: A refuses.
    let ca = active_collection(a, &key).await;
    let cb = active_collection(b, &key).await;
    let r = call(
        a,
        "POST",
        "/api/v1/codex/sync-links",
        Some(&key),
        Some(json!({"collection": ca, "remoteCollection": ca})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", String::from_utf8_lossy(&r.body));
    // An unknown collection of the site server's: 400.
    let r = call(
        b,
        "POST",
        "/api/v1/codex/sync-links",
        Some(&key),
        Some(json!({"collection": cb, "remoteCollection": "4b8e0000-0000-4000-8000-000000000000"})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));

    // B's collection linked with A's; the first run brings each side's songs to the other.
    let link = ok(
        &call(
            b,
            "POST",
            "/api/v1/codex/sync-links",
            Some(&key),
            Some(json!({"collection": cb, "remoteCollection": ca})),
        )
        .await,
        201,
        "link",
    );
    let id = link["id"].as_str().unwrap().to_string();
    assert_eq!(link["remoteCollection"], ca.as_str(), "{link}");
    let run = sync_run(b, &key, &id).await;
    assert!(run["toHere"].as_u64().unwrap() >= 1, "{run}");
    assert!(run["toThere"].as_u64().unwrap() >= 1, "{run}");
    assert_eq!(run["failed"], json!([]), "{run}");
    until("A has B's song", 30, || async {
        super::showbox::has_presentation(&t.a, &on_b)
    })
    .await;
    until("B has A's song", 30, || async {
        super::showbox::has_presentation(&t.b, &on_a)
    })
    .await;
    let links = get(b, &key, "/api/v1/codex/sync-links").await;
    assert_eq!(links[0]["id"], id.as_str(), "{links}");
    assert!(links[0]["lastRun"].is_string(), "{links}");
    assert_eq!(links[0]["collection"], cb.as_str(), "{links}");

    // A later song on A comes over by itself (the box's poll runs the link on change).
    let later = create_presentation(a, &key, "Later Laptop Song").await;
    until("B has A's later song without a run", 60, || async {
        super::showbox::has_presentation(&t.b, &later)
    })
    .await;

    // Both sides rename the same song: the newer (A's, a second later) wins on both, a run
    // flags a conflict. (B first, in the second before A's: only A's change wakes B's poll at
    // once. Should a poll still slip between the two, or both land in the same second, there
    // is no conflict A wins, and the pair is tried again.)
    let mut flagged = None;
    let mut last = Value::Null;
    for round in 0..6 {
        let (b_name, a_name) = (
            format!("Renamed On B {round}"),
            format!("Renamed On A {round}"),
        );
        at_ms_of_second(500).await;
        rename_presentation(b, &key, &on_a, &b_name).await;
        at_ms_of_second(50).await;
        rename_presentation(a, &key, &on_a, &a_name).await;
        sync_run(b, &key, &id).await;
        // (Both in one second after all: a tie, which B, the side running the link, wins.)
        until("both sides have one of the names", 30, || async {
            [&a_name, &b_name]
                .iter()
                .any(|n| has_named(&t.a, n) && has_named(&t.b, n))
        })
        .await;
        last = get(b, &key, "/api/v1/codex/sync-links").await;
        if !has_named(&t.b, &a_name) {
            eprintln!("round {round}: B's name kept: {last}");
            continue;
        }
        if last[0]["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["doc"] == format!("presentation/{on_a}") && c["wonHere"] == false)
        {
            flagged = Some(());
            break;
        }
    }
    assert!(flagged.is_some(), "a conflict flagged: {last}");
    let r = ok(
        &call(
            b,
            "POST",
            &format!("/api/v1/codex/sync-links/{id}/dismiss"),
            Some(&key),
            None,
        )
        .await,
        200,
        "dismiss",
    );
    assert_eq!(r["conflicts"], json!([]), "{r}");

    // A theme (no history) renamed on both sides: the loser is kept as one "(conflict)" copy
    // on each side, made once (its ID comes from the losing version), also by later runs.
    let themes = get(a, &key, "/api/v1/themes").await;
    let theme = themes[0]["id"].as_str().unwrap().to_string();
    let doc = format!("theme/{theme}");
    let mut copied = None;
    for round in 0..6 {
        at_ms_of_second(500).await;
        rename_theme(b, &key, &theme, &format!("Look On B {round}")).await;
        at_ms_of_second(50).await;
        rename_theme(a, &key, &theme, &format!("Look On A {round}")).await;
        sync_run(b, &key, &id).await;
        last = get(b, &key, "/api/v1/codex/sync-links").await;
        copied = last[0]["conflicts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["doc"] == doc.as_str())
            .and_then(|c| c["copy"].as_str().map(str::to_string));
        if copied.is_some() {
            break;
        }
    }
    assert!(copied.is_some(), "a theme conflict kept as a copy: {last}");
    sync_run(b, &key, &id).await;
    let copies = |s: &vesper_server::RunningServer| {
        theme_names(s)
            .into_iter()
            .filter(|n| n.ends_with("(conflict)"))
            .count()
    };
    until("both sides have the theme's copy", 30, || async {
        copies(&t.a) == 1 && copies(&t.b) == 1
    })
    .await;
    sync_run(b, &key, &id).await;
    assert_eq!((copies(&t.a), copies(&t.b)), (1, 1));

    // A delete on B goes to A's trash.
    let r = call(
        b,
        "DELETE",
        &format!("/api/v1/presentations/{on_b}"),
        Some(&key),
        None,
    )
    .await;
    assert!(r.status < 300, "delete: {}", r.status);
    let run = sync_run(b, &key, &id).await;
    assert!(run["trashedThere"].as_u64().unwrap() >= 1, "{run}");
    until("B's delete reaches A", 30, || async {
        !super::showbox::has_presentation(&t.a, &on_b)
    })
    .await;

    // Unlinked: no more links, and A's next song stays on A.
    let r = call(
        b,
        "DELETE",
        &format!("/api/v1/codex/sync-links/{id}"),
        Some(&key),
        None,
    )
    .await;
    assert_eq!(r.status, 204);
    assert_eq!(get(b, &key, "/api/v1/codex/sync-links").await, json!([]));

    let TwoBoxes {
        fa,
        a: sa,
        fb,
        b: sb,
        ..
    } = t;
    sb.shutdown().await.unwrap();
    sa.shutdown().await.unwrap();
    for d in [&fa.dir, &fb.dir] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// A collection's sync still carries a manual bin's items (bins travel as documents; each
/// Codex keeps its own library's sets from its own bins, `bin_sets`): a bin made on B with an
/// uploaded picture reaches A with that item, and both libraries hold the bin's set with it.
/// A synthetic picture.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_collection_sync_carries_a_bins_items_and_each_codex_keeps_its_set() {
    let t = two_boxes_fast("cx-sync-bin").await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    wait_client(&t).await;
    b_shows_its_own(&t).await;
    let ca = active_collection(a, &key).await;
    let cb = active_collection(b, &key).await;
    let bin = ok(
        &call(
            b,
            "POST",
            "/api/v1/media-bins",
            Some(&key),
            Some(json!({"name": "Sync Stills"})),
        )
        .await,
        201,
        "the bin",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let png = super::media::noise_png(48, 32, 11);
    let up = ok(
        &call(
            b,
            "POST",
            "/api/v1/codex/uploads",
            Some(&key),
            Some(
                json!({"collection": cb, "name": "Sync Still.png", "size": png.len(),
                        "sha256": super::media::sha_hex(&png), "bin": bin}),
            ),
        )
        .await,
        201,
        "upload",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bearer = format!("Bearer {key}");
    let range = format!("bytes 0-{}/{}", png.len() - 1, png.len());
    let r = http_bytes(
        b,
        "PUT",
        &format!("/api/v1/codex/uploads/{up}"),
        &[("Authorization", &bearer), ("Content-Range", &range)],
        &png,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    ok(
        &call(
            b,
            "POST",
            &format!("/api/v1/codex/uploads/{up}/finish"),
            Some(&key),
            None,
        )
        .await,
        201,
        "finish",
    );
    let link = ok(
        &call(
            b,
            "POST",
            "/api/v1/codex/sync-links",
            Some(&key),
            Some(json!({"collection": cb, "remoteCollection": ca})),
        )
        .await,
        201,
        "link",
    );
    let id = link["id"].as_str().unwrap().to_string();
    let run = sync_run(b, &key, &id).await;
    assert_eq!(run["failed"], json!([]), "{run}");
    until("A has the bin with its picture", 60, || {
        let (key, bin) = (key.clone(), bin.clone());
        async move {
            let r = call(
                a,
                "GET",
                &format!("/api/v1/media-bins/{bin}"),
                Some(&key),
                None,
            )
            .await;
            r.status == 200
                && r.json()["items"]
                    .as_array()
                    .is_some_and(|i| i.len() == 1 && i[0]["availability"] == "online")
        }
    })
    .await;
    for (s, what) in [(&t.b, "B"), (&t.a, "A")] {
        until(
            &format!("{what}'s library has the bin's set"),
            60,
            || async {
                s.shared
                    .library
                    .local_request(json!({"op": "sets"}))
                    .ok()
                    .and_then(|v| v["sets"].as_array().cloned())
                    .unwrap_or_default()
                    .iter()
                    .any(|x| {
                        x["name"] == "Sync Stills"
                            && x["holder"] == "vesper-codex"
                            && x["items"].as_array().is_some_and(|i| i.len() == 1)
                    })
            },
        )
        .await;
    }

    let TwoBoxes {
        fa,
        a: sa,
        fb,
        b: sb,
        ..
    } = t;
    sb.shutdown().await.unwrap();
    sa.shutdown().await.unwrap();
    for d in [&fa.dir, &fb.dir] {
        std::fs::remove_dir_all(d).ok();
    }
}

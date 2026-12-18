//! The library lists' times (Oriel sorts by them): `createdAt` / `modifiedAt` of presentations,
//! playlists, themes and props (the document's own, else its file's), and `lastUsedAt`, when
//! this server last showed a presentation or a playlist live (`crate::last_used`). Synthetic
//! documents.

use crate::common::*;
use serde_json::{Value, json};

async fn command(addr: std::net::SocketAddr, c: Value) {
    let r = http(addr, "POST", "/api/v1/commands", &[], Some(c.clone())).await;
    assert_eq!(r.status, 200, "{c}: {}", String::from_utf8_lossy(&r.body));
}

async fn post(addr: std::net::SocketAddr, path: &str, body: Value) -> Value {
    let r = http(addr, "POST", path, &[], Some(body)).await;
    assert!(
        r.status == 200 || r.status == 201,
        "POST {path}: {} {}",
        r.status,
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// The playlist tree node `id` (anywhere in the tree).
fn node<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
    tree.as_array()?.iter().find_map(|n| {
        if n["id"] == id {
            Some(n)
        } else {
            node(&n["children"], id)
        }
    })
}

fn row<'a>(list: &'a Value, id: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("{id} not in {list}"))
}

fn is_time(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lists_say_when_things_were_made_changed_and_last_used() {
    let fx = fixture("list-times");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let (song, second) = (fx.song.id.0.to_string(), fx.second.id.0.to_string());
    let (playlist, folder) = (fx.playlist.id.0.to_string(), fx.folder.id.0.to_string());

    // The fixture's documents carry no times of their own: their files' stand in.
    let tree = get_json(addr, "/api/v1/playlists").await;
    let pl = node(&tree, &playlist).expect("the playlist");
    assert!(
        is_time(&pl["createdAt"]) && is_time(&pl["modifiedAt"]),
        "{pl}"
    );
    assert!(pl.get("lastUsedAt").is_none(), "never used yet: {pl}");
    let list = get_json(addr, "/api/v1/presentations").await;
    assert!(is_time(&row(&list, &song)["createdAt"]), "{list}");
    assert!(row(&list, &song).get("lastUsedAt").is_none(), "{list}");

    // The song goes live from the playlist; then its other two shown slides (the same use; its
    // third slide is disabled, and a third `next` would go on to the second song).
    let item = fx.items()[1].id.0.to_string();
    command(
        addr,
        json!({"type": "triggerPlaylistItem", "playlist": playlist, "item": item}),
    )
    .await;
    let mut used = Value::Null;
    for _ in 0..40 {
        let list = get_json(addr, "/api/v1/presentations").await;
        used = row(&list, &song)["lastUsedAt"].clone();
        if !used.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(is_time(&used), "the song's last use: {used}");
    for _ in 0..2 {
        command(addr, json!({"type": "next"})).await;
    }
    let list = get_json(addr, "/api/v1/presentations").await;
    assert_eq!(row(&list, &song)["lastUsedAt"], used, "the same use");
    assert!(row(&list, &second).get("lastUsedAt").is_none(), "{list}");
    let tree = get_json(addr, "/api/v1/playlists").await;
    assert!(
        is_time(&node(&tree, &playlist).unwrap()["lastUsedAt"]),
        "{tree}"
    );
    assert!(node(&tree, &folder).unwrap().get("lastUsedAt").is_none());
    // A playlist's detail carries its presentations' summaries with the same times.
    let detail = get_json(addr, &format!("/api/v1/playlists/{playlist}")).await;
    let it = detail["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == item)
        .unwrap();
    assert_eq!(it["presentation"]["lastUsedAt"], used);
    // It is kept in the box's data folder (per server, read back after a restart).
    let log = std::fs::read_to_string(fx.dir.join("reports").join("last-used.jsonl"))
        .expect("the last-used record");
    assert!(log.contains(&song) && log.contains(&playlist), "{log}");

    // New documents carry their own times: made and changed now.
    let r = post(
        addr,
        "/api/v1/playlists",
        json!({"name": "Midweek Evening"}),
    )
    .await;
    let id = r["id"].as_str().unwrap().to_string();
    let tree = get_json(addr, "/api/v1/playlists").await;
    let n = node(&tree, &id).unwrap();
    assert!(is_time(&n["createdAt"]), "{n}");
    assert_eq!(n["createdAt"], n["modifiedAt"], "{n}");
    post(addr, "/api/v1/themes", json!({"name": "Harbor Plain"})).await;
    let themes = get_json(addr, "/api/v1/themes").await;
    let t = themes
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Harbor Plain")
        .unwrap();
    assert!(is_time(&t["createdAt"]) && is_time(&t["modifiedAt"]), "{t}");
    post(addr, "/api/v1/props", json!({"name": "Corner Logo"})).await;
    let props = get_json(addr, "/api/v1/props").await;
    let p = props
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Corner Logo")
        .unwrap();
    assert!(is_time(&p["createdAt"]) && is_time(&p["modifiedAt"]), "{p}");
}

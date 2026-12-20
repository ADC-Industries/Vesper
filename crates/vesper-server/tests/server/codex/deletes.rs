//! Deletes of what holds something (a playlist folder, a media bin with items, a bin folder):
//! what happens to its contents (`contents=up|trash|move`, `to`), what the answer says moved,
//! and the trash restore's put-back (`putBack`).

use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;

fn status_of(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

/// A manual bin in `folder` holding the fixture's picture `n` times: its id.
async fn bin_doc(addr: SocketAddr, fx: &Fixture, name: &str, folder: &[&str], n: usize) -> String {
    let bin = model::MediaBin {
        name: name.into(),
        folder: folder.iter().map(|s| s.to_string()).collect(),
        kind: model::MediaBinKind::Manual {
            items: (0..n)
                .map(|_| model::MediaBinItem {
                    id: model::MediaBinItemId::new(),
                    name: None,
                    enabled: true,
                    trigger: model::MediaTrigger::new(fx.asset.id, model::MediaLayer::Background),
                    added_at: None,
                })
                .collect(),
        },
        ..model::MediaBin::default()
    };
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins",
        &[],
        Some(json!({"document": bin})),
    )
    .await;
    status_of(&r, 201, "create a bin");
    bin.id.0.to_string()
}

async fn bin_of(addr: SocketAddr, id: &str) -> (u16, Value) {
    let r = http(addr, "GET", &format!("/api/v1/media-bins/{id}"), &[], None).await;
    (r.status, r.json())
}

fn items_of(b: &Value) -> usize {
    b["items"].as_array().map_or(0, |a| a.len())
}

async fn playlist_folder(addr: SocketAddr, name: &str, parent: Option<&str>) -> String {
    let mut body = json!({"name": name, "kind": "folder"});
    if let Some(p) = parent {
        body["parent"] = json!(p);
    }
    let r = http(addr, "POST", "/api/v1/playlists", &[], Some(body)).await;
    let v = status_of(&r, 201, "create a folder");
    v["id"].as_str().unwrap().to_string()
}

/// Restores the trash entry a delete's answer names, with or without its put-back.
async fn restore(addr: SocketAddr, deleted: &Value, put_back: bool) -> Value {
    let entry = deleted["trashEntry"]
        .as_str()
        .unwrap_or_else(|| panic!("a trash entry: {deleted}"));
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/codex/trash/{entry}/restore"),
        &[],
        Some(json!({"putBack": put_back})),
    )
    .await;
    status_of(&r, 200, "the restore")
}

async fn put_parent(addr: SocketAddr, id: &str, parent: Value) {
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/playlists/{id}"),
        &[],
        Some(json!({"parent": parent})),
    )
    .await;
    status_of(&r, 200, "a playlist moved");
}

async fn parent_of(addr: SocketAddr, id: &str) -> (u16, Value) {
    let r = http(addr, "GET", &format!("/api/v1/playlists/{id}"), &[], None).await;
    (r.status, r.json()["parent"].clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn deletes_say_what_happens_to_contents_and_the_restore_puts_it_back() {
    let fx = fixture("content-deletes");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    // A media item taken out of a bin.
    let bin = bin_doc(addr, &fx, "Scope Example", &[], 2).await;
    let item = bin_of(addr, &bin).await.1["items"][0]["id"].clone();
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/media-bins/{bin}/edits"),
        &[],
        Some(json!({"ops": [{"type": "removeItem", "item": item}]})),
    )
    .await;
    status_of(&r, 200, "a bin item out");
    assert_eq!(items_of(&bin_of(addr, &bin).await.1), 1);

    // A playlist folder with a playlist in it: its contents must be said.
    let folder = fx.folder.id.0.to_string();
    let playlist = fx.playlist.id.0.to_string();
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{folder}"),
        &[],
        None,
    )
    .await;
    status_of(&r, 409, "a folder with contents, nothing said");
    // Up a level: the playlist at the top.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{folder}?contents=up"),
        &[],
        None,
    )
    .await;
    let up = status_of(&r, 200, "contents up");
    assert_eq!(parent_of(addr, &folder).await.0, 404);
    assert_eq!(parent_of(addr, &playlist).await, (200, Value::Null));
    // The answer says what moved from where; the restore puts it back.
    assert_eq!(up["moved"]["playlists"][0]["id"], playlist, "{up}");
    assert_eq!(up["moved"]["playlists"][0]["from"], folder);
    assert_eq!(up["moved"]["playlists"][0]["to"], Value::Null);
    let back = restore(addr, &up, true).await;
    assert_eq!(back["putBack"], 1, "{back}");
    assert_eq!(back["documents"], json!([folder]), "{back}");
    assert_eq!(parent_of(addr, &playlist).await, (200, json!(folder)));
    // Moved into another folder.
    let archive = playlist_folder(addr, "Archive", None).await;
    let holder = playlist_folder(addr, "Holder", None).await;
    let r = http(
        addr,
        "PUT",
        &format!("/api/v1/playlists/{playlist}"),
        &[],
        Some(json!({"parent": holder})),
    )
    .await;
    status_of(&r, 200, "into Holder");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{holder}?contents=move&to={archive}"),
        &[],
        None,
    )
    .await;
    let moved = status_of(&r, 200, "contents moved");
    assert_eq!(parent_of(addr, &playlist).await, (200, json!(archive)));
    assert_eq!(moved["moved"]["playlists"][0]["to"], archive, "{moved}");
    // Moved on since: a put-back leaves it where it is now.
    put_parent(addr, &playlist, Value::Null).await;
    let back = restore(addr, &moved, true).await;
    assert_eq!(back["putBack"], 0, "{back}");
    assert_eq!(
        back["documents"],
        json!([holder]),
        "the folder is back: {back}"
    );
    assert_eq!(parent_of(addr, &playlist).await, (200, Value::Null));
    put_parent(addr, &playlist, json!(archive)).await;
    // Into the trash with it.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/playlists/{archive}?contents=trash"),
        &[],
        None,
    )
    .await;
    status_of(&r, 200, "contents trashed");
    assert_eq!(parent_of(addr, &playlist).await.0, 404);

    // Bins: a bin with items says what happens to them; "up" has no level for items.
    let a = bin_doc(addr, &fx, "Loops", &["Motion"], 1).await;
    let b = bin_doc(addr, &fx, "Walk-in", &["Motion", "Seasons"], 1).await;
    let target = bin_doc(addr, &fx, "Keep", &[], 0).await;
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}"),
        &[],
        None,
    )
    .await;
    status_of(&r, 409, "a bin with items, nothing said");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}?contents=up"),
        &[],
        None,
    )
    .await;
    status_of(&r, 400, "a bin's items have no level up");
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/media-bins/{a}?contents=move&to={target}"),
        &[],
        None,
    )
    .await;
    let moved = status_of(&r, 200, "items moved");
    assert_eq!(bin_of(addr, &a).await.0, 404);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    let m = &moved["moved"]["items"][0];
    assert_eq!(
        (&m["from"], &m["to"]),
        (&json!(a), &json!(target)),
        "{moved}"
    );
    assert_eq!(m["items"].as_array().map(Vec::len), Some(1));
    // The bin back with its item, which leaves the bin it went into.
    let back = restore(addr, &moved, true).await;
    assert_eq!(back["putBack"], 1, "{back}");
    assert_eq!(items_of(&bin_of(addr, &a).await.1), 1);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 0);
    // A bin folder: up a level, then moved into a bin, then into the trash.
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Motion"], "contents": "up"})),
    )
    .await;
    let up = status_of(&r, 200, "folder up");
    assert_eq!(bin_of(addr, &b).await.1["path"], json!(["Seasons"]));
    // Nothing in the trash (a bin folder is no document): the answer names the bins moved.
    assert!(up.get("trashEntry").is_none(), "{up}");
    let bins = up["moved"]["bins"].as_array().unwrap();
    let of = |id: &str| bins.iter().find(|x| x["id"] == id).cloned().unwrap();
    assert_eq!(of(&b)["from"], json!(["Motion", "Seasons"]), "{up}");
    assert_eq!(of(&b)["to"], json!(["Seasons"]));
    assert_eq!(of(&a)["from"], json!(["Motion"]));
    assert_eq!(of(&a)["to"], json!([]));
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Seasons"], "contents": "move", "to": target})),
    )
    .await;
    let gone = status_of(&r, 200, "folder moved into a bin");
    assert_eq!(gone["documents"].as_array().map(Vec::len), Some(1));
    assert_eq!(bin_of(addr, &b).await.0, 404);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    assert_eq!(gone["moved"]["items"][0]["from"], b, "{gone}");
    // Restored without the put-back: the bin back, the items stay where they went.
    let back = restore(addr, &gone, false).await;
    assert!(back.get("putBack").is_none(), "{back}");
    assert_eq!(items_of(&bin_of(addr, &b).await.1), 1);
    assert_eq!(items_of(&bin_of(addr, &target).await.1), 1);
    let old = bin_doc(addr, &fx, "Old Loops", &["Old"], 1).await;
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Old"], "contents": "trash"})),
    )
    .await;
    status_of(&r, 200, "folder trashed");
    assert_eq!(bin_of(addr, &old).await.0, 404);
    let r = http(
        addr,
        "POST",
        "/api/v1/media-bins/folders/delete",
        &[],
        Some(json!({"folder": ["Nowhere"], "contents": "trash"})),
    )
    .await;
    status_of(&r, 404, "no such folder");
    server.shutdown().await.unwrap();
}

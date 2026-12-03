//! Vesper packages (`/api/v1/codex/packages`, `/package-imports`), synthetic fixtures only:
//!
//! - a playlist package from box A (the playlist, its song, the song's library and the media
//!   item's file), imported on a fresh box B into a new collection: documents with their IDs,
//!   the file in B's media library by SHA-256, the asset pointing at it;
//! - a damaged package (one media byte changed) refused at upload with why;
//! - A's whole collection as a Codex export file, previewed and imported into B's collection
//!   that has the playlist's documents already: identical ones left alone, a conflict kept by
//!   default, replaced with `conflicts: replace`;
//! - choices per item: a kept-both playlist pointing at its kept-both presentation, a
//!   same-name presentation kept both by default;
//! - Send to: `media/have`, and a package that leaves out the media the target has, linked
//!   to the target's library there and refused by a Codex that lacks them;
//! - a ProPresenter library's package imported twice, with changes on both sides between:
//!   the import's baselines (`import-sources`), then each document by what changed where
//!   (updated, edited here, both, deleted here, removed there), the same name kept both with
//!   " (ProPresenter)".

use super::media::{noise_png, sha_hex, upload};
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(
        r.status,
        status,
        "{what}: {}",
        String::from_utf8_lossy(&r.body)
    );
    r.json()
}

async fn post(addr: SocketAddr, path: &str, body: Value) -> Resp {
    http(addr, "POST", path, &[], Some(body)).await
}

/// Makes a package and downloads it.
async fn package(addr: SocketAddr, body: Value) -> (Value, Vec<u8>) {
    let info = ok(
        &post(addr, "/api/v1/codex/packages", body).await,
        201,
        "package",
    );
    let id = info["id"].as_str().unwrap();
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/codex/packages/{id}/file"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("application/zip"));
    assert!(
        r.header("content-disposition").unwrap().contains(".vesper"),
        "{:?}",
        r.headers
    );
    assert_eq!(r.body.len() as u64, info["size"].as_u64().unwrap());
    (info, r.body)
}

async fn upload_package(addr: SocketAddr, file: &[u8]) -> Resp {
    http_bytes(addr, "POST", "/api/v1/codex/package-imports", &[], file).await
}

fn kinds(items: &Value, kind: &str) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == kind)
        .map(|i| i["name"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn playlist_and_collection_packages_move_to_another_box() {
    let fa = fixture("cx-package-a");
    let a = start_server(&fa, true, false).await;
    let addr = a.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let png = noise_png(40, 30, 11);
    let up = upload(addr, &main, "Walk-in.png", &png).await;
    let asset = up["asset"]["id"].as_str().unwrap().to_string();
    let song = fa.song.id.to_string();
    let pl = ok(
        &post(addr, "/api/v1/playlists", json!({"name": "Sunday"})).await,
        201,
        "playlist",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &post(
            addr,
            &format!("/api/v1/playlists/{pl}/edits"),
            json!({"ops": [
                {"type": "addItem", "item": {"id": "11111111-1111-4111-8111-111111111111",
                    "kind": {"type": "presentation", "presentation": {"id": song}}}},
                {"type": "addItem", "after": "11111111-1111-4111-8111-111111111111",
                    "item": {"id": "22222222-2222-4222-8222-222222222222",
                    "kind": {"type": "media", "asset": asset}}}
            ]}),
        )
        .await,
        200,
        "items",
    );
    // A folder isn't a playlist.
    let folder = ok(
        &post(
            addr,
            "/api/v1/playlists",
            json!({"name": "Archive", "kind": "folder"}),
        )
        .await,
        201,
        "folder",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = post(addr, "/api/v1/codex/packages", json!({"playlist": folder})).await;
    ok(&r, 400, "folder package");

    // The playlist package: the playlist, its song, the song's library, the media file.
    let (info, file) = package(addr, json!({"playlist": pl})).await;
    let m = &info["manifest"];
    assert_eq!(
        (
            m["format"].as_str(),
            m["version"].as_u64(),
            m["kind"].as_str()
        ),
        (Some("vesper-package"), Some(1), Some("playlist"))
    );
    assert_eq!(m["playlistName"], "Sunday");
    assert!(
        info["fileName"]
            .as_str()
            .unwrap()
            .ends_with(".vesperplaylist")
    );
    let docs = m["documents"].as_array().unwrap();
    let has = |kind: &str, id: &str| docs.iter().any(|d| d["kind"] == kind && d["id"] == id);
    assert!(has("playlistNode", &pl), "{m}");
    assert!(has("presentation", &song), "{m}");
    assert!(has("mediaAsset", &asset), "{m}");
    assert!(docs.iter().any(|d| d["kind"] == "library"), "{m}");
    assert!(!has("playlistNode", &folder));
    // (The song's own background is in it too, when it has one.)
    let media = m["media"].as_array().unwrap();
    let ours = media
        .iter()
        .find(|x| x["sha256"] == sha_hex(&png).as_str())
        .unwrap_or_else(|| panic!("{m}"));
    assert_eq!(ours["assets"], json!([asset]));
    assert_eq!(ours["path"], format!("media/{}/Walk-in.png", sha_hex(&png)));
    let n_media = media.len() as u64;

    // Box B: a fresh Codex.
    let fb = fixture("cx-package-b");
    let b = start_server(&fb, true, false).await;
    let baddr = b.addr;

    // A damaged package is refused with why (the media file's bytes changed).
    let mut bad = file.clone();
    let at = bad
        .windows(png.len().min(64))
        .position(|w| w == &png[..png.len().min(64)])
        .expect("the media file is stored");
    bad[at + 40] ^= 0xff;
    let r = upload_package(baddr, &bad).await;
    let e = ok(&r, 400, "damaged");
    assert!(
        e["error"]["message"].as_str().unwrap().contains("damaged"),
        "{e}"
    );
    let r = upload_package(baddr, b"not a zip").await;
    ok(&r, 400, "not a zip");

    // The good one: previewed, then imported into a new collection.
    let p = ok(&upload_package(baddr, &file).await, 201, "upload");
    assert!(p.get("sameCollection").is_none(), "{p}");
    assert_eq!(kinds(&p["items"], "presentation").len(), 1, "{p}");
    assert!(
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["class"] == "new")
    );
    let pid = p["id"].as_str().unwrap();
    let r = ok(
        &post(
            baddr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({}),
        )
        .await,
        200,
        "apply",
    );
    assert_eq!(r["created"], true);
    assert_eq!(r["media"].as_u64(), Some(n_media));
    assert_eq!(r["skipped"], json!([]), "{r}");
    assert_eq!(r["added"].as_u64().unwrap(), docs.len() as u64, "{r}");
    let new = r["collection"].as_str().unwrap().to_string();
    let s = get_json(baddr, &format!("/api/v1/codex/collections/{new}")).await;
    assert_eq!(s["collection"]["name"], "Sunday", "{s}");
    assert_eq!(s["counts"]["presentations"], 1, "{s}");
    assert_eq!(s["counts"]["playlists"], 1, "{s}");
    assert!(s["counts"]["mediaAssets"].as_u64().unwrap() >= 1, "{s}");
    // The file is in B's media library by its SHA-256, and the asset points at it.
    let media = get_json(baddr, &format!("/api/v1/codex/collections/{new}/media")).await;
    let a = media
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["asset"]["id"] == asset.as_str())
        .unwrap_or_else(|| panic!("{media}"))
        .clone();
    assert_eq!(a["asset"]["location"]["type"], "library", "{a}");
    assert_eq!(a["asset"]["location"]["sha256"], sha_hex(&png).as_str());
    let r = http(
        baddr,
        "GET",
        &format!("/api/v1/codex/blobs/{}.png", sha_hex(&png)),
        &[],
        None,
    )
    .await;
    assert_eq!((r.status, r.body == png), (200, true));
    // The upload is used up.
    let r = http(
        baddr,
        "GET",
        &format!("/api/v1/codex/package-imports/{pid}"),
        &[],
        None,
    )
    .await;
    ok(&r, 404, "used up");

    // A's whole collection: a Codex export file (admins), compared with B's new collection.
    let song_path = format!("/api/v1/presentations/{song}/edits");
    ok(
        &post(
            addr,
            &song_path,
            json!({"ops": [{"type": "setPresentation", "name": "Renamed on A"}]}),
        )
        .await,
        200,
        "rename on A",
    );
    let (info, file) = package(addr, json!({})).await;
    assert_eq!(info["manifest"]["kind"], "collection");
    assert!(
        info["fileName"]
            .as_str()
            .unwrap()
            .ends_with(".vespercollection")
    );
    let p = ok(&upload_package(baddr, &file).await, 201, "upload export");
    let pid = p["id"].as_str().unwrap().to_string();
    let p = ok(
        &http(
            baddr,
            "GET",
            &format!("/api/v1/codex/package-imports/{pid}?collection={new}"),
            &[],
            None,
        )
        .await,
        200,
        "preview against new",
    );
    assert_eq!(p["comparedWith"], new.as_str());
    let cmp = |id: &str| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .map(|i| i["class"].as_str().unwrap().to_string())
    };
    assert_eq!(cmp(&song).as_deref(), Some("conflict"), "{p}");
    assert_eq!(cmp(&pl).as_deref(), Some("identical"), "{p}");
    // The media asset is the same (packaged on another box, another library item, the same
    // bytes).
    assert_eq!(cmp(&asset).as_deref(), Some("identical"), "{p}");
    // By default the song is kept; with `conflicts: replace`, replaced.
    let r = ok(
        &post(
            baddr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": new}),
        )
        .await,
        200,
        "apply kept",
    );
    assert_eq!(r["created"], false);
    assert!(r["kept"].as_u64().unwrap() >= 1, "{r}");
    assert!(r["same"].as_u64().unwrap() >= 2, "{r}");
    let p = ok(&upload_package(baddr, &file).await, 201, "upload again");
    let pid = p["id"].as_str().unwrap().to_string();
    let r = ok(
        &post(
            baddr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": new, "conflicts": "replace"}),
        )
        .await,
        200,
        "apply replace",
    );
    assert!(r["replaced"].as_u64().unwrap() >= 1, "{r}");
    // The collection's change log: the song changed (by the import), after being added.
    let c = get_json(
        baddr,
        &format!("/api/v1/codex/collections/{new}/changes?since=0"),
    )
    .await;
    let song_changes: Vec<&str> = c["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["id"] == song.as_str())
        .map(|e| e["change"].as_str().unwrap())
        .collect();
    assert_eq!(song_changes, ["added", "changed"], "{c}");
}

/// A package as anyone could make it: `docs` (kind, document) and `media` (name, bytes,
/// asset IDs), listed in a manifest with their real SHA-256 and size.
fn crafted(docs: &[(&str, Value)], media: &[(&str, &[u8], Vec<String>)]) -> Vec<u8> {
    crafted_from(docs, media, None)
}

/// [`crafted`], made from another program's library (`origin`: the manifest's).
fn crafted_from(
    docs: &[(&str, Value)],
    media: &[(&str, &[u8], Vec<String>)],
    origin: Option<Value>,
) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut documents = Vec::new();
    for (kind, v) in docs {
        let id = v["id"].as_str().unwrap();
        let path = format!("documents/{kind}/{id}.json");
        let b = serde_json::to_vec(v).unwrap();
        z.start_file(path.as_str(), o).unwrap();
        z.write_all(&b).unwrap();
        documents.push(
            json!({"kind": kind, "id": id, "name": v["name"], "path": path,
            "sha256": sha_hex(&b), "size": b.len()}),
        );
    }
    let mut list = Vec::new();
    for (name, b, assets) in media {
        let sha = sha_hex(b);
        let path = format!("media/{sha}/{name}");
        z.start_file(path.as_str(), o).unwrap();
        z.write_all(b).unwrap();
        list.push(
            json!({"name": name, "path": path, "sha256": sha, "size": b.len(),
            "assets": assets}),
        );
    }
    let mut manifest = json!({
        "format": "vesper-package", "version": 1, "kind": "collection",
        "createdAt": "2026-01-01T00:00:00Z",
        "source": {"id": uuid::Uuid::new_v4(), "name": "Crafted"},
        "documents": documents, "media": list,
    });
    if let Some(o) = origin {
        manifest["origin"] = o;
    }
    z.start_file("vesper-package.json", o).unwrap();
    z.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    z.finish().unwrap().into_inner()
}

/// Uploads `file` and applies it with `apply` (`collection`, the collision choices).
async fn import(addr: SocketAddr, file: &[u8], apply: Value) -> Value {
    let p = ok(&upload_package(addr, file).await, 201, "upload");
    let id = p["id"].as_str().unwrap();
    ok(
        &post(
            addr,
            &format!("/api/v1/codex/package-imports/{id}/apply"),
            apply,
        )
        .await,
        200,
        "apply",
    )
}

/// R8 H01-2: an imported asset whose location would name a file outside the media store (a
/// managed "SHA-256" that is a path, a linked path climbing out) is taken in unresolved, and
/// its file is never served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_imported_asset_never_reaches_a_file_outside_the_media_store() {
    let fx = fixture("cx-package-escape");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    std::fs::write(fx.dir.join("secret.json"), br#"{"secret": true}"#).unwrap();
    let abs = fx.dir.join("secret").to_str().unwrap().to_string();
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let file = crafted(
        &[
            (
                "mediaAsset",
                json!({"id": a, "name": "Absolute",
                    "location": {"type": "managed", "sha256": abs, "extension": "json"}}),
            ),
            (
                "mediaAsset",
                json!({"id": b, "name": "Climbing",
                    "location": {"type": "managed", "sha256": "../../../secret", "extension": "json"},
                    "prep": {"original": {"location": {"type": "managed", "sha256": abs, "extension": "json"}}}}),
            ),
        ],
        &[],
    );
    let r = import(addr, &file, json!({"collection": main})).await;
    assert_eq!(r["added"], 2, "{r}");
    for id in [a, b] {
        let m = get_json(addr, &format!("/api/v1/media/{id}")).await;
        // (Unresolved, the default, isn't written out.)
        assert!(m["asset"]["location"].is_null(), "{m}");
        assert_eq!(m["online"], false, "{m}");
        assert!(m["asset"]["prep"]["original"].is_null(), "{m}");
        let r = http(addr, "GET", &format!("/api/v1/media/{id}/file"), &[], None).await;
        assert_ne!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    }
}

/// R8 H01-6, H01-7: a replaced playlist keeps its folder and place, a replaced presentation its
/// library (a playlist package holds its playlist at the top level; a package can name any
/// library); an unchanged one compares "same"; a folder doesn't become a playlist; show
/// documents are checked as their edits are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replacement_keeps_its_place_and_is_checked() {
    let fx = fixture("cx-package-replace");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let pl = fx.playlist.id.0.to_string();
    let folder = fx.folder.id.0.to_string();
    // The playlist as a playlist package holds it: at the top level, another sort key.
    let mut same = serde_json::to_value(&fx.playlist).unwrap();
    same["parent"] = Value::Null;
    same["sortKey"] = json!("zzz");
    let file = crafted(&[("playlistNode", same.clone())], &[]);
    let p = ok(&upload_package(addr, &file).await, 201, "upload");
    let pid = p["id"].as_str().unwrap();
    let p = get_json(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}?collection={main}"),
    )
    .await;
    assert_eq!(p["items"][0]["class"], "identical", "{p}");
    // Renamed: replaced, still in its folder.
    let mut renamed = same.clone();
    renamed["name"] = json!("Renamed by the package");
    // The song pointing at a library the collection lacks.
    let mut song = serde_json::to_value(&fx.song).unwrap();
    song["library"] = json!(uuid::Uuid::new_v4());
    song["name"] = json!("Song renamed by the package");
    // The folder turned into a playlist.
    let mut as_playlist = serde_json::to_value(&fx.playlist).unwrap();
    as_playlist["id"] = json!(folder);
    as_playlist["parent"] = Value::Null;
    // A timer no edit would take (a countdown of a thousand hours).
    let timer = model::Timer {
        name: "Crafted".into(),
        kind: model::TimerKind::Countdown {
            seconds: 3_600_000.0,
        },
        ..Default::default()
    };
    let file = crafted(
        &[
            ("presentation", song),
            ("playlistNode", renamed),
            ("playlistNode", as_playlist),
            ("timer", serde_json::to_value(&timer).unwrap()),
        ],
        &[],
    );
    let r = import(
        addr,
        &file,
        json!({"collection": main, "conflicts": "replace"}),
    )
    .await;
    assert_eq!(r["replaced"], 2, "{r}");
    let skipped: Vec<&str> = r["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert_eq!(skipped, ["playlistNode", "timer"], "{r}");
    let d = get_json(addr, &format!("/api/v1/playlists/{pl}")).await;
    assert_eq!(d["name"], "Renamed by the package", "{d}");
    assert_eq!(d["parent"], folder.as_str(), "{d}");
    let p = get_json(addr, &format!("/api/v1/presentations/{}", fx.song.id.0)).await;
    assert_eq!(p["name"], "Song renamed by the package", "{p}");
    assert_eq!(p["library"], fx.library.id.0.to_string().as_str(), "{p}");
    let t = get_json(addr, "/api/v1/timers").await;
    assert!(!t.to_string().contains("Crafted"), "{t}");
}

/// R8 H01-8: an upload whose length would leave less free space than the Codex keeps is
/// refused before its body is read, and leaves no file behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_too_large_for_the_disk_is_refused_at_once() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let fx = fixture("cx-package-space");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
    // A petabyte announced; a few bytes sent.
    let req = format!(
        "POST /api/v1/codex/package-imports HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\nPK",
        1u64 << 50
    );
    c.write_all(req.as_bytes()).await.unwrap();
    let mut resp = Vec::new();
    tokio::time::timeout(std::time::Duration::from_secs(30), c.read_to_end(&mut resp))
        .await
        .expect("an answer without the body")
        .unwrap();
    let head = String::from_utf8_lossy(&resp);
    assert!(head.starts_with("HTTP/1.1 507"), "{head}");
    let left = std::fs::read_dir(fx.dir.join("codex-packages").join("in"))
        .map(|d| d.count())
        .unwrap_or(0);
    assert_eq!(left, 0);
}

/// The ID of a document of `kind` the collection's change log shows added (the last one).
async fn added(addr: SocketAddr, collection: &str, kind: &str, but: &[&str]) -> String {
    let c = get_json(
        addr,
        &format!("/api/v1/codex/collections/{collection}/changes?since=0"),
    )
    .await;
    c["changes"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .filter(|e| e["kind"] == kind && e["change"] == "added")
        .map(|e| e["id"].as_str().unwrap().to_string())
        .find(|id| !but.contains(&id.as_str()))
        .unwrap_or_else(|| panic!("no {kind} added: {c}"))
}

/// The presentation a playlist's first item shows (`GET /playlists/{id}`).
fn first_presentation(pl: &Value) -> String {
    pl["items"][0]["kind"]["presentation"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{pl}"))
        .to_string()
}

/// Per-item choices: a playlist and its song kept both (the copy points at the copy, both
/// suffixed); a same-name presentation (another ID) kept both by default; a decision for a
/// document the package lacks refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn apply_with_decisions_keeps_both_and_the_copies_point_at_each_other() {
    let fx = fixture("cx-package-decide");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let song = fx.song.id.to_string();
    let pl = ok(
        &post(addr, "/api/v1/playlists", json!({"name": "Evening"})).await,
        201,
        "playlist",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let add = |after: Option<&str>, item: &str| {
        let mut op = json!({"type": "addItem", "item": {"id": item,
            "kind": {"type": "presentation", "presentation": {"id": song}}}});
        if let Some(a) = after {
            op["after"] = json!(a);
        }
        json!({"ops": [op]})
    };
    let first = "33333333-3333-4333-8333-333333333333";
    ok(
        &post(
            addr,
            &format!("/api/v1/playlists/{pl}/edits"),
            add(None, first),
        )
        .await,
        200,
        "item",
    );
    let (_, file) = package(addr, json!({"playlist": pl})).await;
    // Both change here after the package was made: conflicts.
    ok(
        &post(
            addr,
            &format!("/api/v1/presentations/{song}/edits"),
            json!({"ops": [{"type": "setPresentation", "name": "Changed here"}]}),
        )
        .await,
        200,
        "rename",
    );
    ok(
        &post(
            addr,
            &format!("/api/v1/playlists/{pl}/edits"),
            add(Some(first), "44444444-4444-4444-8444-444444444444"),
        )
        .await,
        200,
        "second item",
    );
    let p = ok(&upload_package(addr, &file).await, 201, "upload");
    let pid = p["id"].as_str().unwrap().to_string();
    let p = get_json(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}?collection={main}"),
    )
    .await;
    let item = |id: &str| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{id}: {p}"))
    };
    assert_eq!(item(&song)["class"], "conflict", "{p}");
    assert_eq!(item(&song)["defaultChoice"], "keepExisting", "{p}");
    assert_eq!(item(&pl)["class"], "conflict", "{p}");

    // A decision for a document the package lacks: refused, the upload stays.
    let r = post(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}/apply"),
        json!({"collection": main, "decisions": [
            {"kind": "presentation", "id": uuid::Uuid::new_v4(), "choice": "replace"}]}),
    )
    .await;
    assert_eq!(
        ok(&r, 400, "unknown decision")["error"]["field"],
        "decisions"
    );

    let r = ok(
        &post(
            addr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": main, "decisions": [
                {"kind": "presentation", "id": song, "choice": "keepBoth"},
                {"kind": "playlistNode", "id": pl, "choice": "keepBoth"}]}),
        )
        .await,
        200,
        "apply",
    );
    assert_eq!(
        (r["keptBoth"].as_u64(), r["added"].as_u64()),
        (Some(2), Some(0)),
        "{r}"
    );
    assert_eq!(r["replaced"], 0, "{r}");
    // The copy of the playlist shows the copy of the song; the originals as they were.
    let copy = added(addr, &main, "playlistNode", &[&pl]).await;
    let c = get_json(addr, &format!("/api/v1/playlists/{copy}")).await;
    assert_eq!(c["name"], "Evening (imported)", "{c}");
    let copy_song = first_presentation(&c);
    assert_ne!(copy_song, song);
    let cs = get_json(addr, &format!("/api/v1/presentations/{copy_song}")).await;
    assert_eq!(
        cs["name"].as_str().unwrap(),
        format!("{} (imported)", fx.song.name),
        "{cs}"
    );
    let orig = get_json(addr, &format!("/api/v1/presentations/{song}")).await;
    assert_eq!(orig["name"], "Changed here");
    let o = get_json(addr, &format!("/api/v1/playlists/{pl}")).await;
    assert_eq!(o["items"].as_array().unwrap().len(), 2, "{o}");
    assert_eq!(first_presentation(&o), song);

    // A song made by hand elsewhere with a name this collection has: same-name, kept both by
    // default.
    let mut hand = serde_json::to_value(&fx.song).unwrap();
    let hand_id = uuid::Uuid::new_v4().to_string();
    hand["id"] = json!(hand_id);
    hand["name"] = json!("changed HERE ");
    let file = crafted(&[("presentation", hand)], &[]);
    let p = ok(&upload_package(addr, &file).await, 201, "upload hand");
    let pid = p["id"].as_str().unwrap();
    let p = get_json(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}?collection={main}"),
    )
    .await;
    let it = &p["items"][0];
    assert_eq!(it["class"], "sameName", "{p}");
    assert_eq!(it["existing"]["id"], song.as_str(), "{p}");
    assert_eq!(it["defaultChoice"], "keepBoth", "{p}");
    let r = ok(
        &post(
            addr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": main}),
        )
        .await,
        200,
        "apply hand",
    );
    assert_eq!(r["keptBoth"], 1, "{r}");
    let h = get_json(addr, &format!("/api/v1/presentations/{hand_id}")).await;
    assert_eq!(h["name"], "changed HERE (imported)", "{h}");
}

/// Send to: the target says which media files it has (`media/have`); the package made for it
/// leaves them out, and the target's import links them to its own library's bytes. A Codex
/// that lacks a left-out file refuses the package at its preview, with why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_package_without_the_media_the_target_has_links_its_library() {
    let fa = fixture("cx-package-send-a");
    let a = start_server(&fa, true, false).await;
    let main_a = get_json(a.addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let png = noise_png(48, 32, 23);
    let sha = sha_hex(&png);
    let up = upload(a.addr, &main_a, "Welcome.png", &png).await;
    let asset = up["asset"]["id"].as_str().unwrap().to_string();
    let pl = ok(
        &post(a.addr, "/api/v1/playlists", json!({"name": "Sent"})).await,
        201,
        "playlist",
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        &post(
            a.addr,
            &format!("/api/v1/playlists/{pl}/edits"),
            json!({"ops": [{"type": "addItem", "item": {"id": "55555555-5555-4555-8555-555555555555",
                "kind": {"type": "media", "asset": asset}}}]}),
        )
        .await,
        200,
        "item",
    );

    // The listing: every media file with its SHA-256, no file made.
    let list = ok(
        &post(
            a.addr,
            "/api/v1/codex/packages",
            json!({"playlist": pl, "listOnly": true}),
        )
        .await,
        201,
        "list",
    );
    assert_eq!(
        (list["id"].as_str(), list["size"].as_u64()),
        (Some(""), Some(0)),
        "{list}"
    );
    let listed: Vec<&str> = list["manifest"]["media"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            assert!(m.get("omitted").is_none(), "{m}");
            m["sha256"].as_str().unwrap()
        })
        .collect();
    assert!(listed.contains(&sha.as_str()), "{list}");

    // Box B has the same picture already (uploaded there under another name).
    let fb = fixture("cx-package-send-b");
    let b = start_server(&fb, true, false).await;
    let main_b = get_json(b.addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    upload(b.addr, &main_b, "Same bytes.png", &png).await;
    let other = "f".repeat(64);
    let h = ok(
        &post(
            b.addr,
            "/api/v1/codex/media/have",
            json!({"sha256s": [sha, other, sha]}),
        )
        .await,
        200,
        "have",
    );
    assert_eq!(h["have"], json!([sha]), "{h}");
    let r = post(
        b.addr,
        "/api/v1/codex/media/have",
        json!({"sha256s": ["../x"]}),
    )
    .await;
    assert_eq!(ok(&r, 400, "bad hash")["error"]["field"], "sha256s");
    let r = post(
        a.addr,
        "/api/v1/codex/packages",
        json!({"playlist": pl, "omitMedia": ["nope"]}),
    )
    .await;
    assert_eq!(ok(&r, 400, "bad omit")["error"]["field"], "omitMedia");

    // The package for B leaves the picture out.
    let (info, file) = package(a.addr, json!({"playlist": pl, "omitMedia": h["have"]})).await;
    let m = info["manifest"]["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["sha256"] == sha.as_str())
        .cloned()
        .unwrap_or_else(|| panic!("{info}"));
    assert_eq!(m["omitted"], true, "{m}");
    assert_eq!(m["assets"], json!([asset]));
    let head = &png[..png.len().min(64)];
    assert!(
        !file.windows(head.len()).any(|w| w == head),
        "the picture's bytes aren't in the package"
    );
    let p = ok(&upload_package(b.addr, &file).await, 201, "upload to B");
    let omitted_bytes = m["size"].as_u64().unwrap();
    let all: u64 = info["manifest"]["media"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["size"].as_u64().unwrap())
        .sum();
    assert_eq!(p["mediaBytes"].as_u64(), Some(all - omitted_bytes), "{p}");
    let pid = p["id"].as_str().unwrap();
    let r = ok(
        &post(
            b.addr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": main_b}),
        )
        .await,
        200,
        "apply on B",
    );
    assert_eq!(r["skipped"], json!([]), "{r}");
    let media = get_json(b.addr, &format!("/api/v1/codex/collections/{main_b}/media")).await;
    let x = media
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["asset"]["id"] == asset.as_str())
        .unwrap_or_else(|| panic!("{media}"));
    assert_eq!(x["asset"]["location"]["type"], "library", "{x}");
    assert_eq!(x["asset"]["location"]["sha256"], sha.as_str(), "{x}");
    let r = http(
        b.addr,
        "GET",
        &format!("/api/v1/media/{asset}/file"),
        &[],
        None,
    )
    .await;
    assert_eq!((r.status, r.body == png), (200, true));

    // A fresh Codex lacks the picture: the preview fails, naming it.
    let fc = fixture("cx-package-send-c");
    let c = start_server(&fc, true, false).await;
    let r = upload_package(c.addr, &file).await;
    let e = ok(&r, 409, "missing promised media");
    let msg = e["error"]["message"].as_str().unwrap();
    assert!(msg.contains("Welcome.png") && msg.contains(&sha), "{msg}");
}

/// Import ▸ ProPresenter Library…: a package made from another program's library (its
/// manifest's `origin`) into a collection twice, with changes in between on both sides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_propresenter_library_imported_twice_keeps_what_changed_where() {
    let fx = fixture("cx-package-reimport");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let origin =
        json!({"program": "proPresenter", "library": "made-up-identity", "name": "Made-up Church"});
    let lib = model::Library {
        name: "Made-up PP Library".into(),
        ..Default::default()
    };
    let song = |name: &str| model::Presentation {
        name: name.into(),
        library: Some(lib.id),
        ..Default::default()
    };
    let names = [
        "Same Both",
        "Changed There",
        "Edited Here",
        "Changed Both",
        "Deleted Here",
        "Removed There",
    ];
    let songs: Vec<model::Presentation> = names.iter().map(|n| song(n)).collect();
    // The program has a song named as the collection's own one.
    let twin = song(&fx.song.name);
    let docs = |songs: &[model::Presentation]| -> Vec<(&'static str, Value)> {
        let mut d = vec![("library", serde_json::to_value(&lib).unwrap())];
        d.extend(
            songs
                .iter()
                .map(|s| ("presentation", serde_json::to_value(s).unwrap())),
        );
        d
    };
    let mut first = songs.clone();
    first.push(twin.clone());
    let file = crafted_from(&docs(&first), &[], Some(origin.clone()));

    // Nothing imported from it yet.
    let src = get_json(
        addr,
        &format!("/api/v1/codex/import-sources?collection={main}"),
    )
    .await;
    assert_eq!(src["sources"], json!([]), "{src}");

    let r = import(addr, &file, json!({"collection": main})).await;
    assert_eq!(
        (r["added"].as_u64(), r["keptBoth"].as_u64()),
        (Some(7), Some(1)),
        "{r}"
    );
    let t = get_json(addr, &format!("/api/v1/presentations/{}", twin.id.0)).await;
    assert_eq!(t["name"], format!("{} (ProPresenter)", fx.song.name), "{t}");
    let src = get_json(
        addr,
        &format!("/api/v1/codex/import-sources?collection={main}"),
    )
    .await;
    assert_eq!(src["sources"][0]["program"], "proPresenter", "{src}");
    assert_eq!(src["sources"][0]["library"], "made-up-identity", "{src}");
    assert_eq!(src["sources"][0]["name"], "Made-up Church", "{src}");
    assert_eq!(src["sources"][0]["documents"], 8, "{src}");

    // The same package again: nothing to do.
    let p = ok(&upload_package(addr, &file).await, 201, "upload");
    let pid = p["id"].as_str().unwrap();
    let p = get_json(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}?collection={main}"),
    )
    .await;
    let classes: Vec<&str> = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["class"].as_str().unwrap())
        .collect();
    assert!(classes.iter().all(|c| *c == "identical"), "{p}");
    let _ = http(
        addr,
        "DELETE",
        &format!("/api/v1/codex/package-imports/{pid}"),
        &[],
        None,
    )
    .await;

    // Here: one edited, one edited that changes there too, one deleted.
    for (i, name) in [(2, "Edited Here (ours)"), (3, "Changed Both (ours)")] {
        ok(
            &post(
                addr,
                &format!("/api/v1/presentations/{}/edits", songs[i].id.0),
                json!({"ops": [{"type": "setPresentation", "name": name}]}),
            )
            .await,
            200,
            "edit here",
        );
    }
    ok(
        &http(
            addr,
            "DELETE",
            &format!("/api/v1/presentations/{}", songs[4].id.0),
            &[],
            None,
        )
        .await,
        200,
        "delete here",
    );
    // There: two changed, one removed.
    let mut there = songs[..5].to_vec();
    there[1].category = Some("Changed in ProPresenter".into());
    there[3].category = Some("Changed in ProPresenter".into());
    there.push(twin.clone());
    let file = crafted_from(&docs(&there), &[], Some(origin));
    let p = ok(&upload_package(addr, &file).await, 201, "upload again");
    let pid = p["id"].as_str().unwrap().to_string();
    let p = get_json(
        addr,
        &format!("/api/v1/codex/package-imports/{pid}?collection={main}"),
    )
    .await;
    let class = |id: uuid::Uuid| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id.to_string())
            .map(|i| i["class"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    assert_eq!(class(songs[0].id.0), "identical", "{p}");
    assert_eq!(class(songs[1].id.0), "updated", "{p}");
    assert_eq!(class(songs[2].id.0), "editedHere", "{p}");
    assert_eq!(class(songs[3].id.0), "conflict", "{p}");
    assert_eq!(class(songs[4].id.0), "deletedHere", "{p}");
    assert_eq!(class(twin.id.0), "identical", "{p}");
    let r = ok(
        &post(
            addr,
            &format!("/api/v1/codex/package-imports/{pid}/apply"),
            json!({"collection": main}),
        )
        .await,
        200,
        "apply again",
    );
    assert_eq!(
        (
            r["updated"].as_u64(),
            r["keptHere"].as_u64(),
            r["notRestored"].as_u64(),
            r["kept"].as_u64(),
            r["added"].as_u64(),
            r["replaced"].as_u64()
        ),
        (Some(1), Some(1), Some(1), Some(1), Some(0), Some(0)),
        "{r}"
    );
    let ids: Vec<String> = songs.iter().map(|s| s.id.0.to_string()).collect();
    let get = |i: usize| {
        let path = format!("/api/v1/presentations/{}", ids[i]);
        async move { get_json(addr, &path).await }
    };
    assert_eq!(get(1).await["category"], "Changed in ProPresenter");
    assert_eq!(get(2).await["name"], "Edited Here (ours)");
    assert_eq!(get(3).await["name"], "Changed Both (ours)");
    assert!(get(3).await["category"].is_null());
    let gone = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{}", songs[4].id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(gone.status, 404, "not brought back");
    assert_eq!(get(5).await["name"], "Removed There", "left alone");
    // The updated song's version before is in its history.
    let h = get_json(
        addr,
        &format!("/api/v1/codex/history/presentation/{}", songs[1].id.0),
    )
    .await;
    assert!(
        !h["versions"].as_array().map(Vec::is_empty).unwrap_or(true),
        "{h}"
    );
}

/// Review 5: a package's (or a ProPresenter import's) presentation or macro with an action the
/// server refuses is imported with that action tidied, listed in `tidied`: a delay out of
/// range clamped (an older converter kept ProPresenter's negative delays), an action to this
/// machine left out. A replacement keeps an action the collection's own copy stores as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_actions_are_tidied_and_reported_not_the_document_skipped() {
    let fx = fixture("cx-package-tidy");
    let comm = |protocol, address: &str| {
        model::SlideAction::new(model::ActionKind::Communication {
            protocol,
            address: address.into(),
            message: "GO".into(),
            method: model::HttpMethod::Get,
        })
    };
    let own = comm(model::CommProtocol::Tcp, "127.0.0.1:5556");
    // The fixture's song stores an action to this machine (saved before the check).
    let mut song = fx.song.clone();
    song.sections[0].slides[0].actions = vec![own.clone()];
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &song.id.0.to_string(),
        &song,
    );
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();

    let mut late = comm(model::CommProtocol::Udp, "192.0.2.10:9000");
    late.delay = -2.0;
    let mut new = fx.second.clone();
    new.id = model::PresentationId::new();
    new.name = "Crafted Song".into();
    new.sections[0].slides[0].actions = vec![own.duplicate(), late.clone()];
    let mut renamed = song.clone();
    renamed.name = "Song renamed by the package".into();
    let m = model::Macro {
        name: "Crafted Macro".into(),
        sort_key: "z".into(),
        actions: vec![
            own.duplicate(),
            comm(model::CommProtocol::Udp, "192.0.2.11:9000"),
        ],
        ..model::Macro::default()
    };
    let file = crafted(
        &[
            ("presentation", serde_json::to_value(&new).unwrap()),
            ("presentation", serde_json::to_value(&renamed).unwrap()),
            ("macro", serde_json::to_value(&m).unwrap()),
        ],
        &[],
    );
    let r = import(
        addr,
        &file,
        json!({"collection": main, "conflicts": "replace"}),
    )
    .await;
    assert_eq!(r["skipped"], json!([]), "{r}");
    assert_eq!(r["added"], 2, "{r}");
    assert_eq!(r["replaced"], 1, "{r}");
    let tidied = r["tidied"].as_array().expect("tidied listed");
    let of = |id: String| {
        tidied
            .iter()
            .find(|t| t["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id} in {r}"))["reason"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let why = of(new.id.0.to_string());
    assert!(
        why.contains("set to 0 s") && why.contains("this machine"),
        "{why}"
    );
    assert!(of(m.id.0.to_string()).contains("this machine"), "{r}");
    assert_eq!(
        tidied.len(),
        2,
        "the replaced song keeps its own action: {r}"
    );

    let p = get_json(addr, &format!("/api/v1/presentations/{}", new.id.0)).await;
    let mut kept = late.clone();
    kept.delay = 0.0;
    assert_eq!(
        p["sections"][0]["slides"][0]["actions"],
        json!([kept]),
        "{p}"
    );
    let p = get_json(addr, &format!("/api/v1/presentations/{}", song.id.0)).await;
    assert_eq!(p["name"], "Song renamed by the package");
    assert_eq!(
        p["sections"][0]["slides"][0]["actions"],
        json!([own]),
        "{p}"
    );
    let got = get_json(addr, &format!("/api/v1/macros/{}", m.id.0)).await;
    assert_eq!(got["actions"], json!([m.actions[1]]), "{got}");
}

/// Review 6: a document is listed in `tidied` only once it is added or replaced (a second
/// import of the same package finds it the same: not listed); a TCP / UDP address that can't
/// be read as `host:port` (saved by an older version) is cleared, the action and its message
/// kept, the note showing no more of the address than it could read; so is an HTTP address
/// that isn't an http:// or https:// URL (review 8); an action of a protocol a newer version
/// added is never left out for its address's form.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tidied_lists_documents_that_went_in_and_keeps_actions_with_unreadable_addresses() {
    let fx = fixture("cx-package-tidy-6");
    let s = start_server(&fx, true, false).await;
    let addr = s.addr;
    let main = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let comm = |protocol, address: &str, message: &str| {
        model::SlideAction::new(model::ActionKind::Communication {
            protocol,
            address: address.into(),
            message: message.into(),
            method: model::HttpMethod::Get,
        })
    };
    let no_port = comm(model::CommProtocol::Tcp, "lights.local", r"GO 1\r");
    let secret = comm(model::CommProtocol::Udp, "admin:secret@cam.local:9000", "X");
    let own = comm(model::CommProtocol::Tcp, "127.0.0.1:5556", "Y");
    let ftp = comm(
        model::CommProtocol::Http,
        "ftp://admin:secret@cam.local/x",
        "V",
    );
    let mut song = fx.second.clone();
    song.id = model::PresentationId::new();
    song.name = "Tidied Song".into();
    song.sections[0].slides[0].actions = vec![no_port.clone(), secret.clone(), ftp.clone()];
    let mut song = serde_json::to_value(&song).unwrap();
    // A protocol of a newer version (read as `unknown` here).
    let newer = json!({"id": uuid::Uuid::new_v4().to_string(), "enabled": true,
        "kind": {"type": "communication", "protocol": "websocket",
                 "address": "ws://cam.local/cue", "message": "Z", "method": "GET"}});
    song["sections"][0]["slides"][0]["actions"]
        .as_array_mut()
        .unwrap()
        .push(newer);
    let m = model::Macro {
        name: "Tidied Macro".into(),
        sort_key: "z".into(),
        actions: vec![
            own.clone(),
            comm(model::CommProtocol::Udp, "192.0.2.11:9000", "W"),
        ],
        ..model::Macro::default()
    };
    let file = crafted(
        &[
            ("presentation", song.clone()),
            ("macro", serde_json::to_value(&m).unwrap()),
        ],
        &[],
    );
    let apply = json!({"collection": main, "conflicts": "replace"});
    let r = import(addr, &file, apply.clone()).await;
    assert_eq!(r["skipped"], json!([]), "{r}");
    assert_eq!(r["added"], 2, "{r}");
    let tidied = r["tidied"].as_array().expect("tidied listed").clone();
    assert_eq!(tidied.len(), 2, "{r}");
    let why = tidied
        .iter()
        .find(|t| t["id"] == song["id"])
        .unwrap_or_else(|| panic!("{r}"))["reason"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(why.matches("address was cleared").count(), 3, "{why}");
    assert!(why.contains("ftp://cam.local isn't an http://"), "{why}");
    assert!(
        !why.contains("secret") && !why.contains("left out"),
        "{why}"
    );

    let id = song["id"].as_str().unwrap();
    let p = get_json(addr, &format!("/api/v1/presentations/{id}")).await;
    let actions = p["sections"][0]["slides"][0]["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 4, "every action kept: {p}");
    // Cleared (an empty address isn't written), the message kept.
    assert!(actions[0]["kind"].get("address").is_none(), "{p}");
    assert_eq!(actions[0]["kind"]["message"], r"GO 1\r", "{p}");
    assert!(actions[1]["kind"].get("address").is_none(), "{p}");
    assert!(actions[2]["kind"].get("address").is_none(), "{p}");
    assert_eq!(actions[2]["kind"]["message"], "V", "{p}");
    assert_eq!(actions[3]["kind"]["address"], "ws://cam.local/cue", "{p}");

    // The same package again: nothing changes, nothing is listed as tidied.
    let r = import(addr, &file, apply).await;
    assert_eq!(r["skipped"], json!([]), "{r}");
    assert_eq!(r["same"], 2, "{r}");
    assert!(r["tidied"].as_array().is_none_or(Vec::is_empty), "{r}");
}

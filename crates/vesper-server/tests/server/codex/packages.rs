//! Vesper packages (`/api/v1/codex/packages`, `/package-imports`), synthetic fixtures only:
//!
//! - a playlist package from box A (the playlist, its song, the song's library and the media
//!   item's file), imported on a fresh box B into a new collection: documents with their IDs,
//!   the file in B's media library by SHA-256, the asset pointing at it;
//! - a damaged package (one media byte changed) refused at upload with why;
//! - A's whole collection as a Codex export file, previewed and imported into B's collection
//!   that has the playlist's documents already: same ones left alone, a differing one kept
//!   without `replace`, replaced with it.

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
            .all(|i| i["comparison"] == "new")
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
            .map(|i| i["comparison"].as_str().unwrap().to_string())
    };
    assert_eq!(cmp(&song).as_deref(), Some("differs"), "{p}");
    assert_eq!(cmp(&pl).as_deref(), Some("same"), "{p}");
    // Without `replace` the song is kept; with it, replaced.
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
            json!({"collection": new, "replace": true}),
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
    let manifest = json!({
        "format": "vesper-package", "version": 1, "kind": "collection",
        "createdAt": "2026-01-01T00:00:00Z",
        "source": {"id": uuid::Uuid::new_v4(), "name": "Crafted"},
        "documents": documents, "media": list,
    });
    z.start_file("vesper-package.json", o).unwrap();
    z.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    z.finish().unwrap().into_inner()
}

/// Uploads `file` and applies it with `apply` (`collection`, `replace`).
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
    assert_eq!(p["items"][0]["comparison"], "same", "{p}");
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
    let r = import(addr, &file, json!({"collection": main, "replace": true})).await;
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

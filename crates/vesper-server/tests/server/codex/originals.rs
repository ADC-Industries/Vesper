//! An imported deck keeps its original file (plan item C4): the `.pptx` goes into the media
//! library's `Originals` folder as a `document`, attached to the import's first new picture
//! with the role `original`, named by the presentation's `originalFile`, marked in use, never
//! listed as media; it downloads from the Codex box, survives a deleted slide and a deleted
//! presentation, goes into the library's trash with its picture, and an admin removes it (the
//! library item only once no presentation names it). Synthetic decks
//! (`pptx_import::synthetic`); no slide pictures.

use crate::common::*;
use pptx_import::synthetic::{self, DeckSpec, SlideSpec};
use serde_json::{Value, json};
use sha2::Digest;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use vesper_server::{RunningServer, ServerConfig, start};

async fn start_plain(fx: &Fixture) -> RunningServer {
    start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        slide_pictures: pptx_import::render::Renderer::Off,
        ..crate::common::config(&fx.dir)
    })
    .await
    .expect("server starts")
}

async fn import(addr: SocketAddr, query: &str, bytes: &[u8]) -> Value {
    let r = http_bytes(
        addr,
        "POST",
        &format!("/api/v1/codex/imports/pptx?{query}"),
        &[],
        bytes,
    )
    .await;
    assert_eq!(r.status, 202, "{}", String::from_utf8_lossy(&r.body));
    let id = r.json()["id"].as_str().unwrap().to_string();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let j = get_json(addr, &format!("/api/v1/codex/imports/pptx/{id}")).await;
        match j["state"].as_str() {
            Some("done") => return j,
            Some("failed") => panic!("import failed: {j}"),
            _ => {}
        }
        assert!(Instant::now() < deadline, "import in time: {j}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Two slides: a title with a red picture, then a plain title.
fn deck() -> Vec<u8> {
    synthetic::build(&DeckSpec {
        title: Some("Morning notices".into()),
        slides: vec![
            SlideSpec {
                shapes: format!(
                    "{}{}",
                    synthetic::title(2, "Welcome"),
                    synthetic::picture(
                        4,
                        "Photo",
                        "rIdP",
                        (6_096_000, 0, 6_096_000, 3_429_000),
                        ""
                    )
                ),
                media: vec![(
                    "rIdP".into(),
                    "image1.png".into(),
                    synthetic::png(64, 36, [230, 20, 20]),
                )],
                ..SlideSpec::default()
            },
            SlideSpec {
                shapes: synthetic::title(2, "Thanks"),
                ..SlideSpec::default()
            },
        ],
        ..DeckSpec::default()
    })
}

/// One slide of text: no picture at all.
fn words_only() -> Vec<u8> {
    synthetic::build(&DeckSpec {
        slides: vec![SlideSpec {
            shapes: synthetic::title(2, "Only words"),
            ..SlideSpec::default()
        }],
        ..DeckSpec::default()
    })
}

fn sha(b: &[u8]) -> String {
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// The presentation an import made, and the original file it names.
async fn made(addr: SocketAddr, job: &Value) -> (String, Value) {
    let pid = job["report"]["presentation"].as_str().unwrap().to_string();
    let p = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    (pid, p["originalFile"].clone())
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < deadline, "in time: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_imported_deck_keeps_its_original_file() {
    let fx = fixture("originals-kept");
    let server = start_plain(&fx).await;
    let addr = server.addr;
    let lib = server.shared.library.clone();
    let bytes = deck();

    let job = import(addr, "fileName=Notices.pptx", &bytes).await;
    assert!(
        job["report"].get("originalProblem").is_none(),
        "{}",
        job["report"]
    );
    let collection = job["collection"].as_str().unwrap().to_string();
    let (pid, orig) = made(addr, &job).await;
    assert_eq!(orig["name"], "Notices.pptx", "{orig}");
    assert_eq!(orig["size"], bytes.len() as u64);
    assert_eq!(orig["sha256"], sha(&bytes));
    let item = orig["item"].as_str().expect("an item").to_string();

    // In the library: a document in Originals, attached to the deck's picture as its original.
    let media = get_json(
        addr,
        &format!("/api/v1/codex/collections/{collection}/media"),
    )
    .await;
    let picture = media
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            m["asset"]["name"]
                .as_str()
                .is_some_and(|n| n.contains("image1"))
        })
        .unwrap_or_else(|| panic!("the picture: {media}"));
    let picture_item = picture["asset"]["location"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let it = lib.catalog_item(&item).expect("in the library");
    assert_eq!(it.kind, "document");
    assert_eq!(it.path, "Originals/Notices.pptx");
    assert_eq!(it.attached_to.as_deref(), Some(picture_item.as_str()));
    assert_eq!(it.role, "original");
    let parent = lib.catalog_item(&picture_item).unwrap();
    assert!(
        parent
            .attachments
            .iter()
            .any(|a| a.id == item && a.role == "original"),
        "{:?}",
        parent.attachments
    );
    // Never listed as media.
    let listed = get_json(addr, "/api/v1/codex/library").await;
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["id"] != item.as_str()),
        "{listed}"
    );
    // Marked in use.
    until("the original marked in use", || {
        lib.marked().contains(&item)
    })
    .await;

    // As this box sees it, and downloaded.
    let o = get_json(addr, &format!("/api/v1/presentations/{pid}/original")).await;
    assert_eq!(o["collection"], collection.as_str());
    assert_eq!(o["presentation"], pid.as_str());
    assert_eq!(o["file"]["item"], item.as_str());
    assert_eq!(o["state"], "local", "{o}");
    let url = format!("/api/v1/codex/collections/{collection}/presentations/{pid}/original");
    let r = http(addr, "GET", &url, &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.body, bytes, "the very file");
    assert!(
        r.header("content-disposition")
            .is_some_and(|c| c.starts_with("attachment") && c.contains("Notices.pptx")),
        "{:?}",
        r.headers
    );
    assert!(
        r.header("content-type")
            .is_some_and(|t| t.contains("presentationml")),
        "{:?}",
        r.headers
    );

    // The same file again: the same library item (still attached to the same picture).
    let again = import(addr, "fileName=Notices.pptx&name=Notices%20again", &bytes).await;
    let (pid2, orig2) = made(addr, &again).await;
    assert_eq!(orig2["item"], item.as_str());
    let it = lib.catalog_item(&item).unwrap();
    assert_eq!(it.attached_to.as_deref(), Some(picture_item.as_str()));

    // Its picture's slide deleted: the original stays (the picture's asset stays in the
    // collection), still attached and marked.
    let p = get_json(addr, &format!("/api/v1/presentations/{pid}")).await;
    let first = p["sections"][0]["slides"][0]["id"].as_str().unwrap();
    let r = http(
        addr,
        "POST",
        &format!("/api/v1/presentations/{pid}/edits"),
        &[],
        Some(json!({"ops": [{"type": "deleteSlide", "slide": first}]})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let (_, kept) = made(addr, &job).await;
    assert_eq!(kept["item"], item.as_str(), "a slide's delete keeps it");
    assert_eq!(
        lib.catalog_item(&item).unwrap().attached_to.as_deref(),
        Some(picture_item.as_str())
    );

    // The presentation deleted (into Recently deleted): still kept and marked.
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/presentations/{pid}"),
        &[],
        None,
    )
    .await;
    assert!(r.status < 300, "{}", String::from_utf8_lossy(&r.body));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(lib.catalog_item(&item).is_some());
    assert!(lib.marked().contains(&item));

    // A person deletes the picture in the library: its original goes into the trash with it.
    let srv = lib.server().unwrap();
    srv.delete(&picture_item, "test", Some(picture_item.as_str()))
        .expect("deleted with its id typed back");
    assert!(
        lib.catalog_item(&item).is_none(),
        "the original went with its picture"
    );
    let trash = srv.trash();
    assert!(
        trash["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == item.as_str()),
        "{trash}"
    );
    // The other presentation says it's gone.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let o = get_json(addr, &format!("/api/v1/presentations/{pid2}/original")).await;
        if o["state"] == "missing" {
            break;
        }
        assert!(Instant::now() < deadline, "said missing: {o}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deck_without_pictures_keeps_it_unattached() {
    let fx = fixture("originals-unattached");
    let server = start_plain(&fx).await;
    let addr = server.addr;
    let lib = server.shared.library.clone();
    let bytes = words_only();
    let job = import(addr, "fileName=Words.pptx", &bytes).await;
    assert_eq!(job["report"]["media"], 0);
    let (pid, orig) = made(addr, &job).await;
    let item = orig["item"]
        .as_str()
        .unwrap_or_else(|| panic!("kept: {job}"))
        .to_string();
    let it = lib.catalog_item(&item).unwrap();
    assert_eq!(it.kind, "document");
    assert_eq!(it.attached_to, None);
    let o = get_json(addr, &format!("/api/v1/presentations/{pid}/original")).await;
    assert_eq!(o["state"], "local");
    until("the original marked in use", || {
        lib.marked().contains(&item)
    })
    .await;

    // Deleted, the presentation still names it from Recently deleted: kept and marked, like
    // its media. Recently deleted emptied: unmarked, still in the library (the Codex never
    // deletes library items on its own).
    let r = http(
        addr,
        "DELETE",
        &format!("/api/v1/presentations/{pid}"),
        &[],
        None,
    )
    .await;
    assert!(r.status < 300, "{}", String::from_utf8_lossy(&r.body));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(lib.marked().contains(&item), "kept while in the trash");
    let r = http(addr, "DELETE", "/api/v1/codex/trash", &[], None).await;
    assert!(r.status < 300, "{}", String::from_utf8_lossy(&r.body));
    until("the original no longer marked", || {
        !lib.marked().contains(&item)
    })
    .await;
    assert!(lib.catalog_item(&item).is_some());

    // A presentation of the box's own keeps none.
    let r = http(
        addr,
        "POST",
        "/api/v1/presentations",
        &[],
        Some(json!({"name": "Typed here"})),
    )
    .await;
    assert!(r.status < 300, "{}", String::from_utf8_lossy(&r.body));
    let own = r.json()["id"].as_str().unwrap().to_string();
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{own}/original"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
    server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_admin_removes_an_original() {
    let fx = fixture("originals-removed");
    let server = start_plain(&fx).await;
    let addr = server.addr;
    let lib = server.shared.library.clone();
    let bytes = deck();
    let a = import(addr, "fileName=Notices.pptx&name=A", &bytes).await;
    let b = import(addr, "fileName=Notices.pptx&name=B", &bytes).await;
    let collection = a["collection"].as_str().unwrap().to_string();
    let (pa, oa) = made(addr, &a).await;
    let (pb, ob) = made(addr, &b).await;
    let item = oa["item"].as_str().unwrap().to_string();
    assert_eq!(ob["item"], item.as_str(), "one item for the same file");
    let url =
        |p: &str| format!("/api/v1/codex/collections/{collection}/presentations/{p}/original");

    // B still names it: A forgets it, the library keeps it.
    let r = http(addr, "DELETE", &url(&pa), &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["deleted"], false);
    assert_eq!(r.json()["presentation"], pa.as_str());
    let (_, gone) = made(addr, &a).await;
    assert!(gone.is_null(), "{gone}");
    assert_eq!(
        http(
            addr,
            "GET",
            &format!("/api/v1/presentations/{pa}/original"),
            &[],
            None
        )
        .await
        .status,
        404
    );
    assert_eq!(http(addr, "GET", &url(&pa), &[], None).await.status, 404);
    assert_eq!(http(addr, "DELETE", &url(&pa), &[], None).await.status, 404);
    assert!(lib.catalog_item(&item).is_some());

    // Then B: nothing names it any more, into the library's trash.
    let r = http(addr, "DELETE", &url(&pb), &[], None).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["deleted"], true);
    assert!(lib.catalog_item(&item).is_none());
    let trash = lib.server().unwrap().trash();
    assert!(
        trash["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == item.as_str()),
        "restorable from the library's trash: {trash}"
    );
    // The pictures stay.
    let media = get_json(
        addr,
        &format!("/api/v1/codex/collections/{collection}/media"),
    )
    .await;
    assert!(
        media
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["availability"] == "online"),
        "{media}"
    );
    server.shutdown().await.unwrap();
}

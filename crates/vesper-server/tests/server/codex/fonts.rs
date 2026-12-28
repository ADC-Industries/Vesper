//! Fonts in the media library and the missing-fonts report (`GET /fonts/missing`,
//! `GET /codex/fonts`, font uploads). Synthetic documents; the one font file is the system's
//! DejaVu Serif, read at test time (nothing third-party in the repository; the font test is
//! skipped where DejaVu isn't installed in the usual Linux place).

use super::media::{create_upload, finish, put_chunk, sha_hex};
use super::showbox::{codex_status, until, upload, wait_client};
use crate::common::*;
use crate::site::keys::two_boxes_with;
use crate::site::{call, ok};
use model::{
    Link, PlaylistItem, PlaylistItemKind, PlaylistNode, PlaylistNodeKind, PlaylistPurpose,
    Presentation, Rect, Section, Slide,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use vesper_server::codex::CodexOptions;

const DEJAVU: &str = "/usr/share/fonts/truetype/dejavu";

/// A presentation of two text boxes: `a` and `b` as (family, weight).
fn presentation(fx: &Fixture, name: &str, a: (&str, u16), b: (&str, u16)) -> Presentation {
    let el = |(family, weight): (&str, u16), y: f64| {
        let mut e = text_element(
            Rect::new(0.0, y, 600.0, 100.0),
            "Synthetic words",
            model::Color::WHITE,
        );
        let tb = e.text_box_mut().unwrap();
        tb.default_style.font_family = Some(family.into());
        tb.default_style.font_weight = Some(weight);
        e
    };
    let mut s = Section::new("Verse");
    s.slides = vec![Slide {
        elements: vec![el(a, 0.0), el(b, 120.0)],
        ..Slide::new()
    }];
    let p = Presentation {
        library: Some(fx.library.id),
        canvas_size: model::Size::new(W as f64, H as f64),
        sections: vec![s],
        ..Presentation::new(name)
    };
    write_doc(&fx.dir, "portable", "presentation", &p.id.0.to_string(), &p);
    p
}

fn playlist(fx: &Fixture, items: &[&Presentation]) -> PlaylistNode {
    let n = PlaylistNode {
        name: "Font check".into(),
        kind: PlaylistNodeKind::Playlist {
            purpose: PlaylistPurpose::Service,
            items: items
                .iter()
                .map(|p| {
                    PlaylistItem::new(PlaylistItemKind::Presentation {
                        presentation: Link::named(p.id, p.name.clone()),
                        arrangement: None,
                        unresolved: None,
                    })
                })
                .collect(),
        },
        ..PlaylistNode::default()
    };
    write_doc(&fx.dir, "portable", "playlistNode", &n.id.0.to_string(), &n);
    n
}

async fn missing(addr: SocketAddr, query: &str) -> Resp {
    http(
        addr,
        "GET",
        &format!("/api/v1/fonts/missing?{query}"),
        &[],
        None,
    )
    .await
}

/// The report names what this box lacks for a presentation and for a playlist's
/// presentations (a face of a family it has counts too: "Bold" of a family with a regular
/// face only), and nothing for documents whose fonts are all here; bad questions are refused.
#[tokio::test]
async fn the_missing_fonts_of_a_presentation_and_a_playlist() {
    if !Path::new(DEJAVU).is_dir() {
        eprintln!("DejaVu isn't installed: skipped");
        return;
    }
    let fx = fixture("fonts-missing");
    let odd = presentation(
        &fx,
        "Odd fonts",
        ("Made-up Serif", 700),
        ("DejaVu Sans", 400),
    );
    let faces = presentation(
        &fx,
        "Faces",
        ("DejaVu Sans Mono", 400),
        ("DejaVu Sans", 700),
    );
    let list = playlist(&fx, &[&fx.song, &odd]);
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;

    let r = missing(addr, &format!("presentation={}", odd.id.0)).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let v = r.json();
    let boxes = v["boxes"].as_array().unwrap();
    assert_eq!(boxes.len(), 1, "{v}");
    assert_eq!(boxes[0]["thisBox"], true);
    assert!(boxes[0]["name"].as_str().is_some_and(|n| !n.is_empty()));
    assert_eq!(
        boxes[0]["missing"],
        json!([{"family": "Made-up Serif", "weight": 700}])
    );

    let v = missing(addr, &format!("presentation={}", faces.id.0))
        .await
        .json();
    assert_eq!(v["boxes"], json!([]), "{v}");
    let v = missing(addr, &format!("presentation={}", fx.song.id.0))
        .await
        .json();
    assert_eq!(v["boxes"], json!([]), "every font of the song is here: {v}");

    let v = missing(addr, &format!("playlist={}", list.id.0))
        .await
        .json();
    assert_eq!(
        v["boxes"][0]["missing"],
        json!([{"family": "Made-up Serif", "weight": 700}]),
        "{v}"
    );
    let v = missing(addr, &format!("playlist={}", fx.playlist.id.0))
        .await
        .json();
    assert_eq!(v["boxes"], json!([]), "{v}");

    assert_eq!(missing(addr, "").await.status, 400);
    assert_eq!(missing(addr, "presentation=nope").await.status, 400);
    assert_eq!(
        missing(
            addr,
            &format!("presentation={}&playlist={}", odd.id.0, list.id.0)
        )
        .await
        .status,
        400
    );
    assert_eq!(
        missing(addr, &format!("presentation={}", uuid::Uuid::new_v4()))
            .await
            .status,
        404
    );
    server.shutdown().await.unwrap();
}

/// A font uploaded through the uploads goes into the media library's fonts (no media asset),
/// is listed by `GET /codex/fonts`, and the renderer takes it in without a restart: the font
/// list marks its family as the library's and the missing-fonts report no longer names it.
#[tokio::test]
async fn a_font_uploaded_to_the_library_reaches_the_renderer() {
    let (sans, serif) = (
        Path::new(DEJAVU).join("DejaVuSans.ttf"),
        Path::new(DEJAVU).join("DejaVuSerif.ttf"),
    );
    if !sans.is_file() || !serif.is_file() {
        eprintln!("DejaVu isn't installed: skipped");
        return;
    }
    let fx = fixture("fonts-upload");
    let p = presentation(
        &fx,
        "Serif words",
        ("DejaVu Serif", 400),
        ("DejaVu Sans", 400),
    );
    // The system has DejaVu Sans only: DejaVu Serif comes from the library or not at all.
    let server = start_server_with(&fx, |c| {
        c.renderer.system_fonts = false;
        c.renderer.font_dirs = vec![sans.clone()];
    })
    .await;
    let addr = server.addr;
    let collection = get_json(addr, "/api/v1/codex").await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let v = missing(addr, &format!("presentation={}", p.id.0))
        .await
        .json();
    assert_eq!(
        v["boxes"][0]["missing"],
        json!([{"family": "DejaVu Serif", "weight": 400}]),
        "{v}"
    );
    assert_eq!(
        get_json(addr, "/api/v1/codex/fonts").await,
        json!({"fonts": []})
    );

    // A file of another kind is still refused; a font may not replace a media asset.
    let bytes = std::fs::read(&serif).unwrap();
    let r = create_upload(
        addr,
        json!({"collection": collection, "name": "notes.txt", "size": 4, "sha256": sha_hex(b"abcd")}),
    )
    .await;
    assert_eq!(r.status, 400);
    let r = create_upload(
        addr,
        json!({"collection": collection, "name": "Library Serif.ttf", "size": bytes.len(),
               "sha256": sha_hex(&bytes), "replaces": fx.asset.id.0}),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["field"], "replaces");
    // A "font" past the cap (every render box reads each library font whole) is refused.
    let r = create_upload(
        addr,
        json!({"collection": collection, "name": "Huge.ttf", "size": model::MAX_FONT_BYTES + 1}),
    )
    .await;
    assert_eq!(r.status, 400, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["error"]["field"], "size");
    assert!(
        r.json()["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("at most 50 MiB")),
        "{}",
        String::from_utf8_lossy(&r.body)
    );

    let r = create_upload(
        addr,
        json!({"collection": collection, "name": "Library Serif.ttf", "size": bytes.len(),
               "sha256": sha_hex(&bytes)}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let id = r.json()["id"].as_str().unwrap().to_string();
    let r = put_chunk(addr, &id, &bytes, 0, bytes.len() as u64).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    let r = finish(addr, &id, None).await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let done = r.json();
    assert!(done.get("asset").is_none(), "no media asset: {done}");
    assert_eq!(done["revision"], "");
    let font = &done["font"];
    // The file's own names once the library read them, else its title for now.
    assert!(
        font["family"] == "DejaVu Serif" || font["family"] == "Library Serif",
        "{done}"
    );
    assert_eq!(font["weight"], 400);
    assert_eq!(font["state"], "local");
    assert!(
        font["path"]
            .as_str()
            .is_some_and(|p| p.starts_with("Fonts/")),
        "{done}"
    );
    let item = font["id"].as_str().unwrap().to_string();

    // Listed, and taken in by the renderer (the library's feed, then a build off the render
    // thread): the font list marks the family, the report no longer names it.
    let deadline = Instant::now() + Duration::from_secs(30);
    let fonts = loop {
        let fonts = get_json(addr, "/api/v1/fonts").await;
        let serif = fonts["families"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["family"] == "DejaVu Serif")
            .cloned();
        if let Some(f) = serif {
            break f;
        }
        if Instant::now() > deadline {
            let listed = get_json(addr, "/api/v1/codex/fonts").await;
            panic!(
                "the library's font never reached the renderer: {fonts}\nthe Codex's fonts: {listed}"
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(fonts["library"], true, "{fonts}");
    let listed = get_json(addr, "/api/v1/codex/fonts").await;
    let list = listed["fonts"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{listed}");
    assert_eq!(list[0]["id"], item.as_str());
    assert!(list[0]["style"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(list[0]["state"], "local");
    let sans_family = get_json(addr, "/api/v1/fonts").await["families"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["family"] == "DejaVu Sans")
        .cloned()
        .unwrap();
    assert!(sans_family.get("library").is_none(), "{sans_family}");
    let v = missing(addr, &format!("presentation={}", p.id.0))
        .await
        .json();
    assert_eq!(v["boxes"], json!([]), "{v}");

    // The media browser still lists media only.
    let media: Value = get_json(addr, "/api/v1/codex/library").await;
    assert!(
        media["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "font"),
        "{media}"
    );
    server.shutdown().await.unwrap();
    // Listed by the names the file gives (IDN reads a font's names as it is imported).
    assert_eq!(list[0]["family"], "DejaVu Serif", "{listed}");
}

/// A show box tells the site's Codex box, at each poll, the fonts its copy of the collection
/// uses that it lacks: the Codex box's report lists it by its name beside this box, and only
/// for the fonts the document asked about uses. (No font file: "Made-up Serif" is on no box.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_report_names_a_show_box_lacking_a_font() {
    let mut pid = None;
    let t = two_boxes_with(
        "fonts-boxes",
        crate::common::codex_options(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..crate::common::codex_options()
        },
        |fa| {
            pid = Some(
                presentation(
                    fa,
                    "Odd fonts",
                    ("Made-up Serif", 700),
                    ("DejaVu Sans", 400),
                )
                .id,
            )
        },
    )
    .await;
    let pid = pid.unwrap();
    let key = t.key_a.clone();
    wait_client(&t).await;
    let path = format!("/api/v1/fonts/missing?presentation={}", pid.0);
    let made_up = json!([{"family": "Made-up Serif", "weight": 700}]);
    until("A's report names the show box", 60, || {
        let (key, path) = (key.clone(), path.clone());
        async move {
            let r = call(t.a.addr, "GET", &path, Some(&key), None).await;
            r.status == 200 && r.json()["boxes"].as_array().is_some_and(|b| b.len() == 2)
        }
    })
    .await;
    let v = ok(
        &call(t.a.addr, "GET", &path, Some(&key), None).await,
        200,
        "the report",
    );
    let boxes = v["boxes"].as_array().unwrap();
    assert_eq!(boxes[0]["thisBox"], true, "{v}");
    assert_eq!(boxes[0]["missing"], made_up, "{v}");
    assert!(boxes[1].get("thisBox").is_none(), "{v}");
    // (Its name in the site: the machine's, with the program's.)
    assert!(
        boxes[1]["name"]
            .as_str()
            .is_some_and(|n| n.starts_with("BOX-B")),
        "{v}"
    );
    assert_eq!(boxes[1]["missing"], made_up, "{v}");

    // The song uses no font any box lacks: nobody is listed for it.
    let v = ok(
        &call(
            t.a.addr,
            "GET",
            &format!("/api/v1/fonts/missing?presentation={}", t.fa.song.id.0),
            Some(&key),
            None,
        )
        .await,
        200,
        "the song's report",
    );
    assert_eq!(v["boxes"], json!([]), "{v}");
    // On the show box, only the show box itself.
    let v = ok(
        &call(t.b.addr, "GET", &path, Some(&key), None).await,
        200,
        "B's report",
    );
    assert_eq!(v["boxes"].as_array().map(Vec::len), Some(1), "{v}");
    assert_eq!(v["boxes"][0]["thisBox"], true, "{v}");
    t.end().await;
}

/// A font uploaded on the Codex box reaches a show box's renderer: the show box's cache keeps
/// every font of the library (pinned by kind), copies it, and its renderer takes it in (its
/// font list marks the family as the library's: the library's face replaced the system's);
/// the Codex box lists the font as local on that box. The font file is the system's DejaVu
/// Serif, read at test time; skipped where it isn't installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_library_font_reaches_a_show_boxs_renderer() {
    let serif = Path::new(DEJAVU).join("DejaVuSerif.ttf");
    if !serif.is_file() {
        eprintln!("DejaVu isn't installed: skipped");
        return;
    }
    let t = two_boxes_with(
        "fonts-showbox",
        crate::common::codex_options(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..crate::common::codex_options()
        },
        |_| {},
    )
    .await;
    let key = t.key_a.clone();
    wait_client(&t).await;
    let collection = codex_status(t.a.addr, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    let serif_on = |addr: SocketAddr| {
        let key = key.clone();
        async move {
            let r = call(addr, "GET", "/api/v1/fonts", Some(&key), None).await;
            ok(&r, 200, "fonts")["families"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["family"] == "DejaVu Serif")
                .cloned()
        }
    };
    let before = serif_on(t.b.addr).await;
    assert!(
        before.as_ref().is_none_or(|f| f.get("library").is_none()),
        "{before:?}"
    );

    let bytes = std::fs::read(&serif).unwrap();
    upload(
        t.a.addr,
        &key,
        &collection,
        "Library Serif.ttf",
        &bytes,
        None,
    )
    .await;

    until("the show box renders with the library's font", 90, || {
        let f = serif_on(t.b.addr);
        async move { f.await.is_some_and(|f| f["library"] == true) }
    })
    .await;
    let on_b = ok(
        &call(t.b.addr, "GET", "/api/v1/codex/fonts", Some(&key), None).await,
        200,
        "B's fonts",
    );
    assert_eq!(on_b["fonts"].as_array().map(Vec::len), Some(1), "{on_b}");
    assert_eq!(on_b["fonts"][0]["state"], "local", "{on_b}");
    until(
        "the Codex box lists the font local on the show box",
        60,
        || {
            let key = key.clone();
            async move {
                let r = call(t.a.addr, "GET", "/api/v1/codex/fonts", Some(&key), None).await;
                r.status == 200
                    && r.json()["fonts"][0]["boxes"].as_array().is_some_and(|b| {
                        b.iter().any(|x| {
                            x["state"] == "local"
                                && x["name"].as_str().is_some_and(|n| n.starts_with("BOX-B"))
                        })
                    })
            }
        },
    )
    .await;
    t.end().await;
}

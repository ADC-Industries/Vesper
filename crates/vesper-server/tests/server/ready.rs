//! The "Check Ready" check (`POST /playlists/{id}/ready-check`) of a running server: a
//! playlist with nothing wrong, one with something wrong in every area that can be made up
//! here, and that asking changes nothing in the show. How outputs, display boxes, the disk and
//! backups are judged is unit tested in `src/ready/tests.rs`. Synthetic documents.

use crate::common::*;
use model::{
    FillKind, InputBinding, InputSource, Link, MediaAsset, MediaLayer, MediaTrigger, PlaylistItem,
    PlaylistItemKind, PlaylistNode, PlaylistNodeKind, PlaylistPurpose, Presentation, Rect, Section,
    Slide, SlideAction, VideoInput, VideoInputTrigger,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

pub(crate) fn playlist(fx: &Fixture, name: &str, items: Vec<PlaylistItem>) -> PlaylistNode {
    let n = PlaylistNode {
        name: name.into(),
        kind: PlaylistNodeKind::Playlist {
            purpose: PlaylistPurpose::Service,
            items,
        },
        ..PlaylistNode::default()
    };
    write_doc(&fx.dir, "portable", "playlistNode", &n.id.0.to_string(), &n);
    n
}

pub(crate) fn present(id: model::PresentationId, name: &str) -> PlaylistItem {
    PlaylistItem::new(PlaylistItemKind::Presentation {
        presentation: Link::named(id, name),
        arrangement: None,
        unresolved: None,
    })
}

pub(crate) fn show_input(input: &VideoInput) -> VideoInputTrigger {
    VideoInputTrigger {
        input: Link::to(input.id),
        display: Default::default(),
        audio: Default::default(),
        transition: None,
    }
}

/// A video input document, bound to the IDN source `source` when given.
pub(crate) fn video_input(fx: &Fixture, name: &str, source: Option<&str>) -> VideoInput {
    let v = VideoInput {
        name: name.into(),
        ..VideoInput::default()
    };
    let id = v.id.0.to_string();
    write_doc(&fx.dir, "portable", "videoInput", &id, &v);
    if let Some(s) = source {
        let b = InputBinding {
            schema_version: model::SCHEMA_VERSION,
            input: v.id,
            source: InputSource::Idn {
                source_name: s.into(),
            },
        };
        write_doc(&fx.dir, "machine", "inputBinding", &id, &b);
    }
    v
}

async fn check(addr: SocketAddr, id: &str) -> Resp {
    let path = format!("/api/v1/playlists/{id}/ready-check");
    http(addr, "POST", &path, &[], None).await
}

pub(crate) async fn checked(addr: SocketAddr, n: &PlaylistNode) -> Value {
    let t = Instant::now();
    let r = check(addr, &n.id.0.to_string()).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    // (Each part has 1.5 s at most; the rest is room for a loaded machine.)
    assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    r.json()
}

/// The findings of `area`: `(severity, text, item)`.
pub(crate) fn of<'a>(v: &'a Value, area: &str) -> Vec<(&'a str, &'a str, &'a str)> {
    let s = |f: &'a Value, k: &str| f[k].as_str().unwrap_or("");
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["area"] == area)
        .map(|f| (s(f, "severity"), s(f, "text"), s(f, "item")))
        .collect()
}

async fn server(fx: &Fixture) -> vesper_server::RunningServer {
    start_server_with(fx, |c| {
        // This machine's own disk isn't what is tested.
        c.codex.keep_free_percent = 0.0;
        c.codex.keep_free_bytes = 0;
    })
    .await
}

#[tokio::test]
async fn a_playlist_with_everything_in_place_has_no_problems() {
    let fx = fixture("ready-fine");
    let list = playlist(
        &fx,
        "Fine",
        vec![present(fx.song.id, "Test Song"), {
            // Disabled: skipped in the service, so nothing about it counts.
            let mut gone = present(model::PresentationId::new(), "Gone");
            gone.enabled = false;
            gone
        }],
    );
    let server = server(&fx).await;
    let addr = server.addr;
    let v = checked(addr, &list).await;
    assert_eq!(v["playlist"], json!(list.id.0));
    assert_eq!(v["name"], "Fine");
    assert!(chrono::DateTime::parse_from_rfc3339(v["checkedAt"].as_str().unwrap()).is_ok());
    for area in ["items", "media", "fonts", "storage"] {
        let f = of(&v, area);
        assert_eq!(f.len(), 1, "{area}: {v}");
        assert_eq!(f[0].0, "ok", "{area}: {v}");
    }
    // No cameras in it, no output bindings, no display boxes, no backups turned on: not a word
    // about them.
    for area in ["inputs", "outputs", "displays", "backups"] {
        assert!(of(&v, area).is_empty(), "{area}: {v}");
    }

    // A folder, an unknown playlist, no ID.
    assert_eq!(check(addr, &fx.folder.id.0.to_string()).await.status, 400);
    assert_eq!(
        check(addr, &uuid::Uuid::new_v4().to_string()).await.status,
        404
    );
    assert_eq!(check(addr, "nope").await.status, 400);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn what_is_wrong_is_said_with_its_item() {
    let fx = fixture("ready-wrong");
    // A media file nobody has.
    let lost = MediaAsset {
        name: "Lost loop".into(),
        location: model::AssetLocation::Managed {
            sha256: "0f0f0f".into(),
            extension: "mp4".into(),
        },
        ..MediaAsset::default()
    };
    write_doc(
        &fx.dir,
        "portable",
        "mediaAsset",
        &lost.id.0.to_string(),
        &lost,
    );
    let unbound = video_input(&fx, "Balcony", None);
    let away = video_input(&fx, "Pulpit", Some("NOWHERE-SYNTHETIC (Pulpit)"));
    // A song in a font this server lacks, with a camera action and a camera box on its slide.
    let mut words = text_element(
        Rect::new(0.0, 0.0, 600.0, 100.0),
        "Words",
        model::Color::WHITE,
    );
    let style = &mut words.text_box_mut().unwrap().default_style;
    style.font_family = Some("Made-up Serif".into());
    let mut camera = text_element(Rect::new(0.0, 0.0, 60.0, 60.0), "", model::Color::WHITE);
    camera.fill.enabled = true;
    camera.fill.kind = FillKind::LiveSource {
        source: "192.0.2.7:5961".into(),
        input: None,
        display: Default::default(),
    };
    let slide = Slide {
        elements: vec![words, camera],
        actions: vec![SlideAction::new(model::ActionKind::VideoInput(show_input(
            &away,
        )))],
        ..Slide::new()
    };
    let mut verse = Section::new("Verse");
    verse.slides = vec![slide];
    let odd = Presentation {
        library: Some(fx.library.id),
        sections: vec![verse],
        ..Presentation::new("Odd Song")
    };
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &odd.id.0.to_string(),
        &odd,
    );

    let gone = present(model::PresentationId::new(), "Deleted Song");
    let todo = PlaylistItem::new(PlaylistItemKind::Placeholder);
    let media = PlaylistItem::new(PlaylistItemKind::Media(MediaTrigger::new(
        lost.id,
        MediaLayer::Background,
    )));
    let input = PlaylistItem::new(PlaylistItemKind::VideoInput(show_input(&unbound)));
    let song = present(odd.id, "Odd Song");
    let ids: Vec<String> = [&gone, &todo, &media, &input, &song]
        .iter()
        .map(|i| i.id.0.to_string())
        .collect();
    let list = playlist(&fx, "Wrong", vec![gone, todo, media, input, song]);

    let server = server(&fx).await;
    let addr = server.addr;
    let before = get_json(addr, "/api/v1/state").await;
    let v = checked(addr, &list).await;

    let mut items = of(&v, "items");
    items.sort();
    assert_eq!(
        items,
        [
            (
                "problem",
                "“Deleted Song” isn't in the library any more.",
                ids[0].as_str()
            ),
            (
                "warning",
                "A placeholder still needs to be filled in.",
                ids[1].as_str()
            ),
        ]
    );
    assert_eq!(
        of(&v, "media"),
        [(
            "problem",
            "The media file of “Lost loop” can't be found.",
            ids[2].as_str()
        )]
    );
    if std::path::Path::new("/usr/share/fonts/truetype/dejavu").is_dir() {
        assert_eq!(
            of(&v, "fonts"),
            [(
                "warning",
                "The font Made-up Serif Bold isn't on this server, so “Odd Song” will look different.",
                ids[4].as_str()
            )]
        );
    }
    let inputs = of(&v, "inputs");
    assert_eq!(inputs.len(), 3, "{v}");
    assert_eq!(
        inputs[0],
        (
            "problem",
            "No camera is chosen for the video input “Balcony”.",
            ids[3].as_str()
        )
    );
    // (The source list only just started: not found yet, rather than not there.)
    assert!(
        inputs
            .iter()
            .any(|f| f.1.contains("“Pulpit”") && f.2 == ids[4]),
        "{v}"
    );
    assert!(
        inputs
            .iter()
            .any(|f| f.0 == "warning" && f.1.contains("192.0.2.7")),
        "{v}"
    );

    // Problems first, then warnings, then what is fine.
    let rank = |f: &Value| {
        ["problem", "warning", "ok"]
            .iter()
            .position(|s| f["severity"] == *s)
    };
    let ranks: Vec<_> = v["findings"].as_array().unwrap().iter().map(rank).collect();
    assert!(ranks.is_sorted(), "{v}");

    // Nothing in the show moved, and no source was opened.
    let after = get_json(addr, "/api/v1/state").await;
    assert_eq!(before["state"]["layers"], after["state"]["layers"]);
    let sources = get_json(addr, "/api/v1/sources").await;
    let list = sources["sources"].as_array().unwrap();
    assert!(list.iter().all(|s| s["status"] == "idle"), "{sources}");
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn only_paired_clients_may_ask() {
    let fx = fixture("ready-access");
    let server = start_server(&fx, false, false).await;
    let r = check(server.addr, &fx.playlist.id.0.to_string()).await;
    assert_eq!(r.status, 401);
    server.shutdown().await.unwrap();
}

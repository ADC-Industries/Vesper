//! Exports and printouts: a presentation's enabled slides as a PDF or a zip of pictures at the
//! asked width; a playlist's order of service as JSON (words, CCLI lines, notes as asked) and
//! as a PDF. Synthetic songs.

use crate::common::*;
use model::SongInfo;
use std::io::Read as _;

fn zip_entries(body: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(body.to_vec())).expect("a zip");
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().to_string(), b)
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_presentation_exports_as_pdf_and_pictures() {
    let fx = fixture("export-slides");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let id = fx.song.id.0.to_string();

    // PDF: a page per enabled slide (4 slides, one disabled).
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{id}/export?format=pdf&w=640"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.header("content-type"), Some("application/pdf"));
    assert!(
        r.header("content-disposition")
            .is_some_and(|c| c.contains("filename=\"Test Song.pdf\"")),
        "{:?}",
        r.header("content-disposition")
    );
    let text = String::from_utf8_lossy(&r.body);
    assert!(text.starts_with("%PDF-"));
    assert!(text.contains("/Count 3"), "three pages");
    assert_eq!(text.matches("/DCTDecode").count(), 3);

    // PNG: a picture per slide at the asked width, the canvas's aspect, the slide over its
    // background picture (opaque, blue where the slide draws nothing).
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{id}/export?format=png&w=320"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.header("content-type"), Some("application/zip"));
    let files = zip_entries(&r.body);
    let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(
        names,
        ["Test Song 01.png", "Test Song 02.png", "Test Song 03.png"]
    );
    let img = image::load_from_memory(&files[0].1).unwrap().to_rgba8();
    assert_eq!((img.width(), img.height()), (320, 180));
    let corner = img.get_pixel(2, 2).0;
    assert_eq!(corner[3], 255, "opaque");
    assert!(
        corner[2] > 150 && corner[0] < 80,
        "blue background: {corner:?}"
    );

    // JPEG.
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{id}/export?format=jpeg&w=320"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    let files = zip_entries(&r.body);
    assert_eq!(files.len(), 3);
    assert!(files[0].0.ends_with(".jpg"));
    assert_eq!(&files[0].1[..2], &[0xFF, 0xD8]);

    // Two at once: the second waits for the first (one export at a time); both arrive whole,
    // and no spooled file is left behind once they have been sent.
    let url = format!("/api/v1/presentations/{id}/export?format=pdf&w=640");
    let (a, b) = tokio::join!(
        http(addr, "GET", &url, &[], None),
        http(addr, "GET", &url, &[], None)
    );
    for r in [a, b] {
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let text = String::from_utf8_lossy(&r.body);
        assert!(text.contains("/Count 3") && text.ends_with("%%EOF"));
    }
    let spool = fx.dir.join("export-spool");
    let left: Vec<_> = std::fs::read_dir(&spool)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "spooled files left: {left:?}");

    // Refusals: a width out of range, a bad format, an unknown presentation.
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{id}/export?w=10000"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["error"]["field"], "w");
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/presentations/{id}/export?format=gif"),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 400);
    let r = http(
        addr,
        "GET",
        &format!(
            "/api/v1/presentations/{}/export",
            model::PresentationId::new().0
        ),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_playlist_prints_as_an_order_of_service() {
    let fx = fixture("order-of-service");
    let mut song = fx.song.clone();
    song.song_info = Some(SongInfo {
        title: Some("Test Song".into()),
        ccli_number: Some("7654321".into()),
        authors: Some("A. Writer".into()),
        ..SongInfo::default()
    });
    song.notes = model::RichText::plain("Start quietly");
    write_doc(
        &fx.dir,
        "portable",
        "presentation",
        &song.id.0.to_string(),
        &song,
    );
    let settings = model::ShowSettings {
        ccli: model::CcliSettings {
            license_number: Some("1122334".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    write_doc(
        &fx.dir,
        "portable",
        "showSettings",
        "00000000-0000-0000-0000-000000000000",
        &settings,
    );
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    let pl = fx.playlist.id.0.to_string();

    // Titles only.
    let o = get_json(addr, &format!("/api/v1/playlists/{pl}/order-of-service")).await;
    assert_eq!(o["title"], "Sunday");
    let items = o["items"].as_array().unwrap();
    let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["header", "presentation", "placeholder", "presentation"]
    );
    let titles: Vec<&str> = items.iter().map(|i| i["title"].as_str().unwrap()).collect();
    assert_eq!(
        titles,
        ["Worship", "Test Song", "Placeholder", "Second Song"]
    );
    assert!(items[1].get("ccli").is_none() && items[1].get("lyrics").is_none());
    assert!(o.get("license").is_none());

    // With words, CCLI lines and notes.
    let o = get_json(
        addr,
        &format!("/api/v1/playlists/{pl}/order-of-service?lyrics=true&ccli=true&notes=true"),
    )
    .await;
    let song = &o["items"][1];
    // The licence is printed once, at the end, not under every song.
    assert_eq!(song["ccli"], "Test Song\nA. Writer\nCCLI Song # 7654321");
    assert_eq!(song["notes"], "Start quietly");
    let lyrics = song["lyrics"].as_array().unwrap();
    assert_eq!(lyrics[0]["name"], "Verse 1");
    assert_eq!(lyrics[0]["text"], "ONE\n\nTWO");
    // The disabled slide's words are left out.
    assert_eq!(lyrics[1]["text"], "FOUR");
    // The second song has no song metadata: no CCLI line.
    assert!(o["items"][3].get("ccli").is_none());
    assert_eq!(o["license"], "CCLI Licence # 1122334");

    // As a PDF.
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/playlists/{pl}/order-of-service.pdf?lyrics=true&paper=a4"),
        &[],
        None,
    )
    .await;
    if std::path::Path::new("/usr/share/fonts/truetype/dejavu").is_dir() {
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        assert_eq!(r.header("content-type"), Some("application/pdf"));
        assert!(
            r.header("content-disposition")
                .is_some_and(|c| c.contains("Sunday - Order of Service.pdf"))
        );
        let text = String::from_utf8_lossy(&r.body);
        assert!(text.starts_with("%PDF-"));
        assert!(text.contains("/FontFile2") && text.contains("[0 0 595.28 841.89]"));
    } else {
        // No font the PDF can embed (the test server loads only DejaVu).
        assert_eq!(r.status, 503);
    }

    // A folder or an unknown playlist.
    let r = http(
        addr,
        "GET",
        &format!("/api/v1/playlists/{}/order-of-service", fx.folder.id.0),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 400);
    let r = http(
        addr,
        "GET",
        &format!(
            "/api/v1/playlists/{}/order-of-service",
            model::PlaylistId::new().0
        ),
        &[],
        None,
    )
    .await;
    assert_eq!(r.status, 404);
}

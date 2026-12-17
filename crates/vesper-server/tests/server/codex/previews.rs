//! Preview copies (`crate::codex::previews`, IDN's library making them itself): a 720p clip
//! uploaded gets a small copy the Codex serves with byte ranges (`HEAD`, a range, a range past
//! the end); the status says the maker works and counts the copy; with the setting off a new
//! video gets none, and turned on again it does. A show box answers a `HEAD` without fetching
//! the copy and fetches it for a `GET`. Media are synthetic (FFmpeg's lavfi here; the
//! library finds `ffmpeg` and `ffprobe` on the `PATH` in tests).

use super::media::upload;
use super::media_prep::ff;
use crate::common::*;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use vesper_server::codex::CodexOptions;
use vesper_server::{RunningServer, ServerConfig, start};

async fn start_box(fx: &Fixture) -> RunningServer {
    start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        codex: CodexOptions::default(),
        ..ServerConfig::new(&fx.dir)
    })
    .await
    .expect("server starts")
}

/// A 2 s 1280×720 clip (H.264, AAC) drawn from `pattern` (`testsrc`, `testsrc2`…): higher
/// than a copy (540 lines), so the library makes one.
fn clip_720p(path: &Path, pattern: &str) {
    ff(&[
        "-f",
        "lavfi",
        "-i",
        &format!("{pattern}=s=1280x720:r=25:d=2"),
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:d=2",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
        path.to_str().unwrap(),
    ]);
}

fn preview_path(id: &str) -> String {
    format!("/api/v1/codex/library/{id}/preview")
}

/// Waits until item `id` has a preview copy (`HEAD` answers 2xx); the answer.
async fn copy_made(addr: SocketAddr, id: &str) -> Resp {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let r = http(addr, "HEAD", &preview_path(id), &[], None).await;
        if (200..300).contains(&r.status) {
            return r;
        }
        assert_eq!(r.status, 404, "no copy yet is a 404");
        assert!(
            Instant::now() < deadline,
            "no preview copy of {id}: {}",
            get_json(addr, "/api/v1/codex/previews").await
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn set_previews(addr: SocketAddr, on: bool) -> Value {
    let r = http(
        addr,
        "PUT",
        "/api/v1/codex/previews",
        &[],
        Some(json!({ "on": on })),
    )
    .await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    r.json()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_video_gets_a_preview_copy_served_with_ranges() {
    let fx = fixture("codex-previews");
    let server = start_box(&fx).await;
    let addr = server.addr;
    let status = get_json(addr, "/api/v1/codex").await;
    let main = status["collection"].as_str().unwrap().to_string();

    // IDN's default: on; the maker works (ffmpeg and ffprobe on the PATH).
    let p = &status["mediaLibrary"]["previews"];
    assert_eq!(p["on"], true, "{status}");
    assert_eq!(p["maker"], "working", "{status}");
    assert!(p.get("error").is_none(), "{status}");
    assert_eq!(
        (&p["height"], &p["kbps"]),
        (&json!(540), &json!(1500)),
        "IDN's defaults: {p}"
    );
    let p = get_json(addr, "/api/v1/codex/previews").await;
    assert_eq!(p["maker"], "working", "{p}");

    let tmp = fx.dir.join("src");
    std::fs::create_dir_all(&tmp).unwrap();
    clip_720p(&tmp.join("a.mp4"), "testsrc");
    let bytes = std::fs::read(tmp.join("a.mp4")).unwrap();
    let done = upload(addr, &main, "Synthetic Clip A.mp4", &bytes).await;
    let id = done["asset"]["location"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a library item: {done}"))
        .to_string();

    // The copy appears; HEAD says its whole length and that ranges are taken.
    let head = copy_made(addr, &id).await;
    assert_eq!(
        head.header("content-type"),
        Some("video/mp4"),
        "{:?}",
        head.headers
    );
    assert!(head.body.is_empty(), "HEAD carries no body");
    assert_eq!(
        head.header("accept-ranges"),
        Some("bytes"),
        "{:?}",
        head.headers
    );
    let whole: u64 = head
        .header("content-length")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("the copy's length: {:?}", head.headers));
    assert!(whole > 100, "a copy of {whole} bytes");

    // A range: those bytes of an MP4 (its `ftyp` box first).
    let r = http(
        addr,
        "GET",
        &preview_path(&id),
        &[("Range", "bytes=0-99")],
        None,
    )
    .await;
    assert_eq!(r.status, 206, "{:?}", r.headers);
    assert_eq!(r.body.len(), 100);
    assert_eq!(&r.body[4..8], b"ftyp", "an MP4");
    assert_eq!(
        r.header("content-range"),
        Some(format!("bytes 0-99/{whole}").as_str())
    );
    // The rest from an offset, and past the end.
    let r = http(
        addr,
        "GET",
        &preview_path(&id),
        &[("Range", &format!("bytes={}-", whole - 10))],
        None,
    )
    .await;
    assert_eq!((r.status, r.body.len()), (206, 10));
    let r = http(
        addr,
        "GET",
        &preview_path(&id),
        &[("Range", &format!("bytes={}-", whole + 10))],
        None,
    )
    .await;
    assert_eq!(r.status, 416);
    // An unknown item has none.
    let r = http(addr, "GET", &preview_path("ffffffffffffffff"), &[], None).await;
    assert_eq!(r.status, 404);

    // Counted on disk (the setting saved again counts now).
    let p = set_previews(addr, true).await;
    assert!(p["copies"].as_u64().unwrap() >= 1, "{p}");
    assert!(p["bytes"].as_u64().unwrap() >= whole, "{p}");

    // Off: the maker stops; a new video gets no copy.
    let p = set_previews(addr, false).await;
    assert_eq!(
        (&p["on"], &p["maker"]),
        (&json!(false), &json!("off")),
        "{p}"
    );
    let s = get_json(addr, "/api/v1/codex").await;
    assert_eq!(s["mediaLibrary"]["previews"]["maker"], "off", "{s}");
    clip_720p(&tmp.join("b.mp4"), "testsrc2");
    let bytes = std::fs::read(tmp.join("b.mp4")).unwrap();
    let done = upload(addr, &main, "Synthetic Clip B.mp4", &bytes).await;
    let b = done["asset"]["location"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        let r = http(addr, "HEAD", &preview_path(&b), &[], None).await;
        assert_eq!(r.status, 404, "no copy is made while the setting is off");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    // On again: it gets its copy.
    let p = set_previews(addr, true).await;
    assert_eq!(
        (&p["on"], &p["maker"]),
        (&json!(true), &json!("working")),
        "{p}"
    );
    copy_made(addr, &b).await;
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// The `.mp4` files in a show box's fetched copies' folder.
fn fetched_copies(data: &Path) -> Vec<String> {
    std::fs::read_dir(data.join("codex-cache/previews"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".mp4"))
                .collect()
        })
        .unwrap_or_default()
}

/// A show box (B) answers Oriel's `HEAD` of a copy from the Codex's word, fetching nothing (bug
/// run 6: it fetched the whole copy first); the first `GET` fetches it and plays it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_show_box_fetches_a_copy_only_to_play_it() {
    use super::showbox::{codex_status, upload as upload_with_key, wait_client};
    use crate::site::keys::two_boxes_with;
    let t = two_boxes_with(
        "cx-previews-showbox",
        CodexOptions::default(),
        CodexOptions {
            mirror_poll: Duration::from_secs(2),
            ..CodexOptions::default()
        },
        |_| {},
    )
    .await;
    let (a, b, key) = (t.a.addr, t.b.addr, t.key_a.clone());
    let bearer = format!("Bearer {key}");
    let auth = [("Authorization", bearer.as_str())];
    let col = codex_status(a, &key).await["collection"]
        .as_str()
        .unwrap()
        .to_string();
    wait_client(&t).await;

    let tmp = t.fa.dir.join("src");
    std::fs::create_dir_all(&tmp).unwrap();
    clip_720p(&tmp.join("a.mp4"), "testsrc");
    let bytes = std::fs::read(tmp.join("a.mp4")).unwrap();
    let asset = upload_with_key(a, &key, &col, "Synthetic Clip.mp4", &bytes, None).await;
    let id = asset["location"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a library item: {asset}"))
        .to_string();

    // The Codex box (A) makes the copy.
    let deadline = Instant::now() + Duration::from_secs(120);
    let whole: u64 = loop {
        let r = http(a, "HEAD", &preview_path(&id), &auth, None).await;
        if (200..300).contains(&r.status) {
            break r
                .header("content-length")
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("the copy's length: {:?}", r.headers));
        }
        assert_eq!(r.status, 404, "no copy yet is a 404");
        assert!(Instant::now() < deadline, "no preview copy of {id} on A");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };

    // B: HEAD says the copy is there and its length (once B reaches A's library: 503 until
    // then), and fetches nothing.
    let deadline = Instant::now() + Duration::from_secs(60);
    let head = loop {
        let r = http(b, "HEAD", &preview_path(&id), &auth, None).await;
        if r.status != 503 {
            break r;
        }
        assert!(Instant::now() < deadline, "B never reached A's library");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    assert_eq!(head.status, 200, "{:?}", head.headers);
    assert!(head.body.is_empty(), "HEAD carries no body");
    assert_eq!(head.header("content-type"), Some("video/mp4"));
    assert_eq!(head.header("accept-ranges"), Some("bytes"));
    assert_eq!(
        head.header("content-length"),
        Some(whole.to_string().as_str()),
        "{:?}",
        head.headers
    );
    assert!(
        fetched_copies(&t.fb.dir).is_empty(),
        "a HEAD fetched the copy: {:?}",
        fetched_copies(&t.fb.dir)
    );
    // The first GET fetches it and answers a range of it.
    let r = http(
        b,
        "GET",
        &preview_path(&id),
        &[("Range", "bytes=0-99"), auth[0]],
        None,
    )
    .await;
    assert_eq!(r.status, 206, "{:?}", r.headers);
    assert_eq!(&r.body[4..8], b"ftyp", "an MP4");
    assert_eq!(
        r.header("content-range"),
        Some(format!("bytes 0-99/{whole}").as_str())
    );
    assert_eq!(fetched_copies(&t.fb.dir).len(), 1);
    // Fetched: HEAD answers from the file now.
    let head = http(b, "HEAD", &preview_path(&id), &auth, None).await;
    assert!((200..300).contains(&head.status), "{}", head.status);
    t.end().await;
}

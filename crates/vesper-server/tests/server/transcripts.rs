//! Transcripts of recordings (`/api/v1/transcripts`): made when asked, paused while the desk
//! records, stopped, read, exported, deleted; refused during a service and for what can't be
//! read; a desk recording's sound in pieces. With a stand-in for whisper (one line a second of
//! sound). `whisper_writes_out_speech` runs the real one when `VESPER_TEST_WHISPER_DIR` names a
//! folder holding `ggml-base.en.bin`, on a sentence spoken by FFmpeg's `flite` voice. All
//! synthetic.

use crate::common::*;
use idn_library::transcripts::{
    CANCELLED, TranscribeJob, Transcriber, TranscriberModel, Transcript, TranscriptSegment,
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_server::RunningServer;

fn text(r: &Resp) -> String {
    String::from_utf8_lossy(&r.body).to_string()
}

fn ok(r: &Resp, status: u16, what: &str) -> Value {
    assert_eq!(r.status, status, "{what}: {}", text(r));
    if r.body.is_empty() {
        Value::Null
    } else {
        r.json()
    }
}

async fn call(addr: SocketAddr, method: &str, path: &str, body: Option<Value>) -> Resp {
    http(addr, method, &format!("/api/v1{path}"), &[], body).await
}

/// Reads a tenth of a second at a time and says "Second N." for each second, at `pace` a tenth.
struct Fake {
    pace: Duration,
    next: AtomicU64,
    stops: Mutex<Vec<(u64, Arc<AtomicBool>)>>,
}

impl Transcriber for Fake {
    fn models(&self) -> Vec<TranscriberModel> {
        vec![TranscriberModel {
            name: "base.en".into(),
            english_only: true,
        }]
    }

    fn resolve(&self, _: &str, _: Option<&str>) -> Result<(String, String), String> {
        Ok(("en".into(), "base.en".into()))
    }

    fn submit(&self, job: TranscribeJob) -> Result<u64, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        self.stops.lock().unwrap().push((id, stop.clone()));
        let pace = self.pace;
        std::thread::spawn(move || {
            (job.progress)(0.0, "");
            let whole = job.duration_ms.unwrap_or(0).max(1);
            let r = (|| {
                let mut pcm = (job.source)().map_err(|e| e.to_string())?;
                let mut buf = vec![0f32; pcm.rate() as usize / 10];
                let mut tenths = 0u64;
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return Err(CANCELLED.to_string());
                    }
                    let n = pcm.fill(&mut buf).map_err(|e| e.to_string())?;
                    if n < buf.len() {
                        break;
                    }
                    tenths += 1;
                    (job.progress)((tenths * 100) as f32 / whole as f32, "Second");
                    std::thread::sleep(pace);
                }
                let segments: Vec<_> = (0..tenths / 10)
                    .map(|s| TranscriptSegment {
                        start_ms: s * 1000,
                        end_ms: s * 1000 + 900,
                        text: format!("Second {}.", s + 1),
                    })
                    .collect();
                Ok(Transcript {
                    language: job.language.clone(),
                    model: job.model.clone(),
                    made_ms: 1,
                    duration_ms: whole,
                    text: String::new(),
                    segments,
                })
            })();
            (job.done)(r);
        });
        Ok(id)
    }

    fn cancel(&self, id: u64) -> bool {
        let stops = self.stops.lock().unwrap();
        let found = stops.iter().find(|(j, _)| *j == id);
        found.is_some_and(|(_, s)| !s.swap(true, Ordering::Relaxed))
    }
}

/// A mono 16-bit WAV at 16 kHz, `secs` of silence.
fn wav(secs: usize) -> Vec<u8> {
    let data = vec![0u8; secs * 32_000];
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&16_000u32.to_le_bytes());
    b.extend_from_slice(&32_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    b
}

/// `bytes` as `name` in the server's media library: its id.
fn import(server: &RunningServer, dir: &std::path::Path, name: &str, bytes: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    let (id, _, _) = server.shared.library.import(&path, "Talks").unwrap();
    id
}

async fn job(addr: SocketAddr, n: u64) -> Value {
    let st = ok(
        &call(addr, "GET", "/transcripts", None).await,
        200,
        "status",
    );
    st["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["job"] == n)
        .unwrap_or_else(|| panic!("no job {n}: {st}"))
        .clone()
}

async fn job_until(addr: SocketAddr, n: u64, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let j = job(addr, n).await;
        if pred(&j) {
            return j;
        }
        assert!(Instant::now() < end, "{what}: {j}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn desk(addr: SocketAddr, commands: Value) {
    let r = call(
        addr,
        "PATCH",
        "/cantor",
        Some(json!({ "commands": commands })),
    )
    .await;
    ok(&r, 200, "a desk command");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transcripts_are_made_paused_stopped_read_and_deleted() {
    let fx = fixture("transcripts");
    let server = start_server_with(&fx, |c| {
        c.transcripts.transcriber = Some(Arc::new(Fake {
            pace: Duration::from_millis(60),
            next: AtomicU64::new(0),
            stops: Mutex::default(),
        }));
    })
    .await;
    let addr = server.addr;
    let caps = get_json(addr, "/api/v1/server").await["capabilities"].to_string();
    assert!(caps.contains("\"transcripts\""), "{caps}");

    let st = ok(
        &call(addr, "GET", "/transcripts", None).await,
        200,
        "status",
    );
    assert_eq!(st["available"], true, "{st}");
    assert!(st.get("busy").is_none(), "{st}");
    let models = st["models"].as_array().unwrap();
    let model = |n: &str| models.iter().find(|m| m["name"] == n).unwrap();
    assert_eq!(model("base.en")["installed"], true);
    assert_eq!(model("base.en")["englishOnly"], true);
    assert_eq!(model("small")["installed"], false);
    assert_eq!(model("small")["englishOnly"], false);
    assert_eq!(st["languages"][0], json!({"code": "en", "name": "English"}));

    let id = import(&server, &fx.dir, "Morning talk.wav", &wav(8));
    let it = format!("/transcripts/items/{id}");
    let tr = format!("{it}/transcript");
    let got = ok(&call(addr, "GET", &it, None).await, 200, "the item");
    assert_eq!(got["title"], "Morning talk", "{got}");
    assert_eq!(
        (&got["recording"], &got["kept"]),
        (&json!(false), &json!([]))
    );
    assert_eq!(call(addr, "GET", &tr, None).await.status, 404, "none yet");
    assert_eq!(
        call(addr, "GET", "/transcripts/items/nothing", None)
            .await
            .status,
        404
    );

    // Nothing is made by itself, and nothing is made without a model for the language.
    assert_eq!(st["jobs"], json!([]));
    let r = call(addr, "POST", &tr, Some(json!({"language": "es"}))).await;
    assert_eq!(r.status, 409, "{}", text(&r));
    assert!(text(&r).contains("no speech model"), "{}", text(&r));
    let r = call(addr, "POST", &tr, Some(json!({"model": "small.en"}))).await;
    assert!(text(&r).contains("download it first"), "{}", text(&r));
    // Formats the library can't read are said plainly.
    let mp3 = import(&server, &fx.dir, "Old talk.mp3", &[0xFF; 4000]);
    let got = get_json(addr, &format!("/api/v1/transcripts/items/{mp3}")).await;
    assert!(got["problem"].as_str().unwrap().contains("MP3"), "{got}");
    let r = call(
        addr,
        "POST",
        &format!("/transcripts/items/{mp3}/transcript"),
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 409, "{}", text(&r));

    // Made, then paused while the desk records, and on from there afterwards.
    ok(
        &call(addr, "PUT", "/cantor", Some(json!({"enabled": true}))).await,
        200,
        "Cantor on",
    );
    let j = ok(&call(addr, "POST", &tr, Some(json!({}))).await, 202, "made");
    let n = j["job"].as_u64().unwrap();
    assert_eq!(j["item"], json!(id), "{j}");
    desk(
        addr,
        json!([{"cmd": "record_start", "body": {"channels": [1, 2], "name": "Evening"}}]),
    )
    .await;
    // (The gate looks once a second.)
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let st = get_json(addr, "/api/v1/transcripts").await;
    assert!(
        st["busy"]
            .as_str()
            .unwrap()
            .starts_with("Cantor | Live is recording"),
        "{st}"
    );
    let at = job(addr, n).await;
    assert_eq!(at["state"], "running", "{at}");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(job(addr, n).await["progress"], at["progress"], "paused");
    let r = call(addr, "POST", &tr, Some(json!({"again": true}))).await;
    assert_eq!(r.status, 409, "none is started meanwhile: {}", text(&r));
    desk(addr, json!([{"cmd": "record_stop"}])).await;
    job_until(addr, n, "done", |j| j["state"] == "done").await;

    // Read, asked for again (kept: no job), exported.
    let t = ok(&call(addr, "GET", &tr, None).await, 200, "the transcript");
    let lines = t["lines"].as_array().unwrap();
    assert!(lines.len() >= 5, "{t}");
    assert_eq!(
        lines[1],
        json!({"startMs": 1000, "endMs": 1900, "text": "Second 2."})
    );
    assert_eq!(
        (&t["language"], &t["model"]),
        (&json!("en"), &json!("base.en"))
    );
    assert_eq!(call(addr, "POST", &tr, Some(json!({}))).await.status, 204);
    let got = get_json(addr, &format!("/api/v1{it}")).await;
    assert_eq!(got["kept"], json!([{"track": null, "language": "en"}]));
    let r = call(addr, "GET", &format!("{tr}?format=srt"), None).await;
    assert!(
        text(&r).starts_with("1\n00:00:00,000 --> 00:00:00,900\nSecond 1.\n\n2\n"),
        "{}",
        text(&r)
    );
    let r = call(addr, "GET", &format!("{tr}?format=txt&language=en"), None).await;
    assert!(text(&r).starts_with("Second 1. Second 2."), "{}", text(&r));

    // One made anew is stopped, also while it waits; the one kept stays.
    let j = ok(
        &call(addr, "POST", &tr, Some(json!({"again": true}))).await,
        202,
        "again",
    );
    let n = j["job"].as_u64().unwrap();
    let stop = format!("/transcripts/jobs/{n}");
    assert_eq!(call(addr, "DELETE", &stop, None).await.status, 204);
    job_until(addr, n, "stopped", |j| j["state"] == "cancelled").await;
    assert_eq!(call(addr, "GET", &tr, None).await.status, 200, "still kept");

    // The desk's recording: its tracks, its sound in pieces, a transcript of one track.
    let end = Instant::now() + Duration::from_secs(15);
    let rec = loop {
        let l = get_json(addr, "/api/v1/cantor/recordings").await;
        let r = &l["recordings"][0];
        if r["libraryId"].is_string() && r["growing"] == false {
            break r.clone();
        }
        assert!(Instant::now() < end, "never in the library: {l}");
        tokio::time::sleep(Duration::from_millis(300)).await;
    };
    assert_eq!(rec["transcripts"], json!([]), "{rec}");
    let it = format!("/transcripts/items/{}", rec["libraryId"].as_str().unwrap());
    let got = ok(&call(addr, "GET", &it, None).await, 200, "the recording");
    assert_eq!(got["recording"], true, "{got}");
    assert_eq!(got["tracks"].as_array().unwrap().len(), 2, "{got}");
    let s = ok(
        &call(addr, "GET", &format!("{it}/sound"), None).await,
        200,
        "its sound",
    );
    assert!(s["pieces"].as_u64().unwrap() >= 1, "{s}");
    assert!(s["seconds"].as_f64().unwrap() > 1.0, "{s}");
    for path in ["sound/0", "sound/0?track=1"] {
        let r = call(addr, "GET", &format!("{it}/{path}"), None).await;
        assert_eq!(r.status, 200, "{path}: {}", text(&r));
        assert!(r.body.starts_with(b"OggS"), "{path}");
    }
    assert_ne!(
        call(addr, "GET", &format!("{it}/sound/999"), None)
            .await
            .status,
        200
    );
    let tr2 = format!("{it}/transcript");
    let j = ok(
        &call(addr, "POST", &tr2, Some(json!({"track": 1}))).await,
        202,
        "a track",
    );
    assert_eq!(j["track"], 1, "{j}");
    job_until(addr, j["job"].as_u64().unwrap(), "done", |j| {
        j["state"] == "done"
    })
    .await;
    let got = get_json(addr, &format!("/api/v1{it}")).await;
    assert_eq!(got["kept"], json!([{"track": 1, "language": "en"}]));
    assert_eq!(
        call(addr, "GET", &format!("{tr2}?track=1"), None)
            .await
            .status,
        200
    );
    let l = get_json(addr, "/api/v1/cantor/recordings").await;
    assert_eq!(l["recordings"][0]["transcripts"], json!(["en"]), "{l}");
    let j = ok(
        &call(addr, "POST", &tr2, Some(json!({}))).await,
        202,
        "the whole",
    );
    job_until(addr, j["job"].as_u64().unwrap(), "done", |j| {
        j["state"] == "done"
    })
    .await;

    // Deleted.
    let got = ok(&call(addr, "DELETE", &tr, None).await, 200, "deleted");
    assert_eq!(got["kept"], json!([]));
    assert_eq!(call(addr, "GET", &tr, None).await.status, 404);

    // A service: refused, in a sentence; a download too.
    server.shared.cues.note(&protocol::Command::Next);
    for (method, path) in [
        ("POST", tr.as_str()),
        ("POST", "/transcripts/models/small.en"),
    ] {
        let r = call(addr, method, path, Some(json!({}))).await;
        assert_eq!(r.status, 409, "{path}: {}", text(&r));
        assert!(text(&r).contains("A service is on"), "{}", text(&r));
    }
    let r = call(addr, "POST", "/transcripts/models/huge", None).await;
    assert_eq!(r.status, 404);
    server.shutdown().await.unwrap();
}

/// whisper itself, in its worker, on a synthetic voice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whisper_writes_out_speech() {
    let Some(models) = std::env::var_os("VESPER_TEST_WHISPER_DIR") else {
        eprintln!("skipped: VESPER_TEST_WHISPER_DIR is not set");
        return;
    };
    let fx = fixture("transcripts-whisper");
    let speech = fx.dir.join("Speech.wav");
    let made = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("flite=text='Good morning and welcome. Today we talk about the garden. Please open the window.':voice=slt")
        .args(["-ar", "48000"])
        .arg(&speech)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("skipped: this FFmpeg has no flite voice");
        return;
    }
    let dir = fx.dir.join("cache/whisper");
    std::fs::create_dir_all(&dir).unwrap();
    let file = "ggml-base.en.bin";
    std::fs::copy(std::path::Path::new(&models).join(file), dir.join(file)).unwrap();
    let server = start_server_with(&fx, |c| {
        c.captions.worker = Some(env!("CARGO_BIN_EXE_vesper").into());
    })
    .await;
    let addr = server.addr;
    let (id, _, _) = server.shared.library.import(&speech, "Talks").unwrap();
    let tr = format!("/transcripts/items/{id}/transcript");
    let t0 = Instant::now();
    let j = ok(&call(addr, "POST", &tr, Some(json!({}))).await, 202, "made");
    let j = job_until(addr, j["job"].as_u64().unwrap(), "ends", |j| {
        !matches!(j["state"].as_str(), Some("queued" | "running"))
    })
    .await;
    assert_eq!(j["state"], "done", "{j}");
    let srt = text(&call(addr, "GET", &format!("{tr}?format=srt"), None).await);
    println!("made in {:.1} s:\n{srt}", t0.elapsed().as_secs_f64());
    let low = srt.to_lowercase();
    for w in ["good morning", "garden", "window"] {
        assert!(low.contains(w), "{w}: {srt}");
    }
    server.shutdown().await.unwrap();
}

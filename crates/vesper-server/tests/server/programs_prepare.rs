//! What a service is prepared with, in the real `vesper` and its programs: transcripts wait for
//! the desk program's recording (also while that program is away) and are made below the control
//! program, and "Check Ready" answers while the display program is away or doesn't answer.
//! `speech_is_written_out_below_the_control_program` needs `VESPER_TEST_WHISPER_DIR` (see
//! `transcripts`). All synthetic.
#![cfg(target_os = "linux")]

use crate::codex::media::upload;
use crate::common::*;
use crate::programs::*;
use crate::programs_desk::{cantor_until, commands, turned_on};
use crate::ready;
use model::{PlaylistItem, PlaylistItemKind};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const TRANSCRIPTS: &str = "/api/v1/transcripts";
const DESK_RECORDS: &str = "Cantor | Live is recording";

async fn busy(v: &Vesper) -> Option<String> {
    let st = ask(v.addr, TRANSCRIPTS).await.expect("control answers");
    st["busy"].as_str().map(str::to_owned)
}

async fn busy_until(v: &Vesper, what: &str, ok: impl Fn(Option<&str>) -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let now = busy(v).await;
        if ok(now.as_deref()) {
            return;
        }
        assert!(Instant::now() < end, "{what}: {now:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn desk_records(b: Option<&str>) -> bool {
    b.is_some_and(|b| b.starts_with(DESK_RECORDS))
}

/// A recording is made, stopped, and listed with its transcripts' languages.
async fn records(v: &Vesper, kill: bool) {
    turned_on(v).await;
    assert_eq!(busy(v).await, None);
    let start = json!([{"cmd": "record_start", "body": {"channels": [1], "name": "Evening"}}]);
    commands(v, start).await;
    busy_until(v, "the desk records", desk_records).await;
    if kill {
        // (What runs on the desk is marked for its next start every few moments.)
        tokio::time::sleep(Duration::from_secs(3)).await;
        let desk = v.pid("desk").await;
        signal(desk, libc::SIGKILL);
        // Away, it is taken to record still: it does as soon as it is back (after 200 ms and
        // more; then a moment passes until its recording goes on).
        let end = Instant::now() + Duration::from_millis(100);
        while Instant::now() < end {
            let now = busy(v).await;
            assert!(desk_records(now.as_deref()), "while it is away: {now:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        v.until("the desk is back", 30, |p| {
            of(p, "desk")["state"] == "running" && pid_of(p, "desk") != Some(desk)
        })
        .await;
        cantor_until(v, "it records on", 20, |s| {
            s["desk"]["record"]["path"].is_string()
        })
        .await;
        busy_until(v, "it records on", desk_records).await;
    }
    commands(v, json!([{"cmd": "record_stop"}])).await;
    busy_until(v, "the desk is done", |b| b.is_none()).await;
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let l = ask(v.addr, "/api/v1/cantor/recordings").await;
        let l = l.unwrap_or_default();
        let done = |r: &Value| r["libraryId"].is_string() && r["transcripts"] == json!([]);
        let all = l["recordings"].as_array();
        // (The one cut off stays in the desk's folder.)
        if all.is_some_and(|a| a.iter().any(done)) {
            return;
        }
        assert!(Instant::now() < end, "never in the library: {l}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transcripts_wait_for_the_desk_programs_recording() {
    let v = Vesper::start("prep-desk").await;
    records(&v, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transcripts_wait_for_the_recording_in_one_process_too() {
    let v = Vesper::start_with("prep-one", &["--one-process"]).await;
    records(&v, false).await;
}

/// The command lines of the programs below `pid`.
fn below_lines(pid: i32) -> Vec<String> {
    (below(pid).into_iter())
        .filter_map(|p| std::fs::read(format!("/proc/{p}/cmdline")).ok())
        .map(|b| String::from_utf8_lossy(&b).replace('\0', " "))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn speech_is_written_out_below_the_control_program() {
    let Some(models) = std::env::var_os("VESPER_TEST_WHISPER_DIR") else {
        eprintln!("skipped: VESPER_TEST_WHISPER_DIR is not set");
        return;
    };
    let fx = fixture("prep-whisper");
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
    let v = Vesper::start_in(fx, "prep-whisper", &[]).await;
    turned_on(&v).await;
    let main = get_json(v.addr, "/api/v1/codex").await["collection"].clone();
    let bytes = std::fs::read(&speech).unwrap();
    let up = upload(v.addr, main.as_str().unwrap(), "Speech.wav", &bytes).await;
    let id = up["asset"]["location"]["id"].as_str().expect("its id");
    let tr = format!("{TRANSCRIPTS}/items/{id}/transcript");
    let r = http(v.addr, "POST", &tr, &[], Some(json!({}))).await;
    assert_eq!(r.status, 202, "{}", String::from_utf8_lossy(&r.body));
    let job = r.json()["job"].clone();
    let programs = v.programs().await;
    let worker = |l: &String| l.contains("--idn-captions-worker");
    let mut seen = false;
    let end = Instant::now() + Duration::from_secs(120);
    let done = loop {
        for role in ["desk", "display", "switcher", "node"] {
            let Some(pid) = programs.iter().find(|p| p["role"] == role) else {
                continue;
            };
            let Some(pid) = pid["pid"].as_i64() else {
                continue;
            };
            let lines = below_lines(pid as i32);
            assert!(!lines.iter().any(worker), "below the {role}: {lines:?}");
        }
        let control = pid_of(&programs, "control").unwrap();
        seen |= below_lines(control).iter().any(worker);
        let st = get_json(v.addr, TRANSCRIPTS).await;
        let jobs = st["jobs"].as_array().unwrap();
        let j = jobs.iter().find(|j| j["job"] == job).unwrap().clone();
        if !matches!(j["state"].as_str(), Some("queued" | "running")) {
            break j;
        }
        assert!(Instant::now() < end, "{j}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(done["state"], "done", "{done}");
    assert!(seen, "whisper ran below control");
    let r = http(v.addr, "GET", &format!("{tr}?format=srt"), &[], None).await;
    let srt = String::from_utf8_lossy(&r.body).to_lowercase();
    for w in ["good morning", "garden", "window"] {
        assert!(srt.contains(w), "{w}: {srt}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_ready_answers_while_the_display_is_away() {
    let fx = fixture("prep-ready");
    let input = ready::video_input(&fx, "Pulpit", Some("NOWHERE-SYNTHETIC (Pulpit)"));
    let item = PlaylistItemKind::VideoInput(ready::show_input(&input));
    let list = ready::playlist(&fx, "Sunday", vec![PlaylistItem::new(item)]);
    let v = Vesper::start_in(fx, "prep-ready", &[]).await;
    let away = |c: &Value| {
        let of = ready::of(c, "outputs");
        of.iter()
            .any(|f| f.0 == "problem" && f.1.contains("aren't running"))
    };
    let camera = |c: &Value| ready::of(c, "inputs")[0].1.to_owned();

    // All there: the display says which sources it sees.
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let c = ready::checked(v.addr, &list).await;
        assert!(!away(&c), "{c}");
        if camera(&c).contains("Pulpit") {
            break;
        }
        assert!(Instant::now() < end, "{c}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    // It hangs: the rest is still answered, in time.
    let display = v.pid("display").await;
    signal(display, libc::SIGSTOP);
    let c = ready::checked(v.addr, &list).await;
    signal(display, libc::SIGCONT);
    assert!(camera(&c).contains("couldn't be checked"), "{c}");
    assert_eq!(ready::of(&c, "items")[0].0, "ok", "{c}");

    // It is gone, then back.
    let display = v.pid("display").await;
    signal(display, libc::SIGKILL);
    let end = Instant::now() + Duration::from_secs(5);
    let c = loop {
        let c = ready::checked(v.addr, &list).await;
        if away(&c) {
            break c;
        }
        assert!(Instant::now() < end, "never said: {c}");
    };
    assert!(camera(&c).contains("couldn't be checked"), "{c}");
    v.until("the display is back", 30, |p| {
        of(p, "display")["state"] == "running" && pid_of(p, "display") != Some(display)
    })
    .await;
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let c = ready::checked(v.addr, &list).await;
        if !away(&c) && camera(&c).contains("Pulpit") {
            break;
        }
        assert!(Instant::now() < end, "still away: {c}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

//! Vesper Transept's recordings of cameras and inputs on their own: which of them are recorded,
//! what a camera removed, added or changed meanwhile does to them, and that all files say when
//! their first picture was, by the program's frames. And, on request, what recording four
//! cameras costs the stream:
//!
//! ```text
//! VESPER_MEASURE_LOAD=0 cargo test --release -p vesper-server --test server \
//!     transept_isos::measure -- --ignored --nocapture
//! ```
//! Synthetic pictures only.
#![cfg(target_os = "linux")]

use crate::common::*;
use crate::programs::Vesper;
use crate::programs_switcher::{Camera, Server, brightness, did, free_port, made};
use crate::transept_sound::{call, ok};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TRANSEPT: &str = "/api/v1/transept";
const FPS: i64 = 30;

async fn said(addr: SocketAddr, method: &str, path: &str, status: u16, body: Value) -> Value {
    let r = call(addr, method, &format!("{TRANSEPT}{path}"), Some(body)).await;
    ok(&r, status, path)
}

async fn until(addr: SocketAddr, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let s = get_json(addr, &format!("{TRANSEPT}/streams/status")).await;
        if pred(&s) {
            return s;
        }
        assert!(Instant::now() < end, "{what}: never; {s}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The program at 720p30, on, with nothing in it.
async fn turned_on(addr: SocketAddr) {
    let f = json!({"format": {"resolution": "1280x720", "fps": "30"}});
    said(addr, "PUT", "/format", 200, f).await;
    said(addr, "PUT", "", 200, json!({"enabled": true})).await;
    let end = Instant::now() + Duration::from_secs(20);
    while get_json(addr, TRANSEPT).await["running"] != true {
        assert!(Instant::now() < end, "the engine never ran");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn ran(program: &str, args: &[&str], file: &Path) -> Vec<u8> {
    let mut c = Command::new(program);
    c.args(["-v", "error"]).args(args);
    let out = match program {
        "ffprobe" => c.arg(file),
        _ => c
            .arg("-i")
            .arg(file)
            .args(["-vf", "scale=1:1:flags=area,format=gray"])
            .args(["-fps_mode", "passthrough", "-f", "rawvideo", "-"]),
    };
    out.output().expect("system ffmpeg").stdout
}

/// When each picture of a file is shown.
fn times(file: &Path) -> Vec<f64> {
    let mut a = vec!["-select_streams", "v", "-show_entries"];
    a.extend(["packet=pts_time", "-of", "csv=p=0"]);
    let mut t: Vec<f64> = (String::from_utf8_lossy(&ran("ffprobe", &a, file)).lines())
        .filter_map(|l| l.trim_end_matches(',').parse().ok())
        .collect();
    t.sort_by(f64::total_cmp);
    t
}

/// What a file says and shows.
#[derive(Debug)]
struct Part {
    /// Its timecode in frames, and its creation time (s since midnight, UTC).
    timecode: i64,
    created: i64,
    pictures: usize,
    /// How long it is.
    secs: f64,
    /// Which of the camera's 40 brightnesses its first picture has.
    phase: i64,
}

fn part(file: &Path) -> Part {
    let entries = "stream_tags=timecode:format_tags=timecode,creation_time";
    let said = ran("ffprobe", &["-show_entries", entries, "-of", "json"], file);
    let said: Value = serde_json::from_slice(&said).unwrap();
    let streams = said["streams"].as_array().unwrap().iter();
    let tag = |t: &str| {
        (streams.clone().map(|s| &s["tags"][t]))
            .chain([&said["format"]["tags"][t]])
            .find_map(Value::as_str)
            .unwrap_or_else(|| panic!("{}: no {t}: {said}", file.display()))
            .to_owned()
    };
    let numbers = |s: &str| -> Vec<i64> {
        s.split([':', ';', '.', 'Z'])
            .filter_map(|n| n.parse().ok())
            .collect()
    };
    let t = numbers(&tag("timecode"));
    let created = tag("creation_time");
    let c = numbers(created.split('T').nth(1).unwrap());
    let shown: Vec<u8> = ran("ffmpeg", &[], file);
    // (By its time: on a busy machine some are left out.)
    let times = times(file);
    assert_eq!(times.len(), shown.len(), "{}", file.display());
    let nth = |t: &f64| ((t - times[0]) * FPS as f64).round() as u32;
    let off = |phase: u32| -> i64 {
        (shown.iter().zip(&times).take(40))
            .map(|(s, t)| (i64::from(*s) - i64::from(brightness(phase + nth(t)))).pow(2))
            .sum()
    };
    Part {
        timecode: ((t[0] * 60 + t[1]) * 60 + t[2]) * FPS + t[3],
        created: (c[0] * 60 + c[1]) * 60 + c[2],
        pictures: shown.len(),
        secs: times[times.len() - 1] - times[0],
        phase: i64::from((0..40).min_by_key(|p| off(*p)).unwrap()),
    }
}

/// The files in `dir` by what comes after the recording's name and time, in order.
fn parts(dir: &Path) -> BTreeMap<String, PathBuf> {
    (std::fs::read_dir(dir).unwrap().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp4"))
        .map(|p| {
            let n = p.file_stem().unwrap().to_string_lossy();
            // "Service 2026-12-29 21-00-00" and what follows.
            (
                n["Service 2026-12-29 21-00-00".len()..].to_owned(),
                p.clone(),
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn those_chosen_are_recorded_and_all_files_say_when_they_begin() {
    let fx = fixture("transept-isos");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    turned_on(addr).await;
    if get_json(addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        return;
    }
    // (Some noise, so that the files grow and are split.)
    let mut seed = 1u32;
    let moving = Camera::showing(
        format!("Isos {}", std::process::id()),
        (320, 180),
        move |n| {
            let c = brightness(n);
            let mut px = Vec::with_capacity(320 * 180 * 4);
            for _ in 0..320 * 180 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let v = c - 30 + (seed >> 24) as u8 % 61;
                px.extend([v, v, v, 255]);
            }
            px
        },
    );
    let other = Camera::start(format!("Isos other {}", std::process::id()));
    let source = format!("127.0.0.1:{}", moving.port);
    let mut ids = Vec::new();
    for name in ["Kept", "Changed", "Removed", "Left out"] {
        let c = json!({"name": name, "source": source});
        let c = said(addr, "POST", "/cameras", 201, c).await;
        ids.push(c["id"].as_str().unwrap().to_owned());
    }
    let mut inputs = Vec::new();
    for (name, source) in [
        ("Laptop", json!({"kind": "network", "source": source})),
        ("Words", json!({"kind": "screen", "screen": fx.audience.id})),
        ("Blue", json!({"kind": "colour", "colour": "#0000ff"})),
    ] {
        let i = json!({"name": name, "source": source});
        inputs.push(said(addr, "POST", "/inputs", 201, i).await["id"].clone());
    }
    let layer =
        json!({"source": {"kind": "camera", "camera": ids[0]}, "rect": [0.0, 0.0, 1.0, 1.0]});
    let scene = json!({"name": "Full", "layers": [layer]});
    let scene = said(addr, "POST", "/scenes", 201, scene).await;
    let on = json!({"scene": scene["id"]});
    said(addr, "POST", "/program", 200, on).await;

    let folder = fx.dir.join("transept-recordings");
    let mut settings = json!({"folder": folder.display().to_string(), "name": "Service",
        "minFreeGb": 0.0, "quality": "low", "splitMb": 1});
    let hour = || async {
        let s = get_json(addr, &format!("{TRANSEPT}/streams/status")).await;
        s["disk"]["bytesPerHour"].as_u64().unwrap()
    };
    said(addr, "PUT", "/recording/settings", 200, settings.clone()).await;
    let none = hour().await;
    settings["iso"] = json!(true);
    said(addr, "PUT", "/recording/settings", 200, settings.clone()).await;
    let all = hour().await;
    settings["isoWithout"] = json!([ids[3], "nobody"]);
    // (A colour is no video, "Words" isn't chosen.)
    settings["isoInputs"] = json!([inputs[0], inputs[2]]);
    let some = said(addr, "PUT", "/recording/settings", 200, settings).await;
    assert_eq!(some["recording"]["isoWithout"], json!([ids[3]]), "{some}");
    assert_eq!(some["recording"]["isoInputs"], json!([inputs[0]]), "{some}");
    // The program, and four cameras; three of them and an input take the same.
    assert_eq!(all, 5 * none);
    assert_eq!(hour().await, all);
    tokio::time::sleep(Duration::from_secs(2)).await;

    let st = said(addr, "POST", "/recording/start", 200, Value::Null).await;
    let isos = |s: &Value| s["recording"]["isos"].as_array().unwrap().clone();
    let of = |s: &Value, name: &str| -> Value {
        let i = isos(s).into_iter().find(|i| i["name"] == name);
        i.unwrap_or_else(|| panic!("{name}: {s}"))
    };
    let names: Vec<_> = isos(&st).iter().map(|i| i["name"].clone()).collect();
    assert_eq!(names, ["Kept", "Changed", "Removed", "Laptop"], "{st}");
    assert_eq!(of(&st, "Kept")["camera"], json!(ids[0]));
    assert_eq!(of(&st, "Laptop")["input"], inputs[0]);
    assert_eq!(st["recording"]["isoPictures"], "all", "{st}");
    until(addr, "all are written", |s| {
        isos(s).iter().all(|i| i["bytes"].as_u64() > Some(0))
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;

    // One removed ends there, one added is in the next recording, one changed goes on.
    let gone = format!("/cameras/{}", ids[2]);
    let r = call(addr, "DELETE", &format!("{TRANSEPT}{gone}"), None).await;
    assert!(r.status < 300, "{}", String::from_utf8_lossy(&r.body));
    said(
        addr,
        "POST",
        "/cameras",
        201,
        json!({"name": "Late", "source": source}),
    )
    .await;
    let changed = json!({"name": "Changed", "source": format!("127.0.0.1:{}", other.port)});
    said(addr, "PUT", &format!("/cameras/{}", ids[1]), 200, changed).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let before = get_json(addr, &format!("{TRANSEPT}/streams/status")).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let st = get_json(addr, &format!("{TRANSEPT}/streams/status")).await;
    let grew = |name: &str| {
        let bytes = |s: &Value| of(s, name)["bytes"].as_u64().unwrap();
        bytes(&st) - bytes(&before)
    };
    assert_eq!(isos(&st).len(), 4, "{st}");
    // (Their sound alone is this much, should the machine be too busy for pictures.)
    for name in ["Kept", "Laptop", "Changed"] {
        assert!(grew(name) > 5_000, "{name}: {}: {st}", grew(name));
    }
    assert!(grew("Removed") < 5_000, "{}: {st}", grew("Removed"));
    assert!(of(&st, "Changed")["error"].is_null(), "{st}");
    said(addr, "POST", "/recording/stop", 200, Value::Null).await;

    let files = parts(&folder);
    let names: Vec<_> = files.keys().cloned().collect();
    let has = |n: &str| names.iter().any(|f| f.starts_with(n));
    assert!(has(" - Laptop") && has(" - Removed"), "{names:?}");
    assert!(!has(" - Late") && !has(" - Left out"), "{names:?}");
    let all: BTreeMap<_, _> = files.iter().map(|(n, f)| (n, part(f))).collect();
    for (n, p) in &all {
        eprintln!("ISOS {n:?}: {p:?}");
    }
    let busy = isos(&st).iter().any(|i| i["skippedPictures"] != 0);
    if busy {
        eprintln!("ISOS a busy machine: some pictures are left out: {st}");
    }
    let secs = |name: &str| -> f64 {
        let of = all.iter().filter(|(n, _)| n.starts_with(name));
        of.map(|(_, p)| p.secs).sum()
    };
    // (A camera that is changed is away for a moment, its file goes on through it.)
    let (kept, changed, removed) = (secs(" - Kept"), secs(" - Changed"), secs(" - Removed"));
    assert!(
        busy || (kept - changed).abs() < 1.0,
        "{kept} and {changed} s"
    );
    assert!(busy || removed < kept - 3.0, "{kept} and {removed} s");
    // The program's files, the camera's in it and the same camera as an input, each part.
    let same =
        |n: &str| n.starts_with(" - Kept") || n.starts_with(" - Laptop") || !n.contains(" - ");
    let same: Vec<_> = (all.iter())
        .filter(|(n, p)| same(n) && p.pictures >= 20)
        .collect();
    assert!(
        same.len() >= 3 && (busy || same.len() >= 6),
        "in parts: {names:?}"
    );
    // (The cameras' files; each is compared with the one that began next to it, as the camera's
    // own clock runs beside the program's.)
    let iso = |n: &str| n.contains(" - ");
    let mut off = Vec::new();
    for (n, p) in &same {
        let others = same.iter().filter(|(m, _)| iso(m) && m != n);
        let next = others.min_by_key(|(_, o)| (o.timecode - p.timecode).abs());
        let next = next.unwrap().1;
        let apart = p.timecode - next.timecode;
        // The program shows a camera in a scene, drawn ahead of the frame that shows it: up to
        // two pictures behind the camera's own (IDN's changelog, v0.4.58-Beta93), and one more
        // here: the camera's clock runs beside the program's, so a picture may fall on either
        // side of a frame. (Seen: 1 to 3.)
        let shown = (p.phase - next.phase - apart + 20).rem_euclid(40) - 20;
        eprintln!("ISOS {n:?}: {apart} frames apart, its picture {shown} off");
        let allowed = if iso(n) { -1..=1 } else { -3..=0 };
        if !allowed.contains(&shown) {
            off.push(format!(
                "{n:?}: {apart} frames apart by its timecode, its picture {shown} off"
            ));
        }
        let first = same[0].1;
        let (apart, created) = (p.timecode - first.timecode, p.created - first.created);
        assert!(
            (created * FPS - apart).abs() <= FPS,
            "{n}: made {created} s apart: {all:?}"
        );
    }
    assert!(off.is_empty(), "{off:?}: {all:?}");
    server.shutdown().await.unwrap();
}

/// While the switcher starts it isn't said to run: once it is, a scene can be put on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_said_to_run_once_scenes_can_be_put_on() {
    let fx = fixture("transept-starts");
    let server = start_server(&fx, true, false).await;
    let addr = server.addr;
    turned_on(addr).await;
    let mut scene = Value::Null;
    for n in 0..12 {
        // (Nobody sends them: a camera that isn't there holds nothing up.)
        let c = json!({"name": format!("Cam {n}"), "source": "127.0.0.1:9"});
        let c = said(addr, "POST", "/cameras", 201, c).await;
        let layer =
            json!({"source": {"kind": "camera", "camera": c["id"]}, "rect": [0.0, 0.0, 1.0, 1.0]});
        let s = json!({"name": format!("Scene {n}"), "layers": [layer]});
        scene = said(addr, "POST", "/scenes", 201, s).await["id"].clone();
    }
    for _ in 0..3 {
        said(addr, "PUT", "", 200, json!({"enabled": false})).await;
        let off = get_json(addr, TRANSEPT).await;
        assert!(
            off["running"] == false && off["switcher"].is_null(),
            "{off}"
        );
        let on = tokio::spawn(async move {
            said(addr, "PUT", "", 200, json!({"enabled": true})).await;
        });
        let (t0, mut starting) = (Instant::now(), 0);
        loop {
            let st = get_json(addr, TRANSEPT).await;
            assert_eq!(st["running"], st["switcher"].is_object(), "{st}");
            if st["running"] == true {
                break;
            }
            starting += usize::from(st["enabled"] == true);
            assert!(t0.elapsed() < Duration::from_secs(20), "{st}");
        }
        let took = t0.elapsed();
        let r = json!({"scene": scene});
        said(addr, "POST", "/program", 200, r).await;
        said(addr, "POST", "/cut", 200, json!({})).await;
        eprintln!("ISOS the switcher runs after {took:.0?}, said to be starting {starting} times");
        on.await.unwrap();
    }
    server.shutdown().await.unwrap();
}

/// Four 1080p30 cameras on their own beside the program, its recording and a stream, for a
/// minute, `VESPER_MEASURE_LOAD` threads busy besides from the 15th second to 15 before
/// its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement, by hand"]
async fn measure_four_cameras_beside_the_stream() {
    let number = |k: &str, d: usize| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let (busy, secs) = (
        number("VESPER_MEASURE_LOAD", 0),
        number("VESPER_MEASURE_SECS", 60),
    );
    let v = Vesper::start_with("isos-measure", &["--no-media-prep"]).await;
    let f = json!({"format": {"resolution": "1920x1080", "fps": "30"}});
    did(&v, "PUT", "/format", f).await;
    did(&v, "PUT", "", json!({"enabled": true})).await;
    let mut noise = Vec::with_capacity(2 * 1920 * 1080 * 4);
    let mut seed = 7u32;
    for i in 0..2 * 1920 * 1080u32 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let c = (i / 1920 / 8 % 128) as u8 + 40 + (seed >> 28) as u8;
        noise.extend([c, c / 2, 200 - c, 255]);
    }
    let noise = Arc::new(noise);
    let (mut cameras, mut ids) = (Vec::new(), Vec::new());
    for n in 0..4u32 {
        let noise = noise.clone();
        let name = format!("Measure {n} {}", std::process::id());
        let c = Camera::showing(name, (1920, 1080), move |k| {
            let from = ((k + 40 * n) * 4 % 1080) as usize * 1920 * 4;
            noise[from..from + 1920 * 1080 * 4].to_vec()
        });
        let source = format!("127.0.0.1:{}", c.port);
        let cam = json!({"name": format!("Cam {n}"), "source": source});
        ids.push(made(&v, "/cameras", cam).await["id"].clone());
        cameras.push(c);
    }
    let layer =
        json!({"source": {"kind": "camera", "camera": ids[0]}, "rect": [0.0, 0.0, 1.0, 1.0]});
    let scene = made(&v, "/scenes", json!({"name": "Full", "layers": [layer]})).await;
    did(&v, "POST", "/program", json!({"scene": scene["id"]})).await;
    let port = free_port();
    let rtmp = Server::start(
        &["-listen", "1"],
        format!("rtmp://127.0.0.1:{port}/live/synthetic"),
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    let folder = v.fx.dir.join("transept-recordings");
    let settings = json!({"folder": folder.display().to_string(), "name": "Service",
        "minFreeGb": 0.0, "iso": true});
    did(&v, "PUT", "/recording/settings", settings).await;
    let d =
        json!({"name": "Here", "url": format!("rtmp://127.0.0.1:{port}/live"), "key": "synthetic"});
    let d = made(&v, "/streams/destinations", d).await["id"].clone();
    did(&v, "POST", "/streams/live", json!({"destinations": [d]})).await;
    did(&v, "POST", "/recording/start", Value::Null).await;

    let (t0, stop, mut threads) = (Instant::now(), Arc::new(AtomicBool::new(false)), Vec::new());
    let mut last = String::new();
    while t0.elapsed() < Duration::from_secs(secs as u64) {
        let at = t0.elapsed().as_secs_f64();
        if at > 15.0 && at < secs as f64 - 15.0 && threads.is_empty() {
            for _ in 0..busy {
                let stop = stop.clone();
                threads.push(std::thread::spawn(move || {
                    let mut x = 1u64;
                    while !stop.load(Ordering::Relaxed) {
                        x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005) + 1);
                    }
                }));
            }
        }
        if at > secs as f64 - 15.0 {
            stop.store(true, Ordering::Relaxed);
        }
        let s = get_json(v.addr, &format!("{TRANSEPT}/streams/status")).await;
        let r = &s["recording"];
        let isos: Vec<_> = r["isos"].as_array().into_iter().flatten().collect();
        let left: Vec<_> = isos
            .iter()
            .map(|i| i["skippedPictures"].to_string())
            .collect();
        let now = format!(
            "cameras take {}, left out {}; program skipped {}, stream skipped {}; alerts {:?}",
            r["isoPictures"],
            left.join(" "),
            r["skippedPictures"],
            s["streams"][0]["skippedPictures"],
            (s["alerts"].as_array().into_iter().flatten())
                .map(|a| &a["text"])
                .collect::<Vec<_>>(),
        );
        if now != last {
            eprintln!("MEASURE {at:5.1} s: {now}");
            last = now;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    stop.store(true, Ordering::Relaxed);
    let sent = rtmp.got.lock().unwrap().clone();
    did(&v, "POST", "/recording/stop", Value::Null).await;
    for (n, f) in parts(&folder) {
        let t = times(&f);
        let span = t[t.len() - 1] - t[0];
        let whole = (span * FPS as f64).round() as usize + 1;
        let gap = t.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
        eprintln!(
            "MEASURE load {busy} {n:?}: {} of {whole} pictures in {span:.1} s, longest gap {:.0} ms, {} MB",
            t.len(),
            gap * 1000.0,
            std::fs::metadata(&f).unwrap().len() / 1_000_000
        );
    }
    let sent: Vec<_> = sent.iter().map(|g| g.0).collect();
    let span = (sent[sent.len() - 1] - sent[0]).as_secs_f64();
    eprintln!(
        "MEASURE load {busy} the stream: {} pictures in {span:.1} s, {:.2} a second",
        sent.len(),
        sent.len() as f64 / span
    );
    drop(cameras);
}

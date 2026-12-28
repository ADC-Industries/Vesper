//! The display program (`docs/DISPLAY-PROGRAM-DESIGN.md`) in the real `vesper`: killed, its
//! control killed, both, killed again and again, and hanging, each while a video with sound
//! plays, a screen is recorded, an app is connected and a receiver takes the screen over IDN.
//! The times are printed (`DISPLAY …`). Synthetic pictures and tones only.
//!
//! ```text
//! cargo test -p vesper-server --test server display_program:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::audio::{add_asset, ff};
use crate::common::*;
use crate::programs::*;
use model::{ActionKind, Link, Macro, MediaKind, SlideAction};
use output::{IdnFinder, IdnReceiver, Received};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The clip's luma rises by so much a second, from [`DARK`]; as RGB by [`FULL`] times that.
const RISES: f64 = 2.0;
const FULL: f64 = 255.0 / 219.0;
const DARK: f64 = 30.0;

/// 100 s: a flat picture whose brightness says where in the clip it is, with a 1 kHz tone.
fn clip(path: &Path) {
    let video =
        format!("color=c=black:s=160x90:r=30:d=100,geq=lum='{DARK}+T*{RISES}':cb=128:cr=128");
    let audio = "aevalsrc='0.5*sin(2*PI*1000*t)':s=48000:d=100";
    ff(&[
        "-f",
        "lavfi",
        "-i",
        &video,
        "-f",
        "lavfi",
        "-i",
        audio,
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-g",
        "30",
        "-c:a",
        "aac",
        path.to_str().unwrap(),
    ]);
}

/// What a receiver got.
#[derive(Default)]
struct Got {
    /// When each picture came, and its middle's brightness.
    pictures: Vec<(Instant, u8)>,
    /// When each block with sound in it came.
    sound: Vec<Instant>,
}

impl Got {
    /// The longest time between two pictures that began at `from` or after (or was under way).
    fn longest(at: impl Iterator<Item = Instant> + Clone, from: Instant) -> (Duration, Instant) {
        at.clone()
            .zip(at.skip(1))
            .filter(|(_, b)| *b >= from)
            .map(|(a, b)| (b - a, b))
            .max()
            .expect("more after it")
    }

    fn pictures_gap(&self, from: Instant) -> (Duration, Instant) {
        Got::longest(self.pictures.iter().map(|p| p.0), from)
    }

    fn sound_gap(&self, from: Instant) -> (Duration, Instant) {
        Got::longest(self.sound.iter().copied(), from)
    }

    /// The brightness the pictures had at `t`.
    fn bright(&self, t: Instant) -> f64 {
        let near = |p: &&(Instant, u8)| {
            p.0 + Duration::from_millis(250) > t && p.0 < t + Duration::from_millis(250)
        };
        let l: Vec<f64> = (self.pictures.iter().filter(near))
            .map(|p| f64::from(p.1))
            .collect();
        assert!(!l.is_empty(), "no picture then");
        l.iter().sum::<f64>() / l.len() as f64
    }
}

struct Receiver(Arc<AtomicBool>, std::thread::JoinHandle<Got>);

impl Receiver {
    fn start(name: String) -> Receiver {
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let t = std::thread::spawn(move || {
            let finder = IdnFinder::new().unwrap();
            let src = finder
                .find_by_name(&name, Duration::from_secs(30))
                .expect("the output is on the network");
            let mut rx = IdnReceiver::connect(&src.name).unwrap();
            let mut got = Got::default();
            while !ends.load(Ordering::Relaxed) {
                match rx.capture(Duration::from_millis(200)).unwrap() {
                    Some(Received::Video(f)) => {
                        let p = f.pixel_rgba(f.width / 2, f.height / 2);
                        got.pictures.push((Instant::now(), p[1]));
                    }
                    Some(Received::Audio(a)) if a.channel(0).iter().any(|s| s.abs() > 0.05) => {
                        got.sound.push(Instant::now());
                    }
                    _ => {}
                }
            }
            got
        });
        Receiver(stop, t)
    }

    async fn stop(self) -> Got {
        self.0.store(true, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || self.1.join().unwrap())
            .await
            .unwrap()
    }
}

/// Everything on.
struct Show {
    v: Vesper,
    app: Client,
    rx: Receiver,
    records: bool,
}

async fn show(tag: &str) -> Show {
    let fx = fixture(tag);
    clip(&fx.dir.join("media").join("ramp.mp4"));
    let ramp = add_asset(&fx, "ramp", "mp4", MediaKind::Video);
    let v = Vesper::start_in(fx, tag, &["--no-media-prep"]).await;
    let name = format!("SHOW {tag} {}", std::process::id());
    let output = json!({"screen": v.fx.audience.id, "embedAudio": true,
        "transport": {"type": "idn", "sourceName": name}});
    let r = http(v.addr, "POST", "/api/v1/outputs", &[], Some(output)).await;
    assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
    let rx = Receiver::start(name);
    let mut app = Client::connect(v.addr, "").await;
    let play = json!({"type": "triggerMedia", "asset": ramp.id.0.to_string()});
    app.ok(play).await;
    let encoders = get_json(v.addr, "/api/v1/streaming").await["encoders"].clone();
    let records = (encoders.as_array()).is_some_and(|e| e.iter().any(|e| e["codec"] == "h264"));
    if records {
        let screen = Some(json!({"screen": v.fx.audience.id}));
        let r = http(v.addr, "POST", "/api/v1/recording/start", &[], screen).await;
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    } else {
        eprintln!("DISPLAY {tag}: no H.264 encoder here, nothing is recorded");
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    Show {
        v,
        app,
        rx,
        records,
    }
}

async fn recording(v: &Vesper) -> Value {
    let s = ask(v.addr, "/api/v1/streaming/status").await;
    s.map_or(Value::Null, |s| s["recording"].clone())
}

async fn records_again(v: &Vesper) {
    let end = Instant::now() + Duration::from_secs(20);
    while recording(v).await["state"] != "live" {
        assert!(Instant::now() < end, "it records again");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The recordings' files, with how many seconds each plays.
fn files(v: &Vesper) -> Vec<(PathBuf, f64)> {
    let mut l: Vec<_> = std::fs::read_dir(v.fx.dir.join("recordings"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    l.sort();
    let secs = |p: &Path| {
        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v", "-count_packets"])
            .args(["-show_entries", "stream=nb_read_packets", "-of", "csv=p=0"])
            .arg(p)
            .output()
            .expect("system ffprobe");
        let n = String::from_utf8_lossy(&out.stdout);
        n.trim().trim_end_matches(',').parse::<f64>().unwrap_or(0.0) / 30.0
    };
    l.into_iter()
        .map(|p| {
            let s = secs(&p);
            (p, s)
        })
        .collect()
}

/// The clip goes on where it would be by now: its brightness rose as the clock did.
fn went_on(got: &Got, before: Instant, after: Instant) {
    let (a, b) = (got.bright(before), got.bright(after));
    let should = RISES * FULL * (after - before).as_secs_f64();
    eprintln!(
        "DISPLAY the clip rose by {:.1}, {should:.1} by the clock",
        b - a
    );
    assert!((b - a - should).abs() < 4.0, "{a} {b}, by {should}");
}

fn said(app: &Client, key: &str) -> Vec<String> {
    (app.events.iter())
        .filter(|e| e["key"] == key)
        .map(|e| e["message"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_display_killed_comes_back_with_its_show() {
    let mut s = show("disp-kill").await;
    let all = s.v.programs().await;
    let display = pid_of(&all, "display").unwrap();
    let killed = Instant::now();
    signal(display, libc::SIGKILL);
    s.v.until("the display is back", 30, |p| {
        of(p, "display")["state"] == "running" && pid_of(p, "display") != Some(display)
    })
    .await;
    let back = killed.elapsed();
    if s.records {
        records_again(&s.v).await;
    }
    let records = killed.elapsed();
    tokio::time::sleep(Duration::from_secs(7)).await;
    let now = s.v.programs().await;
    for role in ["node", "desk", "control"] {
        assert_eq!(pid_of(&now, role), pid_of(&all, role), "{role} went on");
    }
    // The app never lost its connection, and was told.
    let end = Instant::now() + Duration::from_secs(10);
    while said(&s.app, "program-display").len() < 2 {
        assert!(Instant::now() < end, "{:?}", s.app.events);
        s.app
            .ok(json!({"type": "clearLayer", "layer": "messages"}))
            .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let told = said(&s.app, "program-display");
    assert!(told[0].contains("The screens stopped"), "{told:?}");
    assert!(told[1].contains("running again"), "{told:?}");
    assert!(
        s.app.state["layers"]["media"].is_object(),
        "{}",
        s.app.state["layers"]["media"]
    );

    let kept = files(&s.v);
    let got = s.rx.stop().await;
    let ((pictures, at), (sound, _)) = (got.pictures_gap(killed), got.sound_gap(killed));
    eprintln!(
        "DISPLAY killed: the program is back after {back:.0?}, records again after \
         {records:.0?}; a receiver misses pictures for {pictures:.1?}, sound for {sound:.1?}; \
         recordings {:?}",
        kept.iter().map(|f| f.1).collect::<Vec<_>>()
    );
    went_on(
        &got,
        killed - Duration::from_secs(1),
        at + Duration::from_secs(2),
    );
    // The first pictures are right already: none is black or an old one.
    let before = got.bright(killed - Duration::from_millis(300));
    let wrong: Vec<_> = (got.pictures.iter())
        .filter(|p| p.0 >= at && f64::from(p.1) < before)
        .collect();
    assert!(wrong.is_empty(), "darker than {before}: {wrong:?}");
    if s.records {
        assert_eq!(kept.len(), 2, "a new file: {kept:?}");
        assert!(kept.iter().all(|f| f.1 > 1.0), "both play: {kept:?}");
    }
    assert!(pictures < Duration::from_secs(10), "{pictures:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_killed_nothing_on_the_screens_changes() {
    let s = show("disp-control").await;
    let all = s.v.programs().await;
    let play = s.app.state["layers"]["media"].clone();
    assert!(play.is_object(), "{}", s.app.state);
    let control = pid_of(&all, "control").unwrap();
    let before = files(&s.v).len();
    let killed = Instant::now();
    signal(control, libc::SIGKILL);
    s.v.until("control is back", 60, |p| {
        of(p, "control")["state"] == "running" && pid_of(p, "control") != Some(control)
    })
    .await;
    let back = killed.elapsed();
    let mut app = Client::connect(s.v.addr, "").await;
    let shown = app.state["layers"]["media"].clone();
    assert_eq!(shown["asset"], play["asset"], "{shown}");
    tokio::time::sleep(Duration::from_secs(4)).await;
    let now = s.v.programs().await;
    assert_eq!(pid_of(&now, "display"), pid_of(&all, "display"));
    if s.records {
        assert_eq!(recording(&s.v).await["state"], "live");
        assert_eq!(files(&s.v).len(), before, "the same file");
    }
    // It is in charge again.
    let cleared = Instant::now();
    app.ok(json!({"type": "clearAll"})).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let got = s.rx.stop().await;
    let until = |l: Vec<Instant>| {
        let l: Vec<Instant> = l.into_iter().filter(|t| *t < cleared).collect();
        Got::longest(l.iter().copied(), killed).0
    };
    let pictures = until(got.pictures.iter().map(|p| p.0).collect());
    let sound = until(got.sound.clone());
    eprintln!(
        "DISPLAY control killed: it answers again after {back:.0?}; a receiver's longest gap in \
         the pictures {pictures:.0?}, in the sound {sound:.0?}"
    );
    went_on(
        &got,
        killed - Duration::from_secs(1),
        cleared - Duration::from_millis(500),
    );
    assert!(pictures < Duration::from_millis(300), "{pictures:?}");
    assert!(sound < Duration::from_millis(300), "{sound:?}");
    assert!(got.pictures.last().unwrap().1 < 25, "cleared");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn display_and_control_killed_the_show_comes_back() {
    let s = show("disp-both").await;
    let all = s.v.programs().await;
    let (display, control) = (
        pid_of(&all, "display").unwrap(),
        pid_of(&all, "control").unwrap(),
    );
    let play = s.app.state["layers"]["media"].clone();
    assert!(play.is_object(), "{}", s.app.state);
    let killed = Instant::now();
    signal(control, libc::SIGKILL);
    signal(display, libc::SIGKILL);
    s.v.until("both are back", 60, |p| {
        ["display", "control"]
            .iter()
            .all(|r| of(p, r)["state"] == "running")
            && pid_of(p, "display") != Some(display)
    })
    .await;
    let back = killed.elapsed();
    let app = Client::connect(s.v.addr, "").await;
    assert_eq!(
        app.state["layers"]["media"]["asset"], play["asset"],
        "{}",
        app.state
    );
    if s.records {
        records_again(&s.v).await;
    }
    tokio::time::sleep(Duration::from_secs(7)).await;
    let got = s.rx.stop().await;
    let ((pictures, at), (sound, _)) = (got.pictures_gap(killed), got.sound_gap(killed));
    eprintln!(
        "DISPLAY both killed: both are back after {back:.0?}; a receiver misses pictures for \
         {pictures:.1?}, sound for {sound:.1?}"
    );
    went_on(
        &got,
        killed - Duration::from_secs(1),
        at + Duration::from_secs(2),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_show_that_kills_the_display_again_and_again_is_left_out() {
    let mut s = show("disp-loop").await;
    let began = Instant::now();
    for _ in 0..3 {
        let display = s.v.pid("display").await;
        signal(display, libc::SIGKILL);
        s.v.until("the display is back", 40, |p| {
            of(p, "display")["state"] == "running" && pid_of(p, "display") != Some(display)
        })
        .await;
    }
    eprintln!(
        "DISPLAY killed three times: back after {:.1?}",
        began.elapsed()
    );
    let end = Instant::now() + Duration::from_secs(10);
    // (That it stopped twice may have had no time to be told.)
    loop {
        s.app
            .ok(json!({"type": "clearLayer", "layer": "messages"}))
            .await;
        let told = said(&s.app, "screens-left-out");
        if told.iter().any(|t| t.contains("only their backgrounds")) {
            break;
        }
        assert!(Instant::now() < end, "{:?}", s.app.events);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // It stays up, and shows the next thing.
    let steady = s.v.pid("display").await;
    let asset = s.v.fx.asset.id.0.to_string();
    s.app
        .ok(json!({"type": "triggerMedia", "asset": asset}))
        .await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(s.v.pid("display").await, steady);
    let shows = get_json(s.v.addr, "/api/v1/state").await;
    assert_eq!(
        shows["state"]["layers"]["media"]["asset"],
        json!(s.v.fx.asset.id),
        "{shows}"
    );
    s.rx.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_display_that_hangs_is_started_again() {
    let s = show("disp-hang").await;
    let display = s.v.pid("display").await;
    let stopped = Instant::now();
    signal(display, libc::SIGSTOP);
    // The API answers meanwhile.
    let mut slowest = Duration::ZERO;
    loop {
        let t = Instant::now();
        let p = get_json(s.v.addr, PROGRAMS).await;
        slowest = slowest.max(t.elapsed());
        let p = p.as_array().unwrap();
        if of(p, "display")["state"] == "running" && pid_of(p, "display") != Some(display) {
            break;
        }
        assert!(stopped.elapsed() < Duration::from_secs(60), "it is ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let back = stopped.elapsed();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let got = s.rx.stop().await;
    let ((pictures, at), _) = (got.pictures_gap(stopped), ());
    eprintln!(
        "DISPLAY hanging: a new one runs after {back:.1?}, a receiver misses pictures for \
         {pictures:.1?}; the API's slowest answer meanwhile {slowest:.0?}"
    );
    went_on(
        &got,
        stopped - Duration::from_secs(1),
        at + Duration::from_secs(2),
    );
    assert!(slowest < Duration::from_secs(2), "{slowest:?}");
}

/// Delayed actions are control's. One whose time comes while it is away runs when it is back,
/// unless that is long ago: then it is left out, and people are told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delayed_actions_run_after_a_restart_of_control_unless_long_overdue() {
    let fx = fixture("disp-delay");
    let (plain, default) = (fx.plain_look.id.0, fx.default_look.id.0);
    let later = |name: &str, delay: f64| Macro {
        name: name.into(),
        sort_key: name.into(),
        actions: vec![SlideAction {
            delay,
            ..SlideAction::new(ActionKind::Look {
                look: Link::to(fx.plain_look.id),
            })
        }],
        ..Macro::default()
    };
    let (soon, long) = (later("Soon", 1.0), later("Long", 2.0));
    for m in [&soon, &long] {
        write_doc(&fx.dir, "portable", "macro", &m.id.0.to_string(), m);
    }
    let v = Vesper::start_in(fx, "disp-delay", &[]).await;
    let starter = v.starter.id() as i32;
    for (m, away, runs) in [(&soon, 2, true), (&long, 9, false)] {
        let mut a = Client::connect(v.addr, "").await;
        a.ok(json!({"type": "setLook", "look": default})).await;
        a.ok(json!({"type": "triggerMacro", "macro": m.id.0})).await;
        assert_eq!(a.state["activeLook"], json!(default));
        let control = v.pid("control").await;
        // (Nobody starts it again for so long.)
        signal(starter, libc::SIGSTOP);
        signal(control, libc::SIGKILL);
        tokio::time::sleep(Duration::from_secs(away)).await;
        signal(starter, libc::SIGCONT);
        v.until("control is back", 60, |p| {
            of(p, "control")["state"] == "running" && pid_of(p, "control") != Some(control)
        })
        .await;
        let mut a = Client::connect(v.addr, "").await;
        a.ok(json!({"type": "clearLayer", "layer": "messages"}))
            .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = get_json(v.addr, "/api/v1/state").await["state"]["activeLook"].clone();
        let told = (a.events.iter()).any(|e| {
            let m = e["message"].as_str().unwrap_or("");
            m.contains("delayed action was left out")
        });
        assert_eq!(
            (now, told),
            (json!(if runs { plain } else { default }), !runs)
        );
    }
}

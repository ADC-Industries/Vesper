//! Recording and streaming a Vesper screen in the switcher program
//! (`docs/SWITCHER-PROGRAM-DESIGN.md` §5.3), in the real `vesper` with Transept off: a video
//! with a tone on the screen, recorded and streamed to a local RTMP server. Then every program
//! is killed in turn, the switcher again and again, and all of it is stopped in order. The
//! times are printed (`SCREENS …`). Synthetic pictures and tones only.
//!
//! ```text
//! cargo test -p vesper-server --test server programs_screens:: -- --nocapture
//! ```
//!
//! `SCREENS_KEEP` names a folder the recordings are copied to.
#![cfg(target_os = "linux")]

use crate::audio::add_asset;
use crate::common::*;
use crate::lent_sync::{self, show_clip};
use crate::programs::*;
use crate::programs_switcher::{self as switcher, Server, free_port, worst};
use crate::transept_sound::{call, ok};
use model::MediaKind;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STATUS: &str = "/api/v1/streaming/status";
const MARK: &str = vesper_server::switcher::again::RUNNING_FILE;
/// A made-up stream key.
const KEY: &str = "made-up-key-0002";

/// Everything on.
struct OnAir {
    v: Vesper,
    app: Client,
    rtmp: Server,
    target: String,
    tag: String,
}

fn both(s: &Value) -> bool {
    s["recording"]["state"] == "live" && s["streams"][0]["state"] == "live"
}

/// `None`: this machine can't stream.
async fn on_air(tag: &str, more: &[&str]) -> Option<OnAir> {
    let fx = fixture(tag);
    show_clip(&fx.dir.join("media").join("show.mp4"), 120, true);
    let show = add_asset(&fx, "show", "mp4", MediaKind::Video);
    let more: Vec<&str> = [&["--no-media-prep"], more].concat();
    let v = Vesper::start_in(fx, tag, &more).await;
    let s = get_json(v.addr, "/api/v1/streaming").await;
    if !(s["encoders"].as_array().into_iter().flatten()).any(|e| e["codec"] == "h264") {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        return None;
    }
    let mut app = Client::connect(v.addr, "").await;
    app.ok(json!({"type": "triggerMedia", "asset": show.id.0.to_string()}))
        .await;
    let port = free_port();
    let rtmp = Server::start(
        &["-listen", "1"],
        format!("rtmp://127.0.0.1:{port}/live/{KEY}"),
    );
    // (Until FFmpeg listens: a first try that fails is only slower.)
    tokio::time::sleep(Duration::from_secs(1)).await;
    let did = async |method: &str, path: &str, body: Value| {
        let path = format!("/api/v1{path}");
        ok(&call(v.addr, method, &path, Some(body)).await, 200, &path)
    };
    // (Matroska says how long it is only once it is finished.)
    let settings = json!({"minFreeGb": 0.0, "container": "mkv", "videoMbps": 4.0});
    did("PUT", "/streaming/recording", settings).await;
    let target = json!({"name": "RTMP here", "kind": "rtmp", "videoMbps": 2.0,
        "url": format!("rtmp://127.0.0.1:{port}/live"), "key": KEY});
    let target = did("POST", "/streaming/targets", target).await["id"].clone();
    let target = target.as_str().unwrap().to_owned();
    let screen = json!({"screen": v.fx.audience.id});
    let start = format!("/streaming/targets/{target}/start");
    did("POST", &start, screen.clone()).await;
    did("POST", "/recording/start", screen).await;
    let on = OnAir {
        v,
        app,
        rtmp,
        target,
        tag: tag.to_owned(),
    };
    on.status("on air", 40, both).await;
    let end = Instant::now() + Duration::from_secs(20);
    while on.rtmp.count() < 60 {
        assert!(Instant::now() < end, "the server gets pictures");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_secs(4)).await;
    Some(on)
}

impl OnAir {
    async fn status(&self, what: &str, secs: u64, good: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let s = ask(self.v.addr, STATUS).await.unwrap_or_default();
            if good(&s) {
                return s;
            }
            assert!(Instant::now() < end, "{what}: not in {secs} s: {s}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn told_until(&mut self, key: &str, what: &str) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.app
                .ok(json!({"type": "clearLayer", "layer": "messages"}))
                .await;
            let told = (self.app.events.iter())
                .filter(|e| e["key"] == key)
                .filter_map(|e| e["message"].as_str());
            if let Some(m) = told.clone().find(|m| m.contains(what)) {
                return m.to_owned();
            }
            let told: Vec<_> = told.collect();
            assert!(Instant::now() < end, "`{what}` with {key}: {told:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Everything stopped by hand; the recordings, oldest first.
    async fn off(&self) -> Vec<PathBuf> {
        let stop = format!("/api/v1/streaming/targets/{}/stop", self.target);
        for path in ["/api/v1/recording/stop", &stop] {
            ok(&call(self.v.addr, "POST", path, None).await, 200, path);
        }
        self.files()
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut l: Vec<_> = std::fs::read_dir(self.v.fx.dir.join("recordings"))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        l.sort();
        if let Some(to) = std::env::var_os("SCREENS_KEEP") {
            std::fs::create_dir_all(&to).unwrap();
            for (i, f) in l.iter().enumerate() {
                let _ = std::fs::copy(f, Path::new(&to).join(format!("{}-{i}.mkv", self.tag)));
            }
        }
        l
    }

    fn mark(&self) -> Option<String> {
        std::fs::read_to_string(self.v.fx.dir.join(MARK)).ok()
    }
}

/// What a recording has.
struct Kept {
    secs: f64,
    /// The longest time between two pictures, and that one stood still.
    gap: f64,
    still: f64,
    /// Its silences: when, how long.
    silences: Vec<(f64, f64)>,
    /// The number of its last picture in the show, and of the first after the longest still.
    pictures: (usize, usize),
}

fn read(path: &Path) -> Kept {
    let f = lent_sync::read(path);
    let (gap, _, still) = f.gaps();
    Kept {
        secs: f.secs,
        gap,
        still,
        silences: switcher::read(path).silences,
        pictures: (f.pictures[0].1, f.pictures[f.pictures.len() - 1].1),
    }
}

/// Kills `role` (not the switcher): one file, one connection, and what they missed.
async fn killed(role: &str) -> Option<Kept> {
    let on = on_air(&format!("scr-{role}"), &[]).await?;
    if role == "desk" {
        // (It runs while Cantor is on.)
        crate::programs_desk::turned_on(&on.v).await;
    }
    let all = on.v.programs().await;
    let pid = pid_of(&all, role).unwrap();
    let at = Instant::now();
    signal(pid, libc::SIGKILL);
    on.v.until("it is back", 30, |p| {
        of(p, role)["state"] == "running" && pid_of(p, role) != Some(pid)
    })
    .await;
    let back = at.elapsed();
    tokio::time::sleep(Duration::from_secs(8)).await;
    on.status("on air all along", 10, both).await;
    let now = on.v.programs().await;
    for other in ["node", "desk", "display", "switcher", "control"] {
        if other != role {
            assert_eq!(pid_of(&now, other), pid_of(&all, other), "{other} went on");
        }
    }
    let rtmp = on.rtmp.gap(at);
    let files = on.off().await;
    assert_eq!(files.len(), 1, "one file: {files:?}");
    let f = read(&files[0]);
    eprintln!(
        "SCREENS {role} killed: back after {back:.1?}; one file of {:.1} s, its longest time \
         without a picture {:.0} ms, its picture still for {:.0} ms, silent {:?}; the stream on \
         {} connection(s), longest without a picture {:.0?}",
        f.secs,
        f.gap * 1000.0,
        f.still * 1000.0,
        f.silences,
        rtmp.1,
        rtmp.0,
    );
    assert_eq!(rtmp.1, 1, "the same connection");
    assert!(rtmp.0 < Duration::from_secs(1), "{rtmp:?}");
    assert!(f.gap < 0.1, "a picture for every tick: {}", f.gap);
    assert!(on.mark().is_none(), "nothing to go on with");
    Some(f)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_display_killed_the_same_file_goes_on_with_the_last_picture_and_silence() {
    if let Some(f) = killed("display").await {
        assert!(f.still < 10.0, "{}", f.still);
        // (The show went on by the clock meanwhile: its pictures are where they would be.)
        let shown = (f.pictures.1 - f.pictures.0) as f64 / 30.0;
        assert!((shown - f.secs).abs() < 1.0, "{shown} of {}", f.secs);
        let last = f.silences.last().expect("silence meanwhile");
        assert!(last.1 < 10.0 && last.0 + last.1 < f.secs - 0.5, "{last:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_killed_the_recording_misses_nothing() {
    if let Some(f) = killed("control").await {
        assert!(worst(&f.silences) < 0.3 && f.still < 0.5, "{}", f.still);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_and_the_desk_killed_the_recording_misses_nothing() {
    for role in ["node", "desk"] {
        if let Some(f) = killed(role).await {
            assert!(worst(&f.silences) < 0.3 && f.still < 0.5, "{}", f.still);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switcher_killed_records_and_streams_again() {
    let Some(mut on) = on_air("scr-switcher", &[]).await else {
        return;
    };
    let mark = on.mark().expect("what is on air is kept");
    assert!(!mark.contains(KEY) && !mark.contains("rtmp"), "{mark}");
    let pid = on.v.pid("switcher").await;
    let at = Instant::now();
    signal(pid, libc::SIGKILL);
    // Its status is answered all the time.
    let (mut slowest, mut away) = (Duration::ZERO, false);
    loop {
        let t = Instant::now();
        let s = get_json(on.v.addr, STATUS).await;
        slowest = slowest.max(t.elapsed());
        away |= s["recording"].is_null();
        if away && both(&s) {
            break;
        }
        assert!(at.elapsed() < Duration::from_secs(60), "again: {s}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let again = at.elapsed();
    let told = on.told_until("screensAgain", "interrupted").await;
    assert!(
        told.contains("goes on: RTMP here.") && told.contains("in a second file"),
        "{told}"
    );
    on.told_until("program-switcher", "records and streams the screens")
        .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let rtmp = on.rtmp.gap(at);
    let files = on.off().await;
    assert_eq!(files.len(), 2, "a second file: {files:?}");
    let f: Vec<Kept> = files.iter().map(|f| read(f)).collect();
    // (By the numbers of the show's pictures.)
    let missing = f[1].pictures.0.saturating_sub(f[0].pictures.1) as f64 / 30.0;
    eprintln!(
        "SCREENS switcher killed: both on again after {again:.1?}; two files of {:.1} s and \
         {:.1} s, {missing:.1} s of the show in neither; the stream on {} connections, {:.1?} \
         without a picture; the API's slowest answer {slowest:.0?}",
        f[0].secs, f[1].secs, rtmp.1, rtmp.0
    );
    assert_eq!(rtmp.1, 2, "one new connection");
    assert!(slowest < Duration::from_secs(3), "{slowest:?}");
    assert!(on.mark().is_none(), "nothing to go on with");
}

/// Three early ends in a row, and it stays off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switcher_that_ends_again_and_again_stops_recording() {
    let Some(mut on) = on_air("scr-loop", &[]).await else {
        return;
    };
    for n in 1..=4 {
        let pid = on.v.pid("switcher").await;
        signal(pid, libc::SIGKILL);
        on.v.until("it is back", 60, |p| {
            of(p, "switcher")["state"] == "running" && pid_of(p, "switcher") != Some(pid)
        })
        .await;
        if n < 4 {
            on.status("on air again", 30, both).await;
        }
    }
    let told = on.told_until("screensAgain", "in a row").await;
    eprintln!("SCREENS switcher killed 4 times: {told}");
    let s = get_json(on.v.addr, STATUS).await;
    assert_eq!(s, json!({"recording": null, "streams": []}));
    assert!(on.mark().is_none());
    // By hand it starts.
    let r = call(on.v.addr, "POST", "/api/v1/recording/start", None).await;
    ok(&r, 200, "record");
}

/// Told to stop: the file is finished, and nothing goes on at the next start; killed whole, it
/// does. In several programs and in one.
async fn stopped(tag: &str, more: &[&str]) {
    let Some(mut on) = on_air(tag, more).await else {
        return;
    };
    let starter = on.v.starter.id() as i32;
    let all = below(starter);
    signal(starter, libc::SIGKILL);
    on.v.starter.wait().unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    while all.iter().any(|p| runs(*p)) {
        assert!(Instant::now() < end, "its programs end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    on.v.start_again().await;
    on.status("on air again", 40, both).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let t = Instant::now();
    signal(on.v.starter.id() as i32, libc::SIGTERM);
    assert!(on.v.starter.wait().unwrap().success());
    eprintln!("SCREENS {tag}: on air, stopped in {:.1?}", t.elapsed());
    assert!(!on.v.log().contains("killed"), "nobody had to be killed");
    assert!(on.mark().is_none(), "no mark is left");
    let files = on.files();
    assert_eq!(files.len(), 2, "{files:?}");
    // (Its length is written at its end.)
    let last = idn_ffmpeg::media::probe(&files[1], media::machine_ffmpeg()).unwrap();
    assert!(last.duration.unwrap() > Duration::from_secs(2), "{last:?}");
    on.v.start_again().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let s = get_json(on.v.addr, STATUS).await;
    assert_eq!(s, json!({"recording": null, "streams": []}));
    assert_eq!(on.files().len(), 2, "nothing is recorded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_what_nobody_stopped_is_recorded_on() {
    stopped("scr-stops", &[]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_one_process_the_files_are_finished_too() {
    stopped("scr-one", &["--one-process"]).await;
}

/// A capture action asks the switcher; while that is away it fails and says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_and_actions_wait_for_the_switcher() {
    let Some(on) = on_air("scr-away", &[]).await else {
        return;
    };
    let pid = on.v.pid("switcher").await;
    signal(pid, libc::SIGSTOP);
    let t = Instant::now();
    // (Silent, and not yet found out: the status says so in time all the same.)
    get_json(on.v.addr, STATUS).await;
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    signal(pid, libc::SIGKILL);
    let mut refused = None;
    while refused.is_none() && t.elapsed() < Duration::from_secs(20) {
        let r = call(on.v.addr, "GET", "/api/v1/streaming", None).await;
        refused = (r.status == 503).then(|| String::from_utf8_lossy(&r.body).into_owned());
        if pid_of(&on.v.programs().await, "switcher").is_some_and(|p| p != pid) {
            break;
        }
    }
    eprintln!("SCREENS while the switcher is away: {refused:?}");
    on.status("on air again", 40, both).await;
}

/// How many files of a GPU `pid` has open.
fn gpu_files(pid: i32) -> usize {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .flatten();
    fds.filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter(|l| l.starts_with("/dev/dri") || l.to_string_lossy().contains("nvidia"))
        .count()
}

/// The switcher program with Transept off: what it costs, and that it has no GPU device.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switcher_with_transept_off_costs_little() {
    let v = Vesper::start("scr-idle").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let pid = v.pid("switcher").await;
    let of = |file: &str, what: &str| -> u64 {
        let s = std::fs::read_to_string(format!("/proc/{pid}/{file}")).unwrap();
        let l = s.lines().find(|l| l.starts_with(what)).unwrap().to_owned();
        l.split_whitespace().nth(1).unwrap().parse().unwrap()
    };
    // (This test's own process hands what it has open on to them all, the node too, which
    // opens none itself.)
    let gpu = gpu_files(pid) - gpu_files(v.pid("node").await);
    let threads = of("status", "Threads:");
    eprintln!(
        "SCREENS the switcher idle, Transept off: {threads} threads, {} MB resident, {} MB its \
         own; {gpu} GPU devices open",
        of("status", "VmRSS:") / 1024,
        of("smaps_rollup", "Private_Dirty:") / 1024,
    );
    assert_eq!(gpu, 0, "no GPU device");
}

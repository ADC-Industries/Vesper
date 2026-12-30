//! The livestream switcher's program (`docs/SWITCHER-PROGRAM-DESIGN.md`) in the real `vesper`,
//! on air: live to a local RTMP and a local SRT server, recording, a camera and a Vesper screen
//! on program, Vesper's sound in the mix, an app connected. Then the switcher and every other
//! program is killed, the switcher hangs, it ends again and again, and all of it is stopped in
//! order and otherwise. The times are printed (`SWITCHER …`). Synthetic pictures and tones only.
//!
//! ```text
//! cargo test -p vesper-server --test server programs_switcher:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::audio::{add_asset, ff};
use crate::common::*;
use crate::programs::*;
use crate::transept_cantor::sine_input;
use crate::transept_sound::{call, ok, transept_on};
use model::MediaKind;
use output::{FrameSink, IdnSenderConfig, IdnSink};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TRANSEPT: &str = "/api/v1/transept";
const STREAMS: &str = "/api/v1/transept/streams/status";
/// Where the switcher's mark is.
const MARK: &str = vesper_server::switcher::again::RUNNING_FILE;
/// The program's pictures a second.
const FPS: f64 = 30.0;

/// A camera: pictures at [`FPS`], until dropped.
pub(crate) struct Camera {
    pub(crate) port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for Camera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How bright picture `n` of [`Camera::start`] is: up and down between 40 and 200, 8 a picture.
pub(crate) fn brightness(n: u32) -> u8 {
    let at = n % 40;
    40 + 8 * at.min(40 - at) as u8
}

impl Camera {
    /// Its brightness changes with every picture ([`brightness`]).
    pub(crate) fn start(name: String) -> Camera {
        Camera::showing(name, (320, 180), |n| {
            let c = brightness(n);
            [c, c, c, 255].repeat(320 * 180)
        })
    }

    /// Picture `n` (RGBA, `size`) is `picture(n)`.
    pub(crate) fn showing(
        name: String,
        size: (u32, u32),
        mut picture: impl FnMut(u32) -> Vec<u8> + Send + 'static,
    ) -> Camera {
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut sink = IdnSink::new(IdnSenderConfig::new(name)).unwrap();
            tx.send(sink.port()).unwrap();
            let start = Instant::now();
            let mut n = 0u32;
            while !ends.load(Ordering::Relaxed) {
                let _ = sink.send(&output::Frame {
                    width: size.0,
                    height: size.1,
                    pixels: &picture(n),
                    alpha: output::AlphaMode::Opaque,
                    frame_rate: output::FrameRate::FPS30,
                    timecode: i64::from(n) * 333_333,
                });
                n += 1;
                let due = start + Duration::from_secs_f64(f64::from(n) / FPS);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        });
        Camera {
            port: rx.recv().unwrap(),
            stop,
        }
    }
}

/// A streaming server on this machine: `ffmpeg` taking what is sent to `url`, started again
/// after each end of the connection.
pub(crate) struct Server {
    stop: Arc<AtomicBool>,
    child: Arc<AtomicI32>,
    /// When each picture came, and on which connection.
    pub(crate) got: Arc<Mutex<Vec<(Instant, usize)>>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub(crate) fn start(before: &'static [&'static str], url: String) -> Server {
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(AtomicI32::new(0));
        let got = Arc::new(Mutex::new(Vec::new()));
        let (ends, pid, to) = (stop.clone(), child.clone(), got.clone());
        let thread = std::thread::spawn(move || {
            let mut connection = 0;
            while !ends.load(Ordering::SeqCst) {
                let mut c = Command::new("ffmpeg")
                    .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
                    .args(["-probesize", "200000", "-analyzeduration", "300000"])
                    .args(before)
                    .args(["-i", &url, "-map", "0:v:0", "-c", "copy"])
                    .args(["-flush_packets", "1", "-f", "framecrc", "pipe:1"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("system ffmpeg");
                pid.store(c.id() as i32, Ordering::SeqCst);
                if ends.load(Ordering::SeqCst) {
                    let _ = c.kill();
                }
                let mut any = false;
                for l in BufReader::new(c.stdout.take().unwrap())
                    .lines()
                    .map_while(Result::ok)
                    .filter(|l| !l.starts_with('#'))
                {
                    any |= !l.is_empty();
                    to.lock().unwrap().push((Instant::now(), connection));
                }
                let _ = c.wait();
                connection += usize::from(any);
                // (A port that is still taken: not all the processor's time.)
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Server {
            stop,
            child,
            got,
            thread: Some(thread),
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.got.lock().unwrap().len()
    }

    /// The longest time without a picture from shortly before `from` on, and on how many
    /// connections pictures came since.
    pub(crate) fn gap(&self, from: Instant) -> (Duration, usize) {
        let got = self.got.lock().unwrap();
        let since: Vec<_> = got.iter().filter(|g| g.0 + TICK > from).collect();
        let gap = (since.windows(2).map(|w| w[1].0 - w[0].0).max()).expect("pictures after it");
        let on: HashSet<usize> = since.iter().map(|g| g.1).collect();
        (gap, on.len())
    }
}

const TICK: Duration = Duration::from_secs(1);

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // SAFETY: a plain call; the child is this one's own and not waited for by anybody else.
        unsafe { libc::kill(self.child.load(Ordering::SeqCst), libc::SIGKILL) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What a recording shows and sounds like.
pub(crate) struct File {
    secs: f64,
    /// The longest time between two of its pictures, and when that was.
    gap: f64,
    gap_at: f64,
    /// The longest time the camera's half stood still.
    still: f64,
    /// The darkest the Vesper screen's half was.
    darkest: u8,
    /// The silences in its sound (10 ms and more), from its second second on: when, how long.
    pub(crate) silences: Vec<(f64, f64)>,
}

pub(crate) fn read(path: &Path) -> File {
    let out = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(["-v", "error"])
            .args(args)
            .output()
            .expect("system ffmpeg");
        out.stdout
    };
    let p = path.to_str().unwrap();
    let times = out(
        "ffprobe",
        &[
            "-select_streams",
            "v",
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
            p,
        ],
    );
    let mut at: Vec<f64> = (String::from_utf8_lossy(&times).lines())
        .filter_map(|l| l.trim_end_matches(',').parse().ok())
        .collect();
    at.sort_by(f64::total_cmp);
    assert!(at.len() > 1, "{p} plays");
    // Two samples a picture: the camera's half, the screen's.
    let half = out(
        "ffmpeg",
        &[
            "-i",
            p,
            "-map",
            "0:v:0",
            "-vf",
            "scale=2:1:flags=area,format=gray",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-",
        ],
    );
    let half = half.as_chunks::<2>().0;
    let (mut run, mut longest) = (0usize, 0usize);
    for w in half.windows(2) {
        run = if w[0][0].abs_diff(w[1][0]) < 2 {
            run + 1
        } else {
            0
        };
        longest = longest.max(run);
    }
    let sound = out(
        "ffmpeg",
        &[
            "-ss", "1", "-i", p, "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-",
        ],
    );
    let (mut silences, mut from) = (Vec::new(), None);
    let blocks = sound.as_chunks::<{ 4 * 480 }>().0;
    for (i, b) in blocks.iter().enumerate() {
        let loud = (b.as_chunks::<4>().0.iter()).any(|s| f32::from_le_bytes(*s).abs() > 0.02);
        match (loud, from) {
            (false, None) => from = Some(i),
            (true, Some(a)) => {
                silences.push((1.0 + a as f64 / 100.0, (i - a) as f64 / 100.0));
                from = None;
            }
            _ => {}
        }
    }
    if let Some(a) = from {
        silences.push((1.0 + a as f64 / 100.0, (blocks.len() - a) as f64 / 100.0));
    }
    // (The screen's first pictures take a moment.)
    let seen = half.iter().skip(FPS as usize);
    // (A recording's first second is its start's, not what the test does.)
    let gaps = (at.windows(2))
        .map(|w| (w[1] - w[0], w[0] - at[0]))
        .filter(|g| g.1 >= 1.0);
    let (gap, gap_at) = gaps.fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a });
    File {
        secs: at[at.len() - 1] - at[0],
        gap,
        gap_at,
        still: longest as f64 / FPS,
        darkest: seen.map(|h| h[1]).min().unwrap_or(0),
        silences,
    }
}

/// Everything on air.
struct OnAir {
    v: Vesper,
    app: Client,
    rtmp: Server,
    srt: Server,
    _camera: Camera,
    folder: PathBuf,
}

pub(crate) fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub(crate) async fn made(v: &Vesper, path: &str, body: Value) -> Value {
    let path = format!("{TRANSEPT}{path}");
    ok(&call(v.addr, "POST", &path, Some(body)).await, 201, &path)
}

pub(crate) async fn did(v: &Vesper, method: &str, path: &str, body: Value) -> Value {
    let path = format!("{TRANSEPT}{path}");
    ok(&call(v.addr, method, &path, Some(body)).await, 200, &path)
}

/// `None`: this machine can't stream.
async fn on_air(tag: &str) -> Option<OnAir> {
    let fx = fixture(tag);
    let white = fx.dir.join("media").join("white.png");
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=white:s=160x90",
        "-frames:v",
        "1",
        white.to_str().unwrap(),
    ]);
    let white = add_asset(&fx, "white", "png", MediaKind::Image);
    sine_input(&fx, "test-sine:500");
    let folder = fx.dir.join("transept-recordings");
    let v = Vesper::start_in(fx, tag, &["--no-media-prep"]).await;
    let mut app = Client::connect(v.addr, "").await;
    app.ok(json!({"type": "triggerMedia", "asset": white.id.0.to_string()}))
        .await;
    if get_json(v.addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        return None;
    }
    transept_on(v.addr).await;
    let camera = Camera::start(format!("Switcher cam {tag} {}", std::process::id()));
    let source = format!("127.0.0.1:{}", camera.port);
    let cam = made(&v, "/cameras", json!({"name": "Moving", "source": source})).await;
    let screen = json!({"kind": "screen", "screen": v.fx.audience.id});
    let screen = made(&v, "/inputs", json!({"name": "Words", "source": screen})).await;
    let layer = |source: Value, x: f64| json!({"source": source, "rect": [x, 0.0, 0.5, 1.0]});
    let scene = json!({"name": "Both", "layers": [
        layer(json!({"kind": "camera", "camera": cam["id"]}), 0.0),
        layer(json!({"kind": "input", "input": screen["id"]}), 0.5),
    ]});
    let scene = made(&v, "/scenes", scene).await;
    did(&v, "POST", "/program", json!({"scene": scene["id"]})).await;

    let (r, s) = (free_port(), free_port());
    let rtmp = Server::start(
        &["-listen", "1"],
        format!("rtmp://127.0.0.1:{r}/live/synthetic"),
    );
    let srt = Server::start(&[], format!("srt://127.0.0.1:{s}?mode=listener"));
    // (Until FFmpeg listens: a first try that fails is only slower.)
    tokio::time::sleep(Duration::from_secs(1)).await;
    let settings = json!({"folder": folder.display().to_string(), "name": "Service",
        "minFreeGb": 0.0, "quality": "low"});
    did(&v, "PUT", "/recording/settings", settings).await;
    let mut ids = Vec::new();
    for d in [
        json!({"name": "RTMP here", "url": format!("rtmp://127.0.0.1:{r}/live"), "key": "synthetic", "quality": "low"}),
        json!({"name": "SRT here", "url": format!("srt://127.0.0.1:{s}"), "quality": "low"}),
    ] {
        ids.push(made(&v, "/streams/destinations", d).await["id"].clone());
    }
    did(&v, "POST", "/streams/live", json!({"destinations": ids})).await;
    let r = call(v.addr, "POST", "/api/v1/transept/recording/start", None).await;
    ok(&r, 200, "record");
    let on = OnAir {
        v,
        app,
        rtmp,
        srt,
        _camera: camera,
        folder,
    };
    on.streams("on air", 40, |s| live(s) == 2).await;
    let end = Instant::now() + Duration::from_secs(20);
    while on.rtmp.count() < 60 || on.srt.count() < 60 {
        assert!(Instant::now() < end, "both servers get pictures");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // (The recording needs a few seconds of its own.)
    tokio::time::sleep(Duration::from_secs(4)).await;
    Some(on)
}

/// How many destinations are live.
fn live(s: &Value) -> usize {
    let l = s["streams"].as_array().into_iter().flatten();
    l.filter(|d| d["state"] == "live").count()
}

/// What it warns of, but for an encoder that can't keep up (a loaded machine).
fn alarms(s: &Value) -> Vec<&str> {
    (s["alerts"].as_array().into_iter().flatten())
        .filter_map(|a| a["text"].as_str())
        .filter(|t| !t.contains("skipping pictures"))
        .collect()
}

impl OnAir {
    async fn streams(&self, what: &str, secs: u64, good: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let s = ask(self.v.addr, STREAMS).await.unwrap_or_default();
            if good(&s) {
                return s;
            }
            assert!(Instant::now() < end, "{what}: not in {secs} s: {s}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The notices with `key` the app got until now.
    async fn told(&mut self, key: &str) -> Vec<String> {
        self.app
            .ok(json!({"type": "clearLayer", "layer": "messages"}))
            .await;
        (self.app.events.iter())
            .filter(|e| e["key"] == key)
            .map(|e| e["message"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    async fn told_until(&mut self, key: &str, what: &str) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let told = self.told(key).await;
            if let Some(m) = told.iter().find(|m| m.contains(what)) {
                return m.clone();
            }
            assert!(Instant::now() < end, "`{what}` with {key}: {told:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Everything stopped by hand; the recordings, oldest first.
    async fn off(&self) -> Vec<PathBuf> {
        did(&self.v, "POST", "/streams/stop", json!({})).await;
        let r = call(self.v.addr, "POST", "/api/v1/transept/recording/stop", None);
        ok(&r.await, 200, "stop");
        self.files()
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut l: Vec<_> = (std::fs::read_dir(&self.folder).unwrap().flatten())
            .map(|e| e.path())
            .collect();
        l.sort();
        l
    }

    fn mark(&self) -> bool {
        self.v.fx.dir.join(MARK).exists()
    }
}

pub(crate) fn worst(l: &[(f64, f64)]) -> f64 {
    l.iter().map(|s| s.1).fold(0.0, f64::max)
}

/// Kills `role` (not the switcher) while on air: the time until it is back, and the one
/// recording. The stream and the recording never stop.
async fn killed(role: &str) -> Option<(Duration, File)> {
    let mut on = on_air(&format!("sw-{role}")).await?;
    if role == "desk" {
        // (With the stream's mix from the desk.)
        let cantor = Some(json!({"enabled": true}));
        let r = call(on.v.addr, "PUT", "/api/v1/cantor", cantor).await;
        ok(&r, 200, "Cantor on");
        let up = json!({"commands": [{"cmd": "channel", "body": {"n": 31, "fader": 0.0, "mute": false}}]});
        let r = http(on.v.addr, "PATCH", "/api/v1/cantor", &[], Some(up)).await;
        ok(&r, 200, "the pair Vesper up");
        crate::transept_cantor::mix_until(on.v.addr, "mixed in Cantor", |m| {
            m["cantor"].is_object()
        })
        .await;
        tokio::time::sleep(Duration::from_secs(4)).await;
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
    // The app sees how it is, and still operates it.
    let s = on.streams("live all along", 10, |s| live(s) == 2).await;
    assert!(alarms(&s).is_empty(), "{s}");
    assert!(s["recording"].is_object(), "{s}");
    did(&on.v, "POST", "/ftb", json!({"on": false})).await;
    let now = on.v.programs().await;
    for other in ["node", "desk", "display", "switcher", "control"] {
        if other != role {
            assert_eq!(pid_of(&now, other), pid_of(&all, other), "{other} went on");
        }
    }
    let (rtmp, srt) = (on.rtmp.gap(at), on.srt.gap(at));
    let files = on.off().await;
    assert_eq!(files.len(), 1, "one file: {files:?}");
    let f = read(&files[0]);
    eprintln!(
        "SWITCHER {role} killed: back after {back:.1?}; longest without a picture: RTMP {:.0?}, \
         SRT {:.0?}, the file {:.0} ms (at {:.1} of {:.1} s); the camera still for {:.0} ms, the screen \
         at least {} bright; silent {:?}",
        rtmp.0,
        srt.0,
        f.gap * 1000.0,
        f.gap_at,
        f.secs,
        f.still * 1000.0,
        f.darkest,
        f.silences
    );
    if role != "control" {
        on.told_until(&format!("program-{role}"), "running again")
            .await;
    }
    assert_eq!((rtmp.1, srt.1), (1, 1), "the same connections");
    // (Pictures sent in bursts on a loaded machine; a new connection takes longer than this.)
    assert!(rtmp.0 < TICK && srt.0 < TICK, "{rtmp:?} {srt:?}");
    assert!(f.gap < 0.5 && f.still < 1.0, "{} {}", f.gap, f.still);
    // (The display away: viewers see what was on its screen last.)
    assert!(f.darkest > 180, "{}", f.darkest);
    Some((back, f))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn control_killed_the_stream_and_the_recording_go_on() {
    if let Some((_, f)) = killed("control").await {
        assert!(worst(&f.silences) < 0.3, "{:?}", f.silences);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_node_killed_the_stream_and_the_recording_go_on() {
    if let Some((_, f)) = killed("node").await {
        assert!(worst(&f.silences) < 0.3, "{:?}", f.silences);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_desk_killed_the_stream_and_the_recording_go_on() {
    if let Some((_, f)) = killed("desk").await {
        assert!(worst(&f.silences) < 1.5, "{:?}", f.silences);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_display_killed_the_stream_goes_on_with_its_last_picture() {
    if let Some((_, f)) = killed("display").await {
        // (Its sound is silent meanwhile, and comes back.)
        assert!(worst(&f.silences) < 10.0, "{:?}", f.silences);
        let last = f.silences.last();
        assert!(last.is_none_or(|(at, n)| at + n < f.secs - 0.5), "{last:?}");
    }
}

/// Every socket process `pid` has open.
fn sockets(pid: i32) -> HashSet<PathBuf> {
    std::fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|d| {
            d.flatten()
                .filter_map(|e| std::fs::read_link(e.path()).ok())
                .filter(|l| l.to_string_lossy().starts_with("socket:"))
                .collect()
        })
        .unwrap_or_default()
}

/// The switcher ended by `how`, on air: live and recording again by itself.
async fn ended(tag: &str, how: i32) {
    let Some(mut on) = on_air(tag).await else {
        return;
    };
    assert!(on.mark(), "what is on air is kept");
    let all = on.v.programs().await;
    let pid = pid_of(&all, "switcher").unwrap();
    let helpers = below(pid);
    // What it started has none of its connections.
    let own = sockets(pid);
    for h in &helpers {
        let both: Vec<_> = sockets(*h).intersection(&own).cloned().collect();
        assert!(both.is_empty(), "{h} inherited {both:?}");
    }
    let at = Instant::now();
    signal(pid, how);
    // The API answers all the time.
    let (mut slowest, mut asked) = (Duration::ZERO, 0);
    let (mut back, mut away) = (None, false);
    let again = loop {
        let t = Instant::now();
        let s = get_json(on.v.addr, STREAMS).await;
        let t2 = Instant::now();
        let st = get_json(on.v.addr, TRANSEPT).await;
        slowest = slowest.max(t2 - t).max(t2.elapsed());
        asked += 2;
        assert!(alarms(&s).is_empty(), "no alarm: {s}");
        away |= st["problem"].is_string();
        let p = on.v.programs().await;
        let new = of(&p, "switcher")["state"] == "running" && pid_of(&p, "switcher") != Some(pid);
        if new && back.is_none() {
            back = Some(at.elapsed());
        }
        if new && live(&s) == 2 && s["recording"].is_object() {
            break at.elapsed();
        }
        assert!(at.elapsed() < Duration::from_secs(90), "on air again: {s}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(away, "the apps are told that it is away");
    let told = on.told_until("transeptAgain", "runs again").await;
    assert!(
        told.contains("goes on: RTMP here, SRT here") && told.contains("in a second file"),
        "{told}"
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    let now = on.v.programs().await;
    for other in ["node", "desk", "display", "control"] {
        assert_eq!(pid_of(&now, other), pid_of(&all, other), "{other} went on");
    }
    let left: Vec<_> = helpers.iter().filter(|p| runs(**p)).collect();
    assert!(left.is_empty(), "left behind: {left:?}");
    let (rtmp, srt) = (on.rtmp.gap(at), on.srt.gap(at));
    let files = on.off().await;
    assert_eq!(files.len(), 2, "a second file: {files:?}");
    let f: Vec<File> = files.iter().map(|f| read(f)).collect();
    eprintln!(
        "SWITCHER {tag}: a new one runs after {:.1?}, all on air after {again:.1?}; without a \
         picture: RTMP {:.2?}, SRT {:.2?}; {} helpers ended; files of {:.1} s and {:.1} s, still \
         for {:.0} ms and {:.0} ms, silent {:?} and {:?}; the API's slowest answer {slowest:.0?} \
         of {asked}",
        back.unwrap(),
        rtmp.0,
        srt.0,
        helpers.len(),
        f[0].secs,
        f[1].secs,
        f[0].still * 1000.0,
        f[1].still * 1000.0,
        f[0].silences,
        f[1].silences,
    );
    assert_eq!((rtmp.1, srt.1), (2, 2), "one new connection each");
    assert!(slowest < Duration::from_secs(3), "{slowest:?}");
    assert!(f.iter().all(|f| f.secs > 3.0), "both play");
    // Stopped by hand: nothing to go on with.
    assert!(!on.mark(), "no mark is left");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switcher_killed_goes_live_and_records_again() {
    ended("sw-killed", libc::SIGKILL).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switcher_that_hangs_is_started_again() {
    ended("sw-hangs", libc::SIGSTOP).await;
}

/// Killed while control hangs too, it starts from what it kept of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_switcher_killed_goes_live_again_without_control() {
    let Some(mut on) = on_air("sw-alone").await else {
        return;
    };
    let all = on.v.programs().await;
    let (control, switcher) = (pid_of(&all, "control"), pid_of(&all, "switcher"));
    signal(control.unwrap(), libc::SIGSTOP);
    let at = Instant::now();
    signal(switcher.unwrap(), libc::SIGKILL);
    while on.rtmp.gap(at).1 < 2 || on.srt.gap(at).1 < 2 {
        assert!(at.elapsed() < Duration::from_secs(40), "both servers again");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let files = on.files().len();
    eprintln!(
        "SWITCHER killed without control: without a picture: RTMP {:.2?}, SRT {:.2?}",
        on.rtmp.gap(at).0,
        on.srt.gap(at).0
    );
    assert_eq!(files, 2, "it records again");
    signal(control.unwrap(), libc::SIGCONT);
    on.streams("control sees it", 30, |s| live(s) == 2).await;
    on.told_until("transeptAgain", "runs again").await;
}

/// Told to stop while on air, it isn't on air at the next start; with its starter gone it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_what_nobody_stopped_goes_on() {
    let Some(mut on) = on_air("sw-stops").await else {
        return;
    };
    // The starter is killed: the server ends, and is started again (by the service).
    let starter = on.v.starter.id() as i32;
    let all = below(starter);
    signal(starter, libc::SIGKILL);
    on.v.starter.wait().unwrap();
    let end = Instant::now() + Duration::from_secs(15);
    while all.iter().any(|p| runs(*p)) {
        assert!(Instant::now() < end, "its programs end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(on.mark(), "kept");
    let t = Instant::now();
    on.v.start_again().await;
    on.streams("on air again", 40, |s| {
        live(s) == 2 && s["recording"].is_object()
    })
    .await;
    eprintln!(
        "SWITCHER the whole server started again: on air after {:.1?}",
        t.elapsed()
    );
    // Stopped in order.
    let starter = on.v.starter.id() as i32;
    signal(starter, libc::SIGTERM);
    let t = Instant::now();
    assert!(on.v.starter.wait().unwrap().success());
    eprintln!("SWITCHER on air, stopped in {:.1?}", t.elapsed());
    assert!(!on.v.log().contains("killed"), "nobody had to be killed");
    assert!(!on.mark(), "no mark is left");
    let files = on.files();
    assert_eq!(files.len(), 2, "{files:?}");
    for f in &files {
        assert!(read(f).secs > 0.5, "{} plays", f.display());
    }
    on.v.start_again().await;
    let running = |s: &Value| s["running"] == true;
    let end = Instant::now() + Duration::from_secs(30);
    while !ask(on.v.addr, TRANSEPT).await.is_some_and(|s| running(&s)) {
        assert!(Instant::now() < end, "the engine runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    let s = get_json(on.v.addr, STREAMS).await;
    assert_eq!((&s["streams"], &s["busy"]), (&json!([]), &json!(false)));
    assert_eq!(on.files().len(), 2, "nothing is recorded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_switcher_that_ends_again_and_again_starts_without_streams() {
    let Some(mut on) = on_air("sw-loop").await else {
        return;
    };
    let mut kills = 0;
    loop {
        let pid = on.v.pid("switcher").await;
        signal(pid, libc::SIGKILL);
        kills += 1;
        on.v.until("it is back", 60, |p| {
            of(p, "switcher")["state"] == "running" && pid_of(p, "switcher") != Some(pid)
        })
        .await;
        let end = Instant::now() + Duration::from_secs(30);
        let s = loop {
            let given_up = (on.told("transeptAgain").await.iter()).any(|m| m.contains("in a row"));
            let s = ask(on.v.addr, STREAMS).await.unwrap_or_default();
            if given_up || (live(&s) >= 1 && s["recording"].is_object()) {
                break (given_up, s);
            }
            assert!(Instant::now() < end, "on air, or given up: {s}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        if s.0 {
            break;
        }
        assert!(kills < 6, "it goes on and on");
    }
    eprintln!("SWITCHER ended {kills} times in a row: no streams any more");
    assert_eq!(kills, 4, "the first, then three early ones");
    let end = Instant::now() + Duration::from_secs(20);
    while get_json(on.v.addr, TRANSEPT).await["running"] != true {
        assert!(Instant::now() < end, "the engine runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let s = get_json(on.v.addr, STREAMS).await;
    assert_eq!((&s["streams"], &s["busy"]), (&json!([]), &json!(false)));
}

//! Pictures and sound together where another program takes what the display lends
//! (`vesper_display::lent`). A synthetic show, a flash and a beep at the same moment every 2 s
//! and the picture's number in the picture, is recorded two ways at once from the real
//! programs of the server, both in the switcher program:
//!
//! - **screen**: the recording of the screen (`vesper_switcher::gateways`);
//! - **transept**: Transept's recording of its program, the screen on it full size.
//!
//! The long measurement (E3 of `docs/SWITCHER-PROGRAM-DESIGN.md`) is ignored by default
//! (minutes long); its numbers are printed (`E3 …`):
//!
//! ```text
//! E3_SECS=300 cargo test -p vesper-server --test server lent_sync::e3 -- --ignored --nocapture
//! ```
//!
//! `E3_AUDIO` names a sound card (default: none, the null output), `E3_GPU` draws on the GPU
//! (default: in software), `E3_FPS` is the program's rate (default 30), `E3_KEEP` names a folder
//! the recordings are copied to.
#![cfg(target_os = "linux")]

use crate::audio::add_asset;
use crate::common::*;
use crate::programs::{ask, signal};
use crate::transept_sound::{call, ok, transept_on};
use idn_ffmpeg::gateway::{Container, Destination, Gateway, StreamSettings};
use idn_open_protocol::api::TappedFrame;
use idn_open_protocol::codec::Codec;
use idn_open_protocol::shq::{Fourcc, Plane};
use model::MediaKind;
use protocol::{ProgramRole as Role, ProgramState, ProgramStatus};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use vesper_programs::talk::{Entry, FromProgram, Hello, Key, SocketFolder, ToProgram};

/// The show's pictures a second (the screen's and every recording's too).
const FPS: usize = 30;
/// A flash and a beep every so many pictures, [`LONG`] pictures long.
const EVERY: usize = 60;
const LONG: usize = 3;
const RATE: usize = 48_000;
/// 100 ns units a second (timecodes).
const TC: f64 = 1e7;

/// The show: the upper half white during a flash; below, 16 cells with the picture's number in
/// binary. The first flash is at 2 s.
/// `tone`: it sounds all the time.
pub(crate) fn show_clip(path: &Path, secs: usize, tone: bool) {
    const W: usize = 320;
    const H: usize = 180;
    let wav = path.with_extension("wav");
    let n = secs * RATE;
    let mut b = Vec::with_capacity(44 + n * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n as u32 * 2).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend_from_slice(&(RATE as u32).to_le_bytes());
    b.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    b.extend_from_slice(b"\x02\0\x10\0data");
    b.extend_from_slice(&(n as u32 * 2).to_le_bytes());
    for i in 0..n {
        let at = i * FPS / RATE;
        let on = at >= EVERY && at % EVERY < LONG;
        // (From the first sample on at its peak: an onset to the sample.)
        let v = (i as f64 / RATE as f64 * 1000.0 * std::f64::consts::TAU).cos() * 0.5;
        let v = if on || tone { (v * 32767.0) as i16 } else { 0 };
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(&wav, b).unwrap();
    let mut c = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-s", "320x180"])
        .args(["-r", &FPS.to_string(), "-i", "-", "-i"])
        .arg(&wav)
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "18"])
        .args(["-pix_fmt", "yuv420p", "-g", "30", "-c:a", "aac"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("system ffmpeg");
    let mut to = std::io::BufWriter::new(c.stdin.take().unwrap());
    let mut px = vec![0u8; W * H];
    for i in 0..secs * FPS {
        let flash = i >= EVERY && i % EVERY < LONG;
        px[..W * H / 2].fill(if flash { 235 } else { 16 });
        for row in px[W * H / 2..].as_chunks_mut::<W>().0 {
            for (x, p) in row.iter_mut().enumerate() {
                *p = if i >> (x / (W / 16)) & 1 == 1 {
                    235
                } else {
                    16
                };
            }
        }
        to.write_all(&px).unwrap();
    }
    drop(to);
    assert!(c.wait().unwrap().success());
    let _ = std::fs::remove_file(wav);
}

/// What a recording has: for each picture its time in the file, its number (`None`: not the
/// show's) and whether it flashes; and when each beep begins.
pub(crate) struct File {
    pub(crate) pictures: Vec<(f64, usize, bool)>,
    beeps: Vec<f64>,
    /// How long it plays.
    pub(crate) secs: f64,
}

pub(crate) fn read(path: &Path) -> File {
    let p = path.to_str().unwrap();
    let run = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(["-v", "error"])
            .args(args)
            .output()
            .expect("system ffmpeg");
        out.stdout
    };
    let times = run(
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
    let small = run(
        "ffmpeg",
        &[
            "-i",
            p,
            "-map",
            "0:v:0",
            "-vf",
            "scale=32:6:flags=area,format=gray",
            "-fps_mode",
            "passthrough",
            "-f",
            "rawvideo",
            "-",
        ],
    );
    let small = small.as_chunks::<{ 32 * 6 }>().0;
    assert!(
        at.len().abs_diff(small.len()) < 3,
        "{p}: {} times, {} pictures",
        at.len(),
        small.len()
    );
    let pictures = at.iter().zip(small).map(|(t, s)| {
        let cell = |i: usize| usize::from(s[32 * 4 + i * 2]) + usize::from(s[32 * 4 + i * 2 + 1]);
        let n = (0..16).fold(0, |n, i| n | usize::from(cell(i) > 256) << i);
        (*t, n, s[32 + 16] > 128)
    });
    let mut pictures: Vec<_> = pictures.collect();
    // (The number begins again after 36 minutes: counted on.)
    let (mut turns, mut last) = (0, 0);
    for p in &mut pictures {
        if p.1 + (1 << 15) < last {
            turns += 1 << 16;
        }
        last = p.1;
        p.1 += turns;
    }
    // (By its time stamps, from the file's zero on: a hole is silence.)
    let sound = run(
        "ffmpeg",
        &[
            "-copyts",
            "-i",
            p,
            "-map",
            "0:a:0",
            "-ac",
            "1",
            "-af",
            "aresample=48000:async=1:first_pts=0",
            "-f",
            "f32le",
            "-",
        ],
    );
    let (mut beeps, mut quiet) = (Vec::new(), RATE);
    for (i, s) in sound.as_chunks::<4>().0.iter().enumerate() {
        if f32::from_le_bytes(*s).abs() > 0.1 {
            if quiet > RATE / 2 {
                beeps.push(i as f64 / RATE as f64);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    let secs = at.last().unwrap_or(&0.0) - at.first().unwrap_or(&0.0);
    File {
        pictures,
        beeps,
        secs,
    }
}

/// How a recording's sound is to its pictures.
struct Sync {
    /// Per flash: its number in the show, its time in the file, and how much later (s) the beep
    /// is there than the flash.
    offsets: Vec<(usize, f64, f64)>,
}

impl File {
    fn sync(&self) -> Sync {
        let mut offsets = Vec::new();
        let mut last = None;
        for (t, n, flash) in &self.pictures {
            let k = n / EVERY;
            if !flash || n % EVERY >= LONG || last == Some(k) {
                continue;
            }
            last = Some(k);
            // (When its first picture was due: that one may be missing.)
            let t = t - (n % EVERY) as f64 / FPS as f64;
            let near = (self.beeps.iter()).min_by(|a, b| (*a - t).abs().total_cmp(&(*b - t).abs()));
            if let Some(b) = near.filter(|b| (*b - t).abs() < 0.7) {
                offsets.push((k, t, b - t));
            }
        }
        Sync { offsets }
    }

    /// The longest time between two pictures; pictures of the show left out; the longest time
    /// one stood still. From its second second on.
    pub(crate) fn gaps(&self) -> (f64, usize, f64) {
        let l: Vec<_> = self.pictures.iter().skip(FPS).collect();
        let (mut gap, mut missed, mut still, mut since) = (0f64, 0, 0f64, l[0].0);
        for w in l.windows(2) {
            gap = gap.max(w[1].0 - w[0].0);
            missed += w[1].1.saturating_sub(w[0].1 + 1);
            if w[0].1 != w[1].1 {
                since = w[1].0;
            }
            still = still.max(w[1].0 - since);
        }
        (gap, missed, still)
    }
}

impl Sync {
    fn between(&self, from: usize, to: usize) -> Sync {
        let within = |o: &&(usize, f64, f64)| (from..to).contains(&o.0);
        Sync {
            offsets: self.offsets.iter().filter(within).copied().collect(),
        }
    }

    /// Lowest, median and highest offset, ms.
    fn spread(&self) -> (f64, f64, f64) {
        let mut l: Vec<f64> = self.offsets.iter().map(|o| o.2 * 1000.0).collect();
        l.sort_by(f64::total_cmp);
        if l.is_empty() {
            return (f64::NAN, f64::NAN, f64::NAN);
        }
        (l[0], l[l.len() / 2], l[l.len() - 1])
    }

    /// How the offset moves, ms a minute (least squares).
    fn drift(&self) -> f64 {
        let n = self.offsets.len() as f64;
        let mean = |f: fn(&(usize, f64, f64)) -> f64| self.offsets.iter().map(f).sum::<f64>() / n;
        let (t, o) = (mean(|o| o.1), mean(|o| o.2));
        let up: f64 = self.offsets.iter().map(|x| (x.1 - t) * (x.2 - o)).sum();
        let down: f64 = self.offsets.iter().map(|x| (x.1 - t).powi(2)).sum();
        up / down * 60_000.0
    }

    fn say(&self, what: &str) {
        let (lo, mid, hi) = self.spread();
        eprintln!(
            "E3 {what}: {} flashes, sound after picture by {mid:.1} ms ({lo:.1} to {hi:.1}), \
             drift {:.2} ms a minute",
            self.offsets.len(),
            self.drift()
        );
    }
}

/// The server's programs, started by this test in the starter's place: what the starter gives
/// each comes from here.
struct Programs {
    addr: SocketAddr,
    fx: Fixture,
    args: Vec<String>,
    log: PathBuf,
    key: Key,
    folder: SocketFolder,
    epoch: u64,
    entries: Arc<Mutex<Vec<Entry>>>,
    to: Arc<Mutex<Vec<(Role, ChildStdin)>>>,
    running: Vec<(Role, Child)>,
}

const ROLES: [Role; 5] = [
    Role::Node,
    Role::Desk,
    Role::Display,
    Role::Switcher,
    Role::Control,
];

impl Drop for Programs {
    fn drop(&mut self) {
        for (_, c) in &mut self.running {
            let _ = c.kill();
            let _ = c.wait();
        }
        if std::thread::panicking() {
            let log = std::fs::read_to_string(&self.log).unwrap_or_default();
            eprintln!("--- the log ---\n{log}");
        }
        let _ = std::fs::remove_dir_all(&self.fx.dir);
    }
}

/// Tells every program how all are.
fn tell(to: &Mutex<Vec<(Role, ChildStdin)>>, entries: &Mutex<Vec<Entry>>) {
    let now = entries.lock().unwrap().clone();
    let line = serde_json::to_string(&ToProgram::Programs(now)).unwrap() + "\n";
    for (_, to) in to.lock().unwrap().iter_mut() {
        let _ = to.write_all(line.as_bytes());
    }
}

impl Programs {
    async fn start(fx: Fixture, tag: &str, card: &str) -> Programs {
        let node = fx.dir.join(vesper_idn_host::STATE_DIR);
        std::fs::create_dir_all(&node).unwrap();
        std::fs::write(node.join("node.toml"), "auto_site = false\n").unwrap();
        let endpoint = std::env::temp_dir().join(format!("vesper-{tag}-{}", std::process::id()));
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        let text = |p: &Path| p.to_str().unwrap().to_owned();
        let mut args = vec!["--data".into(), text(&fx.dir)];
        args.extend(["--listen".into(), addr.to_string()]);
        args.extend(["--audio-device".into(), card.into()]);
        args.extend(["--idn-node-endpoint".into(), text(&endpoint)]);
        args.extend(
            [
                "--no-mdns",
                "--no-displays",
                "--no-site-manager",
                "--no-media-prep",
            ]
            .map(str::to_owned),
        );
        if std::env::var_os("E3_GPU").is_none() {
            args.extend(["--software", "--software-decode"].map(str::to_owned));
        }
        let mut p = Programs {
            addr,
            log: fx.dir.join("vesper.log"),
            fx,
            args,
            key: Key::random(),
            folder: SocketFolder::make().unwrap(),
            epoch: vesper_clock::now_ns(),
            entries: Arc::default(),
            to: Arc::default(),
            running: Vec::new(),
        };
        for role in ROLES {
            p.spawn(role);
        }
        let end = Instant::now() + Duration::from_secs(60);
        while !p.all_ready() || ask(addr, "/api/v1/server").await.is_none() {
            assert!(Instant::now() < end, "every program runs");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        p
    }

    fn all_ready(&self) -> bool {
        let e = self.entries.lock().unwrap();
        e.len() == ROLES.len() && e.iter().all(|e| e.address.is_some())
    }

    fn spawn(&mut self, role: Role) {
        let log = std::fs::File::options()
            .create(true)
            .append(true)
            .open(&self.log)
            .unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_vesper"))
            .args(&self.args)
            .args([vesper_programs::ROLE_FLAG, role.as_str()])
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("IDN_NODE", self.args[7].clone())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .expect("vesper starts");
        let hello = ToProgram::Hello(Hello {
            key: self.key.clone(),
            place: self.folder.place(role.as_str()),
            version: vesper_server::VERSION.into(),
            epoch: self.epoch,
            folder: self.folder.path().to_owned(),
        });
        let mut stdin = c.stdin.take().unwrap();
        writeln!(stdin, "{}", serde_json::to_string(&hello).unwrap()).unwrap();
        let entry = Entry {
            status: ProgramStatus {
                role,
                state: ProgramState::Starting,
                since: chrono::Utc::now().to_rfc3339(),
                pid: Some(c.id()),
                restarts: 0,
                ended: None,
                crashes: Vec::new(),
                starts_again_at: None,
                text: None,
            },
            address: None,
        };
        {
            let mut e = self.entries.lock().unwrap();
            e.retain(|e| e.status.role != role);
            e.push(entry);
            let mut to = self.to.lock().unwrap();
            to.retain(|t| t.0 != role);
            to.push((role, stdin));
        }
        tell(&self.to, &self.entries);
        let (entries, to) = (self.entries.clone(), self.to.clone());
        let out = BufReader::new(c.stdout.take().unwrap());
        std::thread::spawn(move || {
            for l in out.lines().map_while(Result::ok) {
                let Some(FromProgram::Ready { address }) = FromProgram::read(&l) else {
                    continue;
                };
                for e in entries.lock().unwrap().iter_mut() {
                    if e.status.role == role {
                        e.address = address.clone();
                        e.status.state = ProgramState::Running;
                    }
                }
                tell(&to, &entries);
            }
        });
        self.running.push((role, c));
    }

    /// Kills `role` (`kill -9`) and starts it again at once, as the starter does.
    fn kill(&mut self, role: Role) {
        let i = self.running.iter().position(|r| r.0 == role).unwrap();
        let (_, mut c) = self.running.remove(i);
        signal(c.id() as i32, libc::SIGKILL);
        let _ = c.wait();
        self.spawn(role);
    }
}

/// The show on the audience screen, the screen on Transept's program, everything recorded for
/// `secs`; then, with `kill`, the display killed and `kill` seconds more. `None`: no H.264
/// encoder here.
async fn record(tag: &str, card: &str, secs: u64, kill: Option<u64>) -> Option<Recorded> {
    let fx = fixture(tag);
    show_clip(
        &fx.dir.join("media").join("show.mp4"),
        (secs + kill.unwrap_or(0)) as usize + 40,
        false,
    );
    let show = add_asset(&fx, "show", "mp4", MediaKind::Video);
    let mut p = Programs::start(fx, tag, card).await;
    if get_json(p.addr, "/api/v1/transept/streams").await["encoder"]["codec"] != "h264" {
        eprintln!("SKIPPED: no H.264 encoder on this machine");
        return None;
    }
    let addr = p.addr;
    transept_on(addr).await;
    if let Ok(fps) = std::env::var("E3_FPS") {
        let format = json!({"format": {"resolution": "1920x1080", "fps": fps}});
        let path = "/api/v1/transept/format";
        ok(&call(addr, "PUT", path, Some(format)).await, 200, path);
    }
    let made = async |path: &str, body: Value| {
        let path = format!("/api/v1/transept{path}");
        ok(&call(addr, "POST", &path, Some(body)).await, 201, &path)
    };
    let source = json!({"kind": "screen", "screen": p.fx.audience.id});
    let input = made("/inputs", json!({"name": "Screen", "source": source})).await;
    let layer =
        json!({"source": {"kind": "input", "input": input["id"]}, "rect": [0.0, 0.0, 1.0, 1.0]});
    let scene = made("/scenes", json!({"name": "Full", "layers": [layer]})).await;
    let did = async |method: &str, path: &str, body: Value| {
        let path = format!("/api/v1{path}");
        ok(&call(addr, method, &path, Some(body)).await, 200, &path)
    };
    did("POST", "/transept/program", json!({"scene": scene["id"]})).await;
    let folder = p.fx.dir.join("transept-recordings");
    let settings = json!({"folder": folder.display().to_string(), "name": "Program",
        "minFreeGb": 0.0, "quality": "low"});
    did("PUT", "/transept/recording/settings", settings).await;
    let mut app = Client::connect(addr, "").await;
    app.ok(json!({"type": "triggerMedia", "asset": show.id.0.to_string()}))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    if !card.is_empty() {
        let s = get_json(addr, "/api/v1/audio-devices").await;
        eprintln!("E3 the sound cards: {s}");
    }
    let settings = json!({"minFreeGb": 0.0});
    did("PUT", "/streaming/recording", settings).await;
    let screen = json!({"screen": p.fx.audience.id});
    did("POST", "/recording/start", screen).await;
    did("POST", "/transept/recording/start", json!({})).await;
    tokio::time::sleep(Duration::from_secs(secs)).await;
    if let Some(more) = kill {
        p.kill(Role::Display);
        eprintln!("E3 the display was killed");
        tokio::time::sleep(Duration::from_secs(more)).await;
    }
    did("POST", "/recording/stop", json!({})).await;
    did("POST", "/transept/recording/stop", json!({})).await;
    drop(app);
    let files = |dir: &Path| {
        let mut l: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        l.sort();
        l
    };
    let r = Recorded {
        screen: files(&p.fx.dir.join("recordings")),
        transept: files(&folder),
        _p: p,
    };
    for (what, l) in r.all() {
        for (i, f) in l.iter().enumerate() {
            if let Some(d) = std::env::var_os("E3_KEEP") {
                std::fs::create_dir_all(&d).unwrap();
                let to = Path::new(&d).join(format!("{tag}-{what}-{i}.mp4"));
                std::fs::copy(f, to).unwrap();
            }
        }
    }
    if let Some(d) = std::env::var_os("E3_KEEP") {
        std::fs::copy(&r._p.log, Path::new(&d).join(format!("{tag}.log"))).unwrap();
    }
    Some(r)
}

struct Recorded {
    screen: Vec<PathBuf>,
    transept: Vec<PathBuf>,
    _p: Programs,
}

impl Recorded {
    fn all(&self) -> [(&'static str, &Vec<PathBuf>); 2] {
        [("screen", &self.screen), ("transept", &self.transept)]
    }
}

/// How the sound reaches a gateway, everything's time stamps being right.
#[derive(Clone, Copy, Debug, Default)]
struct Given {
    /// The sound begins so many ms after the first picture (negative: before it).
    first: i64,
    /// A block is given so many ms after the picture of its time.
    late: i64,
    /// So many ms of it are left out at 5 s.
    hole: i64,
}

/// What the gateway and this file's reading add of their own: perfect pictures and sound (10 ms
/// blocks) given to a gateway, and the file read back.
fn alone(dir: &Path, i: usize, way: Given) {
    let file = dir.join(format!("alone{i}.mp4"));
    let (ff, _) = media::sending::encoder_for(Codec::H264).expect("an H.264 encoder");
    let gw = Arc::new(Gateway::new(ff));
    gw.set_rate(RATE as u32);
    gw.add_with(
        Destination::File(file.clone(), Container::Mp4),
        StreamSettings::default(),
        false,
    )
    .unwrap();
    let (w, h) = (640, 360);
    let unix = UNIX_EPOCH.elapsed().unwrap().as_nanos() as i64 / 100;
    let ms = RATE as i64 / 1000;
    let sound = |from: i64| -> Vec<f32> {
        (from..from + 480)
            .map(|j| {
                let frame = j.max(0) as usize * FPS / RATE;
                let v = (j as f64 / RATE as f64 * 1000.0 * std::f64::consts::TAU).cos() * 0.5;
                let on = frame >= EVERY && frame % EVERY < LONG;
                if on { v as f32 } else { 0.0 }
            })
            .collect()
    };
    let start = Instant::now() + Duration::from_millis(200);
    let mut next = way.first * ms;
    let mut hole = way.hole * ms;
    let mut i = 0;
    while i < 40 * FPS {
        // The next picture or block, whichever is due first.
        let picture = i as f64 / FPS as f64;
        let block = (next + 480 + way.late * ms) as f64 / RATE as f64;
        let due = start + Duration::from_secs_f64(picture.min(block).max(-0.19) + 0.19);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        if block < picture {
            let at = (next as f64 / RATE as f64 * TC).round() as i64;
            let s = sound(next);
            gw.send(&TappedFrame::sound(
                vec![s.clone(), s],
                RATE as u32,
                (FPS as u32, 1),
                at,
                unix + at,
            ));
            next += 480;
            if next >= 5 * RATE as i64 {
                next += std::mem::take(&mut hole);
            }
            continue;
        }
        let flash = i >= EVERY && i % EVERY < LONG;
        let mut y = vec![if flash { 235 } else { 16 }; w * h / 2];
        for _ in 0..h / 2 {
            y.extend((0..w).map(|x| if i >> (x / 40) & 1 == 1 { 235 } else { 16 }));
        }
        let plane = |width, data| Plane {
            width,
            height: h,
            data,
        };
        let c = || plane(w / 2, vec![128; w / 2 * h]);
        let at = (picture * TC) as i64;
        gw.send(&TappedFrame::picture(
            Fourcc::Shq2,
            w,
            h,
            Arc::new(vec![plane(w, y), c(), c()]),
            (FPS as u32, 1),
            at,
            unix + at,
        ));
        i += 1;
    }
    let left = gw.status()[0].sound_move_us;
    gw.close(Duration::from_secs(10));
    let each: Vec<String> = (read(&file).sync().offsets.iter())
        .map(|o| format!("{:.0}", o.2 * 1000.0))
        .collect();
    eprintln!(
        "E3 {way:?}: each flash (ms) {}; still to move {left} us",
        each.join(" ")
    );
}

#[test]
#[ignore = "an experiment"]
fn e3_the_gateway_alone() {
    let dir = tempfile::tempdir().unwrap();
    let way = |first, late, hole| Given { first, late, hole };
    let ways = [
        way(0, 0, 0),
        way(40, 0, 0),
        way(-10, 0, 0),
        way(-33, 0, 0),
        way(-70, 0, 0),
        way(0, 34, 0),
        way(-33, 34, 0),
        way(-70, 100, 0),
        way(0, 100, 0),
        way(0, 0, 4),
        way(0, 0, 8),
        way(0, 0, 16),
        way(0, 0, 40),
    ];
    for some in ways.chunks(5).enumerate() {
        std::thread::scope(|s| {
            for (i, w) in some.1.iter().enumerate() {
                let dir = dir.path();
                s.spawn(move || alone(dir, some.0 * 5 + i, *w));
            }
        });
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "an experiment, minutes long"]
async fn e3_the_recordings_of_a_screen_over_a_crash_of_the_display() {
    let secs = std::env::var("E3_SECS").map_or(300, |s| s.parse().unwrap());
    let card = std::env::var("E3_AUDIO").unwrap_or_default();
    let Some(r) = record("e3", &card, secs, Some(40)).await else {
        return;
    };
    for (what, files) in r.all() {
        for (i, f) in files.iter().enumerate() {
            let f = read(f);
            let s = f.sync();
            let (gap, missed, still) = f.gaps();
            let each: Vec<String> = (s.offsets.iter())
                .map(|o| format!("{:.0}", o.2 * 1000.0))
                .collect();
            eprintln!(
                "E3 {what}, file {}, each flash (ms): {}",
                i + 1,
                each.join(" ")
            );
            eprintln!(
                "E3 {what}, file {}: {:.1} s; longest between pictures {gap:.3} s, longest still \
                 {still:.3} s, {missed} of the show's pictures not in it",
                i + 1,
                f.secs
            );
            // The kill: where the show's pictures jump furthest.
            let jump = (f.pictures.windows(2).skip(FPS))
                .max_by_key(|w| w[1].1.saturating_sub(w[0].1))
                .filter(|w| w[1].1 > w[0].1 + 5);
            let all = usize::MAX;
            match jump {
                Some(w) => {
                    let k = w[1].1 / EVERY + 1;
                    s.between(0, w[0].1 / EVERY)
                        .say(&format!("{what}, before the kill"));
                    s.between(k, all).say(&format!("{what}, after the kill"));
                    let near: Vec<String> = (s.between(k, k + 5).offsets.iter())
                        .map(|o| format!("{:.1}", o.2 * 1000.0))
                        .collect();
                    eprintln!(
                        "E3 {what}: pictures {} to {} missing at the kill; the next flashes: {} ms",
                        w[0].1,
                        w[1].1,
                        near.join(", ")
                    );
                }
                None => s.say(what),
            }
            for b in 0..=(f.secs as usize / 60) {
                let l = s.offsets.iter().filter(|o| o.1 as usize / 60 == b);
                let part = Sync {
                    offsets: l.copied().collect(),
                };
                let (lo, mid, hi) = part.spread();
                eprintln!(
                    "E3 {what}, minute {}: {mid:.1} ms ({lo:.1} to {hi:.1})",
                    b + 1
                );
            }
        }
    }
}

/// The recordings of a Vesper screen with Vesper's sound: a beep belongs to its flash.
/// (Transept's sound was 40 to 50 ms late, by however much happened to be queued.)
///
/// Late by 33 ms at most: the screen shows the clip's nearest picture and the program the
/// screen's, each up to half a frame off. Early by more: where the engine's frame clock goes over
/// to the site's clock, a few seconds after the programs start, up to a frame of sound is missing, and the gateway
/// makes up for it by 1 ms a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_recordings_of_a_screen_have_their_sound_in_time() {
    let Some(r) = record("lent-sync", "", 20, None).await else {
        return;
    };
    // The screen's own recording has every picture of the screen, at its time: what is off is
    // the show's own.
    let f = read(&r.screen[0]);
    let s = f.sync();
    s.say("screen");
    assert!(s.offsets.len() >= 7, "{} flashes", s.offsets.len());
    let (_, mid, _) = s.spread();
    assert!((-36.0..36.0).contains(&mid), "{mid} ms");
    let f = read(&r.transept[0]);
    let s = f.sync();
    s.say("transept");
    let each: Vec<String> = (s.offsets.iter())
        .map(|o| format!("{:.0}", o.2 * 1000.0))
        .collect();
    eprintln!("each flash (ms): {}; {:?}", each.join(" "), f.gaps());
    assert!(s.offsets.len() >= 7, "{} flashes", s.offsets.len());
    let (_, mid, _) = s.spread();
    assert!((-60.0..36.0).contains(&mid), "{mid} ms");
}

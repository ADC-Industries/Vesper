//! Experiment (lane P3, E1): from a killed server to its picture back on the network.
//!
//! `restart_probe make <data dir> [--screens N] [--songs N]` writes a made-up show: 1080p60
//! screens with an IDN output each, one song on a looping 1080p60 video whose frame `n` shows
//! `n` as blocks (synthetic; system `ffmpeg`).
//!
//! `restart_probe run --server <vesper> --data <dir> --port N --rounds N [--resume <file>]
//! --log <dir> -- <more server arguments>` starts the server, puts the slide up, then again
//! and again: `kill -9`, start, and the times until the receiver has a picture. Without
//! `--resume` it asks for the slide as soon as the API answers, as an operator's program
//! could at best. One receiver stays open all the time.
//! `--hold SECONDS` instead of rounds: shows the slide on every screen and waits (E3).
#![recursion_limit = "256"]

use model::*;
use output::{LiveEvent, LiveInput, LiveInputConfig, SourceChange, SourceWatcher};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vesper_server::mono::clock_ns;

const BITS: usize = 12;
const FRAMES: u32 = 4080;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().take_while(|x| x != "--").collect();
    let i = a.iter().position(|x| x == name)?;
    a.get(i + 1).cloned()
}

fn num(name: &str, or: u64) -> u64 {
    arg(name).and_then(|v| v.parse().ok()).unwrap_or(or)
}

fn make(dir: &Path) {
    let put = |section: &str, kind: &str, id: String, v: Value| {
        let d = dir.join(section).join(kind);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{id}.json")), v.to_string()).unwrap();
    };
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let src = format!(
        "color=c=gray:s=192x108:r=60,format=yuv420p,\
         geq=lum='if(lt(Y,27),if(bitand(N,pow(2,{BITS}-1-floor(X/16))),235,16),126)':cb=128:cr=128,\
         scale=1920:1080:flags=neighbor"
    );
    let ok = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi"])
        .args(["-i", &src, "-frames:v", &FRAMES.to_string()])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "60"])
        .args(["-pix_fmt", "yuv420p", "-colorspace", "bt709"])
        .arg(dir.join("media/count.mp4"))
        .status()
        .unwrap();
    assert!(ok.success());
    let asset = MediaAsset {
        name: "Counter".into(),
        kind: MediaKind::Video,
        location: AssetLocation::Managed {
            sha256: "count".into(),
            extension: "mp4".into(),
        },
        ..MediaAsset::default()
    };
    let ser = |v: &dyn erased::S| v.json();
    put(
        "portable",
        "mediaAsset",
        asset.id.0.to_string(),
        ser(&asset),
    );
    for i in 0..num("--screens", 1) {
        let s = Screen {
            name: format!("Screen {i}"),
            sort_key: format!("{i}"),
            size: Size::HD,
            frame_rate: FrameRate::FPS60,
            ..Screen::default()
        };
        put("portable", "screen", s.id.0.to_string(), ser(&s));
        let id = OutputId::new();
        put(
            "machine",
            "outputBinding",
            id.0.to_string(),
            json!({"id": id, "name": format!("Out {i}"), "screen": s.id,
                "transport": {"type": "idn", "sourceName": format!("P3 Screen {i}")}}),
        );
    }
    let library = Library {
        name: "Songs".into(),
        ..Library::default()
    };
    put(
        "portable",
        "library",
        library.id.0.to_string(),
        ser(&library),
    );
    let mut items = Vec::new();
    for n in 0..num("--songs", 200) {
        let mut p = Presentation {
            library: Some(library.id),
            canvas_size: Size::HD,
            ..Presentation::new(format!("Song {n:04}"))
        };
        for part in 0..7 {
            let mut sec = Section::new(format!("Part {part}"));
            for k in 0..3 {
                let mut tb = TextBox {
                    paragraphs: Paragraph::from_lines(&format!(
                        "A made-up line of slide {k}\nin part {part} of song {n}"
                    )),
                    ..TextBox::default()
                };
                tb.default_style.font_family = Some("DejaVu Sans".into());
                tb.default_style.size = Some(110.0);
                tb.default_style.color = Some(Color::WHITE);
                let mut s = Slide::new();
                s.elements = vec![Element::text(Rect::new(60.0, 500.0, 1800.0, 500.0), tb)];
                if part + k == 0 {
                    let mut t = MediaTrigger::new(asset.id, MediaLayer::Background);
                    t.playback.repeat = Repeat::Loop;
                    s.actions.push(SlideAction::media(t));
                }
                sec.slides.push(s);
            }
            p.sections.push(sec);
        }
        put("portable", "presentation", p.id.0.to_string(), ser(&p));
        if n < 12 {
            items.push(PlaylistItem::new(PlaylistItemKind::Presentation {
                presentation: Link::named(p.id, p.name.clone()),
                arrangement: None,
                unresolved: None,
            }));
        }
        if n == 0 {
            std::fs::write(dir.join("first.txt"), p.id.0.to_string()).unwrap();
        }
    }
    let node = PlaylistNode {
        name: "Sunday".into(),
        kind: PlaylistNodeKind::Playlist {
            purpose: PlaylistPurpose::Service,
            items,
        },
        ..PlaylistNode::default()
    };
    put(
        "portable",
        "playlistNode",
        node.id.0.to_string(),
        ser(&node),
    );
}

mod erased {
    pub trait S {
        fn json(&self) -> serde_json::Value;
    }
    impl<T: serde::Serialize> S for T {
        fn json(&self) -> serde_json::Value {
            serde_json::to_value(self).unwrap()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Seen {
    Up,
    Gone,
    Connecting,
    Connected,
    Lost,
    /// Counter (`None`: no counter readable), text there, all black.
    Picture(Option<u32>, bool, bool),
}

type Log = Arc<Mutex<Vec<(u64, Seen)>>>;

fn read(y: &[u8], w: usize) -> Seen {
    let at = |x: usize, row: usize| y[row * w + x];
    let mut n = Some(0u32);
    for b in 0..BITS {
        let v = at(b * 160 + 80, 130);
        n = match v {
            0..=45 => n.map(|n| n << 1),
            205..=255 => n.map(|n| n << 1 | 1),
            _ => None,
        };
    }
    let grey = at(20, 400);
    if !(110..=140).contains(&grey) {
        n = None;
    }
    let mut white = 0;
    let mut lit = 0;
    for row in (0..1080).step_by(6) {
        for x in (0..w).step_by(6) {
            let v = at(x, row);
            white += (row > 480 && v > 215) as u32;
            lit += (v > 24) as u32;
        }
    }
    Seen::Picture(n, white > 100, lit == 0)
}

fn watch(source: String, log: Log) {
    let l = log.clone();
    let name = source.clone();
    std::thread::spawn(move || {
        let w = SourceWatcher::start(None).unwrap();
        loop {
            let e = match w.next(Duration::from_secs(1)) {
                Some(SourceChange::Up(s)) if s.name.contains(&name) => Seen::Up,
                Some(SourceChange::Gone(n)) if n.contains(&name) => Seen::Gone,
                _ => continue,
            };
            l.lock().unwrap().push((clock_ns(), e));
        }
    });
    std::thread::spawn(move || {
        let host = Command::new("hostname").output().unwrap().stdout;
        let host = String::from_utf8_lossy(&host).trim().to_uppercase();
        let full = format!("{host} ({source})");
        let i = LiveInput::open(&LiveInputConfig {
            source: full,
            ..Default::default()
        })
        .unwrap();
        loop {
            let Some(e) = i.next(Duration::from_secs(1)) else {
                continue;
            };
            let at = clock_ns();
            let e = match e {
                LiveEvent::Connecting => Seen::Connecting,
                LiveEvent::Connected(_) => Seen::Connected,
                LiveEvent::Lost(_) => Seen::Lost,
                LiveEvent::Picture(p) => read(&p.y, p.width as usize),
                _ => continue,
            };
            log.lock().unwrap().push((at, e));
        }
    });
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(200)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    let mut b = String::new();
    s.read_to_string(&mut b).ok()?;
    b.starts_with("HTTP/1.1 2").then_some(b)
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(addr: SocketAddr, log: &Path) -> (Server, u64) {
    let out = std::fs::File::create(log).unwrap();
    let mut c = Command::new(arg("--server").unwrap());
    c.args(["--data", &arg("--data").unwrap()])
        .args(["--listen", &addr.to_string()])
        .args(std::env::args().skip_while(|a| a != "--").skip(1))
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out);
    if let Some(f) = arg("--resume") {
        c.env("VESPER_RESUME", f);
    }
    let t0 = clock_ns();
    c.env("VESPER_T0", t0.to_string());
    (Server(c.spawn().unwrap()), t0)
}

fn trigger(addr: SocketAddr) -> Option<()> {
    let p = std::fs::read_to_string(Path::new(&arg("--data")?).join("first.txt")).ok()?;
    let body = json!({"type": "triggerSlide", "presentation": p, "index": 0});
    http(addr, "POST", "/api/v1/commands", &body.to_string()).map(drop)
}

/// Asks again and again until the server takes the slide; when.
fn trigger_soon(addr: SocketAddr) -> u64 {
    let end = Instant::now() + Duration::from_secs(60);
    while trigger(addr).is_none() {
        assert!(Instant::now() < end, "the server never took the slide");
        std::thread::sleep(Duration::from_millis(10));
    }
    clock_ns()
}

fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .unwrap_or_default()
        .split(' ')
        .next()
        .unwrap_or("")
        .into()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("make") {
        return make(Path::new(&args[2]));
    }
    let addr: SocketAddr = format!("127.0.0.1:{}", num("--port", 5777))
        .parse()
        .unwrap();
    let logs = arg("--log").unwrap();
    let logs = Path::new(&logs);
    std::fs::create_dir_all(logs).unwrap();
    if let Some(f) = arg("--resume") {
        let _ = std::fs::remove_file(f);
    }
    let seen: Log = Default::default();
    watch("P3 Screen 0".into(), seen.clone());
    let (mut server, _) = start(addr, &logs.join("first.log"));
    trigger_soon(addr);
    let counter = |from: u64| -> Option<(u64, u32)> {
        let l = seen.lock().unwrap();
        l.iter()
            .rev()
            .take_while(|(t, _)| *t > from)
            .find_map(|(t, s)| match s {
                Seen::Picture(Some(n), true, _) => Some((*t, *n)),
                _ => None,
            })
    };
    let end = Instant::now() + Duration::from_secs(60);
    while counter(0).is_none() {
        assert!(
            Instant::now() < end,
            "no picture: {:?}",
            seen.lock().unwrap().last()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    if let Some(s) = arg("--hold").and_then(|v| v.parse().ok()) {
        println!("PID {}", server.0.id());
        std::thread::sleep(Duration::from_secs(s));
        return;
    }
    for round in 0..num("--rounds", 10) {
        std::thread::sleep(Duration::from_secs(6));
        let Some((t, n)) = counter(clock_ns() - 500_000_000) else {
            println!("round {round}: no video before the kill");
            continue;
        };
        let last_load = load();
        server.0.kill().unwrap();
        server.0.wait().unwrap();
        let killed = clock_ns();
        seen.lock().unwrap().clear();
        let log = logs.join(format!("{round}.log"));
        let (s, t0) = start(addr, &log);
        server = s;
        let asked = arg("--resume").is_none().then(|| trigger_soon(addr));
        let end = Instant::now() + Duration::from_secs(30);
        while counter(t0).is_none() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(500));
        let ms = |t: u64| ((t.saturating_sub(killed)) as f64 / 1e5).round() / 10.0;
        let l = seen.lock().unwrap().clone();
        let first = |f: &dyn Fn(&Seen) -> bool| l.iter().find(|(_, s)| f(s)).map(|(t, _)| ms(*t));
        let picture = |f: &dyn Fn(Option<u32>, bool, bool) -> bool| {
            first(&|s| matches!(s, Seen::Picture(n, text, black) if f(*n, *text, *black)))
        };
        // Where the video stands against where it would be, had nothing happened.
        let video = l.iter().find_map(|(t, s)| match s {
            Seen::Picture(Some(n), true, _) => Some((*t, *n)),
            _ => None,
        });
        let off = video.map(|(t1, n1)| {
            let want = n as f64 + (t1 - t) as f64 * 60.0 / 1e9;
            let d = (n1 as f64 - want).rem_euclid(FRAMES as f64);
            (if d > FRAMES as f64 / 2.0 {
                d - FRAMES as f64
            } else {
                d
            })
            .round()
        });
        let black = l
            .iter()
            .filter(|(_, s)| matches!(s, Seen::Picture(_, _, true)))
            .count();
        let marks: Vec<(String, f64)> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let (name, v) = l.strip_prefix("MARK ")?.rsplit_once(' ')?;
                Some((name.to_string(), v.parse().ok()?))
            })
            .collect();
        println!(
            "{}",
            json!({"round": round, "load": last_load, "asked": asked.map(ms),
                "nameBack": first(&|s| *s == Seen::Up), "connected": first(&|s| *s == Seen::Connected),
                "lost": first(&|s| *s == Seen::Lost),
                "firstPicture": picture(&|_, _, _| true), "firstNotBlack": picture(&|_, _, b| !b),
                "text": picture(&|_, t, _| t), "video": picture(&|n, t, _| n.is_some() && t),
                "blackPictures": black, "videoOffFrames": off, "marks": marks})
        );
    }
}

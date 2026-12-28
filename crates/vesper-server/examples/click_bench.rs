//! `click_bench`: how long a click takes to reach the screens. Starts a server in this process
//! on a synthetic show, triggers slides over the WebSocket and watches for the frames of every
//! screen that show them; with a video, also for the frames after a video's trigger.
//!
//! ```text
//! cargo run --release -p vesper-server --example click_bench -- <empty folder> \
//!     [clicks=1000] [screens=2] [songs=300] [video file]
//! ```
//!
//! Prints the median, the 95th and 99th percentile and the longest time in milliseconds, from
//! the command's sending to the newest frame of the last screen (`frame`) and to its answer
//! (`answer`).
#![recursion_limit = "256"]

use futures_util::{SinkExt, StreamExt};
use model::{
    AssetLocation, Color, Element, Fill, FrameRate, MediaAsset, MediaKind, Presentation, Rect,
    Screen, Section, Size, Slide,
};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;
use vesper_server::{RunningServer, ServerConfig, start};

const W: u32 = 1920;
const H: u32 = 1080;

fn doc<T: serde::Serialize>(dir: &Path, kind: &str, id: uuid::Uuid, d: &T) {
    let dir = dir.join("portable").join(kind);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{id}.json")),
        serde_json::to_vec(d).unwrap(),
    )
    .unwrap();
}

/// Slide `i` of a song has a colour of its own.
fn colour(i: usize) -> [u8; 3] {
    [40 + 20 * (i % 8) as u8, 230 - 25 * (i % 8) as u8, 60]
}

fn show(dir: &Path, screens: usize, songs: usize) -> Vec<Presentation> {
    let canvas = Size::new(W as f64, H as f64);
    for i in 0..screens {
        let s = Screen {
            name: format!("Screen {i}"),
            sort_key: format!("a{i}"),
            size: canvas,
            frame_rate: FrameRate::FPS60,
            ..Screen::default()
        };
        doc(dir, "screen", s.id.0, &s);
    }
    let settings = model::ShowSettings {
        default_transitions: model::LayerTransitions {
            media: Some(model::Transition::CUT),
            slide: Some(model::Transition::CUT),
            ..Default::default()
        },
        ..Default::default()
    };
    doc(dir, "showSettings", uuid::Uuid::nil(), &settings);
    (0..songs)
        .map(|n| {
            let mut s = Section::new("Verse");
            s.slides = (0..8)
                .map(|i| {
                    let [r, g, b] = colour(i).map(|c| c as f32 / 255.0);
                    let mut e = Element::new(Rect::new(0.0, 0.0, W as f64, H as f64 / 2.0));
                    e.fill = Fill::color(Color::rgb(r, g, b));
                    let text = Element::text(
                        Rect::new(100.0, 600.0, 1700.0, 400.0),
                        model::TextBox {
                            paragraphs: model::Paragraph::from_lines(&format!(
                                "Song {n}, line {i}\nand one more line of it"
                            )),
                            ..Default::default()
                        },
                    );
                    Slide {
                        elements: vec![e, text],
                        ..Slide::new()
                    }
                })
                .collect();
            let p = Presentation {
                canvas_size: canvas,
                sections: vec![s],
                ..Presentation::new(format!("Song {n}"))
            };
            doc(dir, "presentation", p.id.0, &p);
            p
        })
        .collect()
}

fn frames(server: &RunningServer) -> Vec<Option<std::sync::Arc<render::RenderedFrame>>> {
    let list = server.display.screens();
    list.iter()
        .map(|s| s.latest.lock().unwrap().clone())
        .collect()
}

fn told(name: &str, mut ms: Vec<f64>) {
    ms.sort_by(f64::total_cmp);
    let at = |q: f64| ms[((ms.len() - 1) as f64 * q).round() as usize];
    println!(
        "{name}: n {} median {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
        ms.len(),
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0)
    );
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().expect("a folder"));
    let n = |i: usize, d: usize| args.get(i).map_or(d, |a| a.parse().expect("a number"));
    let (clicks, screens, songs) = (n(1, 1000), n(2, 2), n(3, 300));
    std::fs::create_dir_all(dir.join("media")).unwrap();
    let list = show(&dir, screens, songs);
    let clip = args.get(4).map(|file| {
        std::fs::copy(file, dir.join("media/clip.mp4")).expect("the video");
        let a = MediaAsset {
            name: "clip".into(),
            kind: MediaKind::Video,
            location: AssetLocation::Managed {
                sha256: "clip".into(),
                extension: "mp4".into(),
            },
            ..MediaAsset::default()
        };
        doc(&dir, "mediaAsset", a.id.0, &a);
        a.id
    });
    let server = start(ServerConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        trust_localhost: true,
        mdns: false,
        site: vesper_server::site::SiteConfig::off(),
        ..ServerConfig::new(&dir)
    })
    .await
    .expect("the server starts");
    let url = format!("ws://{}/api/v1/ws", server.addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(url)
        .await
        .expect("a WebSocket");
    tokio::time::sleep(Duration::from_secs(3)).await;

    let mut id = 0;
    let (mut to_frame, mut to_answer, mut to_video) = (Vec::new(), Vec::new(), Vec::new());
    let mut seed = 7_u64;
    for k in 0..clicks {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        // (Not in step with the screens' clocks.)
        tokio::time::sleep(Duration::from_micros(30_000 + (seed >> 33) % 30_000)).await;
        // Mostly on in the song, a new song now and then.
        let (song, slide) = (&list[(k / 8 * 7) % list.len()], k % 8);
        let want = colour(slide);
        let command = json!({"type": "triggerSlide", "presentation": song.id.0, "index": slide});
        let shows = move |f: &render::RenderedFrame| {
            let p = f.pixel(W / 2, H / 4);
            (0..3).all(|c| p[c].abs_diff(want[c]) <= 3)
        };
        let (f, a) = click(&mut ws, &server, &mut id, command, shows).await;
        to_frame.push(f);
        to_answer.push(a);
    }
    if let Some(clip) = clip {
        for _ in 0..(clicks / 10).max(10) {
            let clear = json!({"type": "clearLayer", "layer": "slide"});
            say(&mut ws, &mut id, clear).await;
            let clear = json!({"type": "clearLayer", "layer": "media"});
            say(&mut ws, &mut id, clear).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            let command = json!({"type": "triggerMedia", "asset": clip.0});
            let lit =
                |f: &render::RenderedFrame| f.pixel(W / 2, H / 4)[..3].iter().any(|c| *c > 60);
            let (f, _) = click(&mut ws, &server, &mut id, command, lit).await;
            to_video.push(f);
        }
    }
    told("frame", to_frame);
    told("answer", to_answer);
    if !to_video.is_empty() {
        told("video", to_video);
    }
    server.shutdown().await.expect("the server stops");
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Sends a command and waits for its answer.
async fn say(ws: &mut Ws, id: &mut u64, command: Value) {
    *id += 1;
    let m = json!({"type": "command", "id": *id, "command": command}).to_string();
    ws.send(Message::Text(m.into())).await.unwrap();
    answered(ws, *id).await;
}

async fn answered(ws: &mut Ws, id: u64) {
    loop {
        let Message::Text(t) = ws.next().await.unwrap().unwrap() else {
            continue;
        };
        let v: Value = serde_json::from_str(&t).unwrap();
        if v["type"] == "result" && v["id"] == id {
            assert_eq!(v["ok"], true, "{v}");
            return;
        }
    }
}

/// Milliseconds from sending `command` until every screen's newest frame `shows` it, and until
/// its answer.
async fn click(
    ws: &mut Ws,
    server: &RunningServer,
    id: &mut u64,
    command: Value,
    shows: impl Fn(&render::RenderedFrame) -> bool,
) -> (f64, f64) {
    *id += 1;
    let m = json!({"type": "command", "id": *id, "command": command}).to_string();
    let t0 = Instant::now();
    ws.send(Message::Text(m.into())).await.unwrap();
    let seen = async {
        loop {
            if frames(server)
                .iter()
                .all(|f| f.as_ref().is_some_and(|f| shows(f)))
            {
                return t0.elapsed();
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "never seen");
            // (Tokio's timers count whole milliseconds.)
            tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_micros(50)))
                .await
                .unwrap();
        }
    };
    let id = *id;
    let answer = async {
        answered(ws, id).await;
        t0.elapsed()
    };
    let (f, a) = tokio::join!(seen, answer);
    (f.as_secs_f64() * 1e3, a.as_secs_f64() * 1e3)
}

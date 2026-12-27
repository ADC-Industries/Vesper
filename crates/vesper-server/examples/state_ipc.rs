//! Experiment (lane P3, E2): a click's state, as JSON, to another process over a Unix socket.
//!
//! `state_ipc [--count N] [--every MICROS] [--busy THREADS] [--songs N]`
//! The parent serializes and writes; the child (this program again) reads, parses, and builds
//! what the planner needs; the time runs from before the first to after the last, on the
//! machine's monotonic clock.
#![recursion_limit = "256"]

#[cfg(not(unix))]
fn main() {
    eprintln!("Unix sockets only");
}

#[cfg(unix)]
fn main() {
    unix::main()
}

#[cfg(unix)]
mod unix {
    use serde_json::json;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::time::{Duration, Instant};
    use vesper_server::data::ShowData;
    use vesper_server::mono::{clock_ns, take_pair};
    use vesper_server::shadow::{Docs, Level, select, show_data};
    use vesper_server::show::{SentCursor, ShowState};

    fn arg(name: &str, or: u64) -> u64 {
        let a: Vec<String> = std::env::args().collect();
        a.iter()
            .position(|x| x == name)
            .and_then(|i| a.get(i + 1)?.parse().ok())
            .unwrap_or(or)
    }

    fn send(s: &mut UnixStream, sent: u64, state: &[u8], docs: &[u8]) {
        let mut b = Vec::with_capacity(16 + state.len() + docs.len());
        b.extend(sent.to_le_bytes());
        b.extend((state.len() as u32).to_le_bytes());
        b.extend((docs.len() as u32).to_le_bytes());
        b.extend(state);
        b.extend(docs);
        s.write_all(&b).unwrap();
    }

    /// The child: answers every message with how long it took to arrive and to be ready.
    fn child(path: &str) {
        let mut s = UnixStream::connect(path).unwrap();
        let mut head = [0u8; 16];
        let mut held: Option<ShowData> = None;
        while s.read_exact(&mut head).is_ok() {
            let sent = u64::from_le_bytes(head[..8].try_into().unwrap());
            let n = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
            let d = u32::from_le_bytes(head[12..].try_into().unwrap()) as usize;
            let mut b = vec![0u8; n + d];
            s.read_exact(&mut b).unwrap();
            let state: ShowState = serde_json::from_slice(&b[..n]).unwrap();
            if d > 0 {
                let docs: Docs = serde_json::from_slice(&b[n..]).unwrap();
                held = Some(show_data(docs));
            }
            let took = clock_ns().saturating_sub(sent);
            std::hint::black_box((&state, &held));
            s.write_all(&took.to_le_bytes()).unwrap();
        }
    }

    /// Made-up songs of a usual size: 7 sections of 3 slides of 4 lines, a playlist of 12.
    fn show(dir: &Path, songs: u64) -> ShowData {
        let put = |kind: &str, v: serde_json::Value| {
            let d = dir.join("portable").join(kind);
            std::fs::create_dir_all(&d).unwrap();
            let id = v["id"].as_str().unwrap().to_string();
            std::fs::write(d.join(format!("{id}.json")), v.to_string()).unwrap();
        };
        let id = || uuid::Uuid::new_v4().to_string();
        let asset = id();
        put(
            "mediaAsset",
            json!({"id": asset, "name": "Loop", "kind": "image",
            "location": {"type": "managed", "sha256": "bg", "extension": "png"}}),
        );
        for i in 0..3 {
            put(
                "screen",
                json!({"id": id(), "name": format!("Screen {i}"), "size": {"width": 1920.0, "height": 1080.0},
                "kind": {"type": if i == 2 { "stage" } else { "audience" }}}),
            );
        }
        let mut items = Vec::new();
        for n in 0..songs {
            let sections: Vec<_> = (0..7)
                .map(|s| {
                    let slides: Vec<_> = (0..3)
                        .map(|k| {
                            let lines: Vec<_> = (0..4)
                                .map(|l| json!({"runs": [{"text": format!("A made-up line {l} of slide {k}, part {s}, song {n}")}]}))
                                .collect();
                            json!({"id": id(), "elements": [{
                                "id": id(), "name": "Lyrics",
                                "bounds": {"x": 100.0, "y": 100.0, "width": 1720.0, "height": 880.0},
                                "kind": {"type": "text", "text": {"paragraphs": lines,
                                    "defaultStyle": {"fontFamily": "DejaVu Sans", "size": 90.0}}}}],
                              "actions": if s + k == 0 { json!([{"id": id(), "enabled": true, "kind": {"type": "media", "asset": asset, "layer": "background"}}]) } else { json!([]) }})
                        })
                        .collect();
                    json!({"id": id(), "name": format!("Part {s}"), "slides": slides})
                })
                .collect();
            let p = id();
            put(
                "presentation",
                json!({"id": p, "name": format!("Song {n}"), "sections": sections,
                "canvasSize": {"width": 1920.0, "height": 1080.0}}),
            );
            if n < 12 {
                items.push(json!({"id": id(), "enabled": true, "kind": {"type": "presentation", "presentation": {"id": p}}}));
            }
        }
        put(
            "playlistNode",
            json!({"id": id(), "name": "Sunday",
            "kind": {"type": "playlist", "purpose": "service", "items": items}}),
        );
        ShowData::load(dir).unwrap()
    }

    fn line(name: &str, mut v: Vec<u64>, bytes: usize) {
        v.sort_unstable();
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize] as f64 / 1e6;
        println!(
            "{name}: {} B, {} times: p50 {:.3} ms, p90 {:.3}, p99 {:.3}, p99.9 {:.3}, max {:.3}",
            bytes,
            v.len(),
            at(0.5),
            at(0.9),
            at(0.99),
            at(0.999),
            at(1.0)
        );
    }

    pub fn main() {
        let a: Vec<String> = std::env::args().collect();
        if a.get(1).is_some_and(|x| x == "--child") {
            return child(&a[2]);
        }
        let (count, every) = (arg("--count", 10_000), arg("--every", 0));
        for _ in 0..arg("--busy", 0) {
            std::thread::spawn(|| {
                let mut x = 1u64;
                loop {
                    x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                }
            });
        }
        let dir = std::env::temp_dir().join(format!("state-ipc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let songs = arg("--songs", 200);
        let data = show(&dir, songs);
        let sock = dir.join("s");
        let l = UnixListener::bind(&sock).unwrap();
        let mut kid = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--child", sock.to_str().unwrap()])
            .spawn()
            .unwrap();
        let (mut s, _) = l.accept().unwrap();
        let mut st = ShowState::initial(&data, None);
        let node = data.content.playlists.values().next().unwrap();
        let model::PlaylistNodeKind::Playlist { items, .. } = &node.kind else {
            unreachable!()
        };
        st.trigger_playlist_item(&data, node.id, items[0].id)
            .unwrap();
        let step = |st: &mut ShowState| {
            if !st.step(&data, 1).unwrap_or(false) {
                st.trigger_playlist_item(&data, node.id, items[0].id)
                    .unwrap();
            }
            st.sent = None;
            st.sent = Some(SentCursor {
                next: st.cursor(&data),
            });
        };
        let mut run = |name: &str, count: u64, docs: Option<Level>| {
            let mut took = Vec::new();
            let mut bytes = 0;
            for _ in 0..count {
                step(&mut st);
                if every > 0 {
                    std::thread::sleep(Duration::from_micros(every));
                }
                let t0 = clock_ns();
                let state = serde_json::to_vec(&st).unwrap();
                let d = docs.map_or(Vec::new(), |l| {
                    let next = st.sent.and_then(|s| s.next);
                    let d = select(&data, &st, next, &Default::default(), l);
                    serde_json::to_vec(&d).unwrap()
                });
                bytes = bytes.max(state.len() + d.len());
                send(&mut s, t0, &state, &d);
                let mut b = [0u8; 8];
                s.read_exact(&mut b).unwrap();
                took.push(u64::from_le_bytes(b));
            }
            line(name, took, bytes);
        };
        run("state", count, None);
        run(
            "state + every document it refers to",
            count,
            Some(Level::Fixed),
        );
        run(
            &format!("state + whole collection ({songs} songs)"),
            20,
            Some(Level::Whole),
        );
        // How far off one pair of clock readings can be.
        let one: Vec<u64> = (0..200_000)
            .map(|_| take_pair(1).2.as_nanos() as u64)
            .collect();
        line("one clock pair's error", one, 0);
        let t = Instant::now();
        let best: Vec<u64> = (0..2_000)
            .map(|_| take_pair(32).2.as_nanos() as u64)
            .collect();
        line("tightest of 32 pairs", best, 0);
        let _ = t;
        drop(s);
        let _ = kid.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

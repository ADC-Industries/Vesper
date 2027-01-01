//! The desk program (`docs/PROGRAMS-PLAN.md`, "Desk") in the real `vesper`: killed while it
//! records, going on while the control program is killed (the gap measured in its recording and
//! in what it sends), stopped in order with a recording running, and asked by whoever has no
//! key. The times are printed (`DESK …`). Synthetic tones only.
//!
//! ```text
//! cargo test -p vesper-server --test server programs_desk:: -- --nocapture
//! ```
#![cfg(target_os = "linux")]

use crate::audio::pitch;
use crate::common::*;
use crate::programs::*;
use crate::transept_cantor::{mix_until, sine_input};
use crate::transept_sound::{call, ok, record, sound_of, transept_on};
use idn_open_protocol::api::{
    AudioBlock, AudioOptions, Output, OutputConfig, Publisher, PublisherConfig,
};
use idn_open_protocol::input::{Input, InputConfig, InputEvent};
use idn_open_protocol::node::Node;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CANTOR: &str = "/api/v1/cantor";
const RATE: usize = 48_000;
/// The tone's step a sample (1 kHz).
const STEP: f64 = 2.0 * std::f64::consts::PI * 1000.0 / RATE as f64;

pub(crate) async fn commands(v: &Vesper, commands: Value) -> Value {
    let body = Some(json!({ "commands": commands }));
    let r = http(v.addr, "PATCH", CANTOR, &[], body).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    r.json()
}

/// The state until `ok`, within `secs`; nothing answered counts as not yet.
pub(crate) async fn cantor_until(
    v: &Vesper,
    what: &str,
    secs: u64,
    ok: impl Fn(&Value) -> bool,
) -> Value {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let now = ask(v.addr, CANTOR).await.unwrap_or_default();
        if ok(&now) {
            return now;
        }
        assert!(Instant::now() < end, "{what}: not in {secs} s: {now}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) async fn turned_on(v: &Vesper) {
    let on = Some(json!({"enabled": true}));
    let r = http(v.addr, "PUT", CANTOR, &[], on).await;
    assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
    assert_eq!(r.json()["status"]["running"], true);
}

fn folder(state: &Value) -> PathBuf {
    let path = state["desk"]["record"]["path"].as_str();
    path.unwrap_or_else(|| panic!("a recording runs: {}", state["desk"]["record"]))
        .into()
}

/// The first track of the recording in `dir` (32-bit float, mono).
fn track(dir: &Path) -> Vec<f32> {
    let wav = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|e| e == "wav"))
        .expect("a track");
    let b = std::fs::read(wav).unwrap();
    let at = b.windows(4).position(|w| w == b"data").expect("a WAV file") + 8;
    (b[at..].as_chunks::<4>().0.iter())
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// How whole a tone is, from its first sound to its last.
struct Whole {
    /// Before its first sound.
    lead: f64,
    secs: f64,
    /// The silences of a millisecond and more in it: when, and how long.
    silences: Vec<(f64, Duration)>,
    /// Samples that aren't the same sine going on.
    breaks: usize,
}

fn wholeness(s: &[f32]) -> Whole {
    let secs = |n: usize| n as f64 / RATE as f64;
    let loud = |x: &f32| x.abs() > 0.01;
    let a = s.iter().position(loud).expect("sound");
    let s = &s[a..=s.iter().rposition(loud).unwrap()];
    let (mut last, mut silences) = (0, Vec::new());
    for (i, _) in s.iter().enumerate().filter(|(_, x)| loud(x)) {
        if i - last > RATE / 1000 {
            silences.push((secs(last), Duration::from_secs_f64(secs(i - last))));
        }
        last = i;
    }
    Whole {
        lead: secs(a),
        secs: secs(s.len()),
        silences,
        breaks: breaks(s, STEP),
    }
}

/// Samples that aren't the same sine (`step` a sample) going on: the next one follows from the
/// two before it.
fn breaks(s: &[f32], step: f64) -> usize {
    let k = 2.0 * step.cos();
    s.windows(3)
        .filter(|w| (f64::from(w[2]) - k * f64::from(w[1]) + f64::from(w[0])).abs() > 0.002)
        .count()
}

/// A source of its own on the network, as a stage box: 1 kHz at half scale until dropped.
struct Tone {
    name: String,
    stop: Arc<AtomicBool>,
    late: Arc<Mutex<Vec<(Instant, Duration)>>>,
}

/// When it sent a block more than this late (a loaded machine): the desk has nothing to play.
const TONE_LATE: Duration = Duration::from_millis(3);

impl Drop for Tone {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Tone {
    fn start(node: &Node) -> Tone {
        let publisher = Publisher::new(PublisherConfig {
            secure: Some(node.secure_config()),
            listing: false,
            ..PublisherConfig::default()
        })
        .unwrap();
        let name = publisher.full_name(&format!("Stage {}", std::process::id()));
        let config = OutputConfig::new(&format!("Stage {}", std::process::id()));
        let out = Output::new(&publisher, config).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let ends = stop.clone();
        let late = Arc::new(Mutex::new(Vec::new()));
        let lates = late.clone();
        std::thread::spawn(move || {
            let _publisher = publisher;
            let (start, mut n) = (Instant::now(), 0usize);
            while !ends.load(Ordering::Relaxed) {
                let block = (n..n + 480)
                    .map(|i| (0.5 * (STEP * (i % 48) as f64).sin()) as f32)
                    .collect();
                let block = AudioBlock::new(RATE as u32, vec![block]);
                out.send_audio(block, AudioOptions::default()).unwrap();
                n += 480;
                let due = start + Duration::from_secs_f64(n as f64 / RATE as f64);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                if due.elapsed() > TONE_LATE {
                    lates.lock().unwrap().push((due, due.elapsed()));
                }
            }
        });
        Tone { name, stop, late }
    }
}

/// An app with its meters open, as Cantor | Live is: when the socket was ended, and when a new
/// one (asked for every 100 ms) had meters again.
async fn meters_through_a_kill(addr: std::net::SocketAddr) -> (Instant, Instant) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let url = format!("ws://{addr}/api/v1/cantor/meters");
    let mut closed = None;
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(&url).await {
            while let Ok(Some(Ok(m))) =
                tokio::time::timeout(Duration::from_secs(30), ws.next()).await
            {
                if let (Message::Binary(_), Some(closed)) = (&m, closed) {
                    return (closed, Instant::now());
                }
            }
            closed.get_or_insert_with(Instant::now);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("meters again (ended: {})", closed.is_some());
}

/// The TCP ports process `pid` listens on.
fn ports(pid: i32) -> Vec<u16> {
    let sockets: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .flatten()
        .filter_map(|e| {
            std::fs::read_link(e.path())
                .ok()?
                .to_str()
                .map(str::to_owned)
        })
        .filter_map(|l| Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_owned()))
        .collect();
    let mut found = Vec::new();
    for table in ["tcp", "tcp6"] {
        let table = std::fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap();
        for l in table.lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f[3] == "0A" && sockets.iter().any(|s| s == f[9]) {
                found.push(u16::from_str_radix(f[1].rsplit(':').next().unwrap(), 16).unwrap());
            }
        }
    }
    found
}

/// The desk's own source, with `channels` of it (from 0).
fn listen(node: &Node, desk: i32, channels: &[u16]) -> Input {
    ports(desk)
        .into_iter()
        .find_map(|p| {
            let i = Input::open(InputConfig {
                receive_video: false,
                reconnect: false,
                audio_channels: Some(channels.to_vec()),
                secure: Some(node.secure_config()),
                ..InputConfig::new(&format!("127.0.0.1:{p}"))
            })
            .ok()?;
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end {
                if let Some(InputEvent::Audio(_)) = i.recv(Duration::from_millis(100)) {
                    return Some(i);
                }
            }
            None
        })
        .expect("the desk's output")
}

/// The main mix as the desk sends it on the network, received until `stop`: when each block
/// came, and its left samples.
fn mix(
    node: &Node,
    desk: i32,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<(Vec<Instant>, Vec<f32>)> {
    let input = listen(node, desk, &[0]);
    std::thread::spawn(move || {
        let (mut at, mut sound) = (Vec::new(), Vec::new());
        while !stop.load(Ordering::Relaxed) {
            if let Some(InputEvent::Audio(a)) = input.recv(Duration::from_millis(500)) {
                at.push(Instant::now());
                sound.extend_from_slice(&a.channels[0]);
            }
        }
        (at, sound)
    })
}

/// What the desk sends, in words: the shape of a block, and each output that isn't silent in a
/// second of them, by what is patched on it.
fn desk_sent(node: &Node, desk: i32, state: &Value, channels: &[u16]) -> String {
    let outputs = state["desk"]["settings"]["outputs"].as_array().cloned();
    let outputs = outputs.unwrap_or_default();
    let input = listen(node, desk, channels);
    let (mut shape, mut peaks) = (String::new(), Vec::new());
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        if let Some(InputEvent::Audio(a)) = input.recv(Duration::from_millis(100)) {
            let held = a.source_channels();
            shape = format!(
                "{} channels ({}) of {} samples",
                a.channels.len(),
                held.map_or("all".into(), |h| format!("{h:?}")),
                a.channels.first().map_or(0, |c| c.len())
            );
            peaks.resize(a.channels.len().max(peaks.len()), 0f32);
            for (p, c) in peaks.iter_mut().zip(a.channels.iter()) {
                *p = c.iter().fold(*p, |m, v| m.max(v.abs()));
            }
        }
    }
    let heard: Vec<String> = (peaks.iter().zip(channels))
        .filter(|(p, _)| **p > 0.001)
        .map(|(p, c)| {
            format!(
                "{c} {} {p:.2}",
                outputs.get(*c as usize).unwrap_or(&Value::Null)
            )
        })
        .collect();
    format!("{shape}, heard {heard:?}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_desk_program_killed_comes_back_and_records_on() {
    let v = Vesper::start("prog-desk").await;
    turned_on(&v).await;
    let (node, desk, control) = (
        v.pid("node").await,
        v.pid("desk").await,
        v.pid("control").await,
    );
    let st = commands(
        &v,
        json!([
            {"cmd": "channel", "body": {"n": 7, "name": "Lectern", "source": 7, "shown": true, "solo": true, "fader": -7}},
            {"cmd": "talk", "body": {"on": true, "room": true, "dim_db": -10}},
            {"cmd": "record_start", "body": {"channels": [7], "name": "Evening"}},
        ]),
    )
    .await;
    let s = &st["desk"]["settings"];
    assert_eq!(s["talkback"]["on"], true, "{}", s["talkback"]);
    assert_eq!(s["channels"][6]["solo"], true);
    let first = folder(&st);
    let config = st["status"]["configVersion"].as_u64().unwrap();
    let mut app = Client::connect(v.addr, "protocolVersion=1").await;
    let addr = v.addr;
    let meters = tokio::spawn(async move { meters_through_a_kill(addr).await });
    tokio::time::sleep(Duration::from_secs(4)).await;

    let killed = Instant::now();
    signal(desk, libc::SIGKILL);
    let (mut slowest, mut why) = (Duration::ZERO, None);
    let back = loop {
        assert!(
            killed.elapsed() < Duration::from_secs(30),
            "the desk is back"
        );
        let t = Instant::now();
        let r = http(v.addr, "GET", CANTOR, &[], None).await;
        slowest = slowest.max(t.elapsed());
        assert_eq!(r.status, 200, "{}", String::from_utf8_lossy(&r.body));
        let st = r.json();
        if st["status"]["running"] == false {
            assert_eq!(st["status"]["enabled"], true, "{st}");
            why = st["status"]["problem"].as_str().map(str::to_owned).or(why);
        } else if !st["status"]["restarted"].is_null() {
            break st;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let took = killed.elapsed();
    eprintln!(
        "DESK killed: mixing and recording again after {took:.0?}; the slowest answer meanwhile \
         {slowest:.0?}; said meanwhile: {why:?}"
    );
    assert!(why.is_some_and(|w| w.contains("started again")));
    assert!(slowest < Duration::from_secs(2), "{slowest:?}");

    // An app's meters: their socket ends with the desk, and a new one goes on.
    let (closed, meters) = meters.await.unwrap();
    eprintln!(
        "DESK killed: an app's meters end after {:.0?}, come again after {:.0?}",
        closed - killed,
        meters - killed
    );
    assert!(meters - killed < Duration::from_secs(10));

    // The others went on.
    let p = v.programs().await;
    assert_eq!(pid_of(&p, "node"), Some(node));
    assert_eq!(pid_of(&p, "control"), Some(control));
    assert_eq!(of(&p, "desk")["restarts"], 1);

    // The desk is as it was, but for talk and solo.
    let s = &back["desk"]["settings"];
    assert_eq!(s["channels"][6]["name"], "Lectern");
    assert_eq!(s["channels"][6]["fader"].as_f64(), Some(-7.0));
    assert_eq!(s["talkback"]["on"], false, "{}", s["talkback"]);
    assert_eq!(s["talkback"]["dim_main"].as_f64(), Some(0.0));
    assert_eq!(s["channels"][6]["solo"], false);
    assert!(back["status"]["configVersion"].as_u64().unwrap() > config);

    // The recording goes on as a new one of the same channel; the one cut off is there.
    let restarted = &back["status"]["restarted"];
    let now = restarted["recording"]["now"]
        .as_str()
        .unwrap_or_else(|| panic!("{restarted}"));
    assert_eq!(restarted["recording"]["before"], "Evening");
    assert_ne!(now, "Evening");
    assert_eq!(back["desk"]["record"]["folder"], now);
    let kept = track(&first).len() as f64 / RATE as f64;
    eprintln!("DESK killed: the recording cut off keeps {kept:.1} s of about 4 s");
    assert!(kept > 1.0, "{kept}");
    let list = get_json(v.addr, "/api/v1/cantor/recordings").await;
    let list = list["recordings"].as_array().unwrap();
    let of_name = |n: &str| {
        list.iter()
            .find(|r| r["name"] == n)
            .unwrap_or_else(|| panic!("{n}: {list:?}"))
    };
    assert_eq!(of_name(now)["tracks"][0]["channel"], 7);
    assert_eq!(of_name(now)["growing"], true);
    assert!(of_name("Evening")["seconds"].as_f64().unwrap() > 1.0);

    // The app: still connected, told of the program and of the recording.
    let end = Instant::now() + Duration::from_secs(10);
    let said = |app: &Client, key: &str| -> Vec<String> {
        (app.events.iter())
            .filter(|e| e["key"] == key)
            .map(|e| e["message"].as_str().unwrap().to_owned())
            .collect()
    };
    while said(&app, "program-desk").len() < 2 || said(&app, "cantorRecording").is_empty() {
        assert!(Instant::now() < end, "{:?}", app.events);
        app.ok(json!({"type": "clearAll"})).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let program = said(&app, "program-desk");
    assert!(program[0].contains("sound desk stopped"), "{program:?}");
    assert!(program[1].contains("running again"), "{program:?}");
    let recording = said(&app, "cantorRecording");
    assert!(
        recording[0].contains("“Evening” was cut off"),
        "{recording:?}"
    );

    // Put aside by a person; and a second crash doesn't number the number.
    let id = restarted["id"].clone();
    let dismiss = json!([{"cmd": "recording_stopped_dismiss", "body": {"id": id}}]);
    assert!(commands(&v, dismiss).await["status"]["restarted"].is_null());
    tokio::time::sleep(Duration::from_secs(1)).await;
    signal(v.pid("desk").await, libc::SIGKILL);
    let again = cantor_until(&v, "back again", 30, |s| {
        !s["status"]["restarted"].is_null()
    })
    .await;
    let r = &again["status"]["restarted"]["recording"];
    assert_eq!(r["before"], now);
    assert!(!r["now"].as_str().unwrap().contains(now), "{r}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_control_program_killed_the_desk_sounds_on_without_a_gap() {
    let v = Vesper::start("prog-desk-on").await;
    turned_on(&v).await;
    let node = Arc::new(Node::connect_to(&v.endpoint, "Stage box").unwrap());
    let tone = Tone::start(&node);

    // The stage box on channel 7, in the main mix and recorded.
    let end = Instant::now() + Duration::from_secs(20);
    let receiver = loop {
        let s = get_json(v.addr, "/api/v1/cantor/sources").await;
        if let Some(r) = s["receiver"].as_str().filter(|r| !r.is_empty()) {
            break r.to_owned();
        }
        assert!(Instant::now() < end, "the desk's receiver: {s}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    commands(
        &v,
        json!([
            {"cmd": "route", "body": {"receiver": receiver, "changes": [{"ch": 6, "tx": tone.name, "tx_ch": 0}]}},
            {"cmd": "channel", "body": {"n": 7, "name": "Lectern", "source": 7, "shown": true, "mute": false, "fader": 0}},
        ]),
    )
    .await;
    // Recorded from the first block on, so a silence in the mix is found in the channel too, or
    // only in what the desk sends.
    let record = json!([{"cmd": "record_start", "body": {"channels": [7], "name": "Through"}}]);
    let dir = folder(&commands(&v, record).await);
    let recording = Instant::now();
    let desk = v.pid("desk").await;
    let stop = Arc::new(AtomicBool::new(false));
    let (n, s) = (node.clone(), stop.clone());
    let heard = tokio::task::spawn_blocking(move || mix(&n, desk, s))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(7)).await;

    let killed = Instant::now();
    let control = v.pid("control").await;
    signal(control, libc::SIGKILL);
    v.until("control is back", 60, |p| {
        of(p, "control")["state"] == "running" && pid_of(p, "control") != Some(control)
    })
    .await;
    let st = cantor_until(&v, "the desk's state", 20, |s| {
        s["status"]["running"] == true
    })
    .await;
    let took = killed.elapsed();
    assert_eq!(v.pid("desk").await, desk, "the desk wasn't started again");
    assert_eq!(folder(&st), dir, "the same recording runs");
    assert!(st["status"]["restarted"].is_null());
    tokio::time::sleep(Duration::from_secs(3)).await;
    stop.store(true, Ordering::Relaxed);
    let (at, sound) = tokio::task::spawn_blocking(move || heard.join().unwrap())
        .await
        .unwrap();
    let stopped = json!([{"cmd": "record_stop", "body": {}}]);
    commands(&v, stopped).await;

    let gap = |from: Instant, to: Instant| {
        at.windows(2)
            .filter(|w| w[0] >= from && w[1] <= to)
            .map(|w| w[1] - w[0])
            .max()
            .expect("blocks")
    };
    let before = gap(at[0], killed);
    let after = gap(killed, *at.last().unwrap());
    let (rec, out) = (wholeness(&track(&dir)), wholeness(&sound));
    // Every silence by its time from the kill on (before it: below 0). The recording's to about
    // the time its start took to answer.
    let from_kill = |start: Instant, w: &Whole| -> Vec<(f64, Duration)> {
        let start = signed(start, killed) + w.lead;
        (w.silences.iter())
            .map(|(at, long)| (start + at, *long))
            .collect()
    };
    let (rec_silent, out_silent) = (from_kill(recording, &rec), from_kill(at[0], &out));
    let late: Vec<(f64, Duration)> = (tone.late.lock().unwrap().iter())
        .map(|(t, long)| (signed(*t, killed), *long))
        .collect();
    eprintln!(
        "DESK control killed: used again after {took:.2?}. By seconds from the kill: recorded \
         {:.2} s from {:.2}, silences {rec_silent:.3?}, {} samples off the sine; sent {:.2} s from \
         {:.2}, silences {out_silent:.3?}, {} samples off the sine; the tone's own late blocks \
         {late:.3?}; longest wait for a block {before:.1?} before the kill, {after:.1?} from it on",
        rec.secs,
        signed(recording, killed) + rec.lead,
        rec.breaks,
        out.secs,
        signed(at[0], killed) + out.lead,
        out.breaks,
    );
    assert!(rec.secs > took.as_secs_f64() + 9.0, "{}", rec.secs);
    // (From a second before the kill: a route just made settles first.)
    for (what, silent) in [("recording", &rec_silent), ("mix", &out_silent)] {
        assert!(
            silent.iter().all(|(at, _)| *at < -1.0),
            "a gap in the {what}: {silent:?}"
        );
    }
    assert!(
        after < Duration::from_millis(100),
        "a gap in the mix: {after:?}"
    );
}

/// Seconds from `zero` to `t`, below 0 before it.
fn signed(t: Instant, zero: Instant) -> f64 {
    match t.checked_duration_since(zero) {
        Some(d) => d.as_secs_f64(),
        None => -(zero - t).as_secs_f64(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_finishes_the_recording_first() {
    let mut v = Vesper::start("prog-desk-stop").await;
    turned_on(&v).await;
    let record = json!([{"cmd": "record_start", "body": {"channels": [1], "name": "Last"}}]);
    let dir = folder(&commands(&v, record).await);
    let mark = v.fx.dir.join(vesper_server::cantor::again::RUNNING_FILE);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(mark.exists() && dir.join("recording.lock").exists());

    let t0 = Instant::now();
    signal(v.starter.id() as i32, libc::SIGTERM);
    let end = tokio::task::block_in_place(|| v.starter.wait()).unwrap();
    eprintln!(
        "DESK stopped with a recording running: all in {:.2?}",
        t0.elapsed()
    );
    assert!(end.success(), "{end}");
    let log = v.log();
    let at = |r: &str| {
        log.find(&format!("{r} ended with exit code 0"))
            .unwrap_or_else(|| panic!("{r}: {log}"))
    };
    assert!([at("desk"), at("control"), at("node")].is_sorted(), "{log}");
    assert!(!log.contains("killed"), "{log}");
    assert!(
        !dir.join("recording.lock").exists(),
        "the recording is finished"
    );
    assert!(track(&dir).len() > 2 * RATE);
    assert!(!mark.exists(), "nothing to go on with at the next start");
}

/// Vesper's own sound to the desk and the desk's stream bus to Transept, each from one program
/// to the other, also after the desk program was killed. (`VESPER_SOUND_SECS=300` listens on the
/// desk for five minutes instead of three seconds before that.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sound_goes_between_the_programs_both_ways() {
    let fx = fixture("prog-desk-sound");
    sine_input(&fx, "test-sine:740");
    let v = Vesper::start_in(fx, "prog-desk-sound", &[]).await;
    transept_on(v.addr).await;
    // Its own mix muted: a recording with the sine in it carries the desk's.
    let master = "/api/v1/transept/sound/master";
    let muted = Some(json!({"muted": true}));
    ok(&call(v.addr, "PATCH", master, muted).await, 200, "own mix");
    turned_on(&v).await;
    let up = json!([{"cmd": "channel", "body": {"n": 31, "fader": 0.0, "mute": false}}]);
    commands(&v, up).await;
    // (The desk says it after its first 200 blocks: from the send call to the desk's hand.)
    let end = Instant::now() + Duration::from_secs(20);
    let took = loop {
        let log = v.log();
        let line = log
            .lines()
            .find(|l| l.contains("Vesper's sound comes from"));
        if let Some(l) = line {
            break l.to_owned();
        }
        assert!(Instant::now() < end, "Vesper's sound comes: {log}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    eprintln!("DESK Vesper's sound between the real programs: {took}");
    let median = took
        .split("median=")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let ms = match median.strip_suffix("ms") {
        Some(n) => n.parse::<f64>().unwrap(),
        None => {
            median
                .strip_suffix("µs")
                .expect(median)
                .parse::<f64>()
                .unwrap()
                / 1000.0
        }
    };
    assert!(ms < 30.0, "{took}");
    let folder_of = v.fx.dir.join("transept-recordings");
    let h264 = get_json(v.addr, "/api/v1/transept/streams").await["encoder"]["codec"] == "h264";
    let listens = std::env::var("VESPER_SOUND_SECS").map_or(3, |s| s.parse().unwrap());
    for name in ["First", "After the kill"] {
        mix_until(v.addr, "mixed in Cantor", |m| m["cantor"].is_object()).await;
        let level = Some(json!({"levelDb": 0.0, "muted": false}));
        ok(
            &call(v.addr, "PATCH", master, level).await,
            200,
            "the desk's stream bus",
        );

        // On the desk: Vesper's pair, whole.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let start = json!([{"cmd": "record_start", "body": {"channels": [31], "name": name}}]);
        let dir = folder(&commands(&v, start).await);
        let secs = if name == "First" { listens } else { 3 };
        tokio::time::sleep(Duration::from_secs(secs)).await;
        commands(&v, json!([{"cmd": "record_stop", "body": {}}])).await;
        let heard = track(&dir);
        let got = wholeness(&heard);
        // (Without its first and last tenth of a second.)
        let inner = &heard[RATE / 10..heard.len() - RATE / 10];
        let breaks = breaks(inner, STEP * 0.74);
        eprintln!(
            "DESK {name}: Vesper's sound on the desk: {:.2} s, silences {:?}, {breaks} samples off \
             the sine",
            got.secs, got.silences
        );
        assert!(got.secs > 2.0, "{}", got.secs);

        // And from the desk to Transept.
        if h264 {
            let file = record(v.addr, &folder_of, name, 3).await;
            let (sound, peak) = sound_of(&file);
            let hz = pitch(&sound, 2);
            eprintln!("DESK {name}: the desk's stream bus in Transept: peak {peak:.2}, {hz:.0} Hz");
            let (endpoint, desk) = (v.endpoint.clone(), v.pid("desk").await);
            let state = get_json(v.addr, CANTOR).await;
            let sent = tokio::task::spawn_blocking(move || {
                let node = Node::connect_to(&endpoint, "Probe").unwrap();
                let every: Vec<u16> = (0..64).collect();
                [&[62, 63][..], &[0, 1], &every].map(|c| desk_sent(&node, desk, &state, c))
            });
            let sent = sent.await.unwrap();
            eprintln!("DESK {name}: the desk sends: {sent:?}");
            assert!(peak > 0.1, "Transept hears no desk: {sent:?}");
            assert!((hz - 740.0).abs() < 15.0, "{hz} Hz");
        } else {
            eprintln!("SKIPPED (Transept's recordings): no H.264 encoder on this machine");
        }
        if name == "First" {
            let desk = v.pid("desk").await;
            signal(desk, libc::SIGKILL);
            v.until("the desk is back", 30, |p| {
                of(p, "desk")["state"] == "running" && pid_of(p, "desk") != Some(desk)
            })
            .await;
            cantor_until(&v, "the desk mixes", 20, |s| s["status"]["running"] == true).await;
        }
    }
}

/// What the operators' headphones get, sample by sample: the stream (left), and when each piece
/// came with where it ends in it.
#[derive(Default)]
struct Heard {
    left: Vec<f32>,
    came: Vec<(Instant, usize)>,
}

/// Listens to `/transept/sound/monitor` until `stop`.
async fn listened(addr: std::net::SocketAddr, stop: Arc<AtomicBool>) -> Heard {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let url = format!("ws://{addr}/api/v1/transept/sound/monitor");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let (mut heard, mut first) = (Heard::default(), None);
    while !stop.load(Ordering::Relaxed) {
        let m = tokio::time::timeout(Duration::from_secs(5), ws.next()).await;
        let Message::Binary(b) = m.expect("the stream goes on").unwrap().unwrap() else {
            continue;
        };
        let (h, pcm) = protocol::TranseptMonitorHeader::decode(&b).unwrap();
        let at = (h.sequence - *first.get_or_insert(h.sequence)) as usize;
        assert_eq!(at, heard.left.len(), "nothing lost on the way here");
        let left = pcm.as_chunks::<4>().0.iter();
        (heard.left).extend(left.map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0));
        heard.came.push((Instant::now(), heard.left.len()));
    }
    heard
}

/// The desk killed while the stream has its sound: how soon Transept's own mix (12 dB quieter
/// here) is there, and that neither the change nor the way back is a gap or a click.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_desk_killed_the_stream_has_transept_s_own_mix_at_once() {
    let fx = fixture("prog-desk-stream");
    sine_input(&fx, "test-sine:740");
    let v = Vesper::start_in(fx, "prog-desk-stream", &[]).await;
    transept_on(v.addr).await;
    let master = "/api/v1/transept/sound/master";
    let quiet = Some(json!({"levelDb": -12.0}));
    ok(&call(v.addr, "PATCH", master, quiet).await, 200, "own mix");
    turned_on(&v).await;
    let up = json!([{"cmd": "channel", "body": {"n": 31, "fader": 0.0, "mute": false}}]);
    commands(&v, up).await;
    mix_until(v.addr, "mixed in Cantor", |m| m["cantor"].is_object()).await;
    let level = Some(json!({"levelDb": 0.0, "muted": false}));
    ok(&call(v.addr, "PATCH", master, level).await, 200, "the bus");
    tokio::time::sleep(Duration::from_secs(3)).await;

    let stop = Arc::new(AtomicBool::new(false));
    let heard = tokio::spawn(listened(v.addr, stop.clone()));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let desk = v.pid("desk").await;
    let killed = Instant::now();
    signal(desk, libc::SIGKILL);
    v.until("the desk is back", 30, |p| {
        of(p, "desk")["state"] == "running" && pid_of(p, "desk") != Some(desk)
    })
    .await;
    mix_until(v.addr, "mixed in Cantor", |m| m["cantor"].is_object()).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    stop.store(true, Ordering::Relaxed);
    let heard = heard.await.unwrap();

    // The peak of every 5 ms.
    const W: usize = RATE / 200;
    let peaks: Vec<f32> = (heard.left.as_chunks::<W>().0.iter())
        .map(|w| w.iter().fold(0.0, |m, s| s.abs().max(m)))
        .collect();
    let at = heard.came.iter().rfind(|c| c.0 <= killed).unwrap().1;
    let (loud, k) = (peaks[at / W - 100..at / W].iter(), at / W);
    let loud = loud.copied().fold(0.0, f32::max);
    assert!(loud > 0.1, "the desk's sound: {loud}");
    let own = |p: &f32| (0.2..0.32).contains(&(p / loud));
    let ms = |w: usize| w as f64 * 5.0;
    let went = (k..peaks.len()).find(|w| peaks[*w..(*w + 10).min(peaks.len())].iter().all(own));
    let went = went.expect("Transept's own mix is heard");
    let back = (went..peaks.len()).find(|w| peaks[*w] > 0.9 * loud);
    let back = back.expect("the desk's sound is heard again");
    let silent =
        |from: usize, to: usize| ms(peaks[from..to].iter().filter(|p| **p < 0.1 * loud).count());
    // How far off the tone's course a sample is, and how often by much.
    let clicks = |from: usize, to: usize| {
        let k = 2.0 * (STEP * 0.74).cos();
        let off = heard.left[from * W..to * W].windows(3);
        let off = off.map(|w| (f64::from(w[2]) - k * f64::from(w[1]) + f64::from(w[0])).abs());
        off.fold((0.0f64, 0), |(m, n), x| {
            (m.max(x), n + usize::from(x > 0.01))
        })
    };
    // When, in ms after the desk was killed, and by how much.
    let k2 = 2.0 * (STEP * 0.74).cos();
    for (i, w) in heard.left[(k - 20) * W..].windows(3).enumerate() {
        let off = f64::from(w[2]) - k2 * f64::from(w[1]) + f64::from(w[0]);
        if off.abs() > 0.01 {
            let at = i as f64 / RATE as f64 * 1000.0 - ms(20);
            eprintln!("CLICK at {at:.2} ms: {off:.3}, samples {w:.4?}");
        }
    }
    let end = peaks.len();
    let (away, returned) = (clicks(k - 20, went + 20), clicks(went + 20, end));
    // (Both mixes are the same tone here, the desk's later: in the fade to the own mix and the
    // 100 ms crossfade back they can cancel each other out, for up to 5 and 10 ms. That is no gap;
    // anything longer or outside the fades is.)
    let fades = (went.saturating_sub(8).max(k), back.saturating_sub(20));
    let cancelled = (silent(fades.0, went), silent(fades.1.max(went + 20), back));
    let but = |all: f64, c: f64, most: f64| if c <= most { all - c } else { all };
    let gaps = (
        but(silent(k, went + 20), cancelled.0, 5.0),
        but(silent(went + 20, end), cancelled.1, 10.0),
    );
    eprintln!(
        "DESK killed, the stream: Transept's own mix after {} ms, the desk's again after {} ms; \
         silent for {} ms going and {} ms coming back (cancelled in the fades: \
         {cancelled:?} ms); clicks (the largest, how many): {away:.3?} going, {returned:.3?} coming \
         back; the desk's level {loud:.2}",
        ms(went - k),
        ms(back - k),
        gaps.0,
        gaps.1
    );
    assert!(ms(went - k) < 150.0, "{} ms", ms(went - k));
    assert_eq!(gaps, (0.0, 0.0), "no gap");
    assert_eq!((away.1, returned.1), (0, 0), "no click");
}

/// What is fed into the desk in process, on IDN's desk with the machine's Node: Vesper's sound
/// and the PC's talkback microphone, each on a shown channel, heard on the main mix. In one
/// process, as the server was before it had programs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_fed_is_heard_in_one_process_too() {
    let fx = fixture("prog-desk-one");
    sine_input(&fx, "test-sine:740");
    let v = Vesper::start_in(fx, "prog-desk-one", &["--one-process"]).await;
    let end = Instant::now() + Duration::from_secs(20);
    while get_json(v.addr, "/api/v1/site").await["idnNode"]["mode"] != "hosted" {
        assert!(Instant::now() < end, "the machine's Node");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    turned_on(&v).await;
    let stop = Arc::new(AtomicBool::new(false));
    let talk = crate::cantor_live::feed_tone(v.addr, stop.clone());
    let talkback = protocol::CANTOR_TALKBACK_INPUT;
    let mut heard = Vec::new();
    // (Each alone on the main mix.)
    for (what, on, off) in [("Vesper's sound", 31, 5), ("the PC's microphone", 5, 31)] {
        commands(
            &v,
            json!([
                {"cmd": "channel", "body": {"n": 5, "source": talkback, "shown": true}},
                {"cmd": "channel", "body": {"n": on, "fader": 0.0, "mute": false}},
                {"cmd": "channel", "body": {"n": off, "mute": true}},
            ]),
        )
        .await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let state = get_json(v.addr, CANTOR).await;
        let active = state["desk"]["active"][on - 1].clone();
        let (endpoint, pid) = (v.endpoint.clone(), v.starter.id() as i32);
        let sent = tokio::task::spawn_blocking(move || {
            let node = Node::connect_to(&endpoint, "Probe").unwrap();
            desk_sent(&node, pid, &state, &[0, 1])
        });
        let sent = sent.await.unwrap();
        eprintln!("DESK one process, {what}: active {active}, {sent}");
        heard.push((what, active == true && sent.contains("bus:0")));
    }
    stop.store(true, Ordering::Relaxed);
    let _ = talk.await;
    assert!(heard.iter().all(|(_, h)| *h), "{heard:?}");
}

/// The gate is in the control program: without a key none of the desk's routes answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nobody_reaches_the_desk_program_without_a_key() {
    use vesper_server::cantor::access::ROUTES;
    let fx = with_cantor("prog-desk-gate");
    let v = Vesper::start_in(fx, "prog-desk-gate", &["--no-trust-localhost"]).await;
    let end = Instant::now() + Duration::from_secs(60);
    while !v.log().contains("desk is ready") {
        assert!(Instant::now() < end, "the desk program runs");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for (route, methods) in ROUTES {
        let path = route.replace("{name}", "Sunday").replace("{id}", "1");
        for m in *methods {
            let r = http(v.addr, m.as_str(), &format!("/api/v1{path}"), &[], None).await;
            // (A phone's own routes check its code or credential themselves.)
            let phones = path.ends_with("/voice/enrol") || path.ends_with("/voice/session");
            assert!(
                r.status == 401 || (phones && (400..500).contains(&r.status)),
                "{m} {path}: {}",
                r.status
            );
        }
    }
}

//! IDN's desk (`idn_mixer::Console`) by itself, nothing of Vesper's: a channel on an input that
//! is fed in process (`Console::feed`), as Vesper's sound is, with and without the machine's IDN
//! Node. `feed` says: "A channel plays a fed input when its `source` points at that desk input
//! and the channel is shown". Synthetic tone.
//!
//! Fails with IDN v0.4.56-Beta91 (reported): with a Node the channel stays parked and silent.
//! Left failing until a release has it fixed.

use idn_mixer::{Console, ConsoleConfig};
use idn_open_protocol::node::Node;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const INPUT: usize = 63;
const CHANNEL: usize = 31;

/// The main mix's peak over a second with a tone at half scale fed, and whether the state calls
/// the channel active. `again`: the channel is parked and shown once more while it is fed.
fn fed(node: Option<Arc<Node>>, input: usize, channel: usize, again: bool) -> (f32, bool) {
    let dir = tempfile::tempdir().unwrap();
    let desk = Console::start(ConsoleConfig {
        name: "Fed".into(),
        channels: 32,
        inputs: 64,
        rate: Some(48_000),
        state_dir: Some(dir.path().to_path_buf()),
        mdns: Some(false),
        secure: node.as_ref().map(|n| n.secure_config()),
        node,
        ..Default::default()
    })
    .unwrap();
    let on = json!({"source": input, "shown": true, "mute": false, "fader": 0.0});
    desk.channel(channel, &on).unwrap();
    let peak = Arc::new(Mutex::new(0f32));
    let p = peak.clone();
    let _tap = desk.output().tap(move |f| {
        if let Some(c) = f.audio.first() {
            let mut p = p.lock().unwrap();
            *p = c.iter().fold(*p, |m, v| m.max(v.abs()));
        }
    });
    let tone: Vec<f32> = (0..480)
        .map(|i| 0.5 * (i as f32 * std::f32::consts::TAU / 48.0).sin())
        .collect();
    let start = Instant::now();
    for n in 0..300u32 {
        desk.feed("Tone", input, 48_000, &[tone.clone(), tone.clone()])
            .unwrap();
        if again && n == 100 {
            desk.channel(channel, &json!({"shown": false})).unwrap();
            desk.channel(channel, &json!({"shown": true})).unwrap();
        }
        if n == 200 {
            *peak.lock().unwrap() = 0.0;
        }
        let due = start + Duration::from_millis(10) * (n + 1);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
    }
    let active = desk.state()["active"][channel - 1] == true;
    let peak = *peak.lock().unwrap();
    (peak, active)
}

#[test]
fn a_fed_channel_is_heard_with_a_node_too() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("node.toml"), "auto_site = false\n").unwrap();
    let endpoint = std::env::temp_dir()
        .join(format!("vesper-fed-{}.sock", std::process::id()))
        .to_string_lossy()
        .into_owned();
    let idn = vesper_idn_host::Idn {
        carrier: None,
        auto_switch: Some(false),
        link_api: None,
        endpoint: None,
    };
    let _hosted = idn.start_at(dir.path(), &endpoint).expect("a Node starts");
    let node = Arc::new(Node::connect_to(&endpoint, "Fed test").expect("connects to it"));

    let alone = fed(None, INPUT, CHANNEL, false);
    let with = fed(Some(node.clone()), INPUT, CHANNEL, false);
    let again = fed(Some(node.clone()), INPUT, CHANNEL, true);
    let first = fed(Some(node), 1, 1, false);
    eprintln!(
        "FED (main's peak, the channel active): no Node {alone:?}; a Node {with:?}; parked and \
         shown again {again:?}; input 1 on channel 1 {first:?}"
    );
    assert!(alone.0 > 0.1 && alone.1, "without a Node: {alone:?}");
    assert!(with.0 > 0.1 && with.1, "with a Node: {with:?}");
}

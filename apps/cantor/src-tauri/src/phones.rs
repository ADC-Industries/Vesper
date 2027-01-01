//! The engineer's headphones as **IDN media** (`docs/CANTOR-PLAN.md`, "Headphones as IDN
//! media"): the desk's headphone bus received through this PC's IDN Node and played on the
//! output device chosen in Config (else the system's default), with IDN's own low-latency
//! playback, instead of 16-bit chunks over the headphones WebSocket.
//!
//! - **Where from:** the server's headphones socket opened with `format=idn` names the desk's
//!   IDN source (`HOST (Cantor)`) and the two of its channels the output patch gives the
//!   headphone bus (`CantorHeadphonesMessage`); the webview passes them to [`phones_open`].
//! - **The Node:** the one the Vesper Launcher hosts for this PC's link (its endpoint in
//!   `GET /launcher/v1/link`, `nodeEndpoint`), else the machine's own (`Node::connect` finds
//!   it). Its `secure_config` and `link_config` let the input take the site's encrypted
//!   sources; on the server's own machine IDN takes the sound from the desk's shared memory by
//!   itself (`machine/1`).
//! - **A Node that went away:** the Launcher's Node is named per Launcher process and per
//!   link start, so after a Launcher restart or update the connection held points at a Node
//!   that is gone. Each `node()` asks the Launcher first and connects again when its Node is
//!   another one ([`still_current`]); [`NodeInfo::generation`] tells the webview a renewed
//!   connection from the one its headphones failed on, so it can go back to IDN media.
//! - **Receiving:** one IDN `Input`, sound only (`receive_video` off), asking for those two
//!   channels alone (`audio_channels`, IDN's `channels/1`: the source sends no others), told
//!   it is a sound card (`kind`, so the desk's `listeners` shows it as one). It runs on a
//!   thread of its own, which also owns the playback (some audio systems tie a device's
//!   stream to the thread that opened it).
//! - **Playing:** `idn_audio::Playback` on the chosen device with IDN's low-latency monitoring
//!   settings (a small device buffer, [`LATENCY_MS`], the device run at the desk's rate); each
//!   block is played by the numbers of its samples (`Playback::timed`, the block's `account`;
//!   one without is counted as it arrives), at the lowest delay the way here allows. The volume is applied
//!   here, copying the two channels into buffers kept from block to block (the same law as the
//!   browser's player).
//! - **Status** on a Tauri channel as JSON: `{"state": "connecting" | "connected" | "live" |
//!   "lost" | "failed", "message"?, "via"?, "delayMs"?, "missing"?}`; `live`
//!   comes with the first sound and then about once a second with the playback's figures. The
//!   webview falls back to the headphones socket's sound when it fails, is lost for a few
//!   seconds or no sound comes (`apps/cantor/src/lib/phonesSwitch.ts`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use idn_audio::timed::TimedIn;
use idn_audio::{DeviceState, Playback, PlaybackConfig};
use idn_open_protocol::input::{ConnectionState, Input, InputConfig, InputEvent};
use idn_open_protocol::node::routing::ReceiverKind;
use idn_open_protocol::node::Node;
use idn_sound::counted::{stamp_of, CountSettings, Counted};
use serde::Serialize;
use serde_json::json;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::Manager;

/// This program's name at the Node and as the source's receiver.
pub const APP_NAME: &str = "Vesper Cantor";

/// What the output device is asked for, ms: a buffer of about a quarter of it, at least 5 ms.
/// The delay itself is what the way from the desk needs.
pub const LATENCY_MS: u32 = 10;

/// The desk's rate: the device is asked to run at it, so nothing is converted.
pub const DESK_RATE: u32 = 48_000;

/// Blocks of sound that may wait unread before the oldest are dropped (the desk sends a block
/// every 0.67–5.3 ms; this is well over the playback's buffer).
const QUEUE: usize = 64;

/// How long one wait for the input's next event lasts (the stop flag is looked at between).
const WAIT: Duration = Duration::from_millis(50);

/// How often a playing receiver reports its figures.
const REPORT_EVERY: Duration = Duration::from_secs(1);

/// The volume's gain: 0–100 as the browser's player has it (`volumeGain`: the square of the
/// fraction, so the bottom of the slider is fine-grained).
pub fn volume_gain(volume: u32) -> f32 {
    let x = volume.min(100) as f32 / 100.0;
    x * x
}

/// The block's channels `l` and `r` scaled by `gain` into `out`'s two buffers (kept from block
/// to block, so nothing is allocated once they are big enough; the block's own buffers go back
/// to the input when it is dropped).
pub fn copy_pair(
    out: &mut [Vec<f32>; 2],
    channels: &[Vec<f32>],
    (l, r): (usize, usize),
    gain: f32,
) {
    for (o, i) in out.iter_mut().zip([l, r]) {
        o.clear();
        o.extend(channels[i].iter().map(|s| s * gain));
    }
}

/// The headphones' two channels in a received block: the source's `want` (left, right) as
/// the block holds them (`source_channels`, `None`: every channel of the source in order).
/// `None` when the block lacks one of them.
pub fn pick_pair(
    source_channels: Option<&[u16]>,
    held: usize,
    want: (u16, u16),
) -> Option<(usize, usize)> {
    let at = |c: u16| match source_channels {
        Some(list) => list.iter().position(|&s| s == c),
        None => Some(c as usize),
    };
    let (l, r) = (at(want.0)?, at(want.1)?);
    (l < held && r < held).then_some((l, r))
}

/// An output device to choose in Config.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OutputChoice {
    /// What `phones_open` takes as the device ("" the system's default).
    pub id: String,
    pub label: String,
}

/// The choices for the output devices `(name, id, is the default)`: the system's default
/// first, then each device by its name (with its identifier where names repeat: ALSA lists
/// many entries under one name).
pub fn output_choices(devices: &[(String, String, bool)]) -> Vec<OutputChoice> {
    let mut out = vec![OutputChoice {
        id: String::new(),
        label: "This computer's default output".into(),
    }];
    for (name, id, default) in devices {
        let repeated = devices.iter().filter(|(n, _, _)| n == name).count() > 1;
        let mut label = if repeated && !id.is_empty() {
            format!("{name} ({id})")
        } else {
            name.clone()
        };
        if *default {
            label.push_str(" · default");
        }
        let id = if id.is_empty() {
            name.clone()
        } else {
            id.clone()
        };
        if out.iter().any(|o| o.id == id) {
            continue;
        }
        out.push(OutputChoice { id, label });
    }
    out
}

/// A status message.
fn status(state: &str, message: Option<&str>, via: Option<&str>) -> serde_json::Value {
    let mut v = json!({ "state": state });
    if let Some(m) = message {
        v["message"] = json!(m);
    }
    if let Some(m) = via {
        v["via"] = json!(m);
    }
    v
}

fn send(channel: &Channel<InvokeResponseBody>, v: serde_json::Value) -> bool {
    channel
        .send(InvokeResponseBody::Json(v.to_string()))
        .is_ok()
}

/// Which Node this app receives through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeVia {
    /// The Node the Launcher hosts for this PC's link.
    Launcher,
    /// The machine's own Node (a Vesper server or Mosaic Display hosts it, or an installed one).
    Machine,
}

/// What `phones_node` answers.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeInfo {
    pub via: NodeVia,
    /// The machine's name at the Node.
    pub device: String,
    /// Which connection to a Node this is: a new number whenever the connection is made again
    /// (the Launcher restarted, its link moved: [`still_current`]), so the webview can tell a
    /// renewed Node from the one IDN media failed on.
    pub generation: u64,
}

/// What this PC's Vesper Launcher says of the IDN Node it hosts for the PC's link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherNode {
    /// It hosts one, at this endpoint.
    Hosts(String),
    /// It answered and hosts none (no link, or the link is the machine's Node).
    NoNode,
    /// It didn't answer (not installed, stopped, restarting).
    NoAnswer,
}

/// [`LauncherNode`] from the Launcher's answer to `GET /launcher/v1/link`.
pub fn launcher_node_of(answer: Result<protocol::LauncherLink, String>) -> LauncherNode {
    match answer {
        Ok(l) => match l.node_endpoint.filter(|e| !e.is_empty()) {
            Some(ep) => LauncherNode::Hosts(ep),
            None => LauncherNode::NoNode,
        },
        Err(_) => LauncherNode::NoAnswer,
    }
}

/// Whether the Node connection held (made through `via`, to `endpoint`) is still the one to
/// use, given what the Launcher says now. The Launcher's Node lives in the Launcher's process
/// and its endpoint is named per process and per link start, so a Launcher that restarted, or
/// whose link started again, has a Node under another name: IDN's client only reconnects to
/// the name it had, so that connection is dropped and made again. The machine's Node keeps
/// its endpoint (IDN's client reconnects to it by itself): kept unless the Launcher now hosts
/// one, which is preferred; not again for the Launcher's endpoint that was tried and failed
/// when this connection was made (`tried`), or every call would connect anew.
pub fn still_current(
    via: NodeVia,
    endpoint: &str,
    tried: Option<&str>,
    launcher: &LauncherNode,
) -> bool {
    match (via, launcher) {
        (NodeVia::Launcher, LauncherNode::Hosts(now)) => now == endpoint,
        (NodeVia::Launcher, _) => false,
        (NodeVia::Machine, LauncherNode::Hosts(now)) => tried == Some(now.as_str()),
        (NodeVia::Machine, _) => true,
    }
}

/// The Node connection held, how it was made and its number ([`NodeInfo::generation`]).
struct Held {
    node: Arc<Node>,
    via: NodeVia,
    generation: u64,
    /// The Launcher's endpoint that didn't connect when this one was made (see
    /// [`still_current`]).
    tried: Option<String>,
}

/// The receiver playing now.
struct Receiver {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Receiver {
    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The thread ends within one wait; not joined here (a command mustn't block on it).
        drop(self.thread.take());
    }
}

/// The app's headphones: the Node connection, the receiver and the volume.
pub struct Phones {
    node: Mutex<Option<Held>>,
    /// The last [`Held::generation`] given.
    generation: AtomicU64,
    receiver: Mutex<Option<Receiver>>,
    /// 0–100.
    volume: Arc<AtomicU32>,
}

impl Default for Phones {
    fn default() -> Self {
        Phones {
            node: Mutex::default(),
            generation: AtomicU64::new(0),
            receiver: Mutex::default(),
            volume: Arc::new(AtomicU32::new(70)),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Phones {
    /// The Node, connected at the first call and again whenever the one held is no longer the
    /// one to use ([`still_current`]); with its connection's number (blocking).
    fn node(&self) -> Result<(Arc<Node>, NodeVia, u64), String> {
        let launcher = launcher_node_of(crate::launcher::link_here());
        let mut held = lock(&self.node);
        if let Some(h) = held.as_ref() {
            if still_current(h.via, h.node.endpoint(), h.tried.as_deref(), &launcher) {
                return Ok((h.node.clone(), h.via, h.generation));
            }
            *held = None;
        }
        let (node, via, tried) = connect_node(&launcher)?;
        if node.awaiting_approval() {
            return Err("this PC's IDN Node holds Cantor back until it is allowed".into());
        }
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        *held = Some(Held {
            node: node.clone(),
            via,
            generation,
            tried,
        });
        Ok((node, via, generation))
    }
}

/// The Launcher's Node for this PC's link, else the machine's; with the Launcher's endpoint
/// that was tried and didn't connect, if any.
fn connect_node(launcher: &LauncherNode) -> Result<(Arc<Node>, NodeVia, Option<String>), String> {
    let mut why = Vec::new();
    let mut tried = None;
    match launcher {
        LauncherNode::Hosts(ep) => match Node::connect_to(ep, APP_NAME) {
            Ok(n) => return Ok((Arc::new(n), NodeVia::Launcher, None)),
            Err(e) => {
                why.push(format!("the Launcher's IDN Node: {e}"));
                tried = Some(ep.clone());
            }
        },
        LauncherNode::NoNode => {}
        LauncherNode::NoAnswer => why.push("no Vesper Launcher answered".to_string()),
    }
    match Node::connect(APP_NAME) {
        Ok(n) => Ok((Arc::new(n), NodeVia::Machine, tried)),
        Err(e) => {
            why.push(format!("this machine's IDN Node: {e}"));
            Err(format!("no IDN Node on this PC ({})", why.join("; ")))
        }
    }
}

/// Connects to this PC's IDN Node (again when the one held went away: [`still_current`])
/// and says which.
#[tauri::command]
pub async fn phones_node(app: tauri::AppHandle) -> Result<NodeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (node, via, generation) = app.state::<Phones>().node()?;
        Ok(NodeInfo {
            via,
            device: node.device_name().to_string(),
            generation,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// This PC's output devices for Config's headphones picker (the default first).
#[tauri::command]
pub async fn phones_outputs() -> Result<Vec<OutputChoice>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let devices = idn_audio::devices().map_err(|e| format!("the sound devices: {e}"))?;
        let list: Vec<(String, String, bool)> = devices
            .into_iter()
            .filter(|d| d.output.is_some() || d.busy)
            .map(|d| (d.name, d.id, d.default_output))
            .collect();
        Ok(output_choices(&list))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Starts playing the headphone bus: the IDN source `source` (a full name, or `host:port`),
/// its channels `channels` (left, right), on output `device` ("" or absent: the system's
/// default) at `volume` (0–100); statuses go to `channel` (see the module's docs). Replaces
/// the receiver before.
#[tauri::command]
pub async fn phones_open(
    app: tauri::AppHandle,
    source: String,
    channels: Vec<u16>,
    device: Option<String>,
    volume: u32,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let source = source.trim().to_string();
    if source.is_empty() {
        return Err("no IDN source named".into());
    }
    let [l, r] = channels[..] else {
        return Err("the headphones need two channels (left, right)".into());
    };
    tauri::async_runtime::spawn_blocking(move || {
        let phones = app.state::<Phones>();
        let (node, _, _) = phones.node()?;
        phones.volume.store(volume.min(100), Ordering::Relaxed);
        let cfg = input_config(&source, &[l, r], Some(&node));
        let play = PlaybackConfig {
            device: device.filter(|d| !d.trim().is_empty()),
            latency_ms: LATENCY_MS,
            sample_rate: Some(DESK_RATE),
            channels: Some(2),
            ..PlaybackConfig::default()
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (s, v) = (stop.clone(), phones.volume.clone());
        let thread = std::thread::Builder::new()
            .name("cantor-phones".into())
            .spawn(move || receive(cfg, play, (l, r), &channel, &s, &v))
            .map_err(|e| e.to_string())?;
        let old = lock(&phones.receiver).replace(Receiver {
            stop,
            thread: Some(thread),
        });
        if let Some(old) = old {
            old.stop();
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The volume from now on (0–100).
#[tauri::command]
pub fn phones_volume(state: tauri::State<'_, Phones>, volume: u32) {
    state.volume.store(volume.min(100), Ordering::Relaxed);
}

/// Stops playing.
#[tauri::command]
pub fn phones_close(state: tauri::State<'_, Phones>) {
    let r = lock(&state.receiver).take();
    if let Some(r) = r {
        r.stop();
    }
}

/// The input's settings for the headphones: sound only, the two channels alone, a sound card,
/// the Node's encryption and link when there is one.
pub fn input_config(source: &str, pair: &[u16; 2], node: Option<&Node>) -> InputConfig {
    let mut cfg = InputConfig::new(source);
    cfg.receiver_name = APP_NAME.into();
    cfg.receive_video = false;
    cfg.audio_channels = Some(pair.to_vec());
    cfg.kind = Some(ReceiverKind::SoundCard);
    cfg.queue = QUEUE;
    if let Some(n) = node {
        cfg.secure = Some(n.secure_config());
        cfg.link = Some(n.link_config());
    }
    cfg
}

/// The receiver's thread: opens the input and the device, plays until stopped, the device is
/// lost or the webview is gone.
fn receive(
    cfg: InputConfig,
    play: PlaybackConfig,
    want: (u16, u16),
    channel: &Channel<InvokeResponseBody>,
    stop: &AtomicBool,
    volume: &AtomicU32,
) {
    if !send(channel, status("connecting", None, None)) {
        return;
    }
    let input = match Input::open(cfg) {
        Ok(i) => i,
        Err(e) => {
            send(channel, status("failed", Some(&e.to_string()), None));
            return;
        }
    };
    let playback = match Playback::start(&play) {
        Ok(p) => p,
        Err(e) => {
            send(
                channel,
                status(
                    "failed",
                    Some(&format!("the headphones output didn't open: {e}")),
                    None,
                ),
            );
            return;
        }
    };
    let mut timed = playback.timed();
    let mut count = Counted::new(CountSettings::default());
    let mut live = false;
    let mut reported = Instant::now();
    let mut both: [Vec<f32>; 2] = Default::default();
    while !stop.load(Ordering::Relaxed) {
        let ok = match input.recv(WAIT) {
            Some(InputEvent::State(s)) => match s {
                ConnectionState::Connecting => send(channel, status("connecting", None, None)),
                ConnectionState::Connected(_) | ConnectionState::Routed { .. } => {
                    count.another_connection();
                    send(channel, status("connected", None, None))
                }
                ConnectionState::Lost(why) => {
                    live = false;
                    send(channel, status("lost", Some(&why), None))
                }
            },
            Some(InputEvent::Audio(a)) => {
                let source = a.source_channels();
                let Some(pair) = pick_pair(source.as_deref(), a.channels.len(), want) else {
                    continue;
                };
                let gain = volume_gain(volume.load(Ordering::Relaxed));
                copy_pair(&mut both, &a.channels, pair, gain);
                let account = a.account.unwrap_or_else(|| {
                    count.account(
                        stamp_of(a.header.timestamp),
                        a.header.sample_rate,
                        both[0].len(),
                        idn_audio::timed::now().0,
                    )
                });
                timed.over(a.trip);
                timed.arrived(&account, &both);
                if !live || reported.elapsed() >= REPORT_EVERY {
                    live = true;
                    reported = Instant::now();
                    send(channel, live_status(&timed, a.via))
                } else {
                    true
                }
            }
            _ => true,
        };
        if !ok {
            break; // the webview is gone
        }
        if live && playback.status().state == DeviceState::Lost {
            let why = playback.status().text;
            send(
                channel,
                status(
                    "failed",
                    Some(&format!("the headphones output stopped: {why}")),
                    None,
                ),
            );
            break;
        }
    }
}

/// `live` with the playback's figures: the delay from the desk to the ear, and the samples that
/// came too late.
fn live_status(timed: &TimedIn, via: &str) -> serde_json::Value {
    let mut v = status("live", None, Some(via));
    if let Some(ns) = timed.played_ns() {
        v["delayMs"] = json!((ns as f64 / 100_000.0).round() / 10.0);
    }
    v["missing"] = json!(timed.missing_samples());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_held_is_dropped_when_the_launchers_node_is_another() {
        let ep = r"\\.\pipe\vesper-link-100-0";
        let hosts = |e: &str| LauncherNode::Hosts(e.to_string());
        // The Launcher's Node, still the same: kept.
        assert!(still_current(NodeVia::Launcher, ep, None, &hosts(ep)));
        // The Launcher restarted (another process) or its link started again: dropped.
        assert!(!still_current(
            NodeVia::Launcher,
            ep,
            None,
            &hosts(r"\\.\pipe\vesper-link-200-0")
        ));
        assert!(!still_current(
            NodeVia::Launcher,
            ep,
            None,
            &hosts(r"\\.\pipe\vesper-link-100-1")
        ));
        // The Launcher stopped (its Node with it), or its link moved to the machine's Node.
        assert!(!still_current(
            NodeVia::Launcher,
            ep,
            None,
            &LauncherNode::NoAnswer
        ));
        assert!(!still_current(
            NodeVia::Launcher,
            ep,
            None,
            &LauncherNode::NoNode
        ));
        // The machine's Node keeps its endpoint (IDN reconnects to it): kept, unless the
        // Launcher now hosts one, which is preferred.
        let machine = r"\\.\pipe\idn-node";
        assert!(still_current(
            NodeVia::Machine,
            machine,
            None,
            &LauncherNode::NoAnswer
        ));
        assert!(still_current(
            NodeVia::Machine,
            machine,
            None,
            &LauncherNode::NoNode
        ));
        assert!(!still_current(NodeVia::Machine, machine, None, &hosts(ep)));
        // ... but not again for the Launcher's endpoint that failed when it was made (a
        // Node the app may not reach): only for another one.
        assert!(still_current(
            NodeVia::Machine,
            machine,
            Some(ep),
            &hosts(ep)
        ));
        assert!(!still_current(
            NodeVia::Machine,
            machine,
            Some(ep),
            &hosts(r"\\.\pipe\vesper-link-200-0")
        ));
    }

    #[test]
    fn the_launchers_answer_says_which_node_it_hosts() {
        let link = |ep: Option<&str>| protocol::LauncherLink {
            node_endpoint: ep.map(str::to_owned),
            ..Default::default()
        };
        assert_eq!(
            launcher_node_of(Ok(link(Some("/tmp/vesper-link-7-0.sock")))),
            LauncherNode::Hosts("/tmp/vesper-link-7-0.sock".into())
        );
        assert_eq!(launcher_node_of(Ok(link(Some("")))), LauncherNode::NoNode);
        assert_eq!(launcher_node_of(Ok(link(None))), LauncherNode::NoNode);
        assert_eq!(
            launcher_node_of(Err("no Launcher".into())),
            LauncherNode::NoAnswer
        );
    }

    #[test]
    fn the_volume_follows_the_browsers_law() {
        assert_eq!(volume_gain(0), 0.0);
        assert_eq!(volume_gain(100), 1.0);
        assert!((volume_gain(50) - 0.25).abs() < 1e-6);
        assert_eq!(volume_gain(250), 1.0);
        let block = vec![vec![9.0], vec![0.5, -1.0], vec![0.25, 0.0]];
        let mut out: [Vec<f32>; 2] = [vec![7.0; 5], Vec::new()];
        copy_pair(&mut out, &block, (2, 1), 0.5);
        assert_eq!(out, [vec![0.125, 0.0], vec![0.25, -0.5]]);
    }

    #[test]
    fn the_pair_is_found_in_what_the_block_holds() {
        // The source sent only the two asked for, in that order.
        assert_eq!(pick_pair(Some(&[50, 51]), 2, (50, 51)), Some((0, 1)));
        // Asked right before left.
        assert_eq!(pick_pair(Some(&[51, 50]), 2, (50, 51)), Some((1, 0)));
        // A source that sends everything (an NDI one).
        assert_eq!(pick_pair(None, 64, (50, 51)), Some((50, 51)));
        assert_eq!(pick_pair(None, 8, (50, 51)), None);
        assert_eq!(pick_pair(Some(&[50]), 1, (50, 51)), None);
    }

    #[test]
    fn output_choices_put_the_default_first_and_tell_repeated_names_apart() {
        let devs = vec![
            ("Speakers".to_string(), "hw:CARD=A,DEV=0".to_string(), true),
            (
                "USB Headset".to_string(),
                "hw:CARD=B,DEV=0".to_string(),
                false,
            ),
            (
                "USB Headset".to_string(),
                "plughw:CARD=B,DEV=0".to_string(),
                false,
            ),
            ("Speakers".to_string(), "hw:CARD=A,DEV=0".to_string(), true),
        ];
        let c = output_choices(&devs);
        assert_eq!(c[0].id, "");
        assert_eq!(c.len(), 4, "{c:?}");
        assert_eq!(c[1].id, "hw:CARD=A,DEV=0");
        assert!(c[1].label.ends_with("· default"), "{c:?}");
        assert_eq!(c[2].label, "USB Headset (hw:CARD=B,DEV=0)");
        assert_eq!(c[3].label, "USB Headset (plughw:CARD=B,DEV=0)");
        let c = output_choices(&[("Built-in".into(), String::new(), false)]);
        assert_eq!(c[1].id, "Built-in");
        assert_eq!(c[1].label, "Built-in");
    }

    #[test]
    fn the_input_takes_sound_only_and_the_two_channels() {
        let cfg = input_config("BOX (Cantor)", &[50, 51], None);
        assert!(!cfg.receive_video);
        assert_eq!(cfg.audio_channels, Some(vec![50, 51]));
        assert!(matches!(cfg.kind, Some(ReceiverKind::SoundCard)));
        assert_eq!(cfg.receiver_name, APP_NAME);
        assert!(cfg.secure.is_none());
    }

    /// A synthetic IDN source in this process received as the app receives the desk's: four
    /// channels sent, the two asked for arrive alone and convert (IDN's `Publisher`/`Output`
    /// and `Input` as INTEGRATION.md shows them; no Node, nothing encrypted, no sound device).
    #[test]
    fn a_synthetic_idn_source_is_received_two_channels_of_it() {
        use idn_open_protocol::api::{
            AudioBlock, AudioOptions, Output, OutputConfig, Publisher, PublisherConfig,
        };

        let publisher = Publisher::new(PublisherConfig::default()).expect("a publisher");
        let name = format!("Cantor phones test {}", std::process::id());
        let out = Output::new(&publisher, OutputConfig::new(&name)).expect("an output");
        let full = publisher.full_name(&name);
        let sender = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                // 2 ms blocks, each channel its own level: 0.1, 0.2, 0.3, 0.4.
                let chans: Vec<Vec<f32>> = (1..=4).map(|c| vec![c as f32 / 10.0; 96]).collect();
                if out
                    .send_audio(AudioBlock::new(DESK_RATE, chans), AudioOptions::default())
                    .is_err()
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let input = Input::open(input_config(&full, &[2, 3], None)).expect("the input opens");
        let until = Instant::now() + Duration::from_secs(15);
        let mut got = None;
        while Instant::now() < until && got.is_none() {
            if let Some(InputEvent::Audio(a)) = input.recv(WAIT) {
                let source = a.source_channels();
                let Some(pair) = pick_pair(source.as_deref(), a.channels.len(), (2, 3)) else {
                    continue;
                };
                let mut both: [Vec<f32>; 2] = Default::default();
                copy_pair(&mut both, &a.channels, pair, volume_gain(50));
                got = Some((a.header.sample_rate, both));
            }
        }
        let (rate, both) = got.expect("sound from the synthetic source");
        assert_eq!(rate, DESK_RATE);
        assert!(!both[0].is_empty() && both[0].len() == both[1].len());
        // Channels 2 and 3 (0.3, 0.4) at a quarter's gain; lossless float audio by default.
        assert!(
            both[0].iter().all(|s| (s - 0.075).abs() < 1e-3),
            "{:?}",
            &both[0][..4]
        );
        assert!(
            both[1].iter().all(|s| (s - 0.1).abs() < 1e-3),
            "{:?}",
            &both[1][..4]
        );
        drop(input);
        let _ = sender.join();
    }
}

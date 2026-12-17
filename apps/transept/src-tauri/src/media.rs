//! Transept's previews as **IDN media** (`docs/TRANSEPT-PLAN.md`, "Previews as IDN media"):
//! Program, Preview and the multiview received from the switcher engine's IDN sources through
//! this PC's IDN Node, and handed to the webview.
//!
//! - **The Node:** the one the Vesper Launcher hosts for this PC's link (its endpoint in
//!   `GET /launcher/v1/link`, `nodeEndpoint`), else the machine's own (a Vesper server or
//!   Mosaic Display on this PC hosts it on the machine's endpoint, which IDN's
//!   `Node::connect` finds). Its `secure_config` and `link_config` let the inputs take the
//!   site's encrypted sources; on the server's own machine IDN takes the pictures from the
//!   output's shared memory by itself (`machine/1`: no encode, no network).
//! - **A Node that went away:** the Launcher's Node is named per Launcher process and per
//!   link start, so after a Launcher restart or update the connection held points at a Node
//!   that is gone. Each `node()` asks the Launcher first and connects again when its Node is
//!   another one ([`still_current`]); [`NodeInfo::generation`] tells the webview a renewed
//!   connection from the one its previews failed on, so it can go back to IDN media.
//! - **Receiving:** one IDN `Input` per stream on a thread of its own, asking the source for a
//!   picture no larger than the panel needs (`max_size`: IDN sources scale before they encode,
//!   and receivers asking the same size share one encode).
//! - **To the webview:** each picture as I420 (Y, then Cb and Cr at half size each way) behind
//!   a [`HEADER_LEN`]-byte header, sent as raw bytes on a Tauri channel (`ipc::Channel`: a
//!   large payload is fetched by the webview over Tauri's IPC protocol as an `ArrayBuffer`,
//!   no JSON or base64). The webview makes a WebCodecs `VideoFrame` of it (`format: "I420"`)
//!   and draws it on the panel's canvas, as it draws the H.264 decoder's frames. Why not
//!   H.264 to WebCodecs: an IDN input hands over decoded pictures (SpeedHQ is decoded by the
//!   library; compressed video only comes to an input that brings its own decoder), so
//!   encoding them again here would cost an encoder for nothing.
//! - **Pacing:** a picture is sent only when the webview has drawn the last one
//!   (`media_ready`), or [`CREDIT_TIMEOUT`] after the last one sent: the newest picture wins,
//!   nothing queues.
//! - **Status** on the same channel as JSON: `{"state": "connecting" | "connected" | "lost" |
//!   "live" | "failed", "message"?, "via"?}`; the webview falls back to the video socket's
//!   previews when a stream fails or shows no picture in time.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use idn_open_protocol::input::{ConnectionState, Input, InputConfig, InputEvent};
use idn_open_protocol::node::Node;
use idn_open_protocol::shq::{Fourcc, Plane};
use protocol::TranseptVideoStream;
use serde::Serialize;
use serde_json::json;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::Manager;

/// This program's name at the Node and as the sources' receiver.
pub const APP_NAME: &str = "Vesper Transept";

/// Size of the header in front of each picture sent to the webview.
pub const HEADER_LEN: usize = 32;

/// The header's version.
pub const HEADER_VERSION: u8 = 1;

/// A picture is sent this long after the last one even when the webview hasn't said it drew it.
pub const CREDIT_TIMEOUT: Duration = Duration::from_millis(500);

/// How long one wait for the input's next event lasts (the stop flag is looked at between).
const WAIT: Duration = Duration::from_millis(100);

/// The largest picture asked for, either way.
const MAX_SIDE: u32 = 3840;

/// A picture in I420: Y (`width` × `height`), then Cb and Cr (half each way).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct I420 {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

/// The integer step that fits `width` × `height` inside `max` (1: as it is).
pub fn step_for(width: usize, height: usize, max: (u32, u32)) -> usize {
    let (mw, mh) = (max.0.max(2) as usize, max.1.max(2) as usize);
    let mut step = 1;
    while (width / step > mw || height / step > mh) && step < 64 {
        step += 1;
    }
    step
}

/// A picture's Y'CbCr planes (4:2:0, 4:2:2 or 4:4:4, an alpha plane ignored) as I420 that fits
/// inside `max`, every `step`th sample taken (a preview: nearest samples, no filtering). `None`
/// for a picture without its planes (coefficients only, or one kept on a GPU) or a layout it
/// doesn't know.
pub fn to_i420(
    fourcc: Fourcc,
    width: usize,
    height: usize,
    planes: &[Plane],
    max: (u32, u32),
) -> Option<I420> {
    if !matches!(
        fourcc,
        Fourcc::Shq0 | Fourcc::Shq2 | Fourcc::Shq4 | Fourcc::Shq7 | Fourcc::Shq9
    ) || planes.len() < 3
        || width < 2
        || height < 2
    {
        return None;
    }
    let (y, cb, cr) = (&planes[0], &planes[1], &planes[2]);
    let whole = |p: &Plane| p.width > 0 && p.height > 0 && p.data.len() >= p.width * p.height;
    if !whole(y) || !whole(cb) || !whole(cr) || y.width < width || y.height < height {
        return None;
    }
    let step = step_for(width, height, max);
    let ow = ((width / step) & !1).max(2);
    let oh = ((height / step) & !1).max(2);
    let (cw, ch) = (ow / 2, oh / 2);
    let mut data = Vec::with_capacity(ow * oh + 2 * cw * ch);
    for row in 0..oh {
        let sy = (row * step).min(height - 1);
        let line = &y.data[sy * y.width..sy * y.width + y.width];
        data.extend((0..ow).map(|col| line[(col * step).min(width - 1)]));
    }
    for p in [cb, cr] {
        for row in 0..ch {
            // The chroma sample under the luma sample this one stands for.
            let ly = (2 * row * step).min(height - 1);
            let sy = (ly * p.height / height).min(p.height - 1);
            let line = &p.data[sy * p.width..sy * p.width + p.width];
            data.extend((0..cw).map(|col| {
                let lx = (2 * col * step).min(width - 1);
                line[(lx * p.width / width).min(p.width - 1)]
            }));
        }
    }
    Some(I420 {
        width: ow,
        height: oh,
        data,
    })
}

/// The bytes the webview gets for one picture: the header, then the I420 samples.
///
/// ```text
/// offset  size  field
///      0     1  header version (1)
///      1     1  stream: 0 program, 1 preview, 2 inputs (as the video socket's)
///      2     2  reserved (0)
///      4     4  width, u32
///      8     4  height, u32
///     12     4  reserved (0)
///     16     8  the source's frame time, µs since the Unix epoch, u64 (0: not known)
///     24     8  when this app handed it to the webview, µs since the Unix epoch, u64
///     32     …  Y (width × height), Cb, Cr (width/2 × height/2 each)
/// ```
pub fn pack(stream: TranseptVideoStream, p: &I420, frame_time_us: u64, handed_us: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + p.data.len());
    out.push(HEADER_VERSION);
    out.push(stream.wire());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(p.width as u32).to_le_bytes());
    out.extend_from_slice(&(p.height as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&frame_time_us.to_le_bytes());
    out.extend_from_slice(&handed_us.to_le_bytes());
    out.extend_from_slice(&p.data);
    out
}

/// Now, µs since the Unix epoch.
fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

/// A status message on a stream's channel.
fn status(state: &str, message: Option<&str>, via: Option<&str>) -> InvokeResponseBody {
    let mut v = json!({ "state": state });
    if let Some(m) = message {
        v["message"] = json!(m);
    }
    if let Some(m) = via {
        v["via"] = json!(m);
    }
    InvokeResponseBody::Json(v.to_string())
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

/// What `media_node` answers.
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

/// One stream being received.
struct Receiver {
    stop: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Receiver {
    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The thread ends within one wait; not joined here (a command mustn't block on it).
        drop(self.thread.take());
    }
}

/// The app's IDN media: the Node connection and the streams received.
#[derive(Default)]
pub struct Media {
    node: Mutex<Option<Held>>,
    /// The last [`Held::generation`] given.
    generation: AtomicU64,
    receivers: Mutex<HashMap<TranseptVideoStream, Receiver>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Media {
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
            return Err("this PC's IDN Node holds Transept back until it is allowed".into());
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
pub async fn media_node(app: tauri::AppHandle) -> Result<NodeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (node, via, generation) = app.state::<Media>().node()?;
        Ok(NodeInfo {
            via,
            device: node.device_name().to_string(),
            generation,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Starts receiving `stream` from the IDN source `source` (a full name, or `host:port`),
/// pictures no larger than `max_width` × `max_height`, onto `channel` (pictures and status, see
/// the module's docs). Replaces the stream's earlier receiver.
#[tauri::command]
pub async fn media_open(
    app: tauri::AppHandle,
    stream: TranseptVideoStream,
    source: String,
    max_width: u32,
    max_height: u32,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), String> {
    let source = source.trim().to_string();
    if source.is_empty() {
        return Err("no IDN source named".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let media = app.state::<Media>();
        let (node, _, _) = media.node()?;
        let mut cfg = InputConfig::new(&source);
        cfg.receiver_name = APP_NAME.into();
        cfg.secure = Some(node.secure_config());
        cfg.link = Some(node.link_config());
        cfg.max_size = Some((max_width.clamp(2, MAX_SIDE), max_height.clamp(2, MAX_SIDE)));
        // A preview: the newest picture only.
        cfg.queue = 2;
        cfg.receive_video = true;
        let max = cfg.max_size.unwrap_or((960, 540));
        let stop = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(true));
        let (s, r) = (stop.clone(), ready.clone());
        let thread = std::thread::Builder::new()
            .name(format!("transept-media-{}", stream.name()))
            .spawn(move || receive(stream, cfg, max, &channel, &s, &r))
            .map_err(|e| e.to_string())?;
        let old = lock(&media.receivers).insert(
            stream,
            Receiver {
                stop,
                ready,
                thread: Some(thread),
            },
        );
        if let Some(old) = old {
            old.stop();
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The webview drew `stream`'s last picture: the next may come.
#[tauri::command]
pub fn media_ready(state: tauri::State<'_, Media>, stream: TranseptVideoStream) {
    if let Some(r) = lock(&state.receivers).get(&stream) {
        r.ready.store(true, Ordering::Release);
    }
}

/// Stops receiving `stream` (`None`: every stream).
#[tauri::command]
pub fn media_close(state: tauri::State<'_, Media>, stream: Option<TranseptVideoStream>) {
    let mut all = lock(&state.receivers);
    let gone: Vec<Receiver> = match stream {
        Some(s) => all.remove(&s).into_iter().collect(),
        None => all.drain().map(|(_, r)| r).collect(),
    };
    drop(all);
    for r in gone {
        r.stop();
    }
}

/// One stream's thread: opens the input and hands its pictures over until stopped or the
/// webview is gone.
fn receive(
    stream: TranseptVideoStream,
    cfg: InputConfig,
    max: (u32, u32),
    channel: &Channel<InvokeResponseBody>,
    stop: &AtomicBool,
    ready: &AtomicBool,
) {
    let _ = channel.send(status("connecting", None, None));
    let input = match Input::open(cfg) {
        Ok(i) => i,
        Err(e) => {
            let _ = channel.send(status("failed", Some(&e.to_string()), None));
            return;
        }
    };
    let mut last_sent: Option<Instant> = None;
    let mut live = false;
    while !stop.load(Ordering::Relaxed) {
        let sent = match input.recv(WAIT) {
            Some(InputEvent::State(s)) => {
                let m = match s {
                    ConnectionState::Connecting => status("connecting", None, None),
                    ConnectionState::Connected(_) | ConnectionState::Routed { .. } => {
                        status("connected", None, None)
                    }
                    ConnectionState::Lost(why) => {
                        live = false;
                        status("lost", Some(&why), None)
                    }
                };
                channel.send(m)
            }
            Some(InputEvent::Video(v)) => {
                let due = last_sent.is_none_or(|t| t.elapsed() >= CREDIT_TIMEOUT);
                if !ready.swap(false, Ordering::AcqRel) && !due {
                    continue;
                }
                let p = &v.picture;
                let Some(i420) = to_i420(p.fourcc, p.width, p.height, &p.planes, max) else {
                    ready.store(true, Ordering::Release);
                    continue;
                };
                if !live {
                    live = true;
                    if channel.send(status("live", None, Some(v.via))).is_err() {
                        break;
                    }
                }
                last_sent = Some(Instant::now());
                let frame_time = (v.header.timestamp.max(0) / 10) as u64;
                channel.send(InvokeResponseBody::Raw(pack(
                    stream,
                    &i420,
                    frame_time,
                    now_us(),
                )))
            }
            _ => Ok(()),
        };
        if sent.is_err() {
            break; // the webview is gone
        }
    }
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

    fn plane(width: usize, height: usize, f: impl Fn(usize, usize) -> u8) -> Plane {
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                data.push(f(x, y));
            }
        }
        Plane {
            width,
            height,
            data,
        }
    }

    /// A synthetic picture: Y counts across, Cb down, Cr constant.
    fn picture(fourcc: Fourcc, width: usize, height: usize) -> Vec<Plane> {
        let (cw, ch) = match fourcc {
            Fourcc::Shq0 => (width.div_ceil(2), height.div_ceil(2)),
            Fourcc::Shq2 | Fourcc::Shq7 => (width.div_ceil(2), height),
            _ => (width, height),
        };
        vec![
            plane(width, height, |x, _| (16 + x % 200) as u8),
            plane(cw, ch, |_, y| (16 + y % 200) as u8),
            plane(cw, ch, |_, _| 200),
        ]
    }

    #[test]
    fn the_step_fits_the_picture_inside_the_size_asked() {
        assert_eq!(step_for(1920, 1080, (960, 540)), 2);
        assert_eq!(step_for(1920, 1080, (1920, 1080)), 1);
        assert_eq!(step_for(1280, 720, (960, 540)), 2);
        assert_eq!(step_for(3840, 2160, (960, 540)), 4);
        assert_eq!(step_for(960, 540, (1920, 1080)), 1);
    }

    #[test]
    fn a_422_picture_becomes_i420_at_half_size() {
        let planes = picture(Fourcc::Shq2, 64, 36);
        let p = to_i420(Fourcc::Shq2, 64, 36, &planes, (32, 18)).unwrap();
        assert_eq!((p.width, p.height), (32, 18));
        assert_eq!(p.data.len(), 32 * 18 + 2 * 16 * 9);
        // Y: every second sample of the row.
        assert_eq!(&p.data[..4], &[16, 18, 20, 22]);
        // Cb: rows 0, 4, 8, … of the 4:2:2 chroma (every second row of the half-size picture).
        let cb = &p.data[32 * 18..32 * 18 + 16 * 9];
        assert_eq!(cb[0], 16);
        assert_eq!(cb[16], 20);
        let cr = &p.data[32 * 18 + 16 * 9..];
        assert!(cr.iter().all(|&v| v == 200));
    }

    #[test]
    fn a_420_picture_at_its_own_size_is_copied_as_it_is() {
        let planes = picture(Fourcc::Shq0, 16, 8);
        let p = to_i420(Fourcc::Shq0, 16, 8, &planes, (1920, 1080)).unwrap();
        assert_eq!((p.width, p.height), (16, 8));
        assert_eq!(&p.data[..16], &planes[0].data[..]);
        assert_eq!(&p.data[16 * 8..16 * 8 + 8 * 4], &planes[1].data[..]);
    }

    #[test]
    fn odd_sizes_come_out_even_and_444_with_alpha_works() {
        let mut planes = picture(Fourcc::Shq9, 33, 19);
        planes.push(plane(33, 19, |_, _| 255));
        let p = to_i420(Fourcc::Shq9, 33, 19, &planes, (1920, 1080)).unwrap();
        assert_eq!((p.width, p.height), (32, 18));
        assert_eq!(p.data.len(), 32 * 18 + 2 * 16 * 9);
    }

    #[test]
    fn pictures_without_samples_are_skipped() {
        assert!(to_i420(Fourcc::Shq2, 64, 36, &[], (960, 540)).is_none());
        let empty = vec![
            Plane {
                width: 64,
                height: 36,
                data: Vec::new(),
            };
            3
        ];
        assert!(to_i420(Fourcc::Shq2, 64, 36, &empty, (960, 540)).is_none());
    }

    #[test]
    fn the_header_carries_the_stream_size_and_times() {
        let p = I420 {
            width: 4,
            height: 2,
            data: vec![7; 4 * 2 + 2 * 2],
        };
        let b = pack(TranseptVideoStream::Inputs, &p, 0x0102_0304_0506_0708, 99);
        assert_eq!(b.len(), HEADER_LEN + 12);
        assert_eq!(&b[..4], &[1, 2, 0, 0]);
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 4);
        assert_eq!(u32::from_le_bytes(b[8..12].try_into().unwrap()), 2);
        assert_eq!(
            u64::from_le_bytes(b[16..24].try_into().unwrap()),
            0x0102_0304_0506_0708
        );
        assert_eq!(u64::from_le_bytes(b[24..32].try_into().unwrap()), 99);
        assert!(b[HEADER_LEN..].iter().all(|&v| v == 7));
    }

    /// A synthetic IDN source in this process received as the app receives the engine's: its
    /// pictures arrive and convert (IDN's `Publisher`/`Output` and `Input` as INTEGRATION.md
    /// shows them; no Node, nothing encrypted).
    #[test]
    fn a_synthetic_idn_source_is_received_and_converted() {
        use idn_open_protocol::api::{
            Output, OutputConfig, Publisher, PublisherConfig, VideoFrame,
        };
        use idn_open_protocol::color::AlphaMode;

        let publisher = Publisher::new(PublisherConfig::default()).expect("a publisher");
        let name = format!("Transept media test {}", std::process::id());
        let out = Output::new(&publisher, OutputConfig::new(&name)).expect("an output");
        let full = publisher.full_name(&name);
        let sender = std::thread::spawn(move || {
            let rgba: Arc<[u8]> = (0..320 * 180).flat_map(|_| [40u8, 120, 200, 255]).collect();
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                let f = VideoFrame::rgba(320, 180, rgba.clone(), AlphaMode::Premultiplied);
                if out.send(f).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        });
        let mut cfg = InputConfig::new(&full);
        cfg.receiver_name = APP_NAME.into();
        cfg.max_size = Some((160, 90));
        let input = Input::open(cfg).expect("the input opens");
        let until = Instant::now() + Duration::from_secs(15);
        let mut got = None;
        while Instant::now() < until && got.is_none() {
            if let Some(InputEvent::Video(v)) = input.recv(WAIT) {
                let p = &v.picture;
                got = to_i420(p.fourcc, p.width, p.height, &p.planes, (160, 90));
            }
        }
        let p = got.expect("a picture from the synthetic source");
        assert!(p.width <= 160 && p.height <= 90, "{}x{}", p.width, p.height);
        assert_eq!(p.data.len(), p.width * p.height * 3 / 2);
        drop(input);
        let _ = sender.join();
    }
}

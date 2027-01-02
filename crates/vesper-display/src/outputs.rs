//! Output routing: one worker thread per sink, fed with the latest frame of its screen.
//!
//! The screen's clock thread hands each output an `Arc` of the frame through a bounded channel
//! of one slot and never waits: if the worker is still busy with the previous frame (IDN
//! hand-off, scaling, PNG copy, ffmpeg pipe), the new frame is dropped and counted. Each
//! worker owns its sink, so conversion cost is spread over threads.
//!
//! Outputs come from the machine's [`model::OutputBinding`]s (IDN Open Protocol →
//! [`output::IdnSink`]; OMT → [`output::OmtSink`]; display → [`crate::displays`]; SDI → "not
//! supported yet") plus the CLI's development sinks. Each
//! one is an [`OutputRuntime`]; the engine adds, replaces and removes them while everything
//! else keeps running ([`crate::engine::apply_config`]).
//!
//! ## Delivery settings of a binding
//! - **Mode override:** `resolutionOverride` scales the frame on the output's worker thread
//!   (bilinear, premultiplied); `frameRateOverride` gives the output its own clock thread that
//!   samples the screen's latest frame at that rate (frames are repeated or skipped).
//!   Without them the output follows the screen.
//! - **Alpha override:** `opaque` drops the alpha channel (the frame is premultiplied, so
//!   that is "over black"); `straight` / `premultiplied` send alpha.
//! - **Region / tile:** an output shows its `region` of the screen, else its `tile` of a
//!   Grouped / Edge Blend screen ([`model::ScreenArrangement`]): the worker crops it, scales
//!   it to the output's size (its resolution override, else the crop's size) and, in an Edge
//!   Blend screen, multiplies the tile's inner edges by the blend ramps ([`output::tile::apply_blend`],
//!   gamma-aware), before Fill/Key. A placeholder output (no hardware yet) never runs.
//! - **Target:** `fill` / `key` make the output one half of a Fill/Key pair for a hardware
//!   keyer: after scaling, the worker turns the frame into the fill (the colour over black:
//!   straight, or premultiplied when the output's alpha type is `premultiplied`) or the key
//!   (alpha as grey), both opaque (`docs/DISPLAY-OUTPUTS-PLAN.md`, "Fill/Key on two
//!   connectors"). Display outputs of one screen's fill and key are flipped together on KMS
//!   ([`crate::displays`]).
//! - **Keep in step:** IDN outputs with the same `stepGroup` (of any screens) have no worker of
//!   their own: one sender thread per group ([`StepGroups`]) takes each one's screen's latest
//!   frame on every tick of the group's rate (its first output's) and sends the tick's frames
//!   of all of them back to back ([`send_tick`]), as IDN asks for displays that show different
//!   feeds in step (`docs/MEDIA-API.md` §9: the screens share an explicit sync `group`; one
//!   sender per group). Display boxes join with a screen's "Keep in step" group.
//! - **Embedded audio:** an IDN or OMT output whose binding has `embedAudio` sends the program
//!   audio from a thread of its own ([`crate::sound::spawn_embedded_audio`]), delayed like its
//!   video.
//! - **Video delay:** a [`DelayLine`] of `videoDelay + 1` frame references per output. Frames
//!   are shared `Arc`s, so the memory cost is one frame per *distinct* frame in the line: at
//!   most `(delay + 1) × width × height × 4` bytes, e.g. 31 × 8.3 MB ≈ 257 MB for a 30-frame
//!   delay of 1080p content that changes every frame (a moving test pattern or video), and
//!   only a few frames for slides, which change rarely.

use crate::data::ShowData;
use model::{
    AlphaMode, BlendCurve, FrameRate, OutputAlpha, OutputBinding, OutputId, OutputTarget,
    OutputTransport, Screen,
};
use output::{FfmpegSink, FrameSink, IdnSenderConfig, IdnSink, PngSink};
use render::RenderedFrame;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// Development sinks requested on the command line.
#[derive(Clone, Debug, Default)]
pub struct DevOutputs {
    /// Write every `png_every`th frame of every screen to `<dir>/<screen>/`.
    pub png_dir: Option<PathBuf>,
    /// N for `png_dir`.
    pub png_every: u64,
    /// Open an ffplay preview window for this screen (name or ID).
    pub preview: Option<String>,
    /// Send every screen as an IDN Open Protocol source `"<prefix> <screen name>"`.
    pub idn_prefix: Option<String>,
    /// Ignore the machine's output bindings.
    pub no_bindings: bool,
}

/// Longest video delay, frames.
pub const MAX_VIDEO_DELAY: u32 = 30;

/// Live counters of one output.
#[derive(Debug, Default)]
pub struct SinkStats {
    /// Frames delivered to the sink.
    pub sent: AtomicU64,
    /// Frames dropped because the worker was busy.
    pub dropped: AtomicU64,
    /// `send` errors.
    pub errors: AtomicU64,
    /// Last error text.
    pub last_error: Mutex<Option<String>>,
    /// The most recent send failed.
    pub failing: AtomicBool,
}

/// A fixed-length frame delay: [`DelayLine::push`] returns the item pushed `delay` pushes
/// ago (the oldest one while the line is still filling).
#[derive(Debug)]
pub struct DelayLine<T> {
    items: VecDeque<T>,
}

impl<T: Clone> Default for DelayLine<T> {
    fn default() -> Self {
        DelayLine {
            items: VecDeque::new(),
        }
    }
}

impl<T: Clone> DelayLine<T> {
    /// Adds the newest item and returns the one to deliver now.
    pub fn push(&mut self, item: T, delay: u32) -> T {
        self.items.push_back(item);
        while self.items.len() > delay as usize + 1 {
            self.items.pop_front();
        }
        self.items.front().cloned().expect("just pushed")
    }

    /// Items held.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Nothing held.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// How an output delivers frames (from its binding's overrides).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Delivery {
    /// Alpha override (`None` = the screen's).
    pub alpha: Option<AlphaMode>,
    /// Scale to this size (`None` = the screen's size).
    pub size: Option<(u32, u32)>,
    /// Own clock at this rate (`None` = the screen's clock).
    pub rate: Option<FrameRate>,
    /// The whole picture, or the fill or key of a Fill/Key pair.
    pub target: OutputTarget,
    /// The part of the screen sent (left, top, width, height in canvas px; `None` = all of
    /// it): the output's region, else its tile of a Grouped / Edge Blend screen.
    pub crop: Option<(u32, u32, u32, u32)>,
    /// Edge Blend: the ramp widths of the crop's left, right, top and bottom edges (canvas
    /// px) and the ramp's shape.
    pub blend: Option<([u32; 4], BlendCurve)>,
}

impl Delivery {
    /// The delivery settings of a binding on its screen: [`Delivery::of`] plus the crop and
    /// blend of its region or tile.
    pub fn for_screen(b: &OutputBinding, screen: &Screen) -> Delivery {
        let mut d = Delivery::of(b);
        let (cw, ch) = (
            screen.size.width.round().max(1.0) as u32,
            screen.size.height.round().max(1.0) as u32,
        );
        let tile = b
            .tile
            .and_then(|t| screen.arrangement.tile_layout(screen.size, t));
        let crop = match b.region {
            Some(r) => {
                let x0 = r.x.round().clamp(0.0, cw as f64) as u32;
                let y0 = r.y.round().clamp(0.0, ch as f64) as u32;
                let x1 = (r.x + r.width).round().clamp(x0 as f64, cw as f64) as u32;
                let y1 = (r.y + r.height).round().clamp(y0 as f64, ch as f64) as u32;
                Some((x0, y0, x1 - x0, y1 - y0))
            }
            None => tile.map(|t| t.crop),
        };
        d.crop = crop.filter(|&(x, y, w, h)| (x, y, w, h) != (0, 0, cw, ch) && w > 0 && h > 0);
        d.blend = tile
            .filter(|t| t.blend != [0; 4])
            .map(|t| (t.blend, screen.arrangement.blend));
        d
    }

    /// Why a binding can't run on its screen's arrangement (a tile that doesn't exist).
    pub fn problem(b: &OutputBinding, screen: &Screen) -> Option<String> {
        let a = &screen.arrangement;
        let t = b.tile?;
        if !a.is_tiled() || b.region.is_some() || b.transport == OutputTransport::Placeholder {
            return None;
        }
        if t >= a.cells() {
            return Some(format!(
                "tile {} is outside the {}×{} arrangement",
                t + 1,
                a.columns.max(1),
                a.rows.max(1)
            ));
        }
        a.tile_layout(screen.size, t)
            .is_none()
            .then(|| "the arrangement leaves no room for its tiles".to_string())
    }

    /// The delivery settings of a binding (without its screen: no crop or blend).
    pub fn of(b: &OutputBinding) -> Delivery {
        Delivery {
            alpha: match &b.alpha_override {
                Some(OutputAlpha::Opaque) => Some(AlphaMode::Opaque),
                Some(OutputAlpha::Straight) | Some(OutputAlpha::KeyFill { .. }) => {
                    Some(AlphaMode::Straight)
                }
                Some(OutputAlpha::Premultiplied) => Some(AlphaMode::Premultiplied),
                _ => None,
            },
            size: b.resolution_override.map(|r| (r.width, r.height)),
            rate: b.frame_rate_override,
            target: b.target,
            crop: None,
            blend: None,
        }
    }

    /// The size frames go out at for a screen of `screen` px: the resolution override, else
    /// the crop's size, else the screen's.
    pub fn out_size(&self, screen: (u32, u32)) -> (u32, u32) {
        self.size
            .or(self.crop.map(|c| (c.2, c.3)))
            .unwrap_or(screen)
    }
}

/// The fill or key of a premultiplied RGBA8 frame (`dst` is resized): see
/// [`OutputTarget`]. `alpha` is the output's alpha type: `premultiplied` gives a shaped fill
/// (premultiplied colour over black), anything else an unshaped one (straight colour).
pub fn fill_key(target: OutputTarget, alpha: AlphaMode, src: &[u8], dst: &mut Vec<u8>) {
    dst.resize(src.len(), 0);
    match (target, alpha) {
        (OutputTarget::Key, _) => output::convert::premul_rgba_to_key(src, dst),
        (_, AlphaMode::Premultiplied) => output::convert::premul_rgba_to_rgbx(src, dst),
        _ => output::convert::premul_rgba_to_straight_rgbx(src, dst),
    }
}

struct Job {
    frame: Arc<RenderedFrame>,
    timecode: i64,
    frame_rate: FrameRate,
}

/// A sink running on its own thread.
pub struct SinkWorker {
    tx: Option<SyncSender<Job>>,
    handle: Option<JoinHandle<()>>,
    stats: Arc<SinkStats>,
}

/// The crop, scale and blend of one frame for an output of `out` px ([`output::tile`]).
fn reshape_frame(f: &RenderedFrame, d: &Delivery, out: (u32, u32)) -> Vec<u8> {
    output::tile::reshape(&f.data, f.width, f.height, d.crop, d.blend.as_ref(), out)
}

/// What an output makes of a frame before its sink sees it: its crop, scale and blend, then
/// its fill or key, each kept for the frame it was made from (a frame re-sent while nothing
/// changes is not made again).
#[derive(Default)]
struct Prep {
    scaled: Option<(u64, Vec<u8>)>,
    /// The fill or key of the last frame, and which frame it was made from.
    keyed: (Option<u64>, Vec<u8>),
}

/// The output's picture of a frame, as [`Prep::make`] made it.
#[derive(Clone, Copy, Debug)]
struct Shape {
    width: u32,
    height: u32,
    alpha: AlphaMode,
    reshaped: bool,
    keyed: bool,
}

/// A frame's identity for [`Prep`]'s caches.
fn frame_key(f: &Arc<RenderedFrame>) -> u64 {
    Arc::as_ptr(f) as u64 ^ f.sequence.rotate_left(32)
}

impl Prep {
    /// Whether `f` needs work it hasn't done yet (a crop, scale, blend, fill or key).
    fn stale(&self, f: &Arc<RenderedFrame>, d: &Delivery) -> bool {
        let key = Some(frame_key(f));
        let (w, h) = d.out_size((f.width, f.height));
        let reshape = d.crop.is_some() || d.blend.is_some() || (w, h) != (f.width, f.height);
        let keyed = matches!(d.target, OutputTarget::Fill | OutputTarget::Key);
        (reshape && self.scaled.as_ref().map(|s| s.0) != key) || (keyed && self.keyed.0 != key)
    }

    /// Makes the output's picture of `f` (see [`Prep::pixels`]).
    fn make(&mut self, f: &Arc<RenderedFrame>, d: &Delivery) -> Shape {
        let key = frame_key(f);
        let (w, h) = d.out_size((f.width, f.height));
        let reshaped = d.crop.is_some() || d.blend.is_some() || (w, h) != (f.width, f.height);
        if reshaped && self.scaled.as_ref().map(|s| s.0) != Some(key) {
            self.scaled = Some((key, reshape_frame(f, d, (w, h))));
        }
        let mut alpha = d.alpha.unwrap_or(f.alpha);
        let keyed = matches!(d.target, OutputTarget::Fill | OutputTarget::Key);
        if keyed {
            if self.keyed.0 != Some(key) {
                let src: &[u8] = match &self.scaled {
                    Some((_, px)) if reshaped => px,
                    _ => &f.data,
                };
                fill_key(d.target, alpha, src, &mut self.keyed.1);
                self.keyed.0 = Some(key);
            }
            alpha = AlphaMode::Opaque;
        }
        Shape {
            width: w,
            height: h,
            alpha,
            reshaped,
            keyed,
        }
    }

    /// The pixels [`Prep::make`] made of `f`.
    fn pixels<'a>(&'a self, f: &'a RenderedFrame, s: &Shape) -> &'a [u8] {
        match (&self.scaled, s.keyed) {
            (_, true) => &self.keyed.1,
            (Some((_, px)), false) if s.reshaped => px,
            _ => &f.data,
        }
    }
}

/// Sends one frame to a sink and counts it.
fn deliver(sink: &mut dyn FrameSink, frame: &output::Frame<'_>, st: &SinkStats, label: &str) {
    match sink.send(frame) {
        Ok(()) => {
            st.sent.fetch_add(1, Ordering::Relaxed);
            st.failing.store(false, Ordering::Relaxed);
        }
        Err(e) => {
            let n = st.errors.fetch_add(1, Ordering::Relaxed);
            let msg = format!("{e:#}");
            if n == 0 || n.is_power_of_two() {
                tracing::warn!(output = %label, errors = n + 1, "send failed: {msg}");
            }
            *st.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg);
            st.failing.store(true, Ordering::Relaxed);
        }
    }
}

impl SinkWorker {
    fn spawn(
        mut sink: Box<dyn FrameSink>,
        delivery: Delivery,
        stats: Arc<SinkStats>,
    ) -> anyhow::Result<SinkWorker> {
        let (tx, rx) = sync_channel::<Job>(1);
        let st = stats.clone();
        let label = sink.name().to_string();
        let handle = std::thread::Builder::new()
            .name(format!("out {label}").chars().take(15).collect())
            .spawn(move || {
                let mut prep = Prep::default();
                for job in rx {
                    let shape = prep.make(&job.frame, &delivery);
                    let frame = output::Frame {
                        width: shape.width,
                        height: shape.height,
                        pixels: prep.pixels(&job.frame, &shape),
                        alpha: shape.alpha,
                        frame_rate: job.frame_rate,
                        timecode: job.timecode,
                    };
                    deliver(&mut *sink, &frame, &st, &label);
                }
                tracing::debug!(output = %label, "output worker stopped");
                // Dropping the sink here flushes it (an IDN source stops announcing itself and
                // closes its connections, ffmpeg finishes).
            })?;
        Ok(SinkWorker {
            tx: Some(tx),
            handle: Some(handle),
            stats,
        })
    }

    fn offer(&self, frame: &Arc<RenderedFrame>, timecode: i64, frame_rate: FrameRate) {
        let Some(tx) = &self.tx else { return };
        match tx.try_send(Job {
            frame: frame.clone(),
            timecode,
            frame_rate,
        }) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.stats.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for SinkWorker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// One running (or unavailable) output of a screen.
pub struct OutputRuntime {
    /// Display name ("IDN: Program Feed", "PNG every 30: /tmp/x").
    pub name: String,
    /// `idn`, `png`, `preview`, `omt`, `display`, `sdi`.
    pub kind: &'static str,
    /// Where it came from: `binding` or `cli`.
    pub origin: &'static str,
    /// The binding it was built from (`None` for CLI outputs).
    pub binding: Option<OutputBinding>,
    /// Running (false: unavailable, see `detail`).
    pub active: bool,
    /// Why it is not running.
    pub detail: Option<String>,
    /// Counters (zero for inactive outputs).
    pub stats: Arc<SinkStats>,
    /// Delivery settings.
    pub delivery: Delivery,
    /// Level of the embedded audio (`Some` when the output embeds audio).
    pub audio: Option<Arc<crate::sound::OutputAudio>>,
    delay: Arc<AtomicU32>,
    /// The output's frame period, ns (its frame rate override, else its screen's): the
    /// embedded audio is held `delay` of these, so it follows a change of the screen's rate.
    frame_period: Arc<AtomicU64>,
    /// The embedded-audio worker: stop flag and handle.
    audio_worker: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
    line: Mutex<DelayLine<Arc<RenderedFrame>>>,
    worker: Mutex<Option<SinkWorker>>,
    /// Own clock thread (frame rate override): stop flag and handle.
    pub own_clock: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
    /// A display output: what its display looked like when it was built
    /// ([`crate::displays::Displays::signature`]); a change rebuilds it.
    pub display_signature: Option<String>,
    /// Why the binding can't run on its screen's arrangement ([`Delivery::problem`]); a
    /// change rebuilds it.
    pub problem: Option<String>,
    /// Its "Keep in step" group ([`step_group_of`]): its sink goes to the group's sender
    /// ([`StepGroups`]) instead of a worker of its own.
    pub step: Option<String>,
    /// A grouped output's sink until it joins its group ([`OutputRuntime::join_step`]).
    pending: Mutex<Option<Box<dyn FrameSink>>>,
    /// The groups it joined (it leaves on [`OutputRuntime::shutdown`]).
    joined: Mutex<Option<Arc<StepGroups>>>,
    /// An IDN output's receivers that can't play its chosen video format.
    instead: Option<Arc<output::compress::Instead>>,
}

impl OutputRuntime {
    fn new(
        name: String,
        kind: &'static str,
        origin: &'static str,
        binding: Option<&OutputBinding>,
        sink: anyhow::Result<Box<dyn FrameSink>>,
        screen: &Screen,
    ) -> OutputRuntime {
        let delivery = binding
            .map(|b| Delivery::for_screen(b, screen))
            .unwrap_or_default();
        let stats = Arc::new(SinkStats::default());
        let step = binding.and_then(step_group_of);
        let mut pending = None;
        let (worker, active, detail) = match sink.and_then(|s| match &step {
            // Its group's sender sends it ([`OutputRuntime::join_step`]).
            Some(_) => {
                pending = Some(s);
                Ok(None)
            }
            None => SinkWorker::spawn(s, delivery.clone(), stats.clone()).map(Some),
        }) {
            Ok(w) => {
                tracing::info!(screen = %screen.name, output = %name, step = ?step, "output started");
                (w, true, None)
            }
            Err(e) => {
                let msg = format!("{e:#}");
                tracing::warn!(screen = %screen.name, output = %name, "output unavailable: {msg}");
                (
                    None,
                    false,
                    Some(msg.lines().next().unwrap_or_default().to_string()),
                )
            }
        };
        OutputRuntime {
            name,
            kind,
            origin,
            binding: binding.cloned(),
            active,
            detail,
            stats,
            delay: Arc::new(AtomicU32::new(
                binding
                    .map(|b| b.video_delay.min(MAX_VIDEO_DELAY))
                    .unwrap_or(0),
            )),
            frame_period: Arc::new(AtomicU64::new(period_ns(
                binding
                    .and_then(|b| b.frame_rate_override)
                    .unwrap_or(screen.frame_rate),
            ))),
            audio: None,
            audio_worker: Mutex::new(None),
            line: Mutex::new(DelayLine::default()),
            worker: Mutex::new(worker),
            delivery,
            own_clock: Mutex::new(None),
            display_signature: None,
            problem: None,
            step,
            pending: Mutex::new(pending),
            joined: Mutex::new(None),
            instead: None,
        }
    }

    /// Whether its group's sender sends it (the screen's clock doesn't offer it frames).
    pub fn in_step(&self) -> bool {
        self.step.is_some()
    }

    /// A grouped output joins its group (`groups`), its frames taken from `screen`'s latest;
    /// nothing for another output, or one that joined already.
    pub fn join_step(&self, groups: &Arc<StepGroups>, screen: &Arc<crate::ScreenRuntime>) {
        let Some(group) = &self.step else { return };
        let Some(sink) = crate::lock(&self.pending).take() else {
            return;
        };
        groups.join(
            group,
            Member {
                id: self.binding_id(),
                label: self.name.clone(),
                source: Box::new(ScreenSource(screen.clone())),
                sink,
                delivery: self.delivery.clone(),
                stats: self.stats.clone(),
                delay: self.delay.clone(),
                line: DelayLine::default(),
                prep: Prep::default(),
            },
        );
        *crate::lock(&self.joined) = Some(groups.clone());
    }

    /// The binding's ID (`None` for CLI outputs).
    pub fn binding_id(&self) -> Option<OutputId> {
        self.binding.as_ref().map(|b| b.id)
    }

    /// Whether this output runs on its own clock (frame rate override).
    pub fn has_own_clock(&self) -> bool {
        self.delivery.rate.is_some()
    }

    /// Video delay, frames.
    pub fn delay(&self) -> u32 {
        self.delay.load(Ordering::Relaxed)
    }

    /// Whether `b` (a new version of this output's binding) can be applied without
    /// rebuilding the sink: only the operator name or the video delay changed.
    pub fn can_update_in_place(&self, b: &OutputBinding) -> bool {
        let Some(cur) = &self.binding else {
            return false;
        };
        let strip = |x: &OutputBinding| OutputBinding {
            name: String::new(),
            video_delay: 0,
            schema_version: 0,
            ..x.clone()
        };
        strip(cur) == strip(b)
    }

    /// Changes the video delay (takes effect on the next frame).
    pub fn set_delay(&self, frames: u32) {
        self.delay
            .store(frames.min(MAX_VIDEO_DELAY), Ordering::Relaxed);
    }

    /// The frame rate the output runs at now (its override, else its screen's): the delay
    /// of its embedded audio follows it.
    pub fn set_frame_rate(&self, rate: FrameRate) {
        self.frame_period.store(period_ns(rate), Ordering::Relaxed);
    }

    /// The output's frame period now.
    pub fn frame_period(&self) -> std::time::Duration {
        std::time::Duration::from_nanos(self.frame_period.load(Ordering::Relaxed))
    }

    /// Hands the screen's current frame to the output (through its delay line); never waits.
    pub fn offer(&self, frame: &Arc<RenderedFrame>, timecode: i64, frame_rate: FrameRate) {
        let w = crate::lock(&self.worker);
        let Some(worker) = w.as_ref() else { return };
        let out = crate::lock(&self.line).push(frame.clone(), self.delay());
        worker.offer(&out, timecode, frame_rate);
    }

    /// Frames currently held by the delay line.
    pub fn delayed_frames(&self) -> usize {
        crate::lock(&self.line).len()
    }

    /// Stops the output: its own clock (if any), then its worker (the sink is flushed and
    /// closed, e.g. the IDN source is withdrawn). Blocks until both threads ended.
    pub fn shutdown(&self) {
        if let Some((stop, h)) = crate::lock(&self.own_clock).take() {
            stop.store(true, Ordering::Release);
            let _ = h.join();
        }
        if let Some((stop, h)) = crate::lock(&self.audio_worker).take() {
            stop.store(true, Ordering::Release);
            let _ = h.join();
        }
        if let (Some(groups), Some(group)) = (crate::lock(&self.joined).take(), &self.step) {
            // Its sink is dropped (the IDN source withdrawn) before this returns.
            groups.leave(group, self.binding_id());
        }
        crate::lock(&self.pending).take();
        let w = crate::lock(&self.worker).take();
        drop(w);
        crate::lock(&self.line).items.clear();
    }

    /// Snapshot for the show state.
    pub fn state(&self, screen: &Screen) -> protocol::OutputState {
        let failing = self.stats.failing.load(Ordering::Relaxed);
        let last_error = self
            .stats
            .last_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let (status, detail) = if !self.active {
            (protocol::OutputStatus::Unavailable, self.detail.clone())
        } else if failing {
            (protocol::OutputStatus::Error, last_error)
        } else {
            (protocol::OutputStatus::Ok, None)
        };
        let (sw, sh) = (
            screen.size.width.round().max(1.0) as u32,
            screen.size.height.round().max(1.0) as u32,
        );
        let (width, height) = self.delivery.out_size((sw, sh));
        protocol::OutputState {
            name: self.name.clone(),
            kind: self.kind.to_string(),
            origin: self.origin.to_string(),
            binding: self.binding_id(),
            width,
            height,
            frame_rate: self.delivery.rate.unwrap_or(screen.frame_rate),
            delay_frames: self.delay(),
            status,
            detail,
            frames_sent: self.stats.sent.load(Ordering::Relaxed),
            frames_dropped: self.stats.dropped.load(Ordering::Relaxed),
            errors: self.stats.errors.load(Ordering::Relaxed),
            embed_audio: self.audio.is_some(),
            audio_db: self.audio.as_ref().map(|a| a.get().0).unwrap_or(0.0),
            audio_muted: self.audio.as_ref().is_some_and(|a| a.get().1),
            step_group: crate::lock(&self.joined)
                .is_some()
                .then(|| self.step.clone())
                .flatten(),
            video_note: self.instead.as_ref().and_then(|i| i.note()),
        }
    }
}

/// An output's "Keep in step" group: its binding's `stepGroup`, trimmed, for an IDN output
/// (`None`: none, or another transport).
pub fn step_group_of(b: &OutputBinding) -> Option<String> {
    let g = b.step_group.as_deref()?.trim();
    (!g.is_empty() && matches!(b.transport, OutputTransport::Idn { .. })).then(|| g.to_string())
}

/// Where a grouped output's frames come from: its screen's latest frame and frame rate.
pub trait FrameSource: Send {
    /// The latest frame (`None`: nothing rendered yet).
    fn latest(&self) -> Option<Arc<RenderedFrame>>;
    /// The screen's frame rate now.
    fn rate(&self) -> FrameRate;
}

/// A running screen as a [`FrameSource`].
struct ScreenSource(Arc<crate::ScreenRuntime>);

impl FrameSource for ScreenSource {
    fn latest(&self) -> Option<Arc<RenderedFrame>> {
        self.0.outgoing()
    }
    fn rate(&self) -> FrameRate {
        self.0.frame_rate()
    }
}

/// One output of a "Keep in step" group, owned by the group's sender thread.
pub struct Member {
    /// Its binding (`None`: an output made in a test).
    pub id: Option<OutputId>,
    /// Its name, for the log.
    pub label: String,
    /// Its screen.
    pub source: Box<dyn FrameSource>,
    /// Its sink.
    pub sink: Box<dyn FrameSink>,
    delivery: Delivery,
    stats: Arc<SinkStats>,
    delay: Arc<AtomicU32>,
    line: DelayLine<Arc<RenderedFrame>>,
    prep: Prep,
}

impl Member {
    /// A member for tests and tools: `sink` fed from `source` with `delivery`.
    pub fn new(
        label: &str,
        source: Box<dyn FrameSource>,
        sink: Box<dyn FrameSink>,
        delivery: Delivery,
    ) -> Member {
        Member {
            id: None,
            label: label.to_string(),
            source,
            sink,
            delivery,
            stats: Arc::new(SinkStats::default()),
            delay: Arc::new(AtomicU32::new(0)),
            line: DelayLine::default(),
            prep: Prep::default(),
        }
    }

    /// Its frame rate: its override, else its screen's.
    fn rate(&self) -> FrameRate {
        self.delivery.rate.unwrap_or_else(|| self.source.rate())
    }
}

/// One tick of a "Keep in step" group (`docs/MEDIA-API.md` §9, "wall … group"; IDN's word
/// for different feeds in step: one sender per group, a tick's frames for all of the group's
/// outputs sent back to back): every member's frame for the tick is made first (crop, scale,
/// fill or key; on threads of their own when more than one has such work), then all of them
/// go to their sinks one right after the other, in the group's order, with the tick's
/// `timecode` and the group's `rate`. A member whose screen has rendered nothing yet is left
/// out of the tick. Returns how many were sent.
pub fn send_tick(members: &mut [Member], timecode: i64, rate: FrameRate) -> usize {
    let frames: Vec<Option<Arc<RenderedFrame>>> = members
        .iter_mut()
        .map(|m| {
            let f = m.source.latest()?;
            Some(m.line.push(f, m.delay.load(Ordering::Relaxed)))
        })
        .collect();
    let busy = members
        .iter()
        .zip(&frames)
        .filter(|(m, f)| f.as_ref().is_some_and(|f| m.prep.stale(f, &m.delivery)))
        .count();
    let shapes: Vec<Option<Shape>> = if busy > 1 {
        std::thread::scope(|sc| {
            let jobs: Vec<_> = members
                .iter_mut()
                .zip(&frames)
                .map(|(m, f)| {
                    let f = f.clone();
                    sc.spawn(move || f.map(|f| m.prep.make(&f, &m.delivery)))
                })
                .collect();
            jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
        })
    } else {
        members
            .iter_mut()
            .zip(&frames)
            .map(|(m, f)| f.as_ref().map(|f| m.prep.make(f, &m.delivery)))
            .collect()
    };
    let mut sent = 0;
    // Back to back: nothing but the sends between the first and the last.
    for ((m, f), shape) in members.iter_mut().zip(&frames).zip(&shapes) {
        let (Some(f), Some(shape)) = (f, shape) else {
            continue;
        };
        let Member {
            sink,
            prep,
            stats,
            label,
            ..
        } = m;
        let frame = output::Frame {
            width: shape.width,
            height: shape.height,
            pixels: prep.pixels(f, shape),
            alpha: shape.alpha,
            frame_rate: rate,
            timecode,
        };
        deliver(&mut **sink, &frame, stats, label);
        sent += 1;
    }
    sent
}

/// A "Keep in step" group's sender: one thread at the rate of the group's first output,
/// sending each tick's frames of all its outputs back to back ([`send_tick`]).
struct StepGroup {
    members: Arc<Mutex<Vec<Member>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

fn step_loop(members: Arc<Mutex<Vec<Member>>>, stop: Arc<AtomicBool>) {
    let mut fr: Option<FrameRate> = None;
    let mut period = std::time::Duration::from_millis(33);
    let mut next_due = std::time::Instant::now();
    while !stop.load(Ordering::Acquire) {
        let now = std::time::Instant::now();
        let Some(rate) = crate::lock(&members).first().map(Member::rate) else {
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        };
        if fr != Some(rate) {
            fr = Some(rate);
            period = crate::engine::period_of(rate);
            next_due = crate::engine::on_grid(now, period);
        }
        if now < next_due {
            std::thread::sleep((next_due - now).min(std::time::Duration::from_millis(50)));
            continue;
        }
        // The instant this tick presents, as the screens' clocks stamp it (same grid).
        let timecode = audio::timecode(next_due);
        send_tick(&mut crate::lock(&members), timecode, rate);
        next_due += period;
        if next_due < now {
            next_due = crate::engine::on_grid(now, period);
        }
    }
}

/// This server's "Keep in step" groups ([`OutputBinding::step_group`]), by name.
#[derive(Default)]
pub struct StepGroups {
    groups: Mutex<std::collections::HashMap<String, StepGroup>>,
}

impl StepGroups {
    /// Puts `m` at the end of `group`, starting the group's sender with its first output.
    pub fn join(&self, group: &str, m: Member) {
        let mut all = crate::lock(&self.groups);
        if let Some(g) = all.get(group) {
            crate::lock(&g.members).push(m);
            return;
        }
        let members = Arc::new(Mutex::new(vec![m]));
        let stop = Arc::new(AtomicBool::new(false));
        let (ms, st) = (members.clone(), stop.clone());
        let handle = std::thread::Builder::new()
            .name(format!("step {group}").chars().take(15).collect())
            .spawn(move || step_loop(ms, st))
            .map_err(|e| tracing::error!(group, "cannot start the step group's sender: {e}"))
            .ok();
        tracing::info!(group, "keep-in-step group started");
        all.insert(
            group.to_string(),
            StepGroup {
                members,
                stop,
                handle,
            },
        );
    }

    /// Takes the output `id` out of `group`: its sink is dropped (an IDN source withdrawn)
    /// before this returns; the group's last output stops its sender.
    pub fn leave(&self, group: &str, id: Option<OutputId>) {
        let mut all = crate::lock(&self.groups);
        let Some(g) = all.get(group) else { return };
        let gone: Vec<Member> = {
            let mut ms = crate::lock(&g.members);
            let (out, keep): (Vec<Member>, Vec<Member>) = ms.drain(..).partition(|m| m.id == id);
            *ms = keep;
            out
        };
        drop(gone);
        if crate::lock(&g.members).is_empty()
            && let Some(mut g) = all.remove(group)
        {
            g.stop.store(true, Ordering::Release);
            if let Some(h) = g.handle.take() {
                let _ = h.join();
            }
            tracing::info!(group, "keep-in-step group stopped");
        }
    }

    /// The groups and their outputs' names, in sending order.
    pub fn list(&self) -> Vec<(String, Vec<String>)> {
        let mut out: Vec<(String, Vec<String>)> = crate::lock(&self.groups)
            .iter()
            .map(|(n, g)| {
                (
                    n.clone(),
                    crate::lock(&g.members)
                        .iter()
                        .map(|m| m.label.clone())
                        .collect(),
                )
            })
            .collect();
        out.sort();
        out
    }
}

fn safe_file_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if t.is_empty() { "screen".into() } else { t }
}

/// Whether `query` names `screen` (ID, or name case-insensitively).
pub fn screen_matches(screen: &Screen, query: &str) -> bool {
    screen.id.0.to_string() == query || screen.name.eq_ignore_ascii_case(query)
}

/// The display name of a binding's output ("IDN: Main", "Display: HDMI-A-2 (key)").
pub fn binding_label(b: &OutputBinding) -> (String, &'static str) {
    let (name, kind) = transport_label(b);
    match b.target {
        OutputTarget::Fill => (format!("{name} (fill)"), kind),
        OutputTarget::Key => (format!("{name} (key)"), kind),
        _ => (name, kind),
    }
}

fn transport_label(b: &OutputBinding) -> (String, &'static str) {
    match &b.transport {
        OutputTransport::Idn { source_name, .. } => (format!("IDN: {source_name}"), "idn"),
        OutputTransport::Omt { name } => (format!("OMT: {name}"), "omt"),
        OutputTransport::Display { selector, .. } => (
            format!("Display: {}", crate::displays::selector_label(selector)),
            "display",
        ),
        OutputTransport::Sdi { device, .. } => (format!("SDI: {device}"), "sdi"),
        OutputTransport::Placeholder => (format!("Placeholder: {}", b.name), "placeholder"),
        OutputTransport::Unknown => (format!("Output: {}", b.name), "unknown"),
    }
}

/// One frame at `rate`, ns.
fn period_ns(rate: FrameRate) -> u64 {
    1_000_000_000 * rate.den.max(1) as u64 / rate.num.max(1) as u64
}

/// Builds the output of one binding. Unavailable outputs (displays, SDI, a source that
/// fails to start) are logged and kept as inactive entries; nothing here is fatal. With
/// `sound`, an IDN or OMT binding that has `embedAudio` sends the program audio.
pub fn build_binding(
    screen: &Screen,
    b: &OutputBinding,
    sound: Option<&crate::sound::Hub>,
    displays: Option<&crate::displays::Displays>,
) -> OutputRuntime {
    let (name, kind) = binding_label(b);
    let mut audio_sender: Option<Box<dyn output::AudioSink>> = None;
    let mut instead = None;
    let problem = Delivery::problem(b, screen);
    let sink: anyhow::Result<Box<dyn FrameSink>> = match &b.transport {
        // Nothing to open: the slot waits for hardware.
        OutputTransport::Placeholder => Err(anyhow::anyhow!("No hardware yet")),
        _ if let Some(p) = &problem => Err(anyhow::anyhow!(p.clone())),
        OutputTransport::Idn {
            source_name,
            groups,
        } => idn_sink(screen, b, source_name, groups, &mut audio_sender).map(|s| {
            instead = s.instead();
            Box::new(s) as Box<dyn FrameSink>
        }),
        OutputTransport::Omt { name } => omt_sink(b, name, &mut audio_sender),
        OutputTransport::Display { .. } => match displays {
            Some(d) => d.open(b),
            None => Err(anyhow::anyhow!("display outputs are not available here")),
        },
        OutputTransport::Sdi { .. } => Err(anyhow::anyhow!("SDI outputs are not supported yet")),
        OutputTransport::Unknown => Err(anyhow::anyhow!("no transport configured")),
    };
    let mut rt = OutputRuntime::new(name, kind, "binding", Some(b), sink, screen);
    rt.problem = problem;
    rt.instead = instead;
    rt.display_signature = displays.and_then(|d| d.signature(b));
    if let (Some(sender), Some(hub), true) = (audio_sender, sound, rt.active) {
        let level = hub.output(b.id);
        let stop = Arc::new(AtomicBool::new(false));
        match crate::sound::spawn_embedded_audio(
            &rt.name,
            hub,
            sender,
            level.clone(),
            rt.delay.clone(),
            rt.frame_period.clone(),
            stop.clone(),
        ) {
            Ok(h) => {
                *crate::lock(&rt.audio_worker) = Some((stop, h));
                rt.audio = Some(level);
                tracing::info!(output = %rt.name, "embedding program audio");
            }
            Err(e) => tracing::error!(output = %rt.name, "cannot start the audio worker: {e}"),
        }
    }
    rt
}

/// An IDN Open Protocol sink for a binding.
fn idn_sink(
    screen: &Screen,
    b: &OutputBinding,
    source_name: &str,
    groups: &[String],
    audio_sender: &mut Option<Box<dyn output::AudioSink>>,
) -> anyhow::Result<IdnSink> {
    let delivery = Delivery::of(b);
    let alpha = delivery.alpha.unwrap_or(screen.alpha);
    let mut cfg = IdnSenderConfig::new(source_name);
    cfg.groups = groups.to_vec();
    cfg.format = b.video_format;
    // The halves of a Fill/Key pair are opaque pictures.
    let half = matches!(delivery.target, OutputTarget::Fill | OutputTarget::Key);
    cfg.alpha = !half && matches!(alpha, AlphaMode::Straight | AlphaMode::Premultiplied);
    cfg.frame_rate = delivery.rate.unwrap_or(screen.frame_rate);
    let s = IdnSink::new(cfg)?;
    if b.embed_audio {
        *audio_sender = Some(Box::new(s.audio_sender()));
    }
    Ok(s)
}

/// An OMT sink for a binding (the halves of a Fill/Key pair are opaque frames already: the
/// worker flattens them before the sink sees them).
fn omt_sink(
    b: &OutputBinding,
    name: &str,
    audio_sender: &mut Option<Box<dyn output::AudioSink>>,
) -> anyhow::Result<Box<dyn FrameSink>> {
    let s = output::OmtSink::new(output::OmtSenderConfig::new(name))?;
    if b.embed_audio {
        *audio_sender = Some(Box::new(s.audio_sender()));
    }
    Ok(Box::new(s))
}

/// The command-line development outputs of one screen.
pub fn build_cli(screen: &Screen, dev: &DevOutputs) -> Vec<OutputRuntime> {
    let mut out = Vec::new();
    if let Some(prefix) = &dev.idn_prefix {
        let name = format!("{prefix} {}", screen.name);
        let mut cfg = IdnSenderConfig::new(name.clone());
        cfg.alpha = matches!(screen.alpha, AlphaMode::Straight | AlphaMode::Premultiplied);
        cfg.frame_rate = screen.frame_rate;
        out.push(OutputRuntime::new(
            format!("IDN: {name}"),
            "idn",
            "cli",
            None,
            IdnSink::new(cfg).map(|s| Box::new(s) as Box<dyn FrameSink>),
            screen,
        ));
    }
    if let Some(dir) = &dev.png_dir {
        let d = dir.join(safe_file_name(&screen.name));
        out.push(OutputRuntime::new(
            format!("PNG every {}: {}", dev.png_every, d.display()),
            "png",
            "cli",
            None,
            PngSink::every_nth(d, dev.png_every.max(1)).map(|s| Box::new(s) as Box<dyn FrameSink>),
            screen,
        ));
    }
    if let Some(q) = &dev.preview
        && screen_matches(screen, q)
    {
        if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
            tracing::warn!(
                "--preview: no DISPLAY / WAYLAND_DISPLAY set; ffplay will probably fail"
            );
        }
        out.push(OutputRuntime::new(
            format!("Preview: {}", screen.name),
            "preview",
            "cli",
            None,
            Ok(Box::new(FfmpegSink::preview(&screen.name))),
            screen,
        ));
    }
    out
}

/// The enabled bindings of `screen`, in data order (none with `--no-bindings`).
pub fn bindings_of<'a>(
    data: &'a ShowData,
    screen: &Screen,
    dev: &DevOutputs,
) -> Vec<&'a OutputBinding> {
    if dev.no_bindings {
        return Vec::new();
    }
    data.outputs
        .iter()
        .filter(|b| b.screen == screen.id && b.enabled)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    type SendLog = Arc<Mutex<Vec<(String, i64, (u32, u32), FrameRate)>>>;

    /// A sink that writes down what it was sent, in order, into a log shared by a group.
    struct LogSink {
        name: String,
        log: SendLog,
    }

    impl FrameSink for LogSink {
        fn name(&self) -> &str {
            &self.name
        }
        fn send(&mut self, f: &output::Frame<'_>) -> anyhow::Result<()> {
            assert_eq!(f.pixels.len(), (f.width * f.height * 4) as usize);
            self.log.lock().unwrap().push((
                self.name.clone(),
                f.timecode,
                (f.width, f.height),
                f.frame_rate,
            ));
            Ok(())
        }
    }

    /// A screen with a fixed latest frame (`None`: nothing rendered yet).
    struct Still(Option<Arc<RenderedFrame>>, FrameRate);

    impl FrameSource for Still {
        fn latest(&self) -> Option<Arc<RenderedFrame>> {
            self.0.clone()
        }
        fn rate(&self) -> FrameRate {
            self.1
        }
    }

    fn frame(w: u32, h: u32, seq: u64) -> Arc<RenderedFrame> {
        Arc::new(RenderedFrame {
            width: w,
            height: h,
            data: vec![128; (w * h * 4) as usize],
            alpha: AlphaMode::Opaque,
            sequence: seq,
        })
    }

    fn member(name: &str, f: Option<Arc<RenderedFrame>>, d: Delivery, log: &SendLog) -> Member {
        Member::new(
            name,
            Box::new(Still(f, FrameRate::FPS30)),
            Box::new(LogSink {
                name: name.into(),
                log: log.clone(),
            }),
            d,
        )
    }

    #[test]
    fn a_step_groups_tick_goes_out_back_to_back_in_order() {
        let log: SendLog = Arc::default();
        let scaled = Delivery {
            size: Some((64, 36)),
            ..Delivery::default()
        };
        let key = Delivery {
            target: OutputTarget::Key,
            size: Some((32, 18)),
            ..Delivery::default()
        };
        let mut ms = vec![
            member("left", Some(frame(128, 72, 1)), Delivery::default(), &log),
            // Two members with work to do: made on threads of their own, sent in order.
            member("centre", Some(frame(128, 72, 2)), scaled, &log),
            member("right", Some(frame(96, 54, 3)), key, &log),
            // Nothing rendered yet: left out of the tick.
            member("late", None, Delivery::default(), &log),
        ];
        for (tick, tc) in [(0, 1_000), (1, 1_333)] {
            assert_eq!(send_tick(&mut ms, tc, FrameRate::FPS50), 3, "tick {tick}");
        }
        let log = log.lock().unwrap();
        let names: Vec<&str> = log.iter().map(|e| e.0.as_str()).collect();
        assert_eq!(
            names,
            ["left", "centre", "right", "left", "centre", "right"]
        );
        // One tick's frames carry its timecode and the group's rate; each its own size.
        assert!(
            log[..3]
                .iter()
                .all(|e| e.1 == 1_000 && e.3 == FrameRate::FPS50)
        );
        assert!(log[3..].iter().all(|e| e.1 == 1_333));
        assert_eq!(
            log[..3].iter().map(|e| e.2).collect::<Vec<_>>(),
            [(128, 72), (64, 36), (32, 18)]
        );
    }

    #[test]
    fn a_step_member_keeps_its_video_delay() {
        let log: SendLog = Arc::default();
        let src = Arc::new(Mutex::new(frame(8, 8, 1)));
        struct Moving(Arc<Mutex<Arc<RenderedFrame>>>);
        impl FrameSource for Moving {
            fn latest(&self) -> Option<Arc<RenderedFrame>> {
                Some(self.0.lock().unwrap().clone())
            }
            fn rate(&self) -> FrameRate {
                FrameRate::FPS25
            }
        }
        let m = Member::new(
            "delayed",
            Box::new(Moving(src.clone())),
            Box::new(LogSink {
                name: "delayed".into(),
                log: log.clone(),
            }),
            Delivery::default(),
        );
        m.delay.store(1, Ordering::Relaxed);
        assert_eq!(m.rate(), FrameRate::FPS25, "its screen's rate");
        let mut ms = vec![m];
        for seq in 1..=3u64 {
            *src.lock().unwrap() = frame(8, 8, seq);
            send_tick(&mut ms, seq as i64, FrameRate::FPS25);
        }
        assert_eq!(log.lock().unwrap().len(), 3);
        // The line holds the delay plus one; the oldest goes out.
        assert_eq!(ms[0].line.len(), 2);
        assert_eq!(ms[0].line.items.front().map(|f| f.sequence), Some(2));
    }

    #[test]
    fn step_groups_start_with_their_first_output_and_stop_with_their_last() {
        let groups = StepGroups::default();
        let log: SendLog = Arc::default();
        let a = OutputId::new();
        let b = OutputId::new();
        let mut ma = member("A", Some(frame(4, 4, 1)), Delivery::default(), &log);
        ma.id = Some(a);
        let mut mb = member("B", Some(frame(4, 4, 1)), Delivery::default(), &log);
        mb.id = Some(b);
        groups.join("Front", ma);
        groups.join("Front", mb);
        assert_eq!(
            groups.list(),
            [("Front".to_string(), vec!["A".to_string(), "B".to_string()])]
        );
        // The sender ticks: both go out, A before B on each tick. (It runs from A's joining, so
        // the first ticks may be A's alone.)
        let sent_b = || log.lock().unwrap().iter().filter(|s| s.0 == "B").count();
        let t0 = std::time::Instant::now();
        while sent_b() < 2 && t0.elapsed() < std::time::Duration::from_secs(5) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        {
            let l = log.lock().unwrap();
            let first = l.iter().position(|s| s.0 == "B");
            let first = first.expect("the group's sender sends") - 1;
            assert!(l.len() >= first + 4, "the group's sender goes on");
            for pair in l[first..].chunks(2).filter(|c| c.len() == 2) {
                assert_eq!((pair[0].0.as_str(), pair[1].0.as_str()), ("A", "B"));
                assert_eq!(pair[0].1, pair[1].1, "one tick, one timecode");
            }
        }
        groups.leave("Front", Some(a));
        assert_eq!(groups.list()[0].1, ["B"]);
        groups.leave("Front", Some(b));
        assert!(groups.list().is_empty(), "the last output stops the group");
    }

    #[test]
    fn only_idn_outputs_have_a_step_group() {
        let mut b = OutputBinding {
            transport: OutputTransport::Idn {
                source_name: "Left".into(),
                groups: Vec::new(),
            },
            step_group: Some("  Front ".into()),
            ..OutputBinding::default()
        };
        assert_eq!(step_group_of(&b).as_deref(), Some("Front"));
        b.step_group = Some("   ".into());
        assert_eq!(step_group_of(&b), None);
        b.step_group = Some("Front".into());
        b.transport = OutputTransport::Omt { name: "x".into() };
        assert_eq!(step_group_of(&b), None);
    }

    #[test]
    fn delay_line_delivers_in_order_after_n_frames() {
        let mut d = DelayLine::default();
        // Delay 3: the first pushes repeat the oldest frame, then frame n-3 comes out.
        let out: Vec<u32> = (0..8).map(|i| d.push(i, 3)).collect();
        assert_eq!(out, vec![0, 0, 0, 0, 1, 2, 3, 4]);
        assert_eq!(d.len(), 4);
        // Delay 0 passes frames straight through.
        let mut z = DelayLine::default();
        assert_eq!(
            (0..3).map(|i| z.push(i, 0)).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        // Shortening the delay drops the oldest frames at once.
        assert_eq!(d.push(8, 1), 7);
        assert_eq!(d.len(), 2);
    }
}

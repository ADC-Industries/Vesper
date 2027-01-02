//! Vesper Transept's preview video: Program, Preview and the inputs strip (the engine's
//! multiview) encoded once each as low-latency H.264 and sent to every subscriber of the
//! socket `/api/v1/transept/video` (`api/video.rs`; wire format in
//! [`protocol::transept_video`], design in `docs/TRANSEPT-PLAN.md`, "Preview video in the
//! app").
//!
//! - **Pictures in** come from a [`FrameSource`]: Y'CbCr planes (4:2:0, 4:2:2 or 4:4:4, 8 bits,
//!   limited range, as IDN's taps give them), their size, rate and the engine's frame time.
//!   The server starts with [`NoSource`] (every stream reports why it has no pictures) until
//!   the engine's source is set ([`VideoHub::set_source`]): [`TranseptSource`], set at the
//!   server's start. [`TestPattern`] is a synthetic one.
//! - **One encode per stream**, on a thread of its own that runs only while the stream has a
//!   subscriber (the source subscribed only then too): IDN's H.264 encoder through the system
//!   FFmpeg ([`idn_ffmpeg::Ffmpeg::h264`]: the GPU's (VA-API, NVENC, Quick Sync, AMF), else
//!   OpenH264 on the CPU; never libx264, which is refused). No B-frames, constant bit rate
//!   (3.5 Mb/s at 720p30, scaled by pixels a second), a keyframe every 2 s and one forced on the
//!   next frame when a client joins or resumes after a drop (at most one per 250 ms). SPS and
//!   PPS go in front of every IDR. The `stream` message (codec string from the SPS) precedes
//!   each generation's first picture; a new generation starts when the source's pictures
//!   change size, rate or layout or the source starts again (its `source_generation`).
//! - **JPEG fallback:** the same stream as JPEG pictures, at most
//!   [`protocol::TRANSEPT_VIDEO_JPEG_FPS`] a second, for a client without an H.264 decoder;
//!   works when no H.264 encoder opens.
//! - **Slow clients:** each client has a queue of [`QUEUE`] pictures per stream. A picture that
//!   doesn't fit is dropped for that client, and so is every picture after it until the next
//!   keyframe (forced at once), which carries the discontinuity flag. The queue never grows.

mod engine;
pub use engine::TranseptSource;

use idn_open_protocol::codec::{Codec, Encoded, EncoderConfig, VideoEncoder};
use idn_open_protocol::shq::{Fourcc, Plane};
use protocol::{
    TRANSEPT_VIDEO_JPEG_FPS, TRANSEPT_VIDEO_KEYFRAME, TranseptVideoErrorCode,
    TranseptVideoFormat as Format, TranseptVideoHeader, TranseptVideoMessage as Message,
    TranseptVideoStream as Stream,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use vesper_core::lock;

/// Pictures a client's queue holds per stream before it drops to the next keyframe.
pub const QUEUE: usize = 3;

/// The longest gap between keyframes.
pub const GOP: Duration = Duration::from_secs(2);

/// Forced keyframes (a join, a resume) at most this often.
pub const FORCE_EVERY: Duration = Duration::from_millis(250);

/// A source with no pictures is asked again this often while the stream has subscribers.
pub const RETRY: Duration = Duration::from_secs(1);

/// JPEG quality of the fallback format.
const JPEG_QUALITY: u8 = 70;

/// A picture from the engine.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// The planes' layout: `Shq0` (4:2:0), `Shq2` (4:2:2) or `Shq4` (4:4:4); an alpha plane
    /// (`Shq7`, `Shq9`) is ignored.
    pub layout: Fourcc,
    /// Y, Cb, Cr (and alpha): 8 bits, limited range.
    pub planes: Arc<Vec<Plane>>,
    /// Pictures a second, numerator and denominator.
    pub frame_rate: (u32, u32),
    /// The engine's frame time, µs.
    pub time_us: u64,
    /// The source's run (the engine's generation): a change starts a new stream generation.
    pub source_generation: u64,
}

/// Where a source hands a stream's pictures ([`FrameSink::frame`]), and says when they stop
/// ([`FrameSink::paused`]).
#[derive(Clone)]
pub struct FrameSink {
    frame: Arc<dyn Fn(VideoFrame) + Send + Sync>,
    paused: Arc<dyn Fn(&str) + Send + Sync>,
}

impl FrameSink {
    /// A sink calling `frame` with every picture and `paused` with why they stopped.
    pub fn new(
        frame: impl Fn(VideoFrame) + Send + Sync + 'static,
        paused: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        FrameSink {
            frame: Arc::new(frame),
            paused: Arc::new(paused),
        }
    }

    /// One picture.
    pub fn frame(&self, f: VideoFrame) {
        (self.frame)(f)
    }

    /// The pictures stopped after the subscription had some (the engine stopped, nothing on
    /// preview): why, for people. Every subscriber gets it as `streamError` (once per reason);
    /// the next picture resumes the stream: its `stream` message again and a keyframe.
    pub fn paused(&self, reason: &str) {
        (self.paused)(reason)
    }
}

/// Where the streams' pictures come from (the switcher engine; a test pattern in the tests).
pub trait FrameSource: Send + Sync {
    /// Starts calling `sink` with every picture of `stream` until the returned handle is
    /// dropped, following the source across its restarts (a new `source_generation`).
    /// `Err` with the reason, for people, when the stream has no pictures now: asked again
    /// every [`RETRY`].
    fn subscribe(&self, stream: Stream, sink: FrameSink) -> Result<Box<dyn Send>, String>;
}

/// No pictures: the server's source until the engine's is set.
pub struct NoSource;

impl FrameSource for NoSource {
    fn subscribe(&self, _: Stream, _: FrameSink) -> Result<Box<dyn Send>, String> {
        Err("Transept's video isn't available: the switcher engine has no pictures yet".into())
    }
}

/// One encoded picture for one client.
#[derive(Clone, Debug)]
pub struct Item {
    /// The `stream` message of its generation and format: sent first when it differs from the
    /// last one the client got for the stream.
    pub info: Arc<Message>,
    /// Header and payload, the discontinuity flag clear.
    pub bytes: axum::body::Bytes,
    /// Pictures were dropped for this client before this one: set the flag.
    pub discontinuity: bool,
    /// The stream's pauses before its picture was taken: one from before a pause the client
    /// was told of ([`Ctl::Paused`]) is never sent after it.
    pub epoch: u64,
}

impl Item {
    /// The binary message for the client.
    pub fn message(&self) -> axum::body::Bytes {
        if !self.discontinuity {
            return self.bytes.clone();
        }
        let mut v = self.bytes.to_vec();
        v[2] |= protocol::TRANSEPT_VIDEO_DISCONTINUITY;
        v.into()
    }
}

/// Besides pictures, for a client's socket writer.
#[derive(Clone, Debug, PartialEq)]
pub enum Ctl {
    /// A message to send (`streamError`).
    Message(Message),
    /// The stream was subscribed (again): its next picture gets its `stream` message whatever
    /// was sent before. Read before that picture.
    Reset(Stream),
    /// The stream's pictures stopped (its pause number): pictures of an earlier epoch still
    /// queued for the client are dropped, not sent after the reason (the `streamError` that
    /// follows).
    Paused(Stream, u64),
}

/// A client's sending side, kept by the hub.
#[derive(Clone)]
pub struct ClientTx {
    id: u64,
    frames: [mpsc::Sender<Item>; 5],
    ctl: mpsc::UnboundedSender<Ctl>,
}

/// A client's receiving side: its socket writer reads these.
pub struct ClientRx {
    /// Pictures, per stream (wire order).
    pub frames: [mpsc::Receiver<Item>; 5],
    /// `streamError` messages and resets: read first.
    pub ctl: mpsc::UnboundedReceiver<Ctl>,
}

/// The streams and their subscribers.
pub struct VideoHub {
    source: Arc<Mutex<Arc<dyn FrameSource>>>,
    /// Moves on with every [`VideoHub::set_source`]: running streams subscribe again.
    source_epoch: Arc<AtomicU64>,
    streams: [Arc<StreamHub>; 5],
    next_client: AtomicU64,
    drops: Arc<AtomicU64>,
}

impl Default for VideoHub {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoHub {
    /// A hub with [`NoSource`].
    pub fn new() -> Self {
        let source: Arc<Mutex<Arc<dyn FrameSource>>> = Arc::new(Mutex::new(Arc::new(NoSource)));
        let source_epoch = Arc::new(AtomicU64::new(0));
        let drops = Arc::new(AtomicU64::new(0));
        let streams = Stream::ALL.map(|stream| {
            Arc::new(StreamHub {
                stream,
                source: source.clone(),
                source_epoch: source_epoch.clone(),
                drops: drops.clone(),
                state: Mutex::new(State::default()),
                slot: Arc::new(Slot::default()),
                frame_epoch: AtomicU64::new(0),
            })
        });
        VideoHub {
            source,
            source_epoch,
            streams,
            next_client: AtomicU64::new(1),
            drops,
        }
    }

    /// Where pictures come from from now on (running streams subscribe again).
    pub fn set_source(&self, source: Arc<dyn FrameSource>) {
        *lock(&self.source) = source;
        self.source_epoch.fetch_add(1, Ordering::SeqCst);
    }

    /// Pictures dropped for slow clients so far (each drop to the next keyframe counts once).
    pub fn drops(&self) -> u64 {
        self.drops.load(Ordering::Relaxed)
    }

    /// A new client's two sides.
    pub fn client(&self) -> (ClientTx, ClientRx) {
        let (a, ra) = mpsc::channel(QUEUE);
        let (b, rb) = mpsc::channel(QUEUE);
        let (c, rc) = mpsc::channel(QUEUE);
        let (d, rd) = mpsc::channel(QUEUE);
        let (e, re) = mpsc::channel(QUEUE);
        let (ctl, rctl) = mpsc::unbounded_channel();
        let id = self.next_client.fetch_add(1, Ordering::Relaxed);
        (
            ClientTx {
                id,
                frames: [a, b, c, d, e],
                ctl,
            },
            ClientRx {
                frames: [ra, rb, rc, rd, re],
                ctl: rctl,
            },
        )
    }

    /// Starts `stream` for the client in `format` (again, in another format, when it had it).
    /// IDN media (`Format::Idn`) sends no pictures here: the stream is stopped for the client
    /// (the socket answers with the engine's IDN source, `api/video.rs`).
    pub fn subscribe(&self, client: &ClientTx, stream: Stream, format: Format) {
        if format == Format::Idn {
            self.unsubscribe(client, stream);
            return;
        }
        self.streams[stream.wire() as usize].subscribe(client, format);
    }

    /// Stops `stream` for the client.
    pub fn unsubscribe(&self, client: &ClientTx, stream: Stream) {
        self.streams[stream.wire() as usize].remove(client.id);
    }

    /// Stops every stream for the client (its socket closed).
    pub fn leave(&self, client: &ClientTx) {
        for s in &self.streams {
            s.remove(client.id);
        }
    }
}

/// The newest picture, handed from the source to the stream's thread.
#[derive(Default)]
struct Slot {
    frame: Mutex<Option<VideoFrame>>,
    ready: Condvar,
}

struct Sub {
    id: u64,
    format: Format,
    tx: mpsc::Sender<Item>,
    ctl: mpsc::UnboundedSender<Ctl>,
    /// Sends nothing until a keyframe (just joined, or dropped).
    waiting_key: bool,
    /// Pictures were dropped: the next one sent carries the discontinuity flag.
    dropped: bool,
}

#[derive(Default)]
struct State {
    subs: Vec<Sub>,
    /// The stream's thread runs.
    running: bool,
    /// A keyframe is wanted (a join, a resume).
    force_key: bool,
    /// Why the source has no pictures (both formats).
    source_error: Option<String>,
    /// A subscriber came: ask a source that had no pictures again now.
    retry_source: bool,
    /// Why no H.264 encoder opened (H.264 subscribers only).
    encoder_error: Option<String>,
    /// The last generation started: generations keep growing across the thread's runs.
    generation: u32,
    /// The source said its pictures stopped ([`FrameSink::paused`]): the next picture resumes
    /// the stream for everyone (its `stream` message again, a keyframe).
    paused: bool,
    /// Pauses so far ([`Item::epoch`]).
    epoch: u64,
}

struct StreamHub {
    stream: Stream,
    source: Arc<Mutex<Arc<dyn FrameSource>>>,
    source_epoch: Arc<AtomicU64>,
    drops: Arc<AtomicU64>,
    state: Mutex<State>,
    slot: Arc<Slot>,
    /// The epoch of the picture being encoded (set and read by the stream's thread).
    frame_epoch: AtomicU64,
}

fn error_message(stream: Stream, message: &str) -> Message {
    Message::StreamError {
        stream,
        message: message.to_string(),
        code: None,
    }
}

/// No H.264 encoder opened (or it failed): the app switches to JPEG on its code.
fn encoder_message(stream: Stream, message: &str) -> Message {
    Message::StreamError {
        stream,
        message: message.to_string(),
        code: Some(TranseptVideoErrorCode::NoEncoder),
    }
}

impl StreamHub {
    fn subscribe(self: &Arc<Self>, client: &ClientTx, format: Format) {
        let mut st = lock(&self.state);
        st.subs.retain(|s| s.id != client.id);
        let _ = client.ctl.send(Ctl::Reset(self.stream));
        // A source error may be stale (the engine started since): the source is asked again
        // at once and the answer reported afresh. A paused source keeps telling why (it says
        // again when that changes): told now. An encoder that didn't open stays so for the
        // generation: told now too.
        let paused = st.paused.then(|| st.source_error.clone()).flatten();
        if let Some(e) = paused {
            let _ = client
                .ctl
                .send(Ctl::Message(error_message(self.stream, &e)));
        } else {
            st.source_error = None;
            st.retry_source = true;
        }
        let error = (format == Format::H264)
            .then(|| st.encoder_error.clone())
            .flatten();
        if let Some(e) = error {
            let _ = client
                .ctl
                .send(Ctl::Message(encoder_message(self.stream, &e)));
        }
        st.subs.push(Sub {
            id: client.id,
            format,
            tx: client.frames[self.stream.wire() as usize].clone(),
            ctl: client.ctl.clone(),
            waiting_key: true,
            dropped: false,
        });
        st.force_key = true;
        if !st.running {
            st.running = true;
            let me = self.clone();
            let name = format!("transept-video-{}", self.stream.name());
            if let Err(e) = std::thread::Builder::new()
                .name(name)
                .spawn(move || me.run())
            {
                st.running = false;
                tracing::warn!("Transept video: no thread for {:?}: {e}", self.stream);
            }
        }
    }

    fn remove(&self, id: u64) {
        lock(&self.state).subs.retain(|s| s.id != id);
    }

    /// The source's pictures stopped ([`FrameSink::paused`]).
    fn pause(&self, reason: &str) {
        {
            let mut st = lock(&self.state);
            st.paused = true;
            st.epoch += 1;
            for s in &st.subs {
                let _ = s.ctl.send(Ctl::Paused(self.stream, st.epoch));
            }
        }
        self.report(None, reason);
    }

    /// Tells every subscriber of `format` (`None`: all) why there are no pictures, once per
    /// reason.
    fn report(&self, format: Option<Format>, message: &str) {
        let mut st = lock(&self.state);
        let slot = match format {
            Some(Format::H264) => &mut st.encoder_error,
            _ => &mut st.source_error,
        };
        if slot.as_deref() == Some(message) {
            return;
        }
        *slot = Some(message.to_string());
        let m = match format {
            Some(Format::H264) => encoder_message(self.stream, message),
            _ => error_message(self.stream, message),
        };
        for s in st
            .subs
            .iter()
            .filter(|s| format.is_none_or(|f| s.format == f))
        {
            let _ = s.ctl.send(Ctl::Message(m.clone()));
        }
    }

    /// Hands `item` (a keyframe or not) to every subscriber of `format`.
    fn deliver(&self, format: Format, keyframe: bool, info: &Arc<Message>, bytes: &[u8]) {
        let bytes = axum::body::Bytes::copy_from_slice(bytes);
        let mut st = lock(&self.state);
        let mut want_key = false;
        st.subs.retain_mut(|s| {
            if s.format != format || (s.waiting_key && !keyframe) {
                return true;
            }
            let item = Item {
                info: info.clone(),
                bytes: bytes.clone(),
                discontinuity: s.dropped,
                epoch: self.frame_epoch.load(Ordering::Relaxed),
            };
            match s.tx.try_send(item) {
                Ok(()) => {
                    s.waiting_key = false;
                    s.dropped = false;
                    true
                }
                Err(mpsc::error::TrySendError::Full(_)) => {
                    if !s.dropped {
                        self.drops.fetch_add(1, Ordering::Relaxed);
                    }
                    s.dropped = true;
                    s.waiting_key = true;
                    want_key = true;
                    true
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
        if want_key {
            st.force_key = true;
        }
    }

    /// The stream's thread: subscribes to the source, encodes for its subscribers, ends when
    /// the last one leaves.
    fn run(self: Arc<Self>) {
        let mut source: Option<Box<dyn Send>> = None;
        let mut tried_epoch = self.source_epoch.load(Ordering::SeqCst);
        let mut last_try: Option<Instant> = None;
        let mut h264 = H264State::default();
        let mut jpeg = JpegState::default();
        let mut key: Option<FormatKey> = None;
        let mut generation: u32 = lock(&self.state).generation;
        let mut last_forced: Option<Instant> = None;
        *lock(&self.slot.frame) = None;
        loop {
            let (has_h264, has_jpeg, force) = {
                let mut st = lock(&self.state);
                if st.subs.is_empty() {
                    st.running = false;
                    st.force_key = false;
                    st.source_error = None;
                    st.encoder_error = None;
                    st.retry_source = false;
                    st.paused = false;
                    break;
                }
                let force = st.force_key && last_forced.is_none_or(|t| t.elapsed() >= FORCE_EVERY);
                if force {
                    st.force_key = false;
                }
                let h = st.subs.iter().any(|s| s.format == Format::H264);
                let j = st.subs.iter().any(|s| s.format == Format::Jpeg);
                if !h {
                    // The H.264 state starts again below: a new H.264 subscriber isn't told
                    // why the last one had no encoder.
                    st.encoder_error = None;
                }
                if std::mem::take(&mut st.retry_source) {
                    last_try = None;
                }
                (h, j, force)
            };
            // The source: subscribed (again after a new one was set), or asked again.
            let epoch = self.source_epoch.load(Ordering::SeqCst);
            if epoch != tried_epoch {
                tried_epoch = epoch;
                source = None;
                last_try = None;
            }
            if source.is_none() && last_try.is_none_or(|t| t.elapsed() >= RETRY) {
                last_try = Some(Instant::now());
                let src = lock(&self.source).clone();
                let (slot, cleared) = (self.slot.clone(), self.slot.clone());
                let me = Arc::downgrade(&self);
                let sink = FrameSink::new(
                    move |f| {
                        *lock(&slot.frame) = Some(f);
                        slot.ready.notify_one();
                    },
                    move |reason| {
                        // A picture from before the stop doesn't resume it.
                        *lock(&cleared.frame) = None;
                        if let Some(me) = me.upgrade() {
                            me.pause(reason);
                        }
                    },
                );
                match src.subscribe(self.stream, sink) {
                    Ok(handle) => {
                        source = Some(handle);
                        lock(&self.state).source_error = None;
                    }
                    Err(e) => self.report(None, &e),
                }
            }
            let frame = {
                let mut f = lock(&self.slot.frame);
                if f.is_none() {
                    f = self
                        .slot
                        .ready
                        .wait_timeout(f, Duration::from_millis(100))
                        .map(|(g, _)| g)
                        .unwrap_or_else(|e| e.into_inner().0);
                }
                f.take()
            };
            let Some(frame) = frame else {
                if force {
                    // Nothing to force it on yet: still wanted.
                    lock(&self.state).force_key = true;
                }
                continue;
            };
            // Back after a pause: every subscriber gets the `stream` message again and waits
            // for the keyframe forced now.
            let resumed = {
                let mut st = lock(&self.state);
                st.source_error = None;
                let resumed = std::mem::take(&mut st.paused);
                self.frame_epoch.store(st.epoch, Ordering::Relaxed);
                if resumed {
                    for s in &mut st.subs {
                        let _ = s.ctl.send(Ctl::Reset(self.stream));
                        s.waiting_key = true;
                    }
                }
                resumed
            };
            let force = force || resumed;
            let k = FormatKey::of(&frame);
            if key != Some(k) {
                key = Some(k);
                generation = generation.wrapping_add(1).max(1);
                lock(&self.state).generation = generation;
                h264 = self.reset_h264();
                jpeg = JpegState::default();
            }
            let mut forced = false;
            if has_h264 {
                forced = self.encode_h264(&mut h264, &frame, generation, force);
            } else {
                // (Its reason went when the last H.264 subscriber did, above.)
                h264 = H264State::default();
            }
            if has_jpeg {
                self.encode_jpeg(&mut jpeg, &frame, generation);
            }
            if force {
                if forced || !has_h264 {
                    last_forced = Some(Instant::now());
                } else {
                    lock(&self.state).force_key = true;
                }
            }
        }
        drop(source);
    }

    /// A fresh H.264 state; the reason the last one had no encoder goes with it (a new
    /// H.264 subscriber isn't told a stale one: the next state tries again).
    fn reset_h264(&self) -> H264State {
        lock(&self.state).encoder_error = None;
        H264State::default()
    }

    /// Encodes one picture for the H.264 subscribers; whether a forced keyframe went out.
    fn encode_h264(
        &self,
        h: &mut H264State,
        frame: &VideoFrame,
        generation: u32,
        force: bool,
    ) -> bool {
        if h.failed {
            return false;
        }
        if h.encoder.is_none() {
            match open_h264(frame) {
                Ok((enc, label)) => {
                    tracing::info!(
                        "Transept video: {} encodes {:?} at {}×{}",
                        label,
                        self.stream,
                        frame.width,
                        frame.height
                    );
                    lock(&self.state).encoder_error = None;
                    h.encoder = Some(enc);
                }
                Err(e) => {
                    tracing::warn!(
                        "Transept video: no H.264 encoder for {:?}: {e}",
                        self.stream
                    );
                    h.failed = true;
                    self.report(Some(Format::H264), &e);
                    return false;
                }
            }
        }
        let Some(enc) = h.encoder.as_mut() else {
            return false;
        };
        // A key forced on the first picture too: some encoders start with one anyway.
        let ask = force || h.pts == 0;
        let out = enc.encode(&frame.planes, frame.layout, h.pts, ask);
        h.pts += 1;
        let out = match out {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!("Transept video: encoding {:?} failed: {e}", self.stream);
                h.failed = true;
                h.encoder = None;
                self.report(
                    Some(Format::H264),
                    &format!("the H.264 encoder failed: {e}"),
                );
                return false;
            }
        };
        let mut forced = false;
        for e in out {
            let Some(au) = h.access_unit(e) else { continue };
            if au.keyframe {
                forced = true;
                let codec = codec_string(&au.data).unwrap_or_else(|| "avc1.4D401F".into());
                let fresh = !h.info.as_ref().is_some_and(|i| {
                    matches!(&**i, Message::Stream { codec: c, generation: g, .. }
                        if *c == codec && *g == generation)
                });
                if fresh {
                    h.info = Some(Arc::new(stream_info(self.stream, generation, codec, frame)));
                }
            }
            let Some(info) = h.info.clone() else {
                continue; // no keyframe yet: nothing a decoder could start from
            };
            let header = TranseptVideoHeader {
                stream: self.stream,
                flags: if au.keyframe {
                    TRANSEPT_VIDEO_KEYFRAME
                } else {
                    0
                },
                generation,
                sequence: h.sequence,
                time_us: frame.time_us,
            };
            h.sequence += 1;
            self.deliver(Format::H264, au.keyframe, &info, &header.encode(&au.data));
        }
        forced
    }

    /// Encodes one picture for the JPEG subscribers, at most
    /// [`TRANSEPT_VIDEO_JPEG_FPS`] a second.
    fn encode_jpeg(&self, j: &mut JpegState, frame: &VideoFrame, generation: u32) {
        let every = Duration::from_secs(1) / TRANSEPT_VIDEO_JPEG_FPS;
        if j.last
            .is_some_and(|t| t.elapsed() + Duration::from_millis(2) < every)
        {
            return;
        }
        j.last = Some(Instant::now());
        let jpeg = match frame_jpeg(frame, JPEG_QUALITY) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("Transept video: JPEG of {:?} failed: {e}", self.stream);
                return;
            }
        };
        let info = j
            .info
            .get_or_insert_with(|| {
                let mut m = stream_info(self.stream, generation, "jpeg".into(), frame);
                if let Message::Stream { fps, .. } = &mut m {
                    *fps = fps.min(TRANSEPT_VIDEO_JPEG_FPS as f64);
                }
                Arc::new(m)
            })
            .clone();
        let header = TranseptVideoHeader {
            stream: self.stream,
            flags: TRANSEPT_VIDEO_KEYFRAME,
            generation,
            sequence: j.sequence,
            time_us: frame.time_us,
        };
        j.sequence += 1;
        self.deliver(Format::Jpeg, true, &info, &header.encode(&jpeg));
    }
}

/// What makes a generation: a change of any of these starts a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FormatKey {
    width: usize,
    height: usize,
    layout: Fourcc,
    frame_rate: (u32, u32),
    source_generation: u64,
}

impl FormatKey {
    fn of(f: &VideoFrame) -> Self {
        FormatKey {
            width: f.width,
            height: f.height,
            layout: f.layout,
            frame_rate: f.frame_rate,
            source_generation: f.source_generation,
        }
    }
}

fn stream_info(stream: Stream, generation: u32, codec: String, f: &VideoFrame) -> Message {
    Message::Stream {
        stream,
        generation,
        codec,
        width: f.width as u32,
        height: f.height as u32,
        fps: f.frame_rate.0 as f64 / f.frame_rate.1.max(1) as f64,
    }
}

#[derive(Default)]
struct H264State {
    encoder: Option<Box<dyn VideoEncoder>>,
    /// No encoder opened (or it failed) in this generation: not tried again until the next.
    failed: bool,
    pts: i64,
    sequence: u64,
    /// The last parameter sets seen, for a keyframe that comes without them.
    parameter_sets: Vec<u8>,
    info: Option<Arc<Message>>,
}

#[derive(Default)]
struct JpegState {
    last: Option<Instant>,
    sequence: u64,
    info: Option<Arc<Message>>,
}

/// An access unit ready to send.
struct AccessUnit {
    data: Vec<u8>,
    keyframe: bool,
}

impl H264State {
    /// The access unit of `e`, SPS and PPS in front of a keyframe's IDR.
    fn access_unit(&mut self, e: Encoded) -> Option<AccessUnit> {
        if e.data.is_empty() {
            return None;
        }
        if has_start_code(&e.extra) && nal_types(&e.extra).contains(&7) {
            self.parameter_sets = e.extra.clone();
        }
        let types = nal_types(&e.data);
        if types.contains(&7) {
            // Its own parameter sets: kept for a later keyframe without them.
            self.parameter_sets = parameter_sets_of(&e.data);
        }
        let keyframe = e.keyframe || types.contains(&5);
        let data = if keyframe && !types.contains(&7) && !self.parameter_sets.is_empty() {
            with_parameter_sets(&e.data, &self.parameter_sets)
        } else {
            e.data
        };
        Some(AccessUnit { data, keyframe })
    }
}

/// An H.264 encoder for `f`'s size and rate: the GPU's, else OpenH264; never libx264.
fn open_h264(f: &VideoFrame) -> Result<(Box<dyn VideoEncoder>, &'static str), String> {
    let fps = f.frame_rate.0 as f64 / f.frame_rate.1.max(1) as f64;
    let cfg = EncoderConfig {
        codec: Codec::H264,
        width: f.width,
        height: f.height,
        frame_rate: f.frame_rate,
        bitrate: bitrate(f.width, f.height, fps),
        keyframe_interval: ((GOP.as_secs_f64() * fps).round() as u32).max(1),
        ..Default::default()
    };
    let ff = media::machine_ffmpeg();
    match ff.h264(&cfg) {
        Ok((_, idn_ffmpeg::Backend::X264)) => Err(
            "no H.264 encoder here: no GPU encoder and no OpenH264 (libx264 isn't used); \
             the JPEG format still works"
                .into(),
        ),
        Ok((enc, backend)) => Ok((enc, backend.label())),
        Err(e) => Err(format!(
            "no H.264 encoder opened here ({e}); the JPEG format still works"
        )),
    }
}

/// The bit rate for a stream: 3.5 Mb/s at 1280 × 720 × 30, scaled by pixels a second
/// (0.5–12 Mb/s).
pub fn bitrate(width: usize, height: usize, fps: f64) -> u64 {
    let base = 1280.0 * 720.0 * 30.0;
    let r = 3_500_000.0 * (width as f64 * height as f64 * fps) / base;
    r.clamp(500_000.0, 12_000_000.0) as u64
}

fn has_start_code(b: &[u8]) -> bool {
    b.starts_with(&[0, 0, 1]) || b.starts_with(&[0, 0, 0, 1])
}

/// The NAL units of an Annex B access unit: each one's bytes from its header, start codes
/// left out.
pub fn nal_units(au: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (n, &s) in starts.iter().enumerate() {
        let mut end = starts.get(n + 1).map_or(au.len(), |&next| next - 3);
        // A four-byte start code's leading zero belongs to it, not to this unit.
        while n + 1 < starts.len() && end > s && au[end - 1] == 0 {
            end -= 1;
        }
        if end > s {
            out.push(&au[s..end]);
        }
    }
    out
}

/// The NAL unit types of an access unit, in order.
pub fn nal_types(au: &[u8]) -> Vec<u8> {
    nal_units(au).iter().map(|n| n[0] & 0x1f).collect()
}

/// The SPS and PPS of an access unit, each with a 4-byte start code.
fn parameter_sets_of(au: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in nal_units(au) {
        if matches!(n[0] & 0x1f, 7 | 8) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(n);
        }
    }
    out
}

/// `au` with `sets` (Annex B SPS and PPS) put in front: after its access unit delimiter when
/// it starts with one.
fn with_parameter_sets(au: &[u8], sets: &[u8]) -> Vec<u8> {
    let units = nal_units(au);
    let mut out = Vec::with_capacity(au.len() + sets.len() + 8);
    let mut rest = &units[..];
    if let Some(first) = units.first()
        && first[0] & 0x1f == 9
    {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(first);
        rest = &units[1..];
    }
    out.extend_from_slice(sets);
    for n in rest {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(n);
    }
    out
}

/// The WebCodecs codec string of an access unit's SPS: `avc1.` and its profile, constraint
/// flags and level in hex.
pub fn codec_string(au: &[u8]) -> Option<String> {
    let sps = nal_units(au).into_iter().find(|n| n[0] & 0x1f == 7)?;
    (sps.len() >= 4).then(|| format!("avc1.{:02X}{:02X}{:02X}", sps[1], sps[2], sps[3]))
}

/// A picture as RGB (BT.709, limited range).
pub fn frame_rgb(f: &VideoFrame) -> Result<image::RgbImage, String> {
    let (w, h) = (f.width, f.height);
    let (y, cb, cr) = match f.planes.get(..3) {
        Some([y, cb, cr]) => (y, cb, cr),
        _ => return Err("a picture without three planes".into()),
    };
    if y.data.len() < w * h || cb.width == 0 || cb.height == 0 {
        return Err("a picture smaller than its size".into());
    }
    let (cw, ch) = (cb.width, cb.height);
    if cb.data.len() < cw * ch || cr.data.len() < cw * ch {
        return Err("a chroma plane smaller than its size".into());
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for row in 0..h {
        let crow = (row * ch / h).min(ch - 1);
        for col in 0..w {
            let ccol = (col * cw / w).min(cw - 1);
            let yy = (y.data[row * y.width + col] as f32 - 16.0) * (255.0 / 219.0);
            let u = (cb.data[crow * cw + ccol] as f32 - 128.0) * (255.0 / 224.0);
            let v = (cr.data[crow * cw + ccol] as f32 - 128.0) * (255.0 / 224.0);
            let r = yy + 1.5748 * v;
            let g = yy - 0.1873 * u - 0.4681 * v;
            let b = yy + 1.8556 * u;
            rgb.extend_from_slice(&[
                r.round().clamp(0.0, 255.0) as u8,
                g.round().clamp(0.0, 255.0) as u8,
                b.round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    image::RgbImage::from_raw(w as u32, h as u32, rgb).ok_or_else(|| "frame size mismatch".into())
}

/// A picture as JPEG.
pub fn frame_jpeg(f: &VideoFrame, quality: u8) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let img = frame_rgb(f)?;
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// A synthetic source: a moving test pattern (colour bars, a white bar sweeping across, and
/// optionally noise that keeps the bit rate up), 4:2:2 like the engine's pictures, on a thread
/// per subscription at its rate. Its size can change while it runs (a new generation).
pub struct TestPattern {
    inner: Arc<PatternState>,
}

struct PatternState {
    size: Mutex<(usize, usize)>,
    frame_rate: (u32, u32),
    noise: bool,
    source_generation: AtomicU64,
    /// Subscriptions running now.
    running: AtomicU64,
    /// No pictures, and why ([`TestPattern::pause`]).
    paused: Mutex<Option<String>>,
}

impl TestPattern {
    /// A pattern at this size and rate; `noise` makes it hard to compress.
    pub fn new(width: usize, height: usize, frame_rate: (u32, u32), noise: bool) -> Self {
        TestPattern {
            inner: Arc::new(PatternState {
                size: Mutex::new((width, height)),
                frame_rate,
                noise,
                source_generation: AtomicU64::new(1),
                running: AtomicU64::new(0),
                paused: Mutex::new(None),
            }),
        }
    }

    /// Changes the pictures' size from the next one on.
    pub fn set_size(&self, width: usize, height: usize) {
        *lock(&self.inner.size) = (width, height);
    }

    /// Stops the pictures, telling the subscriptions why (`Some`), or starts them again
    /// (`None`), as the engine stopping and starting does.
    pub fn pause(&self, reason: Option<&str>) {
        *lock(&self.inner.paused) = reason.map(str::to_string);
    }

    /// Subscriptions running now (a stream's thread holds one while it has subscribers).
    pub fn running(&self) -> u64 {
        self.inner.running.load(Ordering::SeqCst)
    }

    /// One picture: number `n` at this size.
    pub fn frame(&self, n: u64, width: usize, height: usize) -> VideoFrame {
        pattern_frame(&self.inner, n, width, height)
    }
}

fn pattern_frame(p: &PatternState, n: u64, width: usize, height: usize) -> VideoFrame {
    let cw = width.div_ceil(2);
    let mut y = vec![0u8; width * height];
    let mut cb = vec![128u8; cw * height];
    let mut cr = vec![128u8; cw * height];
    // Colour bars (Y, Cb, Cr, limited range): white, yellow, cyan, green, magenta, red, blue.
    const BARS: [(u8, u8, u8); 7] = [
        (235, 128, 128),
        (219, 16, 138),
        (188, 154, 16),
        (173, 42, 26),
        (78, 214, 230),
        (63, 102, 240),
        (32, 240, 118),
    ];
    let sweep = (n as usize * 8) % width.max(1);
    let mut seed = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    for row in 0..height {
        for col in 0..width {
            let (by, bcb, bcr) = BARS[col * BARS.len() / width.max(1)];
            let mut v = if col.abs_diff(sweep) < 16 { 235 } else { by };
            if p.noise {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                v = v.saturating_sub(40).saturating_add((seed & 0x4f) as u8);
            }
            y[row * width + col] = v;
            if col % 2 == 0 {
                cb[row * cw + col / 2] = bcb;
                cr[row * cw + col / 2] = bcr;
            }
        }
    }
    let plane = |width, data| Plane {
        width,
        height,
        data,
    };
    let time_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    VideoFrame {
        width,
        height,
        layout: Fourcc::Shq2,
        planes: Arc::new(vec![plane(width, y), plane(cw, cb), plane(cw, cr)]),
        frame_rate: p.frame_rate,
        time_us,
        source_generation: p.source_generation.load(Ordering::SeqCst),
    }
}

struct PatternRun {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PatternRun {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl FrameSource for TestPattern {
    fn subscribe(&self, _: Stream, sink: FrameSink) -> Result<Box<dyn Send>, String> {
        let p = self.inner.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        p.running.fetch_add(1, Ordering::SeqCst);
        let thread = std::thread::Builder::new()
            .name("transept-test-pattern".into())
            .spawn(move || {
                let every = Duration::from_secs_f64(p.frame_rate.1 as f64 / p.frame_rate.0 as f64);
                let mut next = Instant::now();
                let mut n = 0u64;
                let mut told: Option<String> = None;
                while !s.load(Ordering::SeqCst) {
                    let paused = lock(&p.paused).clone();
                    match paused {
                        Some(r) => {
                            if told.as_ref() != Some(&r) {
                                sink.paused(&r);
                                told = Some(r);
                            }
                        }
                        None => {
                            told = None;
                            let (w, h) = *lock(&p.size);
                            sink.frame(pattern_frame(&p, n, w, h));
                            n += 1;
                        }
                    }
                    next += every;
                    match next.checked_duration_since(Instant::now()) {
                        Some(wait) => std::thread::sleep(wait),
                        None => next = Instant::now(),
                    }
                }
                p.running.fetch_sub(1, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(PatternRun {
            stop,
            thread: Some(thread),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPS: &[u8] = &[0x67, 0x4D, 0x40, 0x1F, 0xAA];
    const PPS: &[u8] = &[0x68, 0xEE, 0x3C, 0x80];

    fn annexb(units: &[&[u8]]) -> Vec<u8> {
        let mut v = Vec::new();
        for u in units {
            v.extend_from_slice(&[0, 0, 0, 1]);
            v.extend_from_slice(u);
        }
        v
    }

    #[test]
    fn nal_units_split_on_both_start_codes() {
        let mut au = vec![0, 0, 0, 1, 0x09, 0xF0];
        au.extend_from_slice(&[0, 0, 1, 0x67, 1, 2, 3]);
        au.extend_from_slice(&[0, 0, 0, 1, 0x65, 0, 0, 3, 1]);
        let units = nal_units(&au);
        assert_eq!(
            units,
            vec![&[0x09, 0xF0][..], &[0x67, 1, 2, 3], &[0x65, 0, 0, 3, 1]]
        );
        assert_eq!(nal_types(&au), vec![9, 7, 5]);
    }

    #[test]
    fn the_codec_string_is_the_sps_profile_and_level() {
        let au = annexb(&[&[0x09, 0xF0], SPS, PPS, &[0x65, 0x88]]);
        assert_eq!(codec_string(&au).as_deref(), Some("avc1.4D401F"));
        assert_eq!(codec_string(&annexb(&[&[0x41, 0x9A]])), None);
    }

    #[test]
    fn a_keyframe_without_parameter_sets_gets_them_after_its_delimiter() {
        let mut h = H264State::default();
        let first = h
            .access_unit(Encoded {
                data: annexb(&[&[0x09, 0xF0], SPS, PPS, &[0x65, 1]]),
                keyframe: true,
                extra: Vec::new(),
                pts: None,
            })
            .unwrap();
        assert_eq!(nal_types(&first.data), vec![9, 7, 8, 5]);
        let delta = h
            .access_unit(Encoded {
                data: annexb(&[&[0x09, 0xF0], &[0x41, 2]]),
                keyframe: false,
                extra: Vec::new(),
                pts: None,
            })
            .unwrap();
        assert!(!delta.keyframe);
        assert_eq!(nal_types(&delta.data), vec![9, 1]);
        let bare = h
            .access_unit(Encoded {
                data: annexb(&[&[0x09, 0xF0], &[0x65, 3]]),
                keyframe: true,
                extra: Vec::new(),
                pts: None,
            })
            .unwrap();
        assert_eq!(nal_types(&bare.data), vec![9, 7, 8, 5]);
        assert_eq!(codec_string(&bare.data).as_deref(), Some("avc1.4D401F"));
        // From `extra` when the encoder gives them there.
        let mut h = H264State::default();
        let au = h
            .access_unit(Encoded {
                data: annexb(&[&[0x65, 4]]),
                keyframe: true,
                extra: annexb(&[SPS, PPS]),
                pts: None,
            })
            .unwrap();
        assert_eq!(nal_types(&au.data), vec![7, 8, 5]);
    }

    #[test]
    fn bit_rates_scale_with_pixels_a_second() {
        assert_eq!(bitrate(1280, 720, 30.0), 3_500_000);
        assert_eq!(bitrate(640, 360, 30.0), 875_000);
        assert_eq!(bitrate(3840, 2160, 60.0), 12_000_000);
        assert_eq!(bitrate(160, 90, 10.0), 500_000);
    }

    #[test]
    fn the_test_pattern_is_422_and_converts_to_its_colours() {
        let p = TestPattern::new(70, 8, (30, 1), false);
        let f = p.frame(100, 70, 8);
        assert_eq!(f.layout, Fourcc::Shq2);
        assert_eq!((f.planes[1].width, f.planes[1].height), (35, 8));
        let img = frame_rgb(&f).unwrap();
        // The first bar is white, the last blue (the sweep is elsewhere at frame 100).
        let w = img.get_pixel(1, 1).0;
        assert!(w.iter().all(|c| *c > 245), "{w:?}");
        let b = img.get_pixel(68, 1).0;
        assert!(b[2] > 200 && b[0] < 40 && b[1] < 40, "{b:?}");
        let jpeg = frame_jpeg(&f, 80).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        let back = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (70, 8));
    }

    /// A source with pictures only after it is told to (the engine starting later).
    struct Later(Mutex<Option<TestPattern>>);

    impl FrameSource for Later {
        fn subscribe(&self, s: Stream, sink: FrameSink) -> Result<Box<dyn Send>, String> {
            match &*lock(&self.0) {
                Some(p) => p.subscribe(s, sink),
                None => Err("not yet".into()),
            }
        }
    }

    /// The next control message, within 5 s.
    async fn next_ctl(rx: &mut ClientRx) -> Ctl {
        tokio::time::timeout(Duration::from_secs(5), rx.ctl.recv())
            .await
            .expect("a control message")
            .unwrap()
    }

    #[tokio::test]
    async fn a_source_that_stops_says_why_and_resumes_with_its_stream_message_and_a_keyframe() {
        let hub = VideoHub::new();
        let pattern = Arc::new(TestPattern::new(64, 36, (30, 1), false));
        hub.set_source(pattern.clone());
        let (a, mut ra) = hub.client();
        hub.subscribe(&a, Stream::Program, Format::Jpeg);
        assert_eq!(next_ctl(&mut ra).await, Ctl::Reset(Stream::Program));
        tokio::time::timeout(Duration::from_secs(5), ra.frames[0].recv())
            .await
            .unwrap()
            .unwrap();
        // The engine stops: the reason, once, and no pictures meanwhile.
        pattern.pause(Some("the engine is restarting"));
        assert_eq!(next_ctl(&mut ra).await, Ctl::Paused(Stream::Program, 1));
        assert_eq!(
            next_ctl(&mut ra).await,
            Ctl::Message(error_message(Stream::Program, "the engine is restarting"))
        );
        while ra.frames[0].try_recv().is_ok() {}
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(ra.frames[0].try_recv().is_err(), "a picture while stopped");
        assert!(ra.ctl.try_recv().is_err(), "told once");
        // A client joining meanwhile is told too.
        let (b, mut rb) = hub.client();
        hub.subscribe(&b, Stream::Program, Format::Jpeg);
        assert_eq!(next_ctl(&mut rb).await, Ctl::Reset(Stream::Program));
        assert_eq!(
            next_ctl(&mut rb).await,
            Ctl::Message(error_message(Stream::Program, "the engine is restarting"))
        );
        // Another reason is told again.
        pattern.pause(Some("Transept was turned off"));
        assert_eq!(next_ctl(&mut ra).await, Ctl::Paused(Stream::Program, 2));
        assert_eq!(
            next_ctl(&mut ra).await,
            Ctl::Message(error_message(Stream::Program, "Transept was turned off"))
        );
        // Back: the stream message again (a reset first), then a keyframe.
        pattern.pause(None);
        assert_eq!(next_ctl(&mut ra).await, Ctl::Reset(Stream::Program));
        let i = tokio::time::timeout(Duration::from_secs(5), ra.frames[0].recv())
            .await
            .unwrap()
            .unwrap();
        let (h, _) = TranseptVideoHeader::decode(&i.message()).unwrap();
        assert!(h.keyframe());
        assert!(matches!(&*i.info, Message::Stream { codec, .. } if codec == "jpeg"));
        hub.leave(&a);
        hub.leave(&b);
    }

    #[tokio::test]
    async fn a_new_h264_subscriber_is_not_told_a_stale_encoder_error() {
        let hub = VideoHub::new();
        hub.set_source(Arc::new(TestPattern::new(64, 36, (30, 1), false)));
        // A JPEG client keeps the stream's thread running after the H.264 clients left; the
        // encoder had failed for them.
        let (a, mut ra) = hub.client();
        hub.subscribe(&a, Stream::Program, Format::Jpeg);
        assert_eq!(next_ctl(&mut ra).await, Ctl::Reset(Stream::Program));
        let program = &hub.streams[Stream::Program.wire() as usize];
        lock(&program.state).encoder_error = Some("a stale failure".into());
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (b, mut rb) = hub.client();
        hub.subscribe(&b, Stream::Program, Format::H264);
        assert_eq!(next_ctl(&mut rb).await, Ctl::Reset(Stream::Program));
        tokio::time::sleep(Duration::from_millis(200)).await;
        while let Ok(m) = rb.ctl.try_recv() {
            assert_ne!(
                m,
                Ctl::Message(encoder_message(Stream::Program, "a stale failure")),
                "told a stale encoder error"
            );
        }
        hub.leave(&a);
        hub.leave(&b);
    }

    #[test]
    fn an_encoder_error_carries_its_code() {
        let m = serde_json::to_value(encoder_message(Stream::Preview, "none here")).unwrap();
        assert_eq!(m["code"], "noEncoder", "{m}");
        let m = serde_json::to_value(error_message(Stream::Preview, "off")).unwrap();
        assert!(m.get("code").is_none(), "{m}");
    }

    #[tokio::test]
    async fn jpeg_subscribers_share_one_stream_and_slow_ones_drop_to_the_next_picture() {
        let hub = VideoHub::new();
        let later = Arc::new(Later(Mutex::new(None)));
        hub.set_source(later.clone());
        let (a, mut ra) = hub.client();
        hub.subscribe(&a, Stream::Preview, Format::Jpeg);
        assert_eq!(ra.ctl.recv().await, Some(Ctl::Reset(Stream::Preview)));
        let m = tokio::time::timeout(Duration::from_secs(5), ra.ctl.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(m, Ctl::Message(error_message(Stream::Preview, "not yet")));
        let pattern = TestPattern::new(64, 36, (30, 1), false);
        *lock(&later.0) = Some(TestPattern {
            inner: pattern.inner.clone(),
        });
        let first = tokio::time::timeout(Duration::from_secs(5), ra.frames[1].recv())
            .await
            .unwrap()
            .unwrap();
        let (h, jpeg) = TranseptVideoHeader::decode(&first.message())
            .map(|(h, j)| (h, j.to_vec()))
            .unwrap();
        assert!(h.keyframe() && !h.discontinuity());
        assert_eq!(h.stream, Stream::Preview);
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        assert!(
            matches!(&*first.info, Message::Stream { codec, fps, .. } if codec == "jpeg" && *fps == 15.0)
        );
        // A second client joins the same encode; the first stops reading and drops.
        let (b, mut rb) = hub.client();
        hub.subscribe(&b, Stream::Preview, Format::Jpeg);
        let deadline = Instant::now() + Duration::from_secs(10);
        while hub.drops() == 0 {
            assert!(Instant::now() < deadline, "the slow client never dropped");
            while rb.frames[1].try_recv().is_ok() {}
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(pattern.running(), 1, "one source subscription for both");
        // The queue held QUEUE pictures; the next one says frames were dropped.
        let mut last = h.sequence;
        for _ in 0..QUEUE {
            let i = ra.frames[1].recv().await.unwrap();
            let (h, _) = TranseptVideoHeader::decode(&i.message()).unwrap();
            assert!(!h.discontinuity());
            assert_eq!(h.sequence, last + 1, "queued pictures are in order");
            last = h.sequence;
        }
        let i = tokio::time::timeout(Duration::from_secs(5), ra.frames[1].recv())
            .await
            .unwrap()
            .unwrap();
        let (h, _) = TranseptVideoHeader::decode(&i.message()).unwrap();
        assert!(h.discontinuity() && h.sequence > last + 1, "{h:?}");
        // Everybody gone: the source is let go.
        hub.leave(&a);
        hub.unsubscribe(&b, Stream::Preview);
        let deadline = Instant::now() + Duration::from_secs(5);
        while pattern.running() != 0 {
            assert!(Instant::now() < deadline, "the source still runs");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

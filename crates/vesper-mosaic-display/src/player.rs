//! The real [`Engine`]: one receiver per distinct source, shared by every screen showing it
//! ([`Sources`]), and a thread per screen that renders the newest received picture on the GPU
//! (`render`: NV12 upload, YUV → RGB, fit / fill / stretch, rotation) at the screen's size
//! less its overscan, and hands it to the screen's sink (KMS, or a window), which centres it
//! and flips at the next vertical blank.
//!
//! Status per screen: `idle` (no feed), `connecting` (no picture yet: black, also right after
//! a switch from another source), `showing` (pictures
//! arrive), `lost` (none for [`LOST_AFTER`]; the last picture holds for the screen's
//! `fallbackAfterSeconds`, then black — the logo and slideshow fallbacks are a later
//! version's).

use crate::screens::{Engine, ShowStatus, Showing};
use displays::{Display, DisplaySource};
use model::{AlphaMode, DisplayMode, FrameRate, MediaDisplay, ScaleMode};
use output::{Frame, FrameSink, LiveEvent, LiveMatrix, LivePicture};
use protocol::mosaic::{MosaicFit, MosaicScreenStatus};
use protocol::mosaic_box::{BoxScreenSettings, BoxScreenStats};
use render::{LayerContent, RenderedFrame, Renderer, ScreenConfig, ScreenTarget};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// No picture for this long: the feed is `lost`.
pub const LOST_AFTER: Duration = Duration::from_secs(2);
/// How long a screen waits for a picture before it looks at its settings again.
const TICK: Duration = Duration::from_millis(100);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Where received pictures come from (the IDN input, or a test's).
pub trait PictureSource: Send {
    /// The next event, waiting up to `timeout`.
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent>;
}

/// Opens a source by name (`HOST (name)`), on the receiver's own thread.
pub type Opener = Arc<dyn Fn(&str) -> anyhow::Result<Box<dyn PictureSource>> + Send + Sync>;

impl PictureSource for output::LiveInput {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        output::LiveInput::next(self, timeout)
    }
}

/// IDN sources (compatible with NDI®) through `output::idn_live`, H.264 / HEVC decoded with
/// the system FFmpeg.
pub fn idn_opener() -> Opener {
    let decoder = output::LiveDecoder(media::network_decoder());
    Arc::new(move |source: &str| {
        let input = output::LiveInput::open(&output::LiveInputConfig {
            source: source.to_string(),
            decoder: Some(decoder.clone()),
            ..Default::default()
        })?;
        Ok(Box::new(input) as Box<dyn PictureSource>)
    })
}

/// A received picture as the renderer takes it (NV12; alpha ignored: screens are opaque).
pub struct Picture {
    /// Width, px.
    pub width: u32,
    /// Height, px.
    pub height: u32,
    /// The source's rate.
    pub frame_rate: (u32, u32),
    /// The source's timecode, 100 ns units.
    pub timecode: i64,
    matrix: LiveMatrix,
    full_range: bool,
    y: Vec<u8>,
    uv: Vec<u8>,
    /// When it arrived.
    pub received: Instant,
}

impl Picture {
    /// From a received picture.
    pub fn new(p: LivePicture) -> Picture {
        Picture {
            width: p.width,
            height: p.height,
            frame_rate: p.frame_rate,
            timecode: p.timecode,
            matrix: p.matrix,
            full_range: p.full_range,
            y: p.y,
            uv: p.uv,
            received: Instant::now(),
        }
    }

    fn video_ref(&self, stream: u64, seq: u64, rotation: u16) -> render::VideoFrameRef<'_> {
        render::VideoFrameRef {
            stream,
            seq,
            width: self.width,
            height: self.height,
            planes: render::VideoPlanes::Nv12,
            y: &self.y,
            y_stride: self.width as usize,
            uv: &self.uv,
            uv_stride: self.width.div_ceil(2) as usize * 2,
            matrix: match self.matrix {
                LiveMatrix::Bt601 => render::VideoMatrix::Bt601,
                LiveMatrix::Bt709 => render::VideoMatrix::Bt709,
                LiveMatrix::Bt2020 => render::VideoMatrix::Bt2020,
            },
            full_range: self.full_range,
            rotation,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Link {
    Connecting,
    Connected,
    Lost(String),
    /// Compressed video it can't decode.
    Undecodable,
    Failed(String),
}

struct RecvState {
    seq: u64,
    picture: Option<Arc<Picture>>,
    link: Link,
}

struct RecvShared {
    source: String,
    state: Mutex<RecvState>,
    cv: Condvar,
    stop: AtomicBool,
}

/// One source's receiver (its own thread), shared by the screens showing it; stops when the
/// last screen lets go of it.
pub struct Receiver {
    shared: Arc<RecvShared>,
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.cv.notify_all();
    }
}

impl Receiver {
    fn start(source: &str, opener: &Opener) -> Arc<Receiver> {
        let shared = Arc::new(RecvShared {
            source: source.to_string(),
            state: Mutex::new(RecvState {
                seq: 0,
                picture: None,
                link: Link::Connecting,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let (sh, opener) = (shared.clone(), opener.clone());
        let spawned = std::thread::Builder::new()
            .name(format!("recv {source}"))
            .spawn(move || receive(sh, opener));
        if let Err(e) = spawned {
            lock(&shared.state).link = Link::Failed(format!("no thread: {e}"));
        }
        Arc::new(Receiver { shared })
    }

    /// The source's name.
    pub fn source(&self) -> &str {
        &self.shared.source
    }

    /// The newest picture after `seq`, waiting up to `timeout`.
    fn newer(&self, seq: u64, timeout: Duration) -> Option<(u64, Arc<Picture>)> {
        let st = lock(&self.shared.state);
        let (st, _) = self
            .shared
            .cv
            .wait_timeout_while(st, timeout, |s| s.seq <= seq)
            .unwrap_or_else(|p| p.into_inner());
        if st.seq > seq {
            st.picture.clone().map(|p| (st.seq, p))
        } else {
            None
        }
    }

    fn link(&self) -> (Link, Option<Instant>) {
        let st = lock(&self.shared.state);
        (st.link.clone(), st.picture.as_ref().map(|p| p.received))
    }
}

fn receive(sh: Arc<RecvShared>, opener: Opener) {
    let mut input = loop {
        if sh.stop.load(Ordering::Relaxed) {
            return;
        }
        match opener(&sh.source) {
            Ok(i) => break i,
            Err(e) => {
                tracing::warn!(source = %sh.source, "can't receive: {e:#}");
                lock(&sh.state).link = Link::Failed(format!("{e:#}"));
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    };
    while !sh.stop.load(Ordering::Relaxed) {
        let Some(ev) = input.next(TICK) else {
            continue;
        };
        let mut st = lock(&sh.state);
        match ev {
            LiveEvent::Connecting => st.link = Link::Connecting,
            LiveEvent::Connected(a) => {
                tracing::info!(source = %sh.source, "connected ({a})");
                st.link = Link::Connected;
            }
            LiveEvent::Lost(why) => {
                tracing::info!(source = %sh.source, "lost: {why}");
                st.link = Link::Lost(why);
            }
            LiveEvent::Compressed => st.link = Link::Undecodable,
            LiveEvent::Picture(p) => {
                st.link = Link::Connected;
                st.seq += 1;
                st.picture = Some(Arc::new(Picture::new(*p)));
                drop(st);
                sh.cv.notify_all();
            }
            LiveEvent::Sound(_) => {}
        }
    }
}

/// The receivers by source name: one per distinct source ([module docs](self)).
pub struct Sources {
    opener: Opener,
    live: Mutex<HashMap<String, Weak<Receiver>>>,
}

impl Sources {
    /// Receivers opened with `opener`.
    pub fn new(opener: Opener) -> Arc<Sources> {
        Arc::new(Sources {
            opener,
            live: Mutex::new(HashMap::new()),
        })
    }

    /// The receiver of `source`, started when none is.
    pub fn get(&self, source: &str) -> Arc<Receiver> {
        let mut live = lock(&self.live);
        live.retain(|_, w| w.strong_count() > 0);
        if let Some(r) = live.get(source).and_then(Weak::upgrade) {
            return r;
        }
        let r = Receiver::start(source, &self.opener);
        live.insert(source.to_string(), Arc::downgrade(&r));
        r
    }

    /// How many receivers run.
    pub fn count(&self) -> usize {
        let mut live = lock(&self.live);
        live.retain(|_, w| w.strong_count() > 0);
        live.len()
    }
}

/// The renderer every screen shares (one wgpu device per process).
pub type SharedRenderer = Arc<Mutex<Renderer>>;

/// The real engine ([module docs](self)).
pub struct GpuEngine {
    source: Arc<dyn DisplaySource>,
    renderer: Result<SharedRenderer, String>,
    sources: Arc<Sources>,
    streams: AtomicU64,
}

impl GpuEngine {
    /// Screens on `source`'s displays, rendered by `renderer` (an error: why there is none,
    /// said on every screen), pictures from `sources`.
    pub fn new(
        source: Arc<dyn DisplaySource>,
        renderer: Result<SharedRenderer, String>,
        sources: Arc<Sources>,
    ) -> GpuEngine {
        GpuEngine {
            source,
            renderer,
            sources,
            streams: AtomicU64::new(1),
        }
    }
}

struct Control {
    receiver: Option<Arc<Receiver>>,
    settings: BoxScreenSettings,
}

#[derive(Default)]
struct Figures {
    shown: VecDeque<Instant>,
    dropped: u64,
    last: Option<Arc<RenderedFrame>>,
    error: Option<String>,
}

struct ScreenShared {
    name: String,
    control: Mutex<Control>,
    figures: Mutex<Figures>,
    stop: AtomicBool,
}

struct GpuScreen {
    shared: Arc<ScreenShared>,
    sources: Arc<Sources>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for GpuScreen {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Engine for GpuEngine {
    fn start(
        &self,
        display: &Display,
        mode: DisplayMode,
        feed: Option<String>,
        settings: &BoxScreenSettings,
    ) -> anyhow::Result<Box<dyn Showing>> {
        let renderer = self.renderer.clone().map_err(|e| anyhow::anyhow!("{e}"))?;
        let sink = self.source.open(display, mode, true, None)?;
        let shared = Arc::new(ScreenShared {
            name: display.connector.clone(),
            control: Mutex::new(Control {
                receiver: feed.as_deref().map(|f| self.sources.get(f)),
                settings: settings.clone(),
            }),
            figures: Mutex::new(Figures::default()),
            stop: AtomicBool::new(false),
        });
        let stream = self.streams.fetch_add(1, Ordering::Relaxed);
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name(format!("screen {}", display.connector))
            .spawn(move || show(sh, sink, renderer, mode, stream))?;
        Ok(Box::new(GpuScreen {
            shared,
            sources: self.sources.clone(),
            thread: Some(thread),
        }))
    }
}

impl Showing for GpuScreen {
    fn set_feed(&mut self, feed: Option<String>) {
        let r = feed.as_deref().map(|f| self.sources.get(f));
        lock(&self.shared.control).receiver = r;
    }

    fn set_settings(&mut self, settings: &BoxScreenSettings) {
        lock(&self.shared.control).settings = settings.clone();
    }

    fn status(&self) -> ShowStatus {
        let receiver = lock(&self.shared.control).receiver.clone();
        let mut f = lock(&self.shared.figures);
        let now = Instant::now();
        while f
            .shown
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
        {
            f.shown.pop_front();
        }
        let Some(r) = receiver else {
            return ShowStatus {
                status: MosaicScreenStatus::Idle,
                stats: None,
                problem: f.error.clone(),
            };
        };
        let stats = Some(BoxScreenStats {
            fps: f.shown.len() as f32,
            dropped: f.dropped,
            decode_errors: 0,
        });
        let (link, last) = r.link();
        let recent = last.is_some_and(|t| now.duration_since(t) < LOST_AFTER);
        let (status, problem) = match link {
            _ if f.error.is_some() => (MosaicScreenStatus::Error, f.error.clone()),
            Link::Failed(why) => (MosaicScreenStatus::Error, Some(why)),
            Link::Undecodable => (
                MosaicScreenStatus::Error,
                Some(format!("{} sends video this box can't decode", r.source())),
            ),
            _ if recent => (MosaicScreenStatus::Showing, None),
            Link::Lost(why) => (MosaicScreenStatus::Lost, Some(why)),
            Link::Connected if last.is_some() => (
                MosaicScreenStatus::Lost,
                Some(format!("no picture from {} for a while", r.source())),
            ),
            Link::Connecting | Link::Connected => (MosaicScreenStatus::Connecting, None),
        };
        ShowStatus {
            status,
            stats,
            problem,
        }
    }

    fn thumbnail(&self, width: u32) -> Option<Vec<u8>> {
        let last = lock(&self.shared.figures).last.clone()?;
        jpeg(&last, width).ok()
    }
}

/// A JPEG of `frame`, `width` px wide (at most its own width).
pub fn jpeg(frame: &RenderedFrame, width: u32) -> anyhow::Result<Vec<u8>> {
    let img = image::DynamicImage::ImageRgba8(frame.to_straight_rgba());
    let w = width.clamp(16, frame.width.max(16));
    let h = ((frame.height as u64 * w as u64) / frame.width.max(1) as u64).max(1) as u32;
    let small = img
        .resize_exact(w, h, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    small.write_to(&mut out, image::ImageFormat::Jpeg)?;
    Ok(out.into_inner())
}

/// The size a screen renders at: its mode less the overscan on each side (even sizes, the
/// display's aspect kept); the sink centres it with black around.
pub fn render_size(mode: DisplayMode, overscan: f32) -> (u32, u32) {
    let k = 1.0 - 2.0 * (overscan.clamp(0.0, crate::screens::MAX_OVERSCAN) as f64) / 100.0;
    let even = |v: u32| ((v as f64 * k / 2.0).round() as u32 * 2).max(2);
    (even(mode.width), even(mode.height))
}

/// How a picture is fitted to the screen.
pub fn media_display(fit: MosaicFit) -> MediaDisplay {
    MediaDisplay {
        scale: match fit {
            MosaicFit::Fit => ScaleMode::Fit,
            MosaicFit::Fill => ScaleMode::Fill,
            MosaicFit::Stretch => ScaleMode::Stretch,
        },
        ..Default::default()
    }
}

/// Black, centred by the sink over the whole screen.
fn black(sink: &mut dyn FrameSink) -> anyhow::Result<()> {
    let px = vec![0u8; 16 * 9 * 4];
    sink.send(&Frame {
        width: 16,
        height: 9,
        pixels: &px,
        alpha: AlphaMode::Opaque,
        frame_rate: FrameRate::FPS30,
        timecode: 0,
    })
}

/// Renders `p` for a screen of `mode` with `settings`.
pub fn render_picture(
    renderer: &SharedRenderer,
    target: &mut Option<ScreenTarget>,
    p: &Picture,
    stream: u64,
    seq: u64,
    mode: DisplayMode,
    settings: &BoxScreenSettings,
) -> anyhow::Result<RenderedFrame> {
    let (w, h) = render_size(mode, settings.mosaic.overscan);
    let mut r = lock(renderer);
    if target
        .as_ref()
        .is_none_or(|t| (t.config().width, t.config().height) != (w, h))
    {
        *target = Some(r.create_screen(ScreenConfig::opaque(w, h)));
    }
    let t = target.as_mut().expect("just made");
    // The screen turned `rotation` degrees clockwise: the picture turns as far the other way.
    let frame = p.video_ref(stream, seq, settings.mosaic.rotation);
    let layer = LayerContent::video(frame, media_display(settings.mosaic.fit));
    r.submit(t, &[layer])?;
    r.wait(t)?
        .ok_or_else(|| anyhow::anyhow!("the rendered frame was lost"))
}

fn show(
    sh: Arc<ScreenShared>,
    mut sink: Box<dyn FrameSink>,
    renderer: SharedRenderer,
    mode: DisplayMode,
    stream: u64,
) {
    let mut target: Option<ScreenTarget> = None;
    let mut current: Option<Arc<Receiver>> = None;
    let mut seq = 0u64;
    let mut dark = false;
    let mut last_settings: Option<BoxScreenSettings> = None;
    let mut last_picture: Option<Arc<Picture>> = None;
    while !sh.stop.load(Ordering::Relaxed) {
        let (receiver, settings) = {
            let c = lock(&sh.control);
            (c.receiver.clone(), c.settings.clone())
        };
        let same = match (&receiver, &current) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            // Another source: nothing of the old one stays up (its picture, or the thumbnail
            // of it). Black goes up below unless the new source has a picture at once.
            current = receiver.clone();
            seq = 0;
            last_picture = None;
            dark = false;
            lock(&sh.figures).last = None;
        }
        let Some(r) = receiver else {
            if !dark {
                report(&sh, black(sink.as_mut()));
                lock(&sh.figures).last = None;
                dark = true;
            }
            std::thread::sleep(TICK);
            continue;
        };
        let settings_changed = last_settings.as_ref() != Some(&settings);
        let hold = Duration::from_secs(settings.mosaic.fallback_after_seconds as u64);
        let too_old = |p: &Picture| p.received.elapsed() > LOST_AFTER + hold;
        let next = match r.newer(seq, TICK) {
            Some((s, p)) => {
                if seq > 0 && s > seq + 1 {
                    lock(&sh.figures).dropped += s - seq - 1;
                }
                seq = s;
                if too_old(&p) {
                    // A shared receiver's picture from long ago (its source went quiet
                    // before this screen took it): not shown.
                    last_picture = Some(p);
                    None
                } else {
                    Some(p)
                }
            }
            // New settings show on the picture already up (not on black after the hold).
            None if settings_changed && !dark => last_picture.clone(),
            None => None,
        };
        last_settings = Some(settings.clone());
        let Some(p) = next else {
            // Nothing new: after the hold (or at once when this source has shown nothing
            // yet), black (the logo is a later version's).
            let stale = last_picture.as_deref().is_none_or(too_old);
            if stale && !dark {
                report(&sh, black(sink.as_mut()));
                lock(&sh.figures).last = None;
                dark = true;
            }
            continue;
        };
        dark = false;
        last_picture = Some(p.clone());
        let sent = render_picture(&renderer, &mut target, &p, stream, seq, mode, &settings)
            .and_then(|f| {
                sink.send(&Frame {
                    width: f.width,
                    height: f.height,
                    pixels: &f.data,
                    alpha: f.alpha,
                    frame_rate: FrameRate {
                        num: p.frame_rate.0.max(1),
                        den: p.frame_rate.1.max(1),
                    },
                    timecode: p.timecode,
                })?;
                Ok(f)
            });
        match sent {
            Ok(f) => {
                let mut fig = lock(&sh.figures);
                fig.shown.push_back(Instant::now());
                if fig.shown.len() > 240 {
                    fig.shown.pop_front();
                }
                fig.last = Some(Arc::new(f));
                fig.error = None;
            }
            Err(e) => report(&sh, Err(e)),
        }
    }
}

fn report(sh: &ScreenShared, r: anyhow::Result<()>) {
    let mut f = lock(&sh.figures);
    match r {
        Ok(()) => f.error = None,
        Err(e) => {
            if f.error.is_none() {
                tracing::warn!(display = %sh.name, "{e:#}");
            }
            f.error = Some(format!("{e:#}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overscan_shrinks_the_picture_evenly() {
        let hd = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: 60000,
        };
        assert_eq!(render_size(hd, 0.0), (1920, 1080));
        assert_eq!(render_size(hd, 5.0), (1728, 972));
        assert_eq!(render_size(hd, 50.0), render_size(hd, 20.0), "clamped");
        let (w, h) = render_size(hd, 2.5);
        assert_eq!((w % 2, h % 2), (0, 0));
    }

    #[test]
    fn fits_map_to_scale_modes() {
        assert_eq!(media_display(MosaicFit::Fit).scale, ScaleMode::Fit);
        assert_eq!(media_display(MosaicFit::Fill).scale, ScaleMode::Fill);
        assert_eq!(media_display(MosaicFit::Stretch).scale, ScaleMode::Stretch);
    }

    struct Silent;
    impl PictureSource for Silent {
        fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
            std::thread::sleep(timeout.min(Duration::from_millis(5)));
            None
        }
    }

    #[test]
    fn screens_showing_one_source_share_its_receiver() {
        let opened = Arc::new(AtomicU64::new(0));
        let o = opened.clone();
        let sources = Sources::new(Arc::new(move |_s: &str| {
            o.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Silent) as Box<dyn PictureSource>)
        }));
        let a = sources.get("STUDIO (Program)");
        let b = sources.get("STUDIO (Program)");
        let c = sources.get("STUDIO (Slides)");
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(sources.count(), 2);
        drop((a, b));
        assert_eq!(sources.count(), 1, "the last screen let go of it");
        drop(c);
        assert_eq!(sources.count(), 0);
    }
}

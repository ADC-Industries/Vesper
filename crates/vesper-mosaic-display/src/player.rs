//! The real [`Engine`]: one receiver per distinct source, shared by every screen showing it
//! ([`Sources`]), and a thread per screen that renders the newest received picture on the GPU
//! (`render`: NV12 upload, YUV → RGB, fit / fill / stretch, rotation) at the screen's size
//! less its overscan, and hands it to the screen's sink (KMS, or a window), which centres it
//! and flips at the next vertical blank.
//!
//! Status per screen: `idle` (no feed), `connecting` (no picture yet: black, also right after
//! a switch from another source), `showing` (pictures arrive), `lost` (none for
//! [`LOST_AFTER`]; the last picture holds for the screen's `fallbackAfterSeconds`), `fallback`
//! (then the screen's fallback slideshow, the site's logo, black or the last picture:
//! [`crate::fallback`]; the slideshow: [`crate::slideshow`]).
//!
//! Over what it shows, a screen draws the identify label for a while and a test pattern
//! (instead of the picture) while one is up (`render::patterns`); its sound plays on a sound
//! card when its settings say so ([`crate::sound`]).
//!
//! A screen with a wall tile ([`crate::wall`]) shows its part of the picture; its receiver is
//! in the wall's sync group (one receiver per source and group), and its pictures are sent
//! to the display in order, each for the vertical blank nearest its presentation instant.

use crate::fallback::{Decision, Show, Timeline};
use crate::media_store::{Logo, MediaStore};
use crate::offline_mark::SiteWatch;
use crate::screens::{Engine, ShowStatus, Showing};
use crate::sound::{Ring, ScreenSound, SoundOut};
use crate::wall;
use displays::{Display, DisplaySource, Pairing};
use model::{AlphaMode, DisplayMode, FrameRate, MediaDisplay, ScaleMode};
use output::{Frame, FrameSink, LiveEvent, LiveMatrix, LivePicture, SyncStats};
use protocol::mosaic::{MosaicFit, MosaicScreenStatus, MosaicTile};
use protocol::mosaic_box::{BoxScreenSettings, BoxScreenStats};
use render::{LayerContent, RenderedFrame, Renderer, ScreenConfig, ScreenTarget};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

pub use crate::fallback::LOST_AFTER;
/// How long a screen waits for a picture before it looks at its settings again.
const TICK: Duration = Duration::from_millis(100);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// How often a synced receiver reads its sync figures.
const SYNC_FIGURES_EVERY: Duration = Duration::from_secs(1);
/// The pictures a receiver keeps for synced screens, which show them in order.
const KEEP_IN_ORDER: usize = 8;

/// Where received pictures come from (the IDN input, or a test's).
pub trait PictureSource: Send {
    /// The next event, waiting up to `timeout`.
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent>;
    /// Its sync figures, when it is in a sync group.
    fn sync(&self) -> Option<SyncStats> {
        None
    }
}

/// Opens a source by name (`HOST (name)`), on the receiver's own thread.
pub type Opener = Arc<dyn Fn(&str) -> anyhow::Result<Box<dyn PictureSource>> + Send + Sync>;
/// Opens a source by name in a sync group (a wall's tiles: `source`, `group`).
pub type SyncedOpener =
    Arc<dyn Fn(&str, &str) -> anyhow::Result<Box<dyn PictureSource>> + Send + Sync>;

impl PictureSource for output::LiveInput {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        output::LiveInput::next(self, timeout)
    }
    fn sync(&self) -> Option<SyncStats> {
        self.sync_stats()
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
            // For the screens that play it on a sound card (dropped otherwise).
            sound: true,
            ..Default::default()
        })?;
        Ok(Box::new(input) as Box<dyn PictureSource>)
    })
}

/// IDN sources in a sync group (`sync/1`, [`wall::sync_config`]): pictures handed over
/// [`wall::SYNC_LEAD`] before their presentation instant, on the clock frames are stamped with
/// (the site's, from the box's embedded Node).
pub fn idn_synced_opener() -> SyncedOpener {
    let decoder = output::LiveDecoder(media::network_decoder());
    Arc::new(move |source: &str, group: &str| {
        let input = output::LiveInput::open(&output::LiveInputConfig {
            source: source.to_string(),
            decoder: Some(decoder.clone()),
            sync: Some(wall::sync_config(group)),
            sound: true,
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
    /// When it should be on screen (a synced picture).
    pub present_at: Option<Instant>,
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
            present_at: p.present_at,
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
    /// The latest pictures, oldest first (synced receivers: their screens show each).
    recent: VecDeque<(u64, Arc<Picture>)>,
    /// The input's sync figures (a synced receiver).
    sync: Option<SyncStats>,
}

struct RecvShared {
    source: String,
    /// Its sync group (none: unsynced).
    group: Option<String>,
    state: Mutex<RecvState>,
    cv: Condvar,
    stop: AtomicBool,
    /// The sound rings of the screens playing this source's sound.
    taps: Mutex<Vec<Weak<Ring>>>,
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
    fn start(source: &str, group: Option<&str>, opener: Opener) -> Arc<Receiver> {
        let shared = Arc::new(RecvShared {
            source: source.to_string(),
            group: group.map(str::to_owned),
            state: Mutex::new(RecvState {
                seq: 0,
                picture: None,
                link: Link::Connecting,
                recent: VecDeque::new(),
                sync: None,
            }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            taps: Mutex::new(Vec::new()),
        });
        let sh = shared.clone();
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

    /// Hands this source's sound to `ring` from now on (until the ring is dropped).
    pub fn tap(&self, ring: &Arc<Ring>) {
        let mut taps = lock(&self.shared.taps);
        taps.retain(|w| w.strong_count() > 0);
        taps.push(Arc::downgrade(ring));
    }

    /// Its sync group (none: unsynced).
    pub fn group(&self) -> Option<&str> {
        self.shared.group.as_deref()
    }

    /// Its sync figures (a synced receiver, once the input has them).
    pub fn sync(&self) -> Option<SyncStats> {
        lock(&self.shared.state).sync.clone()
    }

    /// The oldest picture kept after `seq`, waiting up to `timeout` (synced screens show
    /// every picture, in order; one that fell further behind than the kept ones takes the
    /// oldest kept).
    fn next_in_order(&self, seq: u64, timeout: Duration) -> Option<(u64, Arc<Picture>)> {
        let st = lock(&self.shared.state);
        let (st, _) = self
            .shared
            .cv
            .wait_timeout_while(st, timeout, |s| s.seq <= seq)
            .unwrap_or_else(|p| p.into_inner());
        st.recent
            .iter()
            .find(|(s, _)| *s > seq)
            .map(|(s, p)| (*s, p.clone()))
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
    let mut figures_read: Option<Instant> = None;
    while !sh.stop.load(Ordering::Relaxed) {
        if sh.group.is_some() && figures_read.is_none_or(|t| t.elapsed() >= SYNC_FIGURES_EVERY) {
            figures_read = Some(Instant::now());
            let figures = input.sync();
            lock(&sh.state).sync = figures;
        }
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
                let picture = Arc::new(Picture::new(*p));
                if sh.group.is_some() {
                    let seq = st.seq;
                    st.recent.push_back((seq, picture.clone()));
                    while st.recent.len() > KEEP_IN_ORDER {
                        st.recent.pop_front();
                    }
                }
                st.picture = Some(picture);
                drop(st);
                sh.cv.notify_all();
            }
            LiveEvent::Sound(s) => {
                drop(st);
                let mut taps = lock(&sh.taps);
                taps.retain(|w| w.strong_count() > 0);
                for ring in taps.iter().filter_map(Weak::upgrade) {
                    ring.push(&s);
                }
            }
        }
    }
}

/// The receivers by source name and sync group: one per distinct source and group ([module
/// docs](self)).
pub struct Sources {
    opener: Opener,
    synced: Option<SyncedOpener>,
    live: Mutex<HashMap<ReceiverKey, Weak<Receiver>>>,
}

/// A receiver's source and sync group (none: unsynced).
type ReceiverKey = (String, Option<String>);

impl Sources {
    /// Receivers opened with `opener` (synced ones too: tests).
    pub fn new(opener: Opener) -> Arc<Sources> {
        Arc::new(Sources {
            opener,
            synced: None,
            live: Mutex::new(HashMap::new()),
        })
    }

    /// Receivers opened with `opener`, those in a sync group with `synced`.
    pub fn with_sync(opener: Opener, synced: SyncedOpener) -> Arc<Sources> {
        Arc::new(Sources {
            opener,
            synced: Some(synced),
            live: Mutex::new(HashMap::new()),
        })
    }

    /// The receiver of `source`, started when none is.
    pub fn get(&self, source: &str) -> Arc<Receiver> {
        self.get_in(source, None)
    }

    /// The receiver of `source` in sync group `group` (none: unsynced), started when none is.
    pub fn get_in(&self, source: &str, group: Option<&str>) -> Arc<Receiver> {
        let key = (source.to_string(), group.map(str::to_owned));
        let mut live = lock(&self.live);
        live.retain(|_, w| w.strong_count() > 0);
        if let Some(r) = live.get(&key).and_then(Weak::upgrade) {
            return r;
        }
        let opener: Opener = match (group, &self.synced) {
            (Some(g), Some(synced)) => {
                let (synced, g) = (synced.clone(), g.to_string());
                Arc::new(move |s: &str| synced(s, &g))
            }
            _ => self.opener.clone(),
        };
        let r = Receiver::start(source, group, opener);
        live.insert(key, Arc::downgrade(&r));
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
    /// The box's media folder (the logo fallback; none: black).
    media: Option<Arc<MediaStore>>,
    /// The sound cards (none: screens play no sound).
    sound: Option<Arc<SoundOut>>,
    /// The screens' fallback slideshows (none: no screen has one; [`crate::slideshow`]).
    slideshows: Option<Arc<crate::slideshow::Slideshows>>,
    /// Whether the box's site answers (the mark on the screens, [`crate::offline_mark`]).
    site: SiteWatch,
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
            media: None,
            sound: None,
            slideshows: None,
            site: SiteWatch::default(),
        }
    }

    /// Screens without a live picture say when the box's site doesn't answer, as `site` has it.
    pub fn with_site(mut self, site: SiteWatch) -> GpuEngine {
        self.site = site;
        self
    }

    /// Screens fall back to the logo in `media` ([`crate::fallback`]).
    pub fn with_media(mut self, media: Arc<MediaStore>) -> GpuEngine {
        self.media = Some(media);
        self
    }

    /// Screens play their fallback slideshows from `s` ([`crate::slideshow`]).
    pub fn with_slideshows(mut self, s: Arc<crate::slideshow::Slideshows>) -> GpuEngine {
        self.slideshows = Some(s);
        self
    }

    /// Screens play their sound on the cards of `sound` ([`crate::sound`]).
    pub fn with_sound(mut self, sound: Arc<SoundOut>) -> GpuEngine {
        self.sound = Some(sound);
        self
    }
}

struct Control {
    feed: Option<String>,
    receiver: Option<Arc<Receiver>>,
    settings: BoxScreenSettings,
}

/// The receiver a screen showing `feed` with `settings` uses: a wall tile's is in the wall's
/// sync group.
fn receiver_for(
    sources: &Sources,
    feed: Option<&str>,
    settings: &BoxScreenSettings,
) -> Option<Arc<Receiver>> {
    let feed = feed?;
    let group = settings.mosaic.tile.as_ref().map(|t| wall::group(t, feed));
    Some(sources.get_in(feed, group.as_deref()))
}

#[derive(Default)]
struct Figures {
    shown: VecDeque<Instant>,
    dropped: u64,
    /// Synced pictures this screen rendered too late for their vertical blank.
    late_here: u64,
    last: Option<Arc<RenderedFrame>>,
    error: Option<String>,
}

struct ScreenShared {
    name: String,
    control: Mutex<Control>,
    figures: Mutex<Figures>,
    stop: AtomicBool,
    /// Identify, test pattern, fallback and sound ([module docs](self)).
    extra: Mutex<Extra>,
    media: Option<Arc<MediaStore>>,
    slideshows: Option<Arc<crate::slideshow::Slideshows>>,
    site: SiteWatch,
}

/// A screen's identify label, test pattern, fallback timeline and sound state.
struct Extra {
    /// The identify label's lines, until when.
    identify: Option<(Vec<String>, Instant)>,
    /// A test pattern is up (until when; none: until taken down).
    pattern: Option<Option<Instant>>,
    /// When the screen took its source (the fallback timeline of a source that never comes).
    started: Instant,
    /// Why its sound doesn't play, if it doesn't.
    sound_problem: Option<String>,
}

impl Extra {
    /// Drops what has run out; the identify lines and whether a pattern is up now.
    fn now(&mut self, now: Instant) -> (Option<Vec<String>>, bool) {
        if self
            .identify
            .as_ref()
            .is_some_and(|(_, until)| *until <= now)
        {
            self.identify = None;
        }
        if self
            .pattern
            .is_some_and(|u| u.is_some_and(|until| until <= now))
        {
            self.pattern = None;
        }
        (
            self.identify.as_ref().map(|(l, _)| l.clone()),
            self.pattern.is_some(),
        )
    }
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
        let pairing = tile_pairing(feed.as_deref(), settings);
        let sink = self.source.open(display, mode, true, pairing.as_ref())?;
        let shared = Arc::new(ScreenShared {
            name: display.connector.clone(),
            control: Mutex::new(Control {
                receiver: receiver_for(&self.sources, feed.as_deref(), settings),
                feed,
                settings: settings.clone(),
            }),
            figures: Mutex::new(Figures::default()),
            stop: AtomicBool::new(false),
            extra: Mutex::new(Extra {
                identify: None,
                pattern: None,
                started: Instant::now(),
                sound_problem: None,
            }),
            media: self.media.clone(),
            slideshows: self.slideshows.clone(),
            site: self.site.clone(),
        });
        let stream = self.streams.fetch_add(1, Ordering::Relaxed);
        let sh = shared.clone();
        let output = Output::new(self.source.clone(), display.clone(), mode, sink, pairing);
        let sound = self.sound.clone();
        let thread = std::thread::Builder::new()
            .name(format!("screen {}", display.connector))
            .spawn(move || show(sh, output, renderer, stream, sound))?;
        Ok(Box::new(GpuScreen {
            shared,
            sources: self.sources.clone(),
            thread: Some(thread),
        }))
    }
}

impl Showing for GpuScreen {
    fn set_feed(&mut self, feed: Option<String>) {
        let mut c = lock(&self.shared.control);
        c.receiver = receiver_for(&self.sources, feed.as_deref(), &c.settings);
        c.feed = feed;
    }

    fn set_settings(&mut self, settings: &BoxScreenSettings) {
        let mut c = lock(&self.shared.control);
        if c.settings.mosaic.tile != settings.mosaic.tile {
            // Into, out of or to another wall: the receiver of its sync group.
            c.receiver = receiver_for(&self.sources, c.feed.as_deref(), settings);
        }
        c.settings = settings.clone();
    }

    fn identify(&mut self, lines: Vec<String>, until: Instant) {
        lock(&self.shared.extra).identify = Some((lines, until));
    }

    fn set_test_pattern(&mut self, on: bool, until: Option<Instant>) {
        lock(&self.shared.extra).pattern = on.then_some(until);
    }

    fn test_pattern_up(&self) -> bool {
        lock(&self.shared.extra).now(Instant::now()).1
    }

    fn status(&self) -> ShowStatus {
        let (receiver, settings) = {
            let c = lock(&self.shared.control);
            (c.receiver.clone(), c.settings.clone())
        };
        let (started, sound_problem) = {
            let x = lock(&self.shared.extra);
            (x.started, x.sound_problem.clone())
        };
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
                problem: f.error.clone().or(sound_problem),
                sync: None,
            };
        };
        let sync = r.sync().map(|s| wall::sync_figures(&s, f.late_here));
        let stats = Some(BoxScreenStats {
            fps: f.shown.len() as f32,
            dropped: f.dropped,
            decode_errors: 0,
        });
        let (link, last) = r.link();
        // A picture from before this screen took the source counts only while it is recent.
        let last = last.filter(|t| *t >= started || now.duration_since(*t) < LOST_AFTER);
        let timeline = timeline(&settings, &self.shared);
        let decided = timeline.decide(now, true, started, last);
        let gone = || match &link {
            Link::Lost(why) => why.clone(),
            _ if last.is_some() => format!("no picture from {} for a while", r.source()),
            _ => format!("no picture from {} yet", r.source()),
        };
        let (status, problem) = match link {
            _ if f.error.is_some() => (MosaicScreenStatus::Error, f.error.clone()),
            Link::Failed(ref why) => (MosaicScreenStatus::Error, Some(why.clone())),
            Link::Undecodable => (
                MosaicScreenStatus::Error,
                Some(format!("{} sends video this box can't decode", r.source())),
            ),
            _ => match decided.status {
                MosaicScreenStatus::Lost | MosaicScreenStatus::Fallback => {
                    (decided.status, Some(gone()))
                }
                s => (s, None),
            },
        };
        ShowStatus {
            status,
            stats,
            problem: problem.or(sound_problem),
            sync,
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

/// The fallback timeline of a screen with `settings` (the logo: whether the box has one).
fn timeline(settings: &BoxScreenSettings, sh: &ScreenShared) -> Timeline {
    Timeline {
        fallback: settings.mosaic.fallback,
        hold: Duration::from_secs(settings.mosaic.fallback_after_seconds as u64),
        has_logo: settings.mosaic.fallback == protocol::mosaic::MosaicFallback::Logo
            && sh.media.as_ref().is_some_and(|m| m.logo().is_some()),
        has_slideshow: has_slideshow(sh),
    }
}

/// The box has a fallback slideshow for this screen ([`crate::slideshow`]).
fn has_slideshow(sh: &ScreenShared) -> bool {
    sh.slideshows.as_ref().is_some_and(|s| s.has(&sh.name))
}

/// The still the screen's slideshow shows now ([`crate::slideshow::Playback`]), kept as an
/// image the renderer fits like the logo; its version changes with every still put up.
fn slideshow_still(
    sh: &ScreenShared,
    playback: &mut crate::slideshow::Playback,
    current: &mut Option<Logo>,
    versions: &mut u64,
    mode: DisplayMode,
    settings: &BoxScreenSettings,
) {
    use crate::slideshow::Step;
    let Some(store) = &sh.slideshows else {
        *current = None;
        return;
    };
    let size = render_size(mode, settings.mosaic.overscan);
    match playback.step(
        store,
        &sh.name,
        Instant::now(),
        size,
        settings.mosaic.rotation,
    ) {
        Step::None => *current = None,
        Step::Same => {}
        Step::Show(still) => {
            *versions += 1;
            *current = image::RgbaImage::from_raw(still.width, still.height, still.rgba.clone())
                .map(|img| Logo {
                    // Apart from the logo's own versions (the renderer's image cache key).
                    version: (1 << 40) + *versions,
                    image: Arc::new(img),
                });
        }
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

/// What a screen's frame is made of.
pub enum Base<'a> {
    /// A received picture (`stream`, `seq`: the renderer's upload cache key).
    Picture(&'a Picture, u64, u64),
    /// The site's logo, fitted on black.
    Logo(&'a Logo),
    /// Black.
    Black,
}

/// What goes over (or instead of) the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlays {
    /// The identify label's lines.
    pub identify: Option<Vec<String>>,
    /// A test pattern instead of the picture, captioned with this name.
    pub pattern: Option<String>,
    /// What the mark in the corner says ([`crate::offline_mark`]; `None`: no mark).
    pub mark: Option<String>,
}

/// The logo's cache key in the renderer (apart from other images' keys).
fn logo_key(l: &Logo) -> u64 {
    0x1060_0000_0000 + l.version
}

/// Renders a frame of `base` with `overlays` for a screen of `mode` with `settings`. A picture
/// alone is the whole picture or a wall tile's part ([`render_picture`]; `None`: nothing of it
/// on this tile). While the identify label is up on a wall tile, the label shows on black
/// (it names the screen, not the picture).
pub fn render_frame(
    renderer: &SharedRenderer,
    target: &mut Option<ScreenTarget>,
    base: Base<'_>,
    overlays: &Overlays,
    mode: DisplayMode,
    settings: &BoxScreenSettings,
) -> anyhow::Result<Option<RenderedFrame>> {
    let plain =
        overlays.pattern.is_none() && overlays.identify.is_none() && overlays.mark.is_none();
    if plain && let Base::Picture(p, stream, seq) = base {
        return render_picture(renderer, target, p, stream, seq, mode, settings);
    }
    let (w, h) = render_size(mode, settings.mosaic.overscan);
    let mut r = lock(renderer);
    if target
        .as_ref()
        .is_none_or(|t| (t.config().width, t.config().height) != (w, h))
    {
        *target = Some(r.create_screen(ScreenConfig::opaque(w, h)));
    }
    let t = target.as_mut().expect("just made");
    // Without a font on the box (a minimal system) the captions and label text are left out:
    // the text shaper has nothing to fall back on.
    let no_fonts = !plain && r.font_families().is_empty();
    let strip = |mut s: render::patterns::Scene| {
        if no_fonts {
            s.slide
                .elements
                .retain(|e| !matches!(e.kind, model::ElementKind::Text { .. }));
        }
        s
    };
    let pattern = overlays
        .pattern
        .as_ref()
        .map(|name| {
            render::patterns::test_pattern(
                &model::TestPattern::ColorBars,
                (w, h),
                &render::patterns::PatternInfo {
                    name: name.clone(),
                    fps: mode.refresh_mhz as f64 / 1000.0,
                    frame: 0,
                },
            )
        })
        .map(strip);
    let label = overlays
        .identify
        .as_ref()
        .map(|lines| strip(render::patterns::identify_overlay(lines, (w, h))));
    let mark = overlays
        .mark
        .as_ref()
        .filter(|_| pattern.is_none())
        .map(|m| crate::offline_mark::scene((w, h), settings.mosaic.rotation, m, !no_fonts));
    let mut layers: Vec<LayerContent<'_>> = Vec::new();
    match (&pattern, base) {
        (Some(p), _) => layers.extend(p.layers()),
        (None, Base::Picture(_, _, _)) if settings.mosaic.tile.is_some() => {}
        (None, Base::Picture(p, stream, seq)) => {
            // The screen turned `rotation` degrees clockwise: the picture turns as far the
            // other way.
            let frame = p.video_ref(stream, seq, settings.mosaic.rotation);
            layers.push(LayerContent::video(
                frame,
                media_display(settings.mosaic.fit),
            ));
        }
        (None, Base::Logo(l)) => layers.push(LayerContent::media(
            render::ImageSource::Rgba {
                key: logo_key(l),
                image: l.image.clone(),
            },
            MediaDisplay::default(),
        )),
        (None, Base::Black) => {}
    }
    if let Some(m) = &mark {
        layers.extend(m.layers());
    }
    if let Some(l) = &label {
        layers.extend(l.layers());
    }
    r.submit(t, &layers)?;
    r.wait(t)?
        .ok_or_else(|| anyhow::anyhow!("the rendered frame was lost"))
        .map(Some)
}

/// Renders `p` for a screen of `mode` with `settings`: the whole picture, or a wall tile's
/// part of it ([`render_tile`]). `None`: nothing of the picture is on this tile (black).
pub fn render_picture(
    renderer: &SharedRenderer,
    target: &mut Option<ScreenTarget>,
    p: &Picture,
    stream: u64,
    seq: u64,
    mode: DisplayMode,
    settings: &BoxScreenSettings,
) -> anyhow::Result<Option<RenderedFrame>> {
    if let Some(t) = &settings.mosaic.tile {
        return render_tile(renderer, target, p, stream, seq, mode, settings, t);
    }
    let (w, h) = render_size(mode, settings.mosaic.overscan);
    // The screen turned `rotation` degrees clockwise: the picture turns as far the other way.
    let frame = p.video_ref(stream, seq, settings.mosaic.rotation);
    let layer = LayerContent::video(frame, media_display(settings.mosaic.fit));
    render_layer(renderer, target, (w, h), layer).map(Some)
}

fn render_layer(
    renderer: &SharedRenderer,
    target: &mut Option<ScreenTarget>,
    (w, h): (u32, u32),
    layer: LayerContent<'_>,
) -> anyhow::Result<RenderedFrame> {
    let mut r = lock(renderer);
    if target
        .as_ref()
        .is_none_or(|t| (t.config().width, t.config().height) != (w, h))
    {
        *target = Some(r.create_screen(ScreenConfig::opaque(w, h)));
    }
    let t = target.as_mut().expect("just made");
    r.submit(t, &[layer])?;
    r.wait(t)?
        .ok_or_else(|| anyhow::anyhow!("the rendered frame was lost"))
}

/// A wall tile's part of `p` ([`wall::plan`]): the crop on the GPU, turned with the screen;
/// where a fitted picture leaves black on the tile, the part is placed on black.
#[allow(clippy::too_many_arguments)]
pub fn render_tile(
    renderer: &SharedRenderer,
    target: &mut Option<ScreenTarget>,
    p: &Picture,
    stream: u64,
    seq: u64,
    mode: DisplayMode,
    settings: &BoxScreenSettings,
    tile: &MosaicTile,
) -> anyhow::Result<Option<RenderedFrame>> {
    let m = &settings.mosaic;
    let (w, h) = render_size(mode, m.overscan);
    let upright = wall::turned_size((w, h), m.rotation);
    let Some(plan) = wall::plan(tile, m.fit, (p.width, p.height), upright) else {
        return Ok(None);
    };
    let crop = wall::turned_rect(plan.crop, (p.width, p.height), m.rotation);
    let turned = wall::turned_size((p.width, p.height), m.rotation);
    let (ax, ay, aw, ah) = wall::turned_rect(plan.at, upright, m.rotation);
    let frame = p.video_ref(stream, seq, m.rotation);
    let layer = LayerContent::video(frame, wall::display(crop, turned));
    let part = render_layer(renderer, target, (aw.max(1), ah.max(1)), layer)?;
    if (ax, ay, part.width, part.height) == (0, 0, w, h) {
        return Ok(Some(part));
    }
    Ok(Some(place(&part, (w, h), (ax, ay))))
}

/// `part` on an opaque black frame of `size`, its top left corner at `at` (clipped).
pub fn place(part: &RenderedFrame, (w, h): (u32, u32), (x, y): (u32, u32)) -> RenderedFrame {
    let mut data = [0u8, 0, 0, 255].repeat((w * h) as usize);
    let cw = part.width.min(w.saturating_sub(x)) as usize;
    for row in 0..part.height.min(h.saturating_sub(y)) {
        let src = (row * part.width) as usize * 4;
        let dst = (((y + row) * w + x) as usize) * 4;
        data[dst..dst + cw * 4].copy_from_slice(&part.data[src..src + cw * 4]);
    }
    RenderedFrame {
        width: w,
        height: h,
        data,
        alpha: part.alpha,
        sequence: part.sequence,
    }
}

/// The flip pair a screen's display joins: a wall tile's ([`wall::pairing`]). A 1×1 wall (a
/// lone screen kept in step with others, `step:` groups) has no neighbour to flip with, and two
/// such screens of one group on this box show different feeds: none.
fn tile_pairing(feed: Option<&str>, settings: &BoxScreenSettings) -> Option<Pairing> {
    let t = settings
        .mosaic
        .tile
        .as_ref()
        .filter(|t| t.rows * t.columns > 1)?;
    Some(wall::pairing(t, &wall::group(t, feed.unwrap_or(""))))
}

/// A screen's display: its sink, reopened when the screen joins another flip pair.
struct Output {
    source: Arc<dyn DisplaySource>,
    display: Display,
    mode: DisplayMode,
    sink: Box<dyn FrameSink>,
    /// The flip pair `sink` was opened for; `None` while it is [`Closed`] (a reopen failed:
    /// tried again).
    pairing: Option<Option<Pairing>>,
    /// The display's [`DisplaySource::power_epoch`] when last looked at.
    power_epoch: u64,
    /// After a failed reopen: not tried again before then, and why it failed.
    retry_at: Option<(Instant, String)>,
}

/// How long a screen waits before it tries a failed reopen of its display again.
const REOPEN_AFTER: Duration = Duration::from_secs(1);

impl Output {
    fn new(
        source: Arc<dyn DisplaySource>,
        display: Display,
        mode: DisplayMode,
        sink: Box<dyn FrameSink>,
        pairing: Option<Pairing>,
    ) -> Output {
        let power_epoch = source.power_epoch(&display);
        Output {
            source,
            display,
            mode,
            sink,
            pairing: Some(pairing),
            power_epoch,
            retry_at: None,
        }
    }

    /// Joins `pairing`'s flip pair (none: flips alone) by reopening the sink; true when the
    /// picture must be sent again: a new sink, or the display was switched off or on since
    /// (what was sent while it was off never showed).
    fn pair(&mut self, pairing: Option<Pairing>) -> anyhow::Result<bool> {
        let epoch = self.source.power_epoch(&self.display);
        let switched = epoch != self.power_epoch;
        self.power_epoch = epoch;
        if self.pairing.as_ref() == Some(&pairing) {
            return Ok(switched);
        }
        if let Some((at, why)) = &self.retry_at
            && Instant::now() < *at
        {
            anyhow::bail!("{why}");
        }
        // The old sink lets go of the display (its CRTC, its pair role) first.
        self.sink = Box::new(Closed);
        self.pairing = None;
        match self
            .source
            .open(&self.display, self.mode, true, pairing.as_ref())
        {
            Ok(sink) => {
                self.sink = sink;
                self.pairing = Some(pairing);
                self.retry_at = None;
                Ok(true)
            }
            Err(e) => {
                self.retry_at = Some((Instant::now() + REOPEN_AFTER, format!("{e:#}")));
                Err(e)
            }
        }
    }
}

/// A sink in between two (while a display is reopened).
struct Closed;

impl FrameSink for Closed {
    fn name(&self) -> &str {
        "closed"
    }
    fn send(&mut self, _: &Frame<'_>) -> anyhow::Result<()> {
        anyhow::bail!("the display is being reopened")
    }
}

/// How a synced screen paces its pictures: the measured cost of a send (the copy into the
/// display's buffer before the flip).
struct Pace {
    refresh: Duration,
    send_cost: Duration,
}

impl Pace {
    fn new(mode: DisplayMode) -> Pace {
        Pace {
            refresh: wall::refresh_period(mode.refresh_mhz),
            send_cost: Duration::from_millis(2),
        }
    }

    /// Waits for the moment to send a picture due at `at` ([`wall::when_to_send`]); false
    /// when it is late (not to be shown) or the screen stops meanwhile.
    fn wait(&self, at: Instant, stop: &AtomicBool) -> bool {
        loop {
            match wall::when_to_send(at, Instant::now(), self.refresh, self.send_cost) {
                wall::Due::Now => return true,
                wall::Due::Late => return false,
                // A picture due over a second from now: a clock step; shown now.
                wall::Due::Wait(d) if d > Duration::from_secs(1) => return true,
                wall::Due::Wait(d) => {
                    if stop.load(Ordering::Relaxed) {
                        return false;
                    }
                    std::thread::sleep(d.min(TICK));
                }
            }
        }
    }

    /// A picture due at `at` is already too late to show ([`wall::Due::Late`]).
    fn late(&self, at: Instant) -> bool {
        wall::when_to_send(at, Instant::now(), self.refresh, self.send_cost) == wall::Due::Late
    }

    /// A send took `took`: the cost follows it (an eighth of the way each time).
    fn sent(&mut self, took: Duration) {
        self.send_cost = (self.send_cost * 7 + took.min(self.refresh)) / 8;
    }
}

/// What a screen's frame was made of, to send a new one only when it changes.
#[derive(Clone, Debug, PartialEq)]
enum Shown {
    /// Plain black (no overlays): sent as a small black frame.
    Black,
    /// Rendered: what of, the settings and overlays it was drawn with.
    Rendered {
        show: Show,
        /// The picture's number (picture or hold), the logo's version.
        version: u64,
        /// Boxed: the settings are far larger than the rest.
        settings: Box<BoxScreenSettings>,
        overlays: Overlays,
    },
}

/// The screen's sound as its settings and source say ([`crate::sound`]).
fn follow_sound(
    sh: &ScreenShared,
    out: Option<&Arc<SoundOut>>,
    playing: &mut Option<(ScreenSound, Arc<Ring>)>,
    receiver: Option<&Arc<Receiver>>,
    settings: &BoxScreenSettings,
    switched: bool,
) {
    let wanted = settings.mosaic.sound.as_ref().zip(out).zip(receiver);
    let Some(((sound, out), r)) = wanted else {
        if playing.take().is_some() {
            lock(&sh.extra).sound_problem = None;
        }
        return;
    };
    match playing {
        Some((p, _)) if !switched && p.sound().device == sound.device => {
            if p.sound() != sound {
                p.set_level(sound);
            }
        }
        _ => {
            *playing = None;
            let ring = Arc::new(Ring::default());
            r.tap(&ring);
            *playing = Some((out.play(sound, ring.clone()), ring));
        }
    }
    let problem = playing
        .as_ref()
        .and_then(|(p, _)| p.problem())
        .map(|why| format!("no sound on {}: {why}", sound.device));
    lock(&sh.extra).sound_problem = problem;
}

fn show(
    sh: Arc<ScreenShared>,
    mut out: Output,
    renderer: SharedRenderer,
    stream: u64,
    sound_out: Option<Arc<SoundOut>>,
) {
    let mode = out.mode;
    let mut target: Option<ScreenTarget> = None;
    let mut current: Option<Arc<Receiver>> = None;
    let mut seq = 0u64;
    let mut shown: Option<Shown> = None;
    let mut last_picture: Option<(u64, Arc<Picture>)> = None;
    let mut pace = Pace::new(mode);
    let mut sound: Option<(ScreenSound, Arc<Ring>)> = None;
    let mut last_sound_check = Instant::now() - Duration::from_secs(60);
    let mut first = true;
    let mut playback = crate::slideshow::Playback::default();
    let mut still: Option<Logo> = None;
    let mut still_versions = 0u64;
    while !sh.stop.load(Ordering::Relaxed) {
        let (receiver, settings, feed) = {
            let c = lock(&sh.control);
            (c.receiver.clone(), c.settings.clone(), c.feed.clone())
        };
        match out.pair(tile_pairing(feed.as_deref(), &settings)) {
            Ok(true) => shown = None,
            Ok(false) => {}
            Err(e) => {
                report(&sh, Err(e));
                std::thread::sleep(TICK);
                continue;
            }
        }
        let sink = &mut out.sink;
        let same = match (&receiver, &current) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let switched = !same || first;
        if !same {
            // Another source: nothing of the old one stays up (its picture, or the thumbnail
            // of it). Black goes up below unless the new source has a picture at once.
            current = receiver.clone();
            seq = 0;
            last_picture = None;
            shown = None;
            lock(&sh.extra).started = Instant::now();
            lock(&sh.figures).last = None;
        }
        first = false;
        // The sound follows the settings at once; a card's health now and then.
        if switched
            || sound.as_ref().map(|(p, _)| p.sound()) != settings.mosaic.sound.as_ref()
            || last_sound_check.elapsed() > Duration::from_secs(2)
        {
            follow_sound(
                &sh,
                sound_out.as_ref(),
                &mut sound,
                receiver.as_ref(),
                &settings,
                switched,
            );
            last_sound_check = Instant::now();
        }
        let hold = Duration::from_secs(settings.mosaic.fallback_after_seconds as u64);
        // A synced tile shows every picture in order, each at its instant.
        let synced = receiver.as_ref().is_some_and(|r| r.group().is_some());
        let mut fresh = false;
        match &receiver {
            Some(r) => {
                let got = if synced {
                    r.next_in_order(seq, TICK)
                } else {
                    r.newer(seq, TICK)
                };
                if let Some((s, p)) = got {
                    if seq > 0 && s > seq + 1 {
                        lock(&sh.figures).dropped += s - seq - 1;
                    }
                    seq = s;
                    // A shared receiver's picture from long ago (its source went quiet
                    // before this screen took it) isn't shown.
                    if p.received.elapsed() <= LOST_AFTER + hold {
                        last_picture = Some((s, p));
                        fresh = true;
                    }
                }
            }
            None => std::thread::sleep(TICK),
        }
        let now = Instant::now();
        let started = lock(&sh.extra).started;
        let (identify, pattern) = lock(&sh.extra).now(now);
        let logo = match settings.mosaic.fallback {
            protocol::mosaic::MosaicFallback::Logo => sh.media.as_ref().and_then(|m| m.logo()),
            _ => None,
        };
        let decided = Timeline {
            fallback: settings.mosaic.fallback,
            hold,
            has_logo: logo.is_some(),
            has_slideshow: has_slideshow(&sh),
        }
        .decide(
            now,
            receiver.is_some(),
            started,
            last_picture.as_ref().map(|(_, p)| p.received),
        );
        if decided.show == Show::Slideshow {
            slideshow_still(
                &sh,
                &mut playback,
                &mut still,
                &mut still_versions,
                mode,
                &settings,
            );
        } else if let Some(store) = &sh.slideshows {
            playback.stop(store, &sh.name);
            still = None;
        }
        let mark = mark_now(&sh, decided, still.is_some(), &settings);
        let overlays = Overlays {
            identify,
            pattern: pattern.then(|| sh.name.clone()),
            mark,
        };
        let plain = overlays == Overlays::default();
        let next = match decided.show {
            Show::Black if plain => Shown::Black,
            show => Shown::Rendered {
                show,
                version: match show {
                    Show::Picture | Show::Hold => last_picture.as_ref().map_or(0, |(s, _)| *s),
                    Show::Logo => logo.as_ref().map_or(0, |l| l.version),
                    Show::Slideshow => still.as_ref().map_or(0, |l| l.version),
                    Show::Black => 0,
                },
                settings: Box::new(settings.clone()),
                overlays: overlays.clone(),
            },
        };
        let live = fresh && decided.show == Show::Picture;
        if shown.as_ref() == Some(&next) && !live {
            continue;
        }
        // A live synced picture waits for its instant; late, it isn't shown. One already late
        // is dropped before it is rendered: a tile that fell behind catches up at once instead
        // of rendering every late picture (and never catching up when a render takes a frame).
        let paced = live && plain && synced;
        if paced
            && let Some((_, p)) = &last_picture
            && let Some(at) = p.present_at
            && pace.late(at)
        {
            lock(&sh.figures).late_here += 1;
            continue;
        }
        if next == Shown::Black {
            report(&sh, black(sink.as_mut()));
            lock(&sh.figures).last = None;
            shown = Some(next);
            continue;
        }
        let held = last_picture.clone();
        let base = match (decided.show, &held, &logo) {
            (Show::Picture | Show::Hold, Some((s, p)), _) => Base::Picture(p, stream, *s),
            (Show::Logo, _, Some(l)) => Base::Logo(l),
            (Show::Slideshow, _, _) => match &still {
                Some(s) => Base::Logo(s),
                None => Base::Black,
            },
            _ => Base::Black,
        };
        let picture = match &base {
            Base::Picture(p, _, s) => Some((*s, *p)),
            _ => None,
        };
        let rendered = render_frame(&renderer, &mut target, base, &overlays, mode, &settings);
        let rendered = match rendered {
            Ok(Some(f)) => f,
            Ok(None) => {
                // Nothing of the picture on this tile (a fitted wall's black edge).
                report(&sh, black(sink.as_mut()));
                lock(&sh.figures).last = None;
                shown = Some(next);
                continue;
            }
            Err(e) => {
                report(&sh, Err(e));
                continue;
            }
        };
        if paced
            && let Some((_, p)) = &picture
            && let Some(at) = p.present_at
            && !pace.wait(at, &sh.stop)
        {
            if !sh.stop.load(Ordering::Relaxed) {
                lock(&sh.figures).late_here += 1;
            }
            continue;
        }
        let (rate, timecode) = match &picture {
            Some((s, p)) => (
                FrameRate {
                    num: p.frame_rate.0.max(1),
                    den: p.frame_rate.1.max(1),
                },
                // A tile's flip pair matches ticks: the picture's number, the same on every
                // screen sharing its receiver (a source's timecodes can repeat).
                if settings.mosaic.tile.is_some() {
                    *s as i64
                } else {
                    p.timecode
                },
            ),
            None => (FrameRate::FPS30, 0),
        };
        let sent_at = Instant::now();
        let sent = sink.send(&Frame {
            width: rendered.width,
            height: rendered.height,
            pixels: &rendered.data,
            alpha: rendered.alpha,
            frame_rate: rate,
            timecode,
        });
        if paced {
            pace.sent(sent_at.elapsed());
        }
        match sent {
            Ok(()) => {
                let mut fig = lock(&sh.figures);
                if decided.show == Show::Picture {
                    fig.shown.push_back(Instant::now());
                    if fig.shown.len() > 240 {
                        fig.shown.pop_front();
                    }
                }
                fig.last = Some(Arc::new(rendered));
                fig.error = None;
                shown = Some(next);
            }
            Err(e) => report(&sh, Err(e)),
        }
    }
}

/// What the mark in the screen's corner says now ([`crate::offline_mark`]): over a slideshow's
/// still (`still`: one is up), unless switched off, that the screen isn't live; over any fallback
/// that the box's site doesn't answer.
fn mark_now(
    sh: &ScreenShared,
    decided: Decision,
    still: bool,
    settings: &BoxScreenSettings,
) -> Option<String> {
    use protocol::mosaic::MosaicScreenStatus as S;
    let searching = || {
        // (A wall is one picture: said once, in its corner.)
        let corner = settings
            .mosaic
            .tile
            .as_ref()
            .is_none_or(|t| t.row + 1 >= t.rows && t.column + 1 >= t.columns);
        sh.site.words().filter(|_| corner)
    };
    if decided.show == Show::Slideshow && still {
        let marked = sh.slideshows.as_ref().is_some_and(|s| s.marked(&sh.name));
        return marked
            .then(|| searching().unwrap_or_else(|| crate::offline_mark::TEXT.to_string()));
    }
    matches!(decided.status, S::Idle | S::Fallback)
        .then(searching)
        .flatten()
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

    /// Sends `n` small pictures, then nothing.
    struct Pictures(u32);
    impl PictureSource for Pictures {
        fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
            if self.0 == 0 {
                std::thread::sleep(timeout.min(Duration::from_millis(5)));
                return None;
            }
            self.0 -= 1;
            Some(LiveEvent::Picture(Box::new(LivePicture {
                width: 2,
                height: 2,
                frame_rate: (60, 1),
                timecode: self.0 as i64,
                present_at: Some(Instant::now()),
                present_site_us: Some(1),
                field: 0,
                interlaced: false,
                alpha: false,
                a: None,
                premultiplied: false,
                matrix: LiveMatrix::Bt709,
                full_range: false,
                y: vec![16; 4],
                uv: vec![128; 2],
            })))
        }
        fn sync(&self) -> Option<SyncStats> {
            Some(SyncStats {
                mode: "auto",
                group: "wall:Front".into(),
                delay_ms: 42.0,
                ..Default::default()
            })
        }
    }

    #[test]
    fn a_lone_screen_kept_in_step_is_synced_in_its_group_without_a_flip_pair() {
        let sources = Sources::with_sync(
            Arc::new(|_: &str| Ok(Box::new(Silent) as Box<dyn PictureSource>)),
            Arc::new(|_: &str, _: &str| Ok(Box::new(Pictures(5)) as Box<dyn PictureSource>)),
        );
        let mut settings = BoxScreenSettings::default();
        settings.mosaic.tile = Some(MosaicTile {
            rows: 1,
            columns: 1,
            row: 0,
            column: 0,
            bezel_mm: [0.0; 2],
            screen_mm: None,
            group: Some("step:Front".into()),
        });
        // Two screens of the group with different feeds: each its own receiver, both synced
        // in the group.
        let left = receiver_for(&sources, Some("STUDIO (Left)"), &settings).unwrap();
        let right = receiver_for(&sources, Some("STUDIO (Right)"), &settings).unwrap();
        assert!(!Arc::ptr_eq(&left, &right));
        assert_eq!(
            (left.group(), right.group()),
            (Some("step:Front"), Some("step:Front"))
        );
        // No flip pair: two fills of one pair would refuse each other.
        assert_eq!(tile_pairing(Some("STUDIO (Left)"), &settings), None);
        settings.mosaic.tile.as_mut().unwrap().columns = 2;
        assert!(tile_pairing(Some("STUDIO (Left)"), &settings).is_some());
    }

    #[test]
    fn a_wall_tile_has_its_own_synced_receiver_that_keeps_pictures_in_order() {
        let opened = Arc::new(Mutex::new(Vec::<(String, Option<String>)>::new()));
        let (o1, o2) = (opened.clone(), opened.clone());
        let sources = Sources::with_sync(
            Arc::new(move |s: &str| {
                o1.lock().unwrap().push((s.into(), None));
                Ok(Box::new(Silent) as Box<dyn PictureSource>)
            }),
            Arc::new(move |s: &str, g: &str| {
                o2.lock().unwrap().push((s.into(), Some(g.into())));
                Ok(Box::new(Pictures(5)) as Box<dyn PictureSource>)
            }),
        );
        let mut settings = BoxScreenSettings::default();
        let plain = receiver_for(&sources, Some("STUDIO (Program)"), &settings).unwrap();
        settings.mosaic.tile = Some(MosaicTile {
            rows: 1,
            columns: 2,
            row: 0,
            column: 1,
            bezel_mm: [0.0; 2],
            screen_mm: None,
            group: Some("wall:Front".into()),
        });
        let tile = receiver_for(&sources, Some("STUDIO (Program)"), &settings).unwrap();
        let other_tile = receiver_for(&sources, Some("STUDIO (Program)"), &settings).unwrap();
        assert!(
            !Arc::ptr_eq(&plain, &tile),
            "another receiver: in the group"
        );
        assert!(
            Arc::ptr_eq(&tile, &other_tile),
            "the tiles of a box share it"
        );
        assert_eq!(tile.group(), Some("wall:Front"));
        assert_eq!(plain.group(), None);
        assert!(receiver_for(&sources, None, &settings).is_none());
        // Every picture in order (not only the newest), each with its instant.
        let mut seq = 0;
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while seen.len() < 5 && Instant::now() < deadline {
            if let Some((s, p)) = tile.next_in_order(seq, Duration::from_millis(50)) {
                assert!(p.present_at.is_some());
                seen.push(s);
                seq = s;
            }
        }
        assert_eq!(seen, vec![1, 2, 3, 4, 5]);
        // Its sync figures, read by its thread.
        let deadline = Instant::now() + Duration::from_secs(5);
        while tile.sync().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(tile.sync().map(|s| s.group), Some("wall:Front".to_string()));
        assert_eq!(plain.sync(), None);
        let mut o = opened.lock().unwrap().clone();
        o.sort();
        assert_eq!(
            o,
            vec![
                ("STUDIO (Program)".to_string(), None),
                (
                    "STUDIO (Program)".to_string(),
                    Some("wall:Front".to_string())
                ),
            ]
        );
    }

    #[test]
    fn a_tile_is_placed_on_black() {
        let part = RenderedFrame {
            width: 2,
            height: 1,
            data: vec![9; 8],
            alpha: AlphaMode::Opaque,
            sequence: 3,
        };
        let f = place(&part, (4, 2), (1, 1));
        assert_eq!((f.width, f.height, f.sequence), (4, 2, 3));
        assert_eq!(f.pixel(0, 0), [0, 0, 0, 255]);
        assert_eq!(f.pixel(1, 1), [9, 9, 9, 9]);
        assert_eq!(f.pixel(2, 1), [9, 9, 9, 9]);
        assert_eq!(f.pixel(3, 1), [0, 0, 0, 255]);
        // Clipped at the edge.
        let f = place(&part, (2, 2), (1, 0));
        assert_eq!(f.pixel(1, 0), [9, 9, 9, 9]);
    }

    /// R11 B1-2: a reopen for another flip pair that fails is tried again (the screen isn't
    /// left on a closed sink for good), and the picture is sent again after it.
    #[test]
    fn a_failed_reopen_for_another_flip_pair_is_tried_again() {
        let fake = Arc::new(displays::FakeDisplays::default());
        let d = displays::FakeDisplays::display("HDMI-A-1", "Lab", true);
        fake.set(vec![d.clone()]);
        let mode = d.preferred.unwrap();
        let sink = fake.open(&d, mode, true, None).unwrap();
        let mut out = Output::new(fake.clone(), d, mode, sink, None);
        assert!(!out.pair(None).unwrap(), "nothing changed");
        let pair = Some(Pairing {
            screen: "wall:Front".into(),
            part: "row 0 pair 0".into(),
            key: false,
        });
        // No display controller free at the moment of the reopen.
        fake.set_controllers(Some(0));
        let e = out.pair(pair.clone()).unwrap_err();
        assert!(format!("{e:#}").contains("no free display controller"));
        // Not tried again at once; it says why meanwhile.
        fake.set_controllers(None);
        let e = out.pair(pair.clone()).unwrap_err();
        assert!(format!("{e:#}").contains("no free display controller"));
        assert_eq!(fake.shown("HDMI-A-1").opened, 1);
        std::thread::sleep(REOPEN_AFTER + Duration::from_millis(50));
        assert!(out.pair(pair.clone()).unwrap(), "reopened: send again");
        let shown = fake.shown("HDMI-A-1");
        assert_eq!((shown.opened, shown.pair.clone()), (2, pair.clone()));
        assert!(black(out.sink.as_mut()).is_ok(), "a sink that shows");
        assert!(!out.pair(pair).unwrap());
    }

    /// R11 B1-1: a display switched off or on asks for the picture again.
    #[test]
    fn a_display_switched_off_or_on_asks_for_the_picture_again() {
        let fake = Arc::new(displays::FakeDisplays::default());
        let d = displays::FakeDisplays::display("HDMI-A-1", "Lab", true);
        fake.set(vec![d.clone()]);
        let mode = d.preferred.unwrap();
        let sink = fake.open(&d, mode, true, None).unwrap();
        let mut out = Output::new(fake.clone(), d.clone(), mode, sink, None);
        assert!(!out.pair(None).unwrap());
        fake.set_power(&d, false).unwrap();
        assert!(out.pair(None).unwrap());
        assert!(!out.pair(None).unwrap());
        fake.set_power(&d, true).unwrap();
        assert!(
            out.pair(None).unwrap(),
            "back on: what was sent while off never showed"
        );
        assert!(!out.pair(None).unwrap());
    }
}

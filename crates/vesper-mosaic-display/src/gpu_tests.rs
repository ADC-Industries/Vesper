//! The real engine on the GPU: a synthetic source through `render` to a fake display, and the
//! latency harness (a test source whose pictures carry a timecode; the time from a picture
//! handed over as received to its frame reaching the display's sink). Both need a GPU
//! renderer and are skipped with a message without one; the latency figures are printed and
//! checked against the plan's target (≤ 2 frames at 60 Hz) only with
//! `VESPER_LATENCY_STRICT=1` on real hardware (a busy or software GPU is slower).
//!
//! What the harness leaves out: the network and SpeedHQ / H.264 decode (the IDN library's,
//! before the picture is received), and the wait for the next vertical blank (a KMS flip).

use crate::player::{GpuEngine, Opener, PictureSource, SharedRenderer, Sources};
use crate::screens::Engine;
use displays::{Display, DisplaySource, FakeDisplays, Pairing};
use model::DisplayMode;
use output::{Frame, FrameSink, LiveEvent, LiveMatrix, LivePicture};
use protocol::mosaic::MosaicScreenStatus;
use protocol::mosaic_box::BoxScreenSettings;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

fn renderer() -> Option<SharedRenderer> {
    static R: OnceLock<Option<SharedRenderer>> = OnceLock::new();
    R.get_or_init(|| {
        match render::Renderer::new(render::RendererOptions {
            system_fonts: false,
            ..Default::default()
        }) {
            Ok(r) => {
                eprintln!("rendering on {}", r.adapter());
                Some(Arc::new(Mutex::new(r)))
            }
            Err(e) => {
                eprintln!("skipped: no GPU renderer here ({e:#})");
                None
            }
        }
    })
    .clone()
}

/// A grey NV12 picture with `timecode`.
fn picture(w: u32, h: u32, timecode: i64) -> LivePicture {
    LivePicture {
        width: w,
        height: h,
        frame_rate: (60, 1),
        timecode,
        field: 0,
        interlaced: false,
        alpha: false,
        a: None,
        premultiplied: false,
        matrix: LiveMatrix::Bt709,
        full_range: false,
        y: vec![180; (w * h) as usize],
        uv: vec![128; (w.div_ceil(2) * 2 * h.div_ceil(2)) as usize],
    }
}

/// Sends `count` pictures at `fps`, timecode = their index, noting when each was handed over.
struct TestSource {
    w: u32,
    h: u32,
    next: i64,
    count: i64,
    every: Duration,
    due: Instant,
    sent: Arc<Mutex<HashMap<i64, Instant>>>,
    connected: bool,
}

impl PictureSource for TestSource {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        if !self.connected {
            self.connected = true;
            return Some(LiveEvent::Connected("192.0.2.1:5960".into()));
        }
        if self.next >= self.count {
            std::thread::sleep(timeout);
            return None;
        }
        let wait = self.due.saturating_duration_since(Instant::now());
        if wait > timeout {
            std::thread::sleep(timeout);
            return None;
        }
        std::thread::sleep(wait);
        self.due += self.every;
        let tc = self.next;
        self.next += 1;
        let p = picture(self.w, self.h, tc);
        self.sent.lock().unwrap().insert(tc, Instant::now());
        Some(LiveEvent::Picture(Box::new(p)))
    }
}

fn opener(w: u32, h: u32, count: i64, sent: Arc<Mutex<HashMap<i64, Instant>>>) -> Opener {
    Arc::new(move |_s: &str| {
        Ok(Box::new(TestSource {
            w,
            h,
            next: 0,
            count,
            every: Duration::from_micros(16_667),
            due: Instant::now(),
            sent: sent.clone(),
            connected: false,
        }) as Box<dyn PictureSource>)
    })
}

#[test]
fn a_source_is_rendered_full_screen_with_its_overscan() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let sent = Arc::new(Mutex::new(HashMap::new()));
    let engine = GpuEngine::new(
        fake.clone(),
        Ok(r),
        Sources::new(opener(640, 360, 1000, sent)),
    );
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.overscan = 5.0;
    let mode = DisplayMode {
        width: 1280,
        height: 720,
        refresh_mhz: 60000,
    };
    let show = engine
        .start(&d, mode, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while fake.shown("HDMI-A-1").frames < 10 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let shown = fake.shown("HDMI-A-1");
    assert!(shown.frames >= 10, "frames shown: {}", shown.frames);
    assert_eq!(shown.last_size, (1152, 648), "the mode less 5 % each side");
    // The grey picture (limited-range Y 180) fills the frame (16:9 into 16:9).
    let c = shown.last_centre;
    assert!(c[0] > 150 && c[0] == c[1] && c[1] == c[2], "centre {c:?}");
    let st = show.status();
    assert_eq!(st.status, MosaicScreenStatus::Showing, "{st:?}");
    assert!(st.stats.unwrap().fps > 0.0);
    let jpeg = show.thumbnail(320).expect("a thumbnail");
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "a JPEG");
}

/// A display whose sink notes when each timecode arrived.
#[derive(Debug, Default)]
struct Stopwatch {
    arrived: Arc<Mutex<HashMap<i64, Instant>>>,
}

struct StopwatchSink(Arc<Mutex<HashMap<i64, Instant>>>);

impl FrameSink for StopwatchSink {
    fn name(&self) -> &str {
        "stopwatch"
    }
    fn send(&mut self, frame: &Frame<'_>) -> anyhow::Result<()> {
        self.0
            .lock()
            .unwrap()
            .insert(frame.timecode, Instant::now());
        Ok(())
    }
}

impl DisplaySource for Stopwatch {
    fn backend(&self) -> &'static str {
        "fake"
    }
    fn list(&self) -> Vec<Display> {
        vec![FakeDisplays::display("HDMI-A-1", "Stopwatch", true)]
    }
    fn open(
        &self,
        _d: &Display,
        _m: DisplayMode,
        _f: bool,
        _p: Option<&Pairing>,
    ) -> anyhow::Result<Box<dyn FrameSink>> {
        Ok(Box::new(StopwatchSink(self.arrived.clone())))
    }
}

#[test]
fn latency_from_received_to_the_display() {
    let Some(r) = renderer() else { return };
    let software = r.lock().unwrap().adapter().is_software;
    const COUNT: i64 = 90;
    let watch = Arc::new(Stopwatch::default());
    let arrived = watch.arrived.clone();
    let sent = Arc::new(Mutex::new(HashMap::new()));
    let engine = GpuEngine::new(
        watch.clone(),
        Ok(r),
        Sources::new(opener(1920, 1080, COUNT, sent.clone())),
    );
    let d = watch.list().remove(0);
    let hd = d.preferred.unwrap();
    let show = engine
        .start(
            &d,
            hd,
            Some("TEST (Timecode)".into()),
            &BoxScreenSettings::default(),
        )
        .unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    while arrived.lock().unwrap().len() < (COUNT as usize * 9 / 10) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(200));
    drop(show);
    let sent = sent.lock().unwrap();
    let arrived = arrived.lock().unwrap();
    // The first frames warm the GPU up (pipelines, uploads): left out.
    let mut ms: Vec<f64> = arrived
        .iter()
        .filter(|(tc, _)| **tc >= 10)
        .filter_map(|(tc, at)| Some(at.duration_since(*sent.get(tc)?).as_secs_f64() * 1e3))
        .collect();
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(!ms.is_empty(), "no frame reached the display");
    let pct = |p: f64| ms[((ms.len() - 1) as f64 * p).round() as usize];
    let shown = arrived.len();
    eprintln!(
        "latency, received → display sink, 1920×1080 at 60 Hz: {} of {COUNT} frames shown, \
         p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms{}",
        shown,
        pct(0.5),
        pct(0.95),
        ms[ms.len() - 1],
        if software { " (software GPU)" } else { "" }
    );
    if std::env::var("VESPER_LATENCY_STRICT").is_ok_and(|v| v == "1") {
        // Plan §3: at most 2 frames at 60 Hz added by the box, of which the vblank wait (up
        // to one frame) isn't in this figure: render and hand-over within one frame.
        assert!(
            pct(0.95) <= 16.7,
            "p95 {:.1} ms is over one frame",
            pct(0.95)
        );
        assert!(
            shown as i64 >= COUNT * 9 / 10,
            "frames dropped: {shown} of {COUNT}"
        );
    }
}

/// Sends nothing, ever (a source that is offline or misnamed).
struct Silent;

impl PictureSource for Silent {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        std::thread::sleep(timeout);
        None
    }
}

/// `TEST (Bars)` sends `count` grey pictures; any other source sends nothing.
fn bars_or_silent(count: i64) -> Opener {
    let bars = opener(640, 360, count, Arc::new(Mutex::new(HashMap::new())));
    Arc::new(move |s: &str| {
        if s == "TEST (Bars)" {
            bars(s)
        } else {
            Ok(Box::new(Silent) as Box<dyn PictureSource>)
        }
    })
}

fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

const HD720: DisplayMode = DisplayMode {
    width: 1280,
    height: 720,
    refresh_mhz: 60000,
};

#[test]
fn switching_to_a_silent_source_takes_the_old_picture_down() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(bars_or_silent(100_000)));
    let mut settings = BoxScreenSettings::default();
    // A long hold: the old picture must go at once anyway, not after it.
    settings.mosaic.fallback_after_seconds = 600;
    let mut show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    wait_for("the grey picture", || {
        let s = fake.shown("HDMI-A-1");
        s.frames >= 3 && s.last_centre[0] > 150
    });
    assert!(show.thumbnail(320).is_some());

    show.set_feed(Some("OFFLINE (Nothing)".into()));
    wait_for("black", || {
        let s = fake.shown("HDMI-A-1");
        s.last_size == (16, 9) && s.last_centre[..3] == [0, 0, 0]
    });
    assert_eq!(show.status().status, MosaicScreenStatus::Connecting);
    assert!(
        show.thumbnail(320).is_none(),
        "no thumbnail of the old source"
    );
}

#[test]
fn new_settings_while_black_after_the_hold_dont_bring_the_old_picture_back() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    // Five pictures, then the source goes quiet.
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(bars_or_silent(5)));
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.fallback_after_seconds = 0;
    let mut show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    wait_for("the grey picture", || {
        fake.shown("HDMI-A-1").last_centre[0] > 150
    });
    wait_for("black after the hold", || {
        let s = fake.shown("HDMI-A-1");
        s.last_size == (16, 9) && s.last_centre[..3] == [0, 0, 0]
    });
    let frames = fake.shown("HDMI-A-1").frames;

    settings.mosaic.fit = protocol::mosaic::MosaicFit::Stretch;
    settings.mosaic.overscan = 2.0;
    show.set_settings(&settings);
    std::thread::sleep(Duration::from_millis(600));
    let s = fake.shown("HDMI-A-1");
    assert_eq!(s.frames, frames, "nothing sent: the screen stays black");
    assert_eq!(s.last_size, (16, 9));
    assert!(show.thumbnail(320).is_none());
}

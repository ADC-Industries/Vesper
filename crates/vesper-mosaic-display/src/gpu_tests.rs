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
        present_at: None,
        present_site_us: None,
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

/// D6: a source that goes falls back to the site's logo (drawn on the box from its media
/// folder), a test pattern replaces the picture while it is up, and the identify label goes
/// over it.
#[test]
fn a_lost_source_falls_back_to_the_logo_and_patterns_go_up_and_down() {
    let Some(r) = renderer() else { return };
    let dir = std::env::temp_dir().join(format!("vesper-mosaic-gpu-logo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let media = crate::media_store::MediaStore::new(&dir);
    // A red 16:9 logo: it fills a 16:9 screen.
    media
        .put(
            protocol::mosaic_box::LOGO_MEDIA,
            &crate::media_store::tests::png(160, 90, [220, 0, 0]),
        )
        .unwrap();
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    // Five pictures, then the source goes quiet.
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(bars_or_silent(5)))
        .with_media(media.clone());
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.fallback_after_seconds = 0;
    let mut show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    wait_for("the grey picture", || {
        fake.shown("HDMI-A-1").last_centre[0] > 150
    });
    wait_for("the logo after the hold", || {
        let c = fake.shown("HDMI-A-1").last_centre;
        c[0] > 180 && c[1] < 40 && c[2] < 40
    });
    assert_eq!(fake.shown("HDMI-A-1").last_size, (1280, 720));
    let st = show.status();
    assert_eq!(st.status, MosaicScreenStatus::Fallback, "{st:?}");
    assert!(st.problem.is_some(), "says why");
    assert!(show.thumbnail(320).is_some(), "a thumbnail of the logo");

    // A test pattern instead (colour bars: the centre is the green bar), then down again.
    show.set_test_pattern(true, None);
    assert!(show.test_pattern_up());
    wait_for("the colour bars", || {
        let c = fake.shown("HDMI-A-1").last_centre;
        c[1] > 150 && c[0] < 60 && c[2] < 60
    });
    show.set_test_pattern(false, None);
    assert!(!show.test_pattern_up());
    wait_for("the logo again", || {
        let c = fake.shown("HDMI-A-1").last_centre;
        c[0] > 180 && c[1] < 40
    });

    // The identify label over it for a moment: a new frame, then the logo alone again.
    let before = fake.shown("HDMI-A-1").frames;
    show.identify(
        vec!["Screen 1".into(), "HDMI-A-1".into()],
        Instant::now() + Duration::from_millis(500),
    );
    wait_for("the label drawn", || fake.shown("HDMI-A-1").frames > before);
    let with_label = fake.shown("HDMI-A-1").frames;
    wait_for("the label gone", || {
        fake.shown("HDMI-A-1").frames > with_label
    });

    // The logo removed: black (the logo fallback without a logo).
    media.delete(protocol::mosaic_box::LOGO_MEDIA).unwrap();
    wait_for("black without a logo", || {
        let s = fake.shown("HDMI-A-1");
        s.last_size == (16, 9) && s.last_centre[..3] == [0, 0, 0]
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// A test pattern on a screen with no feed (idle) shows too, and its timer takes it down.
#[test]
fn a_timed_test_pattern_goes_down_by_itself() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(bars_or_silent(0)));
    let mut show = engine
        .start(&d, HD720, None, &BoxScreenSettings::default())
        .unwrap();
    show.set_test_pattern(true, Some(Instant::now() + Duration::from_millis(700)));
    wait_for("the colour bars", || {
        let c = fake.shown("HDMI-A-1").last_centre;
        c[1] > 150 && c[0] < 60
    });
    assert_eq!(show.status().status, MosaicScreenStatus::Idle);
    wait_for("black again", || {
        let s = fake.shown("HDMI-A-1");
        s.last_size == (16, 9) && s.last_centre[..3] == [0, 0, 0]
    });
    assert!(!show.test_pattern_up());
}

/// A picture dark on its left half and light on its right, sent every 20 ms.
struct Split;
impl PictureSource for Split {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        std::thread::sleep(timeout.min(Duration::from_millis(20)));
        let (w, h) = (640u32, 360u32);
        let mut p = picture(w, h, 0);
        for row in p.y.chunks_mut(w as usize) {
            for (x, v) in row.iter_mut().enumerate() {
                *v = if x < w as usize / 2 { 16 } else { 235 };
            }
        }
        Some(LiveEvent::Picture(Box::new(p)))
    }
}

/// D5: a 1×2 wall on one box: each screen shows its half of the picture, and the two
/// displays share a flip pair (the left the fill, the right the key); a screen put into the
/// wall later joins the pair (its display reopened).
#[test]
fn a_wall_on_one_box_shows_each_screens_half_and_pairs_their_flips() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let left = FakeDisplays::display("HDMI-A-1", "Left", true);
    let right = FakeDisplays::display("HDMI-A-2", "Right", true);
    fake.set(vec![left.clone(), right.clone()]);
    let split: Opener = Arc::new(|_s: &str| Ok(Box::new(Split) as Box<dyn PictureSource>));
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(split));
    let tile = |column| protocol::mosaic::MosaicTile {
        rows: 1,
        columns: 2,
        row: 0,
        column,
        bezel_mm: [0.0; 2],
        screen_mm: None,
        group: Some("wall:Front".into()),
    };
    let mut ls = BoxScreenSettings::default();
    ls.mosaic.tile = Some(tile(0));
    ls.mosaic.fit = protocol::mosaic::MosaicFit::Stretch;
    let _l = engine
        .start(&left, HD720, Some("TEST (Split)".into()), &ls)
        .unwrap();
    // The right screen starts as a whole screen, then joins the wall.
    let mut rs = BoxScreenSettings::default();
    rs.mosaic.fit = protocol::mosaic::MosaicFit::Stretch;
    let mut rshow = engine
        .start(&right, HD720, Some("TEST (Split)".into()), &rs)
        .unwrap();
    wait_for("the whole picture on the right screen", || {
        let s = fake.shown("HDMI-A-2");
        // Its centre is where the halves meet; either side is fine: just a picture.
        s.frames >= 2 && s.last_size == (1280, 720)
    });
    assert_eq!(fake.shown("HDMI-A-2").pair, None);
    rs.mosaic.tile = Some(tile(1));
    rshow.set_settings(&rs);
    wait_for("the left half, dark", || {
        let s = fake.shown("HDMI-A-1");
        s.frames >= 2 && s.last_size == (1280, 720) && s.last_centre[0] < 40
    });
    wait_for("the right half, light", || {
        let s = fake.shown("HDMI-A-2");
        s.pair.is_some() && s.last_centre[0] > 200
    });
    let pair = |key| {
        Some(Pairing {
            screen: "wall:Front".into(),
            part: "row 0 pair 0".into(),
            key,
        })
    };
    assert_eq!(fake.shown("HDMI-A-1").pair, pair(false));
    assert_eq!(fake.shown("HDMI-A-2").pair, pair(true));
    assert_eq!(
        fake.shown("HDMI-A-2").opened,
        2,
        "reopened to join the pair"
    );
}

/// Sends grey pictures at 30 a second while `on`, nothing while not (a source that goes and
/// comes back).
struct Switchable {
    on: Arc<std::sync::atomic::AtomicBool>,
    next: i64,
    connected: bool,
}

impl PictureSource for Switchable {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        if !self.connected {
            self.connected = true;
            return Some(LiveEvent::Connected("192.0.2.1:5960".into()));
        }
        std::thread::sleep(Duration::from_millis(33).min(timeout));
        if !self.on.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        self.next += 1;
        Some(LiveEvent::Picture(Box::new(picture(640, 360, self.next))))
    }
}

/// D9: a source that goes falls back to the screen's slideshow (its stills in turn, status
/// `fallback`), ahead of the logo, and the live picture comes back when pictures do.
#[test]
fn a_lost_source_plays_the_slideshow_and_comes_back_live() {
    let Some(r) = renderer() else { return };
    let dir = std::env::temp_dir().join(format!("vesper-mosaic-gpu-slides-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // A logo too: the slideshow comes first.
    let media = crate::media_store::MediaStore::new(&dir);
    media
        .put(
            protocol::mosaic_box::LOGO_MEDIA,
            &crate::media_store::tests::png(160, 90, [0, 220, 0]),
        )
        .unwrap();
    let slides = crate::slideshow::Slideshows::open(&dir);
    let red = crate::slideshow::tests::png(160, 90, [220, 0, 0]);
    let blue = crate::slideshow::tests::png(160, 90, [0, 0, 220]);
    let (sr, sb) = (
        crate::slideshow::sha256_hex(&red),
        crate::slideshow::sha256_hex(&blue),
    );
    slides.put_still(&sr, &red).unwrap();
    slides.put_still(&sb, &blue).unwrap();
    let slide = |sha: &str| protocol::mosaic_box::BoxSlide {
        sha256: sha.into(),
        duration_ms: 1000,
    };
    slides
        .set(
            "HDMI-A-1",
            &protocol::mosaic_box::BoxSlideshow {
                screen: 1,
                hash: "set".into(),
                items: vec![slide(&sr), slide(&sb)],
                no_mark: false,
            },
        )
        .unwrap();
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let o = on.clone();
    let opener: Opener = Arc::new(move |_s: &str| {
        Ok(Box::new(Switchable {
            on: o.clone(),
            next: 0,
            connected: false,
        }) as Box<dyn PictureSource>)
    });
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(opener))
        .with_media(media.clone())
        .with_slideshows(slides.clone());
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.fallback_after_seconds = 0;
    let show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    let centre = || fake.shown("HDMI-A-1").last_centre;
    let grey = |c: [u8; 4]| c[0] > 150 && c[1] > 150 && c[2] > 150;
    let is_red = |c: [u8; 4]| c[0] > 180 && c[1] < 40 && c[2] < 40;
    let is_blue = |c: [u8; 4]| c[2] > 180 && c[0] < 40 && c[1] < 40;
    wait_for("the live picture", || grey(centre()));
    assert_eq!(show.status().status, MosaicScreenStatus::Showing);

    // The source goes: after the hold, the first still, then the next (not the logo).
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_for("the first still", || is_red(centre()));
    assert_eq!(fake.shown("HDMI-A-1").last_size, (1280, 720));
    let st = show.status();
    assert_eq!(st.status, MosaicScreenStatus::Fallback, "{st:?}");
    assert!(slides.list(&[("HDMI-A-1".into(), 1)])[0].playing);
    assert!(show.thumbnail(320).is_some(), "a thumbnail of the still");
    wait_for("the second still", || is_blue(centre()));
    wait_for("the first again", || is_red(centre()));

    // Pictures again: live at once, the slideshow stopped.
    on.store(true, std::sync::atomic::Ordering::Relaxed);
    wait_for("live again", || grey(centre()));
    assert_eq!(show.status().status, MosaicScreenStatus::Showing);
    assert!(!slides.list(&[("HDMI-A-1".into(), 1)])[0].playing);

    // Gone again with the slideshow taken off: the logo (green).
    slides
        .set(
            "HDMI-A-1",
            &protocol::mosaic_box::BoxSlideshow {
                screen: 1,
                ..Default::default()
            },
        )
        .unwrap();
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_for("the logo without a slideshow", || {
        let c = centre();
        c[1] > 180 && c[0] < 40 && c[2] < 40
    });
    drop(show);
    let _ = std::fs::remove_dir_all(&dir);
}

/// O1: while a fallback slideshow's still is up, the "offline" mark is drawn in the corner of
/// the picture as the audience sees it (inside the overscan, turned with the screen); not when
/// the site's server switched it off, and never over the live picture. (The test renderer has
/// no fonts: the pill and its dot, without the words.)
#[test]
fn the_offline_mark_is_drawn_over_the_stills_unless_switched_off() {
    let Some(r) = renderer() else { return };
    let dir = std::env::temp_dir().join(format!("vesper-mosaic-gpu-mark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let slides = crate::slideshow::Slideshows::open(&dir);
    let red = crate::slideshow::tests::png(160, 90, [220, 0, 0]);
    let sr = crate::slideshow::sha256_hex(&red);
    slides.put_still(&sr, &red).unwrap();
    let set = |no_mark: bool| {
        slides
            .set(
                "HDMI-A-1",
                &protocol::mosaic_box::BoxSlideshow {
                    screen: 1,
                    hash: "set".into(),
                    items: vec![protocol::mosaic_box::BoxSlide {
                        sha256: sr.clone(),
                        duration_ms: 60_000,
                    }],
                    no_mark,
                },
            )
            .unwrap()
    };
    set(false);
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let o = on.clone();
    let opener: Opener = Arc::new(move |_s: &str| {
        Ok(Box::new(Switchable {
            on: o.clone(),
            next: 0,
            connected: false,
        }) as Box<dyn PictureSource>)
    });
    let engine =
        GpuEngine::new(fake.clone(), Ok(r), Sources::new(opener)).with_slideshows(slides.clone());
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.fallback_after_seconds = 0;
    settings.mosaic.overscan = 5.0;
    let mut show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    // The pixel at (x, y) of the last frame shown (straight RGBA).
    let px = |x: f64, y: f64| {
        let s = fake.shown("HDMI-A-1");
        let i = ((y as usize) * s.last_size.0 as usize + x as usize) * 4;
        [s.last_pixels[i], s.last_pixels[i + 1], s.last_pixels[i + 2]]
    };
    let is_red = |c: [u8; 3]| c[0] > 180 && c[1] < 40 && c[2] < 40;
    // The still under the dim pill: red, darkened.
    let dimmed = |c: [u8; 3]| (40..150).contains(&c[0]) && c[1] < 40 && c[2] < 40;
    let amber = |c: [u8; 3]| c[0] > 200 && (120..220).contains(&c[1]) && c[2] < 120;
    let grey = |c: [u8; 3]| c[0] > 150 && c[0] == c[1] && c[1] == c[2];
    let size = (1152.0, 648.0); // 1280×720 less 5 % each side
    let (x, y, pw, ph) = crate::offline_mark::upright_pill(size, crate::offline_mark::TEXT);
    let in_pill = (x + pw * 0.6, y + ph / 2.0);
    let dot = (x + ph * 0.45 + (ph * 0.26).round() / 2.0, y + ph / 2.0);
    let outside = (x - 4.0, y - 4.0);
    let corner = (size.0 - 2.0, size.1 - 2.0);
    wait_for("the live picture", || {
        fake.shown("HDMI-A-1").last_size == (1152, 648) && grey(px(in_pill.0, in_pill.1))
    });

    // The source goes: the still, with the mark in its bottom-right corner, inside the
    // overscan.
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_for("the still", || is_red(px(size.0 / 2.0, size.1 / 2.0)));
    wait_for("the mark", || dimmed(px(in_pill.0, in_pill.1)));
    let c = px(dot.0, dot.1);
    assert!(amber(c), "the dot: {c:?}");
    for (what, (a, b)) in [("above the pill", outside), ("the corner", corner)] {
        let c = px(a, b);
        assert!(is_red(c), "{what}: {c:?}");
    }

    // Turned 90° clockwise: the audience's bottom-right corner is the render's top-right.
    settings.mosaic.rotation = 90;
    show.set_settings(&settings);
    // (Its dot: the still may not cover that corner, the dot shows over black too.)
    let turned = crate::offline_mark::scene((1152, 648), 90, crate::offline_mark::TEXT, true);
    let centre = |b: model::Rect| (b.x + b.width / 2.0, b.y + b.height / 2.0);
    let (px_, py_) = centre(turned.slide.elements[0].bounds);
    assert!(px_ > size.0 / 2.0 && py_ < size.1 / 2.0, "the pill");
    let (cx, cy) = centre(turned.slide.elements[1].bounds);
    wait_for("the turned mark", || amber(px(cx, cy)));
    let c = px(dot.0, dot.1);
    assert!(!amber(c), "not where it was: {c:?}");

    // Switched off by the site's server: the still alone.
    settings.mosaic.rotation = 0;
    show.set_settings(&settings);
    wait_for("the mark back unturned", || {
        dimmed(px(in_pill.0, in_pill.1))
    });
    set(true);
    wait_for("the still without the mark", || {
        is_red(px(in_pill.0, in_pill.1)) && is_red(px(dot.0, dot.1))
    });

    // Switched on again, then the source is back: live, no mark.
    set(false);
    wait_for("the mark again", || dimmed(px(in_pill.0, in_pill.1)));
    on.store(true, std::sync::atomic::Ordering::Relaxed);
    wait_for("live without the mark", || {
        grey(px(in_pill.0, in_pill.1)) && grey(px(dot.0, dot.1))
    });
    drop(show);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A screen without a live picture says in its corner that the box's site doesn't answer; a live
/// picture stays clean, and so do a wall's screens but the corner one. (No fonts here: the pill
/// and its dot.)
#[test]
fn a_site_that_does_not_answer_is_said_on_screens_without_a_live_picture() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let on = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let o = on.clone();
    let opener: Opener = Arc::new(move |_s: &str| {
        Ok(Box::new(Switchable {
            on: o.clone(),
            next: 0,
            connected: false,
        }) as Box<dyn PictureSource>)
    });
    let site = crate::offline_mark::SiteWatch::default();
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(opener)).with_site(site.clone());
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.fallback_after_seconds = 0;
    settings.mosaic.fallback = protocol::mosaic::MosaicFallback::Black;
    let mut show = engine
        .start(&d, HD720, Some("TEST (Bars)".into()), &settings)
        .unwrap();
    let words = crate::offline_mark::searching("Example Church");
    let (x, y, _, ph) = crate::offline_mark::upright_pill((1280.0, 720.0), &words);
    let (dx, dy) = (x + ph * 0.45 + (ph * 0.26).round() / 2.0, y + ph / 2.0);
    let dot = || {
        let s = fake.shown("HDMI-A-1");
        if s.last_size != (1280, 720) {
            return false; // (Plain black is sent small.)
        }
        let i = ((dy as usize) * 1280 + dx as usize) * 4;
        let c = &s.last_pixels[i..i + 3];
        c[0] > 200 && (120..220).contains(&c[1]) && c[2] < 120
    };
    let live = || fake.shown("HDMI-A-1").last_centre[0] > 150;
    wait_for("the live picture", live);

    // The site goes, the picture still comes: nothing over it.
    let t0 = Instant::now();
    site.look(t0, Some("Example Church"), false);
    site.look(
        t0 + crate::offline_mark::SiteWatch::SAID_AFTER,
        Some("Example Church"),
        false,
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(live() && !dot());
    // The picture goes too: said on black.
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_for("the site is searched for", dot);
    // The site answers: plain black.
    site.look(Instant::now(), Some("Example Church"), true);
    wait_for("nothing said", || !dot());
    // One of a wall's screens, not its bottom right one: nothing said.
    settings.mosaic.tile = Some(protocol::mosaic::MosaicTile {
        rows: 1,
        columns: 2,
        row: 0,
        column: 0,
        bezel_mm: [0.0, 0.0],
        screen_mm: None,
        group: None,
    });
    show.set_settings(&settings);
    site.look(t0, Some("Example Church"), false);
    site.look(
        t0 + crate::offline_mark::SiteWatch::SAID_AFTER,
        Some("Example Church"),
        false,
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(!dot());
    settings.mosaic.tile.as_mut().unwrap().column = 1;
    show.set_settings(&settings);
    wait_for("the wall's corner says it", dot);
}

/// R11 B1-1: what a screen shows changes while its display is switched off (frames sent then
/// aren't shown): it is sent again when the display comes back on, not left on the old one.
#[test]
fn a_change_while_the_display_is_off_shows_when_it_comes_back_on() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let engine = GpuEngine::new(fake.clone(), Ok(r), Sources::new(bars_or_silent(0)));
    let mut show = engine
        .start(&d, HD720, None, &BoxScreenSettings::default())
        .unwrap();
    wait_for("black", || {
        let s = fake.shown("HDMI-A-1");
        s.frames >= 1 && s.last_size == (16, 9)
    });
    fake.set_power(&d, false).unwrap();
    show.set_test_pattern(true, None);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        fake.shown("HDMI-A-1").last_size,
        (16, 9),
        "nothing shows while off"
    );
    fake.set_power(&d, true).unwrap();
    wait_for("the colour bars once the display is on", || {
        let c = fake.shown("HDMI-A-1").last_centre;
        c[1] > 150 && c[0] < 60
    });
}

/// Sends a picture every 5 ms, each already due a second ago (a wall tile far behind).
struct LateSource;
impl PictureSource for LateSource {
    fn next(&mut self, timeout: Duration) -> Option<LiveEvent> {
        std::thread::sleep(timeout.min(Duration::from_millis(5)));
        let mut p = picture(64, 36, 0);
        p.present_at = Some(Instant::now() - Duration::from_secs(1));
        Some(LiveEvent::Picture(Box::new(p)))
    }
    fn sync(&self) -> Option<output::SyncStats> {
        Some(output::SyncStats {
            mode: "auto",
            group: "wall:Front".into(),
            ..Default::default()
        })
    }
}

/// R11 B1-3: a synced tile drops a late picture before rendering it (so one that fell behind
/// catches up instead of spending a render on every late picture): late pictures are counted
/// while the shared renderer is busy elsewhere.
#[test]
fn a_synced_tile_drops_late_pictures_without_rendering_them() {
    let Some(r) = renderer() else { return };
    let fake = Arc::new(FakeDisplays::default());
    let d = FakeDisplays::display("HDMI-A-1", "Lab", true);
    fake.set(vec![d.clone()]);
    let plain: Opener = Arc::new(|_s: &str| Ok(Box::new(Silent) as Box<dyn PictureSource>));
    let sources = Sources::with_sync(
        plain,
        Arc::new(|_s: &str, _g: &str| Ok(Box::new(LateSource) as Box<dyn PictureSource>)),
    );
    let engine = GpuEngine::new(fake.clone(), Ok(r.clone()), sources);
    let mut settings = BoxScreenSettings::default();
    settings.mosaic.tile = Some(protocol::mosaic::MosaicTile {
        rows: 1,
        columns: 2,
        row: 0,
        column: 0,
        bezel_mm: [0.0; 2],
        screen_mm: None,
        group: Some("wall:Front".into()),
    });
    // Every other screen of the box renders meanwhile (the renderer is taken).
    let busy = r.lock().unwrap_or_else(|p| p.into_inner());
    let show = engine
        .start(&d, HD720, Some("TEST (Late)".into()), &settings)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let late = loop {
        let late = show.status().sync.map_or(0, |s| s.late);
        if late >= 5 || Instant::now() >= until {
            break late;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    drop(busy);
    assert!(
        late >= 5,
        "late pictures dropped without the renderer: {late}"
    );
}

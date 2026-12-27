//! Experiment (lane P3, E3): what else may use the GPU beside the live screens.
//! - thumbnails without a pause: 320×180 slides over a 1080p picture, each a new slide (text
//!   laid out and drawn each time), one after the other, as a "drawer" would;
//! - a switcher picture: 1080p30, four 1080p camera pictures uploaded each frame, two mixed
//!   full screen, two as insets, a title over them, read back.
//!
//! `VESPER_DRAWER=<a second, 0 = no pause>` runs the thumbnails on a thread of the server's own process, with a
//! renderer of its own on the process's device. The example `gpu_load` runs either elsewhere.

use model::{
    CharStyle, Color, Element, FitMode, MediaDisplay, Paragraph, Rect, Size, Slide, TextBox,
};
use render::{
    ImageSource, LayerContent, LayerMix, LayerSource, MixInput, Renderer, RendererOptions,
    ScreenConfig, VideoFrameRef, VideoMatrix, VideoPlanes,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What a load did.
#[derive(Default)]
pub struct Count {
    /// Pictures made.
    pub made: AtomicU64,
    /// Pictures ready after their frame's time (the switcher).
    pub late: AtomicU64,
}

fn text(n: u64, r: Rect, size: f64) -> Slide {
    let tb = TextBox {
        paragraphs: Paragraph::from_lines(&format!(
            "Line {n} of a made-up song\nwith a second line {}\nand a third one",
            n * 7
        )),
        default_style: CharStyle {
            font_family: Some("DejaVu Sans".into()),
            size: Some(size),
            color: Some(Color::WHITE),
            ..CharStyle::default()
        },
        fit: FitMode::ShrinkToFit,
        ..TextBox::default()
    };
    Slide {
        elements: vec![Element::text(r, tb)],
        ..Slide::new()
    }
}

/// Thumbnails until `until` (`None`: for ever), at most `rate` a second (0: without a pause).
pub fn thumbnails(until: Option<Instant>, rate: f64, count: &Count) -> anyhow::Result<()> {
    let mut r = Renderer::new(RendererOptions::default())?;
    let bg = Arc::new(image::RgbaImage::from_fn(1920, 1080, |x, y| {
        image::Rgba([(x / 8) as u8, (y / 5) as u8, 128, 255])
    }));
    let start = Instant::now();
    while until.is_none_or(|u| Instant::now() < u) {
        if rate > 0.0 {
            let due =
                start + Duration::from_secs_f64(count.made.load(Ordering::Relaxed) as f64 / rate);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        let n = count.made.fetch_add(1, Ordering::Relaxed);
        let s = text(n, Rect::new(50.0, 50.0, 1800.0, 900.0), 110.0);
        let image = ImageSource::Rgba {
            key: 1,
            image: bg.clone(),
        };
        let layers = [
            LayerContent::media(image, MediaDisplay::default()),
            LayerContent::slide(&s, Size::HD),
        ];
        r.render_layers(ScreenConfig::opaque(320, 180), &layers)?;
    }
    Ok(())
}

/// The switcher's picture until `until`.
pub fn switcher(until: Option<Instant>, count: &Count) -> anyhow::Result<()> {
    const W: usize = 1920;
    const H: usize = 1080;
    let mut r = Renderer::new(RendererOptions::default())?;
    let mut target = r.create_screen(ScreenConfig::opaque(W as u32, H as u32));
    let ys: Vec<Vec<u8>> = (0..4)
        .map(|k| (0..W * H).map(|i| (i / 97 + k * 40) as u8).collect())
        .collect();
    let uv = vec![128u8; W * H / 2];
    let title = text(0, Rect::new(100.0, 850.0, 1700.0, 180.0), 60.0);
    let period = Duration::from_nanos(1_000_000_000 / 30);
    let mut due = Instant::now();
    let mut seq = 0u64;
    while until.is_none_or(|u| Instant::now() < u) {
        seq += 1;
        let cam = |k: usize| LayerSource::Video {
            frame: VideoFrameRef {
                stream: k as u64 + 1,
                seq,
                width: W as u32,
                height: H as u32,
                planes: VideoPlanes::Nv12,
                y: &ys[k],
                y_stride: W,
                uv: &uv,
                uv_stride: W,
                matrix: VideoMatrix::Bt709,
                full_range: false,
                rotation: 0,
            },
            display: MediaDisplay::default(),
        };
        let one = |k: usize, opacity: f32| LayerContent {
            layer: model::Layer::Slide,
            source: cam(k),
            opacity,
        };
        let layers = [
            LayerContent::mix(
                model::Layer::Media,
                LayerMix {
                    from: MixInput::Content(cam(0), 1.0),
                    to: MixInput::Content(cam(1), 1.0),
                    progress: (seq % 60) as f32 / 60.0,
                    store: 1,
                    kind: model::TransitionKind::Dissolve,
                },
            ),
            one(2, 0.5),
            one(3, 0.5),
            LayerContent::slide(&title, Size::HD),
        ];
        r.submit(&mut target, &layers)?;
        if let Some(f) = r.wait(&mut target)? {
            target.recycle(f);
        }
        count.made.fetch_add(1, Ordering::Relaxed);
        due += period;
        let now = Instant::now();
        if now > due {
            count.late.fetch_add(1, Ordering::Relaxed);
            due = now;
        } else {
            std::thread::sleep(due - now);
        }
    }
    Ok(())
}

/// The thumbnails on a thread of this process, when `VESPER_DRAWER` is set.
pub fn from_env() {
    let Ok(rate) = std::env::var("VESPER_DRAWER") else {
        return;
    };
    let rate = rate.parse().unwrap_or(0.0);
    static MADE: Count = Count {
        made: AtomicU64::new(0),
        late: AtomicU64::new(0),
    };
    std::thread::spawn(move || thumbnails(None, rate, &MADE));
    std::thread::spawn(|| {
        loop {
            let a = MADE.made.load(Ordering::Relaxed);
            std::thread::sleep(Duration::from_secs(10));
            let n = MADE.made.load(Ordering::Relaxed) - a;
            eprintln!("DRAWER {:.1} thumbnails/s", n as f64 / 10.0);
        }
    });
}

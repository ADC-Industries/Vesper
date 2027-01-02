//! The switcher engine as the video's picture source ([`TranseptSource`]).
//!
//! - **program:** the engine's program output, tapped in this process
//!   ([`Feed::Program`]).
//! - **preview:** the scene on preview, tapped as an input ([`Feed::Scene`]: the engine has no
//!   preview output in this process), tapped again whenever preview changes.
//! - **vertProgram / vertPreview:** the vertical version's output ([`Feed::Vertical`], the
//!   engine's `tap_mix`) and the vertical framing of the scene on its preview
//!   ([`Feed::VerticalScene`]), tapped again when the vertical version is made again.
//! - **inputs:** the engine's multiview JPEG (960 × 540: preview and program across the top,
//!   every camera and scene below), read [`MULTIVIEW_FPS`] times a second, decoded and handed
//!   on only when it is a new picture. Each read keeps the engine drawing it for 5 s, so it is
//!   drawn only while someone watches. Chosen over a tap per camera scaled into a strip: those
//!   would be full-size pictures (1080p with the GPU) at the program's rate, one per camera,
//!   scaled on the CPU here, many times the work of one 960 × 540 JPEG the engine draws
//!   anyway, and the multiview already has the labels, tally and the scenes. The cost: a
//!   picture at most 15 times a second, a JPEG generation older.
//!
//! Each subscription runs a follower thread that taps again when the engine starts again (a
//! new [`Transept::generation`], the pictures' `source_generation`) and, for preview, when
//! the scene on preview changes. While Transept is off a subscription is refused with the
//! reason (the hub asks again every second). When the pictures of a subscription made while
//! it ran stop, the follower says why ([`FrameSink::paused`], [`stopped_reason`]: "Transept
//! was turned off", "the engine is restarting", "the engine stopped: …", "nothing is on
//! preview"; the hub sends it as `streamError`) and the stream resumes with the engine's next
//! start (or the next scene on preview): its `stream` message and a keyframe.

use super::{FrameSink, FrameSource, VideoFrame};
use crate::transept::{Feed, FrameTap, Transept};
use idn_open_protocol::api::TappedFrame;
use idn_open_protocol::shq::{Fourcc, Plane};
use protocol::TranseptVideoStream as Stream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// How often the follower looks for an engine restart or a preview change.
const FOLLOW_EVERY: Duration = Duration::from_millis(100);

/// Multiview pictures read a second for the `inputs` stream.
pub const MULTIVIEW_FPS: u32 = 15;

/// Transept's engine as a [`FrameSource`].
pub struct TranseptSource {
    transept: Weak<Transept>,
}

impl TranseptSource {
    /// The source of `transept`'s pictures (kept weakly: the server owns the engine).
    pub fn new(transept: &Arc<Transept>) -> Self {
        TranseptSource {
            transept: Arc::downgrade(transept),
        }
    }
}

/// A subscription's follower: stopped and joined when dropped.
struct Follower {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl FrameSource for TranseptSource {
    fn subscribe(&self, stream: Stream, sink: FrameSink) -> Result<Box<dyn Send>, String> {
        let t = self
            .transept
            .upgrade()
            .ok_or_else(|| "the server is stopping".to_string())?;
        if t.generation() == 0 {
            let st = t.status();
            return Err(match st.problem {
                Some(p) if st.enabled => format!("Transept's engine doesn't run: {p}"),
                _ if st.enabled => "Transept's engine is starting".into(),
                _ => "Transept is off on this server".into(),
            });
        }
        if stream == Stream::Preview && t.preview_scene().is_none() {
            return Err("nothing is on preview".into());
        }
        if matches!(stream, Stream::VertProgram | Stream::VertPreview) && t.vertical_mix().is_none()
        {
            return Err(VERTICAL_OFF.into());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (s, weak) = (stop.clone(), self.transept.clone());
        let name = format!("transept-video-source-{}", stream.name());
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(move || match stream {
                Stream::Inputs => follow_multiview(&weak, &sink, &s),
                _ => follow_taps(&weak, stream, &sink, &s),
            })
            .map_err(|e| e.to_string())?;
        Ok(Box::new(Follower {
            stop,
            thread: Some(thread),
        }))
    }
}

/// Why the vertical streams have no pictures while the engine runs without the vertical
/// version.
const VERTICAL_OFF: &str = "the vertical version is off";

/// Why a stream's pictures stopped now that the engine doesn't run (said to its subscribers).
pub fn stopped_reason(t: &Transept) -> String {
    if t.stopping() {
        return "the server is stopping".into();
    }
    let st = t.status();
    match st.problem {
        _ if !st.enabled => "Transept was turned off".into(),
        Some(p) => format!("the engine stopped: {p}"),
        None => "the engine is restarting".into(),
    }
}

/// Tells the sink why its pictures stopped, once per reason ([`FrameSink::paused`]).
#[derive(Default)]
struct Pauses {
    told: Option<String>,
}

impl Pauses {
    /// `reason`: why there are no pictures now (`None`: there are).
    fn now(&mut self, sink: &FrameSink, reason: Option<String>) {
        if let Some(r) = &reason
            && self.told.as_ref() != Some(r)
        {
            sink.paused(r);
        }
        self.told = reason;
    }
}

/// Program or preview (the program's or the vertical version's): a tap, made again for a new
/// engine, a new scene on preview or the vertical version made again.
fn follow_taps(weak: &Weak<Transept>, stream: Stream, sink: &FrameSink, stop: &AtomicBool) {
    // The tap and what it was made for: (engine, preview scene, vertical mix).
    let mut tap: Option<(FrameTap, Option<String>, Option<u64>)> = None;
    let mut pauses = Pauses::default();
    let vertical = matches!(stream, Stream::VertProgram | Stream::VertPreview);
    let previewing = matches!(stream, Stream::Preview | Stream::VertPreview);
    while !stop.load(Ordering::SeqCst) {
        let Some(t) = weak.upgrade() else { break };
        let generation = t.generation();
        let mix = if vertical { t.vertical_mix() } else { None };
        let scene = match stream {
            Stream::Preview => t.preview_scene(),
            Stream::VertPreview => t.vertical_preview_scene(),
            _ => None,
        };
        let no_preview = previewing && scene.is_none();
        let current = tap
            .as_ref()
            .is_some_and(|(ft, s, m)| ft.generation == generation && *s == scene && *m == mix);
        if !current {
            tap = None;
            let feed = match (&stream, &scene) {
                (Stream::Program, _) => Some(Feed::Program),
                (Stream::VertProgram, _) => mix.map(|_| Feed::Vertical),
                (Stream::VertPreview, Some(id)) if mix.is_some() => {
                    Some(Feed::VerticalScene(id.clone()))
                }
                (Stream::Preview, Some(id)) => Some(Feed::Scene(id.clone())),
                _ => None,
            };
            if generation != 0
                && let Some(feed) = feed
            {
                let sink = sink.clone();
                match t.tap(feed, move |f| {
                    if let Some(v) = from_tap(f, generation) {
                        sink.frame(v);
                    }
                }) {
                    Ok(ft) => tap = Some((ft, scene, mix)),
                    Err(e) => tracing::debug!(
                        "Transept video: no {} tap yet: {}",
                        stream.name(),
                        e.message
                    ),
                }
            }
        }
        // (The tap is gone by now when there is a reason: no picture after it.)
        let reason = if generation == 0 {
            Some(stopped_reason(&t))
        } else if vertical && mix.is_none() {
            Some(VERTICAL_OFF.to_string())
        } else if stream == Stream::VertPreview && t.vertical_follows() {
            Some("the vertical version follows program: it has no preview of its own".to_string())
        } else if no_preview {
            Some("nothing is on preview".to_string())
        } else {
            None
        };
        pauses.now(sink, reason);
        drop(t);
        std::thread::sleep(FOLLOW_EVERY);
    }
}

/// A tapped picture as the video's ([`None`]: sound alone, or no samples here).
fn from_tap(f: &TappedFrame, generation: u64) -> Option<VideoFrame> {
    if f.width == 0 || f.planes.len() < 3 || f.planes[0].data.len() < f.width * f.height {
        return None;
    }
    Some(VideoFrame {
        width: f.width,
        height: f.height,
        layout: f.layout,
        planes: f.planes.made().clone(),
        frame_rate: f.frame_rate,
        time_us: (f.timestamp.max(0) / 10) as u64,
        source_generation: generation,
    })
}

/// `inputs`: the multiview JPEG, read at [`MULTIVIEW_FPS`], each new one decoded and handed on.
fn follow_multiview(weak: &Weak<Transept>, sink: &FrameSink, stop: &AtomicBool) {
    let every = Duration::from_secs(1) / MULTIVIEW_FPS;
    let mut last: Option<Arc<Vec<u8>>> = None;
    let mut next = Instant::now();
    let mut pauses = Pauses::default();
    while !stop.load(Ordering::SeqCst) {
        let Some(t) = weak.upgrade() else { break };
        let generation = t.generation();
        let jpeg = t.multiview_jpeg();
        pauses.now(sink, (generation == 0).then(|| stopped_reason(&t)));
        drop(t);
        if let Some(j) = jpeg
            && !last
                .as_ref()
                .is_some_and(|l| Arc::ptr_eq(l, &j) || **l == *j)
        {
            match image::load_from_memory(&j) {
                Ok(img) => sink.frame(from_rgb(&img.to_rgb8(), generation)),
                Err(e) => tracing::debug!("Transept video: a multiview JPEG: {e}"),
            }
            last = Some(j);
        }
        next += every;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            None => next = Instant::now(),
        }
    }
}

/// An RGB picture as Y'CbCr 4:2:0 (BT.709, limited range), at [`MULTIVIEW_FPS`].
pub fn from_rgb(img: &image::RgbImage, generation: u64) -> VideoFrame {
    // Even sizes, as encoders want: an odd last row or column is dropped.
    let (w, h) = ((img.width() as usize) & !1, (img.height() as usize) & !1);
    let (cw, ch) = (w / 2, h / 2);
    let mut y = vec![16u8; w * h];
    let mut cb = vec![128u8; cw * ch];
    let mut cr = vec![128u8; cw * ch];
    let px = |x: usize, yy: usize| {
        let p = img.get_pixel(x as u32, yy as u32).0;
        (p[0] as f32, p[1] as f32, p[2] as f32)
    };
    for row in 0..h {
        for col in 0..w {
            let (r, g, b) = px(col, row);
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            y[row * w + col] = (16.0 + luma * 219.0 / 255.0).round().clamp(16.0, 235.0) as u8;
        }
    }
    for row in 0..ch {
        for col in 0..cw {
            let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (pr, pg, pb) = px(col * 2 + dx, row * 2 + dy);
                r += pr / 4.0;
                g += pg / 4.0;
                b += pb / 4.0;
            }
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let u = (b - luma) / 1.8556;
            let v = (r - luma) / 1.5748;
            let chroma = |c: f32| (128.0 + c * 224.0 / 255.0).round().clamp(16.0, 240.0) as u8;
            cb[row * cw + col] = chroma(u);
            cr[row * cw + col] = chroma(v);
        }
    }
    let time_us = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let plane = |width, height, data| Plane {
        width,
        height,
        data,
    };
    VideoFrame {
        width: w,
        height: h,
        layout: Fourcc::Shq0,
        planes: Arc::new(vec![plane(w, h, y), plane(cw, ch, cb), plane(cw, ch, cr)]),
        frame_rate: (MULTIVIEW_FPS, 1),
        time_us,
        source_generation: generation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_converts_to_420_and_back() {
        let mut img = image::RgbImage::new(9, 5);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 4 {
                image::Rgb([255, 255, 255])
            } else {
                image::Rgb([0, 0, 255])
            };
        }
        let f = from_rgb(&img, 7);
        assert_eq!((f.width, f.height, f.layout), (8, 4, Fourcc::Shq0));
        assert_eq!((f.planes[1].width, f.planes[1].height), (4, 2));
        assert_eq!(f.source_generation, 7);
        assert_eq!(f.planes[0].data[0], 235, "white is Y 235");
        let back = super::super::frame_rgb(&f).unwrap();
        let w = back.get_pixel(0, 0).0;
        assert!(w.iter().all(|c| *c > 245), "{w:?}");
        let b = back.get_pixel(7, 3).0;
        assert!(b[2] > 230 && b[0] < 25 && b[1] < 25, "{b:?}");
    }
}

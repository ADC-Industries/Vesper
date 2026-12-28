//! The drawer: pictures nobody sees on a screen (thumbnails, the editor's pictures, export
//! frames, slideshow stills), drawn by a renderer and a thread of their own.
//!
//! The live screens' render thread draws nothing but the screens. The screens are to move to a
//! program of their own (`docs/DISPLAY-PROGRAM-DESIGN.md`); these pictures stay with the
//! documents.
//!
//! - **One device.** The drawer's [`Renderer`] is on the process's one GPU device (`render`
//!   crate docs) with small caches of its own, made as the server starts: the device is there
//!   before the switcher asks for it, and it is what lists the fonts ([`Shared::fonts`]).
//! - **Order.** Interactive requests before prefetches and exports, one job at a time. A job
//!   whose images are still decoding is parked and tried again after the next finished decode.
//! - **Live screens first.** Both threads share the GPU, which finishes what it is given in
//!   order. While a screen moves (a video, a transition), the drawer starts a job only between
//!   two live passes, when the time until the next one is enough for it, going by how long
//!   jobs of its size took lately ([`crate::gate::Gate`]). On a machine with no such gaps each job still
//!   gets its turn after 300 ms, right after a live pass, so thumbnails come slowly but
//!   come. While nothing moves it draws at full speed.
//! - It never waits *in* the GPU driver (a live thread could have to wait for it there): it
//!   looks for its picture every [`LOOK`].
//! - GPU errors of its jobs are its own ([`render::keep_own_errors`]).

use crate::{Shared, lock};
use render::{DecodePriority, RenderedFrame, Renderer, RendererOptions, ScreenTarget};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use vesper_display::drawing::{ThumbJob, files};

/// How often the drawer looks whether its picture is done.
const LOOK: Duration = Duration::from_micros(500);

/// A picture that takes this long never comes (the GPU hangs).
const LOST: Duration = Duration::from_secs(20);

/// Without a job for so long, the display need not say when it draws.
const IDLE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Queue {
    interactive: VecDeque<ThumbJob>,
    others: VecDeque<ThumbJob>,
    /// Waiting for image decodes.
    parked: Vec<ThumbJob>,
    /// A decode finished.
    images: bool,
    /// The thread runs.
    running: bool,
    stop: bool,
    /// The renderer's caches ([`Drawer::cache_sizes`]).
    caches: Vec<render::CacheSize>,
    decoder: Option<Arc<render::ImageDecoder>>,
}

#[derive(Default)]
struct Work {
    queue: Mutex<Queue>,
    more: Condvar,
}

/// The drawer (part of [`Shared`]).
#[derive(Default)]
pub struct Drawer {
    work: Arc<Work>,
}

impl Drawer {
    /// Queues a job (`false`: the drawer doesn't run).
    pub fn draw(&self, job: ThumbJob) -> bool {
        let mut q = lock(&self.work.queue);
        if !q.running || q.stop {
            return false;
        }
        if job.interactive {
            q.interactive.push_back(job);
        } else {
            q.others.push_back(job);
        }
        drop(q);
        self.work.more.notify_one();
        true
    }

    /// What its caches hold (empty before its first job).
    pub fn cache_sizes(&self) -> Vec<render::CacheSize> {
        lock(&self.work.queue).caches.clone()
    }

    /// Its image decoder (`None` while it doesn't run).
    pub fn decoder(&self) -> Option<Arc<render::ImageDecoder>> {
        lock(&self.work.queue).decoder.clone()
    }

    /// Its image decoder's counters (`None` before it runs).
    pub fn decode_stats(&self) -> Option<render::DecodeStats> {
        lock(&self.work.queue).decoder.as_ref().map(|d| d.stats())
    }

    /// Starts its thread and makes its renderer (blocking); `options` as the live renderer's.
    pub(crate) fn start(shared: Arc<Shared>, options: RendererOptions) -> anyhow::Result<Running> {
        let options = RendererOptions {
            slide_cache_entries: 1,
            media_cache_bytes: 0,
            decode_threads: 2,
            decode_cache_bytes: 64 << 20,
            readback_depth: 1,
            wait_for_images: false,
            ..options
        };
        let work = shared.drawer.work.clone();
        let mut running = Running(work.clone(), None);
        let (ready, made) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("drawer".into())
            .spawn(move || {
                render::keep_own_errors();
                let board = match make(&work, options) {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                lock(&work.queue).running = true;
                publish_fonts(&board.renderer, &shared);
                let _ = ready.send(Ok(()));
                run(&shared, &work, board);
            })?;
        match made.recv() {
            Ok(Ok(())) => {
                running.1 = Some(thread);
                Ok(running)
            }
            Ok(Err(e)) => Err(e.context("creating the drawer's renderer")),
            Err(_) => anyhow::bail!("the drawer died during start-up"),
        }
    }
}

/// The drawer's thread. Dropped, it is told to stop; jobs still waiting are answered with an
/// error.
pub(crate) struct Running(Arc<Work>, Option<std::thread::JoinHandle<()>>);

impl Running {
    fn halt(&self) {
        lock(&self.0.queue).stop = true;
        self.0.more.notify_all();
    }

    /// Stops it and waits for it.
    pub(crate) fn stop(mut self) {
        self.halt();
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.halt();
    }
}

impl Work {
    fn stopping(&self) -> bool {
        lock(&self.queue).stop
    }

    /// The next job, `None` when there is none for a while (shorter unless `fonts`: the
    /// library's are taken in); `Err`: stop.
    fn next(&self, fonts: bool) -> Result<Option<ThumbJob>, ()> {
        let mut q = lock(&self.queue);
        let until = Instant::now() + Duration::from_millis(if fonts { 500 } else { 20 });
        loop {
            if q.stop {
                return Err(());
            }
            if std::mem::take(&mut q.images) {
                // Back to the front of their queues, oldest first.
                for j in std::mem::take(&mut q.parked).into_iter().rev() {
                    if j.interactive {
                        q.interactive.push_front(j);
                    } else {
                        q.others.push_front(j);
                    }
                }
            }
            if let Some(j) = q.interactive.pop_front().or_else(|| q.others.pop_front()) {
                return Ok(Some(j));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            q = (self.more.wait_timeout(q, left))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// How long jobs take, by [`ThumbJob::class`].
#[derive(Default)]
struct Costs(HashMap<u32, f64>);

impl Costs {
    /// The time to have free for a job: what it took lately and some.
    fn need(&self, class: u32) -> Duration {
        // (Never seen: as the next smaller one, else a guess.)
        let ms = (0..=class).rev().find_map(|c| self.0.get(&c));
        Duration::from_secs_f64((ms.unwrap_or(&3.0) * 1.2 + 0.5) / 1000.0)
    }

    fn took(&mut self, class: u32, d: Duration) {
        let ms = d.as_secs_f64() * 1000.0;
        let c = self.0.entry(class).or_insert(ms);
        // (Up at once by half, down slowly: a job too many costs a live frame.)
        *c += (ms - *c) * if ms > *c { 0.5 } else { 0.1 };
    }
}

/// What came of a job.
enum Drawn {
    Done(anyhow::Result<RenderedFrame>),
    /// An image is still decoding.
    Decoding,
}

struct Board {
    renderer: Renderer,
    /// The target last drawn on, for the next job of its size.
    target: Option<ScreenTarget>,
    costs: Costs,
}

/// The font families as the server lists them ([`Shared::fonts`]).
fn publish_fonts(renderer: &Renderer, shared: &Shared) {
    *lock(&shared.fonts) = (
        renderer.font_families(),
        renderer.fallback_family().to_string(),
    );
    shared.fonts_generation.fetch_add(1, Ordering::Relaxed);
}

fn run(shared: &Shared, work: &Arc<Work>, mut d: Board) {
    let mut last = Instant::now();
    while let Ok(job) = work.next(d.renderer.fonts_current()) {
        if d.renderer.poll_fonts() {
            publish_fonts(&d.renderer, shared);
        }
        lock(&work.queue).caches = d.renderer.cache_sizes();
        let Some(job) = job else {
            if last.elapsed() > IDLE {
                shared.display.tell_passes(false);
            }
            continue;
        };
        if job.reply.is_closed() {
            continue;
        }
        match d.draw(shared, work, &job) {
            Drawn::Done(r) => {
                shared.report(crate::wire::Report::of(&mut d.renderer, Vec::new()));
                let _ = job.reply.send(r);
            }
            Drawn::Decoding => lock(&work.queue).parked.push(job),
        }
        last = Instant::now();
    }
    let mut q = lock(&work.queue);
    q.running = false;
    q.caches.clear();
    q.decoder = None;
    let q = &mut *q;
    for j in (q.interactive.drain(..))
        .chain(q.others.drain(..))
        .chain(q.parked.drain(..))
    {
        let _ = j
            .reply
            .send(Err(anyhow::anyhow!("the renderer is stopping")));
    }
}

fn make(work: &Arc<Work>, options: RendererOptions) -> anyhow::Result<Board> {
    let t = Instant::now();
    let renderer = Renderer::new(options)?;
    lock(&work.queue).decoder = Some(renderer.decoder().clone());
    let work = work.clone();
    renderer.decoder().set_notify(move || {
        lock(&work.queue).images = true;
        work.more.notify_one();
    });
    tracing::debug!(ms = t.elapsed().as_millis() as u64, "the drawer is ready");
    Ok(Board {
        renderer,
        target: None,
        costs: Costs::default(),
    })
}

impl Board {
    fn draw(&mut self, shared: &Shared, work: &Work, job: &ThumbJob) -> Drawn {
        let r = &mut self.renderer;
        // Pictures are kept under the fonts they were asked for with: never draw one with the
        // fonts from before.
        let limit = Instant::now() + LOST;
        while !r.fonts_current() && Instant::now() < limit && !work.stopping() {
            if r.poll_fonts() {
                publish_fonts(r, shared);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let data = shared.data();
        let files = files(&data);
        let layers = job.layers(&files);
        let size = (job.width, job.height);
        if r.request_images(&layers, size, DecodePriority::Thumbnail) > 0 {
            return Drawn::Decoding;
        }
        let class = job.class();
        shared.display.tell_passes(true);
        if !(shared.display.gate).wait(self.costs.need(class), || work.stopping()) {
            return Drawn::Done(Err(anyhow::anyhow!("the renderer is stopping")));
        }
        let config = job.config();
        let t = match &mut self.target {
            Some(t) if t.config() == config => t,
            t => t.insert(r.create_screen(config)),
        };
        let started = Instant::now();
        if let Err(e) = r.submit_offscreen(t, &layers) {
            return Drawn::Done(Err(e));
        }
        // An image that went out of the cache between the check and the picture: again.
        let whole = r.missing_images() == 0;
        let device = r.device_generation();
        let frame = loop {
            match r.poll(t) {
                Ok(Some(f)) => break Ok(f),
                Err(e) => break Err(e),
                Ok(None) => {}
            }
            let _ = r.recover();
            if r.device_generation() != device {
                break Err(anyhow::anyhow!("the GPU device was lost"));
            }
            if started.elapsed() > LOST {
                // (Its target may still be written to: not used again.)
                self.target = None;
                return Drawn::Done(Err(anyhow::anyhow!("the GPU doesn't answer")));
            }
            std::thread::sleep(LOOK);
        };
        self.costs.took(class, started.elapsed());
        match frame {
            Ok(_) if !whole => Drawn::Decoding,
            f => Drawn::Done(f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_time_needed_follows_the_jobs() {
        let mut c = Costs::default();
        assert_eq!(c.need(10), Duration::from_secs_f64(0.0041));
        c.took(10, 10 * MS);
        assert!(c.need(10) > 10 * MS && c.need(10) < 14 * MS);
        assert_eq!(c.need(12), c.need(10), "like the next smaller");
        for _ in 0..100 {
            c.took(10, 2 * MS);
        }
        assert!(c.need(10) < 4 * MS);
    }
}

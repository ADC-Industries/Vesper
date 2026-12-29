//! What the gateways of one Vesper screen are given: its pictures and the program sound, on a
//! frame grid of their own.
//!
//! - **From where.** The screen and the sound as the server lends them ([`Host::screen_pictures`],
//!   [`Host::program_sound`]); each says when it is shown or heard. They may stop at any time
//!   (the program that shows and plays them crashed): the files and streams go on.
//! - **Pictures.** One for every tick of the screen's frame rate, the newest one shown by then:
//!   the last one again where nothing changed or nothing comes. Transparency is over black; an
//!   odd width loses its last column. A screen's new rate goes on in the same file; with a new
//!   size the gateway itself begins the file's next part (`NAME-2.mp4`).
//! - **Sound.** Each block when it is heard; where there is none, silence to the sample; none
//!   from before a gateway's first picture.
//! - **Clock.** The machine's, counted from the instant all of the server's programs count from
//!   ([`Host::zero`]), [`HOLD`] behind it: what belongs together has come by then. Transept's
//!   engine has no part in it.

use super::Gateways;
use crate::host::{Host, ScreenPicture};
use idn_ffmpeg::gateway::Gateway;
use idn_open_protocol::api::TappedFrame;
use idn_open_protocol::shq::{Fourcc, Plane};
use model::ScreenId;
use protocol::{ApiError, ErrorCode};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};
use vesper_core::lock;
use vesper_core::sound::SoundBlock;

/// How far behind the clock pictures and sound are given on.
pub const HOLD: Duration = Duration::from_millis(100);
/// Timecodes are in 100 ns.
const SECOND: i64 = 10_000_000;
const RATE: i64 = media::AUDIO_RATE as i64;
/// A picture's own time may be so much after the tick it is for.
const SAME_TICK: i64 = 1000;
/// Sound this much off where the last block ended still follows it (the gateway evens it out);
/// more is a hole, or was there already.
const SLIP: i64 = SECOND / 200;
/// No sound for so long: silence.
const SILENT: i64 = SECOND / 20;
/// Pictures waiting to be given on, at most.
const WAITING: usize = 60;
/// A machine that stood still for longer goes on from now.
const BEHIND: Duration = Duration::from_secs(2);
const DISK_EVERY: Duration = Duration::from_secs(5);

/// A screen's feed: the gateways it feeds, and its threads.
pub struct Feed {
    sinks: Arc<Mutex<Vec<Sink>>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Feed {
    /// Takes `screen` from `host` from now on. `of`: whose disk checks it does.
    pub fn start(
        host: &Arc<dyn Host>,
        screen: ScreenId,
        of: Weak<Gateways>,
    ) -> Result<Feed, ApiError> {
        let sinks = Arc::new(Mutex::new(Vec::new()));
        let mut feed = Feed {
            sinks: sinks.clone(),
            stop: Arc::default(),
            threads: Vec::new(),
        };
        let pictures = Arc::new(Mutex::new(VecDeque::new()));
        let sound = Arc::new(Mutex::new(VecDeque::new()));
        let started = (|| {
            let (h, to) = (host.clone(), pictures.clone());
            feed.spawn("feed pictures", move |stop| {
                take_pictures(&*h, screen, &to, stop)
            })?;
            let (h, to) = (host.clone(), sound.clone());
            feed.spawn("feed sound", move |stop| take_sound(&*h, &to, stop))?;
            let zero = host.zero();
            feed.spawn("gateway feed", move |stop| {
                run(zero, &pictures, &sound, &sinks, &of, screen, stop);
            })
        })();
        match started {
            Ok(()) => Ok(feed),
            Err(e) => {
                feed.shutdown();
                Err(ApiError::new(
                    ErrorCode::Internal,
                    format!("cannot take the screen's pictures: {e}"),
                ))
            }
        }
    }

    fn spawn(
        &mut self,
        name: &str,
        f: impl FnOnce(&AtomicBool) + Send + 'static,
    ) -> std::io::Result<()> {
        let stop = self.stop.clone();
        let t = std::thread::Builder::new().name(name.into());
        self.threads.push(t.spawn(move || f(&stop))?);
        Ok(())
    }

    pub fn add(&self, gw: &Arc<Gateway>) {
        lock(&self.sinks).push(Sink {
            gw: gw.clone(),
            first: None,
        });
    }

    /// Nothing more goes to `gw`; whether it was the last one.
    pub fn remove(&self, gw: &Arc<Gateway>) -> bool {
        let mut sinks = lock(&self.sinks);
        sinks.retain(|s| !Arc::ptr_eq(&s.gw, gw));
        sinks.is_empty()
    }

    pub fn shutdown(self) {
        self.stop.store(true, Ordering::Release);
        let me = std::thread::current().id();
        for t in self.threads {
            // Never on a feed's own thread (it would join itself); it stops on its own.
            if t.thread().id() != me {
                let _ = t.join();
            }
        }
    }
}

/// A picture of the screen as the gateways take it.
struct Shown {
    at: i64,
    width: usize,
    height: usize,
    rate: (u32, u32),
    planes: Arc<Vec<Plane>>,
}

/// A block of sound, `at` when it is heard.
struct Heard {
    at: i64,
    left: Vec<f32>,
    right: Vec<f32>,
}

/// `at` as a timecode counted from `zero`.
fn timecode(zero: Instant, at: Instant) -> i64 {
    (at.saturating_duration_since(zero).as_nanos() / 100) as i64
}

/// How many samples `time` has, and how long `n` samples are.
fn samples(time: i64) -> usize {
    ((time.max(0) * RATE + SECOND / 2) / SECOND) as usize
}

fn length(n: usize) -> i64 {
    (n as i64 * SECOND + RATE / 2) / RATE
}

fn take_pictures(
    host: &dyn Host,
    screen: ScreenId,
    to: &Mutex<VecDeque<Shown>>,
    stop: &AtomicBool,
) {
    let zero = host.zero();
    let mut from = None;
    while !stop.load(Ordering::Acquire) {
        let Some(from) = &mut from else {
            from = host.screen_pictures(screen);
            if from.is_none() {
                std::thread::sleep(Duration::from_millis(50));
            }
            continue;
        };
        let Some(p) = from.next(Duration::from_millis(50)) else {
            continue;
        };
        if let Some(p) = shown(p, zero) {
            let mut to = lock(to);
            if to.len() >= WAITING {
                to.pop_front();
            }
            to.push_back(p);
        }
    }
}

fn take_sound(host: &dyn Host, to: &Mutex<VecDeque<Heard>>, stop: &AtomicBool) {
    let zero = host.zero();
    let mut from = None;
    let mut b = SoundBlock::default();
    while !stop.load(Ordering::Acquire) {
        let Some(from) = &mut from else {
            from = host.program_sound();
            if from.is_none() {
                std::thread::sleep(Duration::from_millis(50));
            }
            continue;
        };
        // (The show's sound has one rate, the gateways'.)
        if from.next(Duration::from_millis(50), &mut b) && i64::from(b.rate) == RATE {
            lock(to).push_back(Heard {
                at: timecode(zero, b.heard.unwrap_or_else(Instant::now)),
                left: std::mem::take(&mut b.left),
                right: std::mem::take(&mut b.right),
            });
        }
    }
}

/// `p` over black, its width even (`None`: nothing of it is left, or it isn't 4:2:2).
fn shown(p: ScreenPicture, zero: Instant) -> Option<Shown> {
    let (w, h) = (p.width & !1, p.height);
    let mut planes = p.planes;
    let alpha = (planes.len() == 4).then(|| planes.pop()).flatten();
    let sizes = [p.width, p.width.div_ceil(2), p.width.div_ceil(2)];
    let whole = |(p, w): (&Plane, usize)| p.width == w && p.height == h && p.data.len() == w * h;
    let good = planes.len() == 3
        && planes.iter().zip(sizes).all(whole)
        && alpha.iter().all(|a| whole((a, p.width)));
    if !good || w == 0 || h == 0 {
        return None;
    }
    if let Some(a) = alpha {
        over_black(&mut planes, &a);
    }
    if w != p.width {
        for (plane, w) in planes.iter_mut().zip([w, w / 2, w / 2]) {
            let rows = plane.data.chunks_exact(plane.width);
            plane.data = rows.flat_map(|r| &r[..w]).copied().collect();
            plane.width = w;
        }
    }
    let rate = p.rate;
    Some(Shown {
        at: timecode(zero, p.shown),
        width: w,
        height: h,
        rate: if rate.0 == 0 || rate.1 == 0 {
            (30, 1)
        } else {
            rate
        },
        planes: Arc::new(planes),
    })
}

/// Puts limited-range Y'CbCr 4:2:2 with straight `alpha` over black.
fn over_black(planes: &mut [Plane], alpha: &Plane) {
    // `v` of `zero` + something, that something × `a` / `full`.
    let part = |v: u8, zero: i32, a: i32, full: i32| {
        let d = (i32::from(v) - zero) * a;
        (zero + (d + d.signum() * full / 2) / full) as u8
    };
    let [y, cb, cr] = planes else { return };
    for (v, a) in y.data.iter_mut().zip(&alpha.data) {
        if *a != 255 {
            *v = part(*v, 16, i32::from(*a), 255);
        }
    }
    let rows = alpha.data.chunks_exact(alpha.width);
    let (cb, cr) = (
        cb.data.chunks_exact_mut(cb.width),
        cr.data.chunks_exact_mut(cr.width),
    );
    for ((a, cb), cr) in rows.zip(cb).zip(cr) {
        // (A sample of colour is for two of the picture.)
        for ((a, cb), cr) in a.chunks(2).zip(cb).zip(cr) {
            let a = i32::from(a[0]) + i32::from(*a.last().unwrap_or(&a[0]));
            if a != 510 {
                *cb = part(*cb, 128, a, 510);
                *cr = part(*cr, 128, a, 510);
            }
        }
    }
}

/// A gateway that is fed.
struct Sink {
    gw: Arc<Gateway>,
    /// Its first picture's time.
    first: Option<i64>,
}

/// What a tick gives.
enum Piece<'a> {
    Picture(&'a Shown, i64),
    Sound(&'a Heard),
}

impl Sink {
    fn give(&mut self, piece: &Piece, unix: i64) {
        match piece {
            Piece::Picture(p, at) => {
                self.first.get_or_insert(*at);
                self.gw.send(&TappedFrame::picture(
                    Fourcc::Shq2,
                    p.width,
                    p.height,
                    p.planes.clone(),
                    p.rate,
                    *at,
                    unix + at,
                ));
            }
            Piece::Sound(s) => {
                let Some((at, cut)) = self.first.and_then(|f| after(s, f)) else {
                    return;
                };
                self.gw.send(&TappedFrame::sound(
                    vec![s.left[cut..].to_vec(), s.right[cut..].to_vec()],
                    media::AUDIO_RATE,
                    (30, 1),
                    at,
                    unix + at,
                ));
            }
        }
    }
}

/// The part of `s` from `from` on: when it begins, and how many samples are before it (`None`:
/// all of them).
fn after(s: &Heard, from: i64) -> Option<(i64, usize)> {
    let cut = samples(from - s.at);
    (cut < s.left.len()).then(|| (s.at + length(cut), cut))
}

/// What has been given on so far.
#[derive(Default)]
struct Line {
    picture: Option<Shown>,
    /// Where the sound given ends.
    sound: Option<i64>,
    /// It ends in silence made here: what comes next is put to the sample.
    silent: bool,
}

impl Line {
    /// Gives what belongs to the tick at `now`: its picture, then the sound until then.
    fn tick(
        &mut self,
        now: i64,
        pictures: &mut VecDeque<Shown>,
        sound: &mut VecDeque<Heard>,
        mut give: impl FnMut(Piece),
    ) {
        while let Some(p) = pictures.pop_front_if(|p| p.at <= now + SAME_TICK) {
            self.picture = Some(p);
        }
        let Some(p) = &self.picture else {
            sound.retain(|s| s.at > now);
            return;
        };
        give(Piece::Picture(p, now));
        let mut end = *self.sound.get_or_insert(now);
        let silence = |from: i64, to: i64| {
            let n = samples(to - from);
            Heard {
                at: from,
                left: vec![0.0; n],
                right: vec![0.0; n],
            }
        };
        while let Some(mut s) = sound.pop_front_if(|s| s.at <= now) {
            let slip = if self.silent { 0 } else { SLIP };
            if samples(s.at - end - slip) > 0 {
                give(Piece::Sound(&silence(end, s.at)));
            } else if s.at < end - slip {
                // (Its time has its sound already: a source just opened again.)
                let Some((at, cut)) = after(&s, end) else {
                    continue;
                };
                s.at = at;
                s.left.drain(..cut);
                s.right.drain(..cut);
            }
            end = s.at + length(s.left.len());
            self.silent = false;
            give(Piece::Sound(&s));
        }
        if now - end > SILENT {
            let s = silence(end, now);
            end += length(s.left.len());
            self.silent = true;
            give(Piece::Sound(&s));
        }
        self.sound = Some(end);
    }
}

/// The time between two pictures, as the screens' own frame grid has it.
fn period((num, den): (u32, u32)) -> Duration {
    Duration::from_nanos((1_000_000_000 * u64::from(den) / u64::from(num)).max(1_000_000))
}

/// The first tick after `at` (both from the zero instant).
fn next_tick(at: Duration, period: Duration) -> Duration {
    let p = period.as_nanos();
    Duration::from_nanos(((at.as_nanos() / p + 1) * p) as u64)
}

fn run(
    zero: Instant,
    pictures: &Mutex<VecDeque<Shown>>,
    sound: &Mutex<VecDeque<Heard>>,
    sinks: &Mutex<Vec<Sink>>,
    of: &Weak<Gateways>,
    screen: ScreenId,
    stop: &AtomicBool,
) {
    // (Once: the machine's clock may be set meanwhile.)
    let unix = (UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos() / 100) as i64
        - timecode(zero, Instant::now());
    let mut line = Line::default();
    let mut every = period((30, 1));
    let behind = || zero.elapsed().saturating_sub(HOLD);
    let mut due = next_tick(behind(), every);
    let (mut checked, checking) = (Instant::now(), Arc::new(AtomicBool::new(false)));
    while !stop.load(Ordering::Acquire) {
        let left = due.saturating_sub(behind());
        if !left.is_zero() {
            std::thread::sleep(left.min(Duration::from_millis(50)));
            continue;
        }
        let now = (due.as_nanos() / 100) as i64;
        {
            let (mut pictures, mut sound) = (lock(pictures), lock(sound));
            let mut sinks = lock(sinks);
            line.tick(now, &mut pictures, &mut sound, |piece| {
                sinks.iter_mut().for_each(|s| s.give(&piece, unix));
            });
        }
        if let Some(p) = &line.picture {
            every = period(p.rate);
        }
        if behind() > due + BEHIND {
            due = behind();
        }
        due = next_tick(due, every);
        if checked.elapsed() >= DISK_EVERY && !checking.swap(true, Ordering::AcqRel) {
            checked = Instant::now();
            let (of, busy) = (of.clone(), checking.clone());
            // Off this thread: stopping the recording joins it, and the disk may stall.
            let spawned = std::thread::Builder::new()
                .name("rec disk check".into())
                .spawn(move || {
                    Gateways::check_disk(&of, screen);
                    busy.store(false, Ordering::Release);
                });
            if spawned.is_err() {
                checking.store(false, Ordering::Release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: i64 = SECOND / 25;

    fn picture(at: i64, y: u8) -> Shown {
        Shown {
            at,
            width: 2,
            height: 1,
            rate: (25, 1),
            planes: Arc::new(vec![plane(2, vec![y; 2])]),
        }
    }

    fn plane(width: usize, data: Vec<u8>) -> Plane {
        Plane {
            width,
            height: data.len() / width,
            data,
        }
    }

    /// 10 ms from `at` on, each sample its number since the zero.
    fn block(at: i64) -> Heard {
        let first = samples(at);
        let s: Vec<f32> = (first..first + 480).map(|n| n as f32).collect();
        Heard {
            at,
            left: s.clone(),
            right: s,
        }
    }

    /// The pictures (time, brightness) and the sound (every sample, from the first one's time
    /// on) of ticks `ticks`.
    #[derive(Default)]
    struct Out {
        pictures: Vec<(i64, u8)>,
        from: Option<i64>,
        sound: Vec<f32>,
    }

    fn ticks(
        line: &mut Line,
        of: std::ops::Range<i64>,
        mut pictures: VecDeque<Shown>,
        mut sound: VecDeque<Heard>,
        out: &mut Out,
    ) {
        for t in of {
            line.tick(t * TICK, &mut pictures, &mut sound, |p| match p {
                Piece::Picture(p, at) => out.pictures.push((at, p.planes[0].data[0])),
                Piece::Sound(s) => {
                    let from = *out.from.get_or_insert(s.at);
                    let end = from + length(out.sound.len());
                    // (Half a sample at most.)
                    assert!((s.at - end).abs() <= 105, "no hole: {} {end}", s.at);
                    out.sound.extend_from_slice(&s.left);
                }
            });
        }
    }

    #[test]
    fn a_display_that_goes_leaves_its_last_picture_and_silence_to_the_sample() {
        let mut line = Line::default();
        let mut out = Out::default();
        // Pictures from the third tick on, sound since long before; both end at 1 s. They come
        // back at 3 s, the sound in the middle of a block that would have been.
        let pictures = (3..25).map(|t| picture(t * TICK, t as u8));
        let sound = (0..100).map(|n| block(n * SECOND / 100));
        let back = 3 * SECOND + 12_345;
        let pictures = pictures.chain((75..100).map(|t| picture(t * TICK, t as u8)));
        let sound = sound.chain((0..100).map(|n| block(back + n * SECOND / 100)));
        ticks(
            &mut line,
            0..99,
            pictures.collect(),
            sound.collect(),
            &mut out,
        );
        // A picture at every tick from the first one on.
        let at: Vec<i64> = out.pictures.iter().map(|p| p.0).collect();
        assert_eq!(at, (3..99).map(|t| t * TICK).collect::<Vec<_>>());
        for (at, y) in &out.pictures {
            let t = at / TICK;
            assert_eq!(i64::from(*y), if (25..75).contains(&t) { 24 } else { t });
        }
        // Its sound begins with the first picture, and every sample is where it belongs.
        assert_eq!(out.from, Some(3 * TICK));
        let first = samples(3 * TICK);
        for (i, s) in out.sound.iter().enumerate() {
            let n = first + i;
            let there = n < 48_000 || n >= samples(back);
            let want = if there { n as f32 } else { 0.0 };
            assert!((s - want).abs() <= 1.0, "sample {n}: {s}");
        }
        // Up to the last tick: nothing is missing at the end either.
        assert!(out.sound.len() >= samples(98 * TICK) - first);
    }

    #[test]
    fn sound_that_comes_twice_is_taken_once() {
        let mut line = Line::default();
        let mut out = Out::default();
        let sound = (0..20).chain(10..40).map(|n| block(n * SECOND / 100 + 77));
        let pictures = [picture(0, 1)].into();
        ticks(&mut line, 0..9, pictures, sound.collect(), &mut out);
        let whole = |w: &[f32]| w[1] - w[0] == 1.0;
        assert!(out.sound.windows(2).all(whole));
    }

    #[test]
    fn a_gateway_that_comes_later_has_no_sound_from_before_its_first_picture() {
        let s = block(SECOND);
        assert_eq!(after(&s, SECOND - 5), Some((SECOND, 0)));
        assert_eq!(
            after(&s, SECOND + SECOND / 200),
            Some((SECOND + SECOND / 200, 240))
        );
        assert_eq!(after(&s, SECOND + SECOND / 100), None);
    }

    #[test]
    fn the_grid_is_the_screens_own() {
        let p = period((30_000, 1001));
        assert_eq!(p, Duration::from_nanos(33_366_666));
        let t = next_tick(Duration::from_secs(5), p);
        assert_eq!(t.as_nanos() % p.as_nanos(), 0);
        assert!(t > Duration::from_secs(5) && t <= Duration::from_secs(5) + p);
        assert_eq!(next_tick(t, p), t + p);
    }

    #[test]
    fn transparency_is_over_black_and_an_odd_width_loses_its_last_column() {
        let zero = Instant::now();
        let picture = |width, planes| ScreenPicture {
            shown: zero + Duration::from_secs(1),
            width,
            height: 1,
            rate: (0, 0),
            planes,
        };
        let of = |s: &Shown| s.planes.iter().map(|p| p.data.clone()).collect::<Vec<_>>();
        // White, half of it, a red with nothing of it, and one more column.
        let planes = vec![
            plane(5, vec![235, 235, 63, 63, 99]),
            plane(3, vec![128, 102, 7]),
            plane(3, vec![128, 240, 7]),
        ];
        let mut clear = planes.clone();
        clear.push(plane(5, vec![255, 128, 0, 0, 255]));
        let s = shown(picture(5, planes), zero).unwrap();
        assert_eq!((s.at, s.width, s.rate), (SECOND, 4, (30, 1)));
        assert_eq!(
            of(&s),
            [vec![235, 235, 63, 63], vec![128, 102], vec![128, 240]]
        );
        let s = shown(picture(5, clear), zero).unwrap();
        assert_eq!(
            of(&s),
            [vec![235, 126, 16, 16], vec![128, 128], vec![128, 128]]
        );
        assert!(shown(picture(1, vec![plane(1, vec![0]); 3]), zero).is_none());
    }
}

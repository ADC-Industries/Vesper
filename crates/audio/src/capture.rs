//! Live audio inputs: a capture device's sound, mixed into the bus.
//!
//! ```text
//!  capture device ──idn-audio Capture (its own thread)──► Feed ──► FeedSource (engine thread)
//!       (or a synthetic sine, `test-sine:<Hz>`)          (queue, meters)    (cushion, trim)
//! ```
//!
//! - [`Capturer`] keeps one device open on a thread of its own through `idn-audio`'s
//!   [`idn_audio::Capture`] (ALSA on Linux, PipeWire and PulseAudio through their ALSA
//!   devices, WASAPI on Windows): 48 kHz float, the device's period as it comes (128 frames by
//!   default, under 3 ms), its clock drift corrected by the library. A device that does not
//!   open, is unplugged or is taken by another program is [`CaptureState::Missing`] with
//!   why, and tried again every [`RETRY`] until it is back: nothing else stops.
//!   [`Capturer::close_detached`] closes one without waiting (a slow ALSA or WASAPI close
//!   must not hold up its owner); a device being closed so is not opened again, by any
//!   [`Capturer`], until that close has finished ([`CaptureState::Starting`] meanwhile).
//! - [`Feed`] is what the capture hands over: interleaved samples in a short queue (at most
//!   [`FEED_LIMIT`] while nobody plays them) and the peaks for the input's meter (before its
//!   level, what the device gives).
//! - [`FeedSource`] plays a feed on the bus. The engine mixes 10 ms at a time while the
//!   capture delivers small blocks, so it keeps a cushion of [`CUSHION`] frames on top of the
//!   block it mixes: it starts once the block and the cushion are queued, so the capture may
//!   come up to 15 ms late (its thread or the engine's held up on a busy machine) without a
//!   gap. What stays queued beyond [`TRIM_ABOVE`] for a whole [`TRIM_WINDOW`] (the least
//!   seen in that time) is dropped back to the cushion: an engine that mixes a few blocks at
//!   once to catch up after a hold-up drains its surplus itself and loses nothing. Out of
//!   sound (a device lost) it is silent and fills the cushion again. It never waits: it only
//!   `try_lock`s the queue, and plays what it already holds when the capture thread has it.
//!
//! **Latency**, from the microphone to the speaker: the device's period (about 3 ms), the
//! cushion and the block being mixed (25 ms), the bus's output buffer (on a sound card the
//! engine's 20 ms plus the device's own buffer and output delay, see [`crate::engine`]):
//! about 50 ms on a sound card, 30 ms into the bus on the null output (the server test
//! measures it). Fine for a pastor's microphone into a stream; not for in-room reinforcement,
//! which stays on the desk.

use crate::SAMPLE_RATE;
use crate::mixer::{BlockCtx, Source};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Frames a [`FeedSource`] keeps queued beyond the block it mixes (15 ms): how late the
/// capture may come without a gap.
pub const CUSHION: usize = SAMPLE_RATE as usize * 15 / 1000;
/// Frames beyond the block being mixed above which a [`FeedSource`] that held more all
/// through a [`TRIM_WINDOW`] drops back to [`CUSHION`] (35 ms).
pub const TRIM_ABOVE: usize = CUSHION + SAMPLE_RATE as usize / 50;
/// Frames mixed over which a [`FeedSource`] watches the least it held before trimming
/// (0.5 s).
pub const TRIM_WINDOW: usize = SAMPLE_RATE as usize / 2;
/// Frames a [`Feed`] keeps while nobody plays it (0.5 s).
pub const FEED_LIMIT: usize = SAMPLE_RATE as usize / 2;
/// How often a missing device is tried again.
pub const RETRY: Duration = Duration::from_secs(2);
/// Name prefix of a synthetic capture device for tests: `test-sine:<Hz>` plays a sine at
/// −6 dBFS on every channel, in real time; [`test_unplug`] unplugs it, [`test_slow_close`]
/// makes it slow to close. Like a hardware device it opens once at a time (a second open
/// while it is open fails as busy). Both rules are per name and process-wide: tests that run in
/// one binary each use names of their own.
pub const TEST_SINE: &str = "test-sine:";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- the feed ---------------------------------------------------------------------------------

/// What a capture hands to the bus (see the [module docs](self)).
pub struct Feed {
    channels: usize,
    queue: Mutex<VecDeque<f32>>,
    peaks: Mutex<Vec<f32>>,
}

impl Feed {
    /// An empty feed of `channels` channels.
    pub fn new(channels: usize) -> Arc<Feed> {
        let channels = channels.clamp(1, crate::MAX_CHANNELS);
        Arc::new(Feed {
            channels,
            queue: Mutex::new(VecDeque::with_capacity(FEED_LIMIT * channels)),
            peaks: Mutex::new(vec![0.0; channels]),
        })
    }

    /// Channels.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Adds a block of planar channels (missing channels are silent, extra ones dropped).
    pub fn push_planar<C: AsRef<[f32]>>(&self, block: &[C]) {
        let frames = block.iter().map(|c| c.as_ref().len()).min().unwrap_or(0);
        if frames == 0 {
            return;
        }
        let ch = self.channels;
        {
            let mut p = lock(&self.peaks);
            for (c, peak) in p.iter_mut().enumerate() {
                if let Some(x) = block.get(c) {
                    let m = x.as_ref()[..frames]
                        .iter()
                        .fold(0f32, |m, v| m.max(v.abs()));
                    *peak = peak.max(m);
                }
            }
        }
        let mut q = lock(&self.queue);
        for f in 0..frames {
            for c in 0..ch {
                q.push_back(block.get(c).map_or(0.0, |x| x.as_ref()[f]));
            }
        }
        let limit = FEED_LIMIT * ch;
        if q.len() > limit {
            let over = q.len() - limit;
            q.drain(..over);
        }
    }

    /// Peak level of each channel since the last call, dBFS rounded (see
    /// [`crate::dsp::meter_db`]); the peaks start over.
    pub fn take_levels(&self) -> Vec<f64> {
        let mut p = lock(&self.peaks);
        let out = p.iter().map(|v| crate::dsp::meter_db(*v)).collect();
        p.iter_mut().for_each(|v| *v = 0.0);
        out
    }

    /// Moves everything queued into `out` without waiting (`false`: the capture thread holds
    /// the queue now).
    fn drain_into(&self, out: &mut VecDeque<f32>) -> bool {
        match self.queue.try_lock() {
            Ok(mut q) => {
                out.extend(q.drain(..));
                true
            }
            Err(std::sync::TryLockError::Poisoned(e)) => {
                out.extend(e.into_inner().drain(..));
                true
            }
            Err(std::sync::TryLockError::WouldBlock) => false,
        }
    }
}

/// Plays a [`Feed`] on the bus (see the [module docs](self)). Never ends by itself: the owner
/// removes it.
pub struct FeedSource {
    feed: Arc<Feed>,
    held: VecDeque<f32>,
    primed: bool,
    underruns: u64,
    /// The least held (frames, beyond the block mixed) in this trim window, and frames mixed
    /// in it.
    low: usize,
    mixed: usize,
}

impl FeedSource {
    /// A source of `feed`, silent until its cushion is filled.
    pub fn new(feed: Arc<Feed>) -> FeedSource {
        FeedSource {
            held: VecDeque::with_capacity(TRIM_ABOVE * 2 * feed.channels()),
            feed,
            primed: false,
            underruns: 0,
            low: usize::MAX,
            mixed: 0,
        }
    }

    /// Times it ran out of sound while playing.
    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    fn keep_last(&mut self, frames: usize) {
        let keep = frames * self.feed.channels;
        if self.held.len() > keep {
            let over = self.held.len() - keep;
            self.held.drain(..over);
        }
    }
}

impl Source for FeedSource {
    fn channels(&self) -> usize {
        self.feed.channels
    }

    fn render(&mut self, out: &mut [f32], ctx: &BlockCtx) -> bool {
        let ch = self.feed.channels;
        self.feed.drain_into(&mut self.held);
        let have = self.held.len() / ch;
        if !self.primed {
            if have < CUSHION + ctx.frames {
                return true;
            }
            self.primed = true;
            self.keep_last(CUSHION + ctx.frames);
            self.low = usize::MAX;
            self.mixed = 0;
        } else {
            // Trimmed only when it held too much all through the window: a burst (the
            // engine catching up, the capture's late blocks arriving at once) is no surplus.
            self.low = self.low.min(have.saturating_sub(ctx.frames));
            self.mixed += ctx.frames;
            if self.mixed >= TRIM_WINDOW {
                if self.low > TRIM_ABOVE {
                    let keep = have - (self.low - CUSHION);
                    self.keep_last(keep);
                }
                self.low = usize::MAX;
                self.mixed = 0;
            }
        }
        let have = self.held.len() / ch;
        let n = have.min(ctx.frames);
        for (o, v) in out[..n * ch].iter_mut().zip(self.held.drain(..n * ch)) {
            *o = v;
        }
        if n < ctx.frames {
            self.underruns += 1;
            self.primed = false;
        }
        true
    }
}

// ---- the device ---------------------------------------------------------------------------------

/// A capture device's state ([`Capturer::state`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureState {
    /// Opening.
    Starting,
    /// Capturing.
    Running,
    /// Capturing, with recent errors: why.
    Failing(String),
    /// Not there, unplugged or held by another program (tried again every [`RETRY`]): why.
    Missing(String),
}

/// A capture device the machine has ([`input_devices`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDevice {
    /// The name to open (on ALSA the hardware device, `hw:CARD=USB,DEV=0`; `default`).
    pub name: String,
    /// Its name for people.
    pub description: String,
    /// Channels it opens with by default (when known).
    pub channels: Option<u32>,
    /// The system's default capture device.
    pub default: bool,
    /// Held by another program now.
    pub busy: bool,
}

/// The capture devices: `default` (the system's), then every device with inputs `idn-audio`
/// lists (on ALSA the hardware devices by card ID and the sound servers' devices, as for
/// playback), without opening any. An error listing them is logged and answers `default` only.
pub fn input_devices() -> Vec<InputDevice> {
    let mut out = vec![InputDevice {
        name: "default".into(),
        description: "System default".into(),
        channels: None,
        default: false,
        busy: false,
    }];
    match idn_audio::devices_known() {
        Ok(devs) => out.extend(
            devs.into_iter()
                .filter(|d| (d.input.is_some() || d.busy) && crate::device::offered(&d.id))
                .map(|d| InputDevice {
                    channels: d
                        .input
                        .as_ref()
                        .map(|i| i.channels as u32)
                        .filter(|c| *c > 0),
                    default: d.default_input,
                    busy: d.busy,
                    name: d.id,
                    description: d.name,
                }),
        ),
        Err(e) => log::warn!("audio: listing capture devices: {e}"),
    }
    out
}

/// Synthetic devices unplugged by [`test_unplug`].
static UNPLUGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Tests: unplugs (or plugs back) the synthetic device `name` (`test-sine:<Hz>`).
pub fn test_unplug(name: &str, unplugged: bool) {
    let mut u = lock(&UNPLUGGED);
    u.retain(|n| n != name);
    if unplugged {
        u.push(name.to_string());
    }
}

fn unplugged(name: &str) -> bool {
    lock(&UNPLUGGED).iter().any(|n| n == name)
}

/// Synthetic devices slow to close ([`test_slow_close`]), and how slow.
static SLOW_CLOSE: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());
/// Synthetic devices open now (each opens once at a time, as hardware does).
static SINES_OPEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Tests: the synthetic device `name` takes `d` to close (`None`: closes at once).
pub fn test_slow_close(name: &str, d: Option<Duration>) {
    let mut s = lock(&SLOW_CLOSE);
    s.retain(|(n, _)| n != name);
    if let Some(d) = d {
        s.push((name.to_string(), d));
    }
}

fn slow_close(name: &str) -> Option<Duration> {
    lock(&SLOW_CLOSE)
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, d)| *d)
}

/// Devices being closed by [`Capturer::close_detached`]: how many closes of each are under
/// way (by [`device_key`]); notified as each finishes.
static CLOSING: (Mutex<Vec<(String, usize)>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

/// The name a device is known by while it closes (`""` is `default`).
fn device_key(name: &str) -> &str {
    if name.is_empty() { "default" } else { name }
}

fn closing_add(name: &str, by: isize) {
    let key = device_key(name);
    let mut c = lock(&CLOSING.0);
    match c.iter_mut().find(|(n, _)| n == key) {
        Some((_, k)) => *k = k.saturating_add_signed(by),
        None if by > 0 => c.push((key.to_string(), by as usize)),
        None => {}
    }
    c.retain(|(_, k)| *k > 0);
    drop(c);
    CLOSING.1.notify_all();
}

/// Waits until no close of `name` is under way; `false` when stopped meanwhile.
fn wait_closed(name: &str, stop: &AtomicBool) -> bool {
    let key = device_key(name);
    let mut c = lock(&CLOSING.0);
    while c.iter().any(|(n, _)| n == key) {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        c = CLOSING
            .1
            .wait_timeout(c, Duration::from_millis(20))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    !stop.load(Ordering::Acquire)
}

/// Why a device did not open, for people.
fn open_error(e: &std::io::Error) -> String {
    let t = crate::device::first_line(&e.to_string()).to_string();
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("{t} (no such device: unplugged?)"),
        std::io::ErrorKind::ResourceBusy => {
            format!("{t} (the device is in use by another program)")
        }
        std::io::ErrorKind::PermissionDenied => {
            format!("{t} (permission denied: the server user must be in the `audio` group)")
        }
        _ => t,
    }
}

/// What runs while a device is open.
enum Open {
    Device(idn_audio::Capture),
    Sine(JoinHandle<()>, Arc<AtomicBool>),
}

/// One capture device kept open on a thread of its own (see the [module docs](self)); dropping
/// it closes the device.
pub struct Capturer {
    device: String,
    state: Arc<Mutex<CaptureState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capturer {
    /// Opens `device` (`""` / `default`: the system's) for `channels` channels into `feed`
    /// (which has as many), and keeps it open: reopened every [`RETRY`] while it is missing.
    pub fn start(device: &str, feed: Arc<Feed>) -> Capturer {
        let state = Arc::new(Mutex::new(CaptureState::Starting));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp, name) = (state.clone(), stop.clone(), device.to_string());
        let thread = std::thread::Builder::new()
            .name("audio in".into())
            .spawn(move || run(&name, &feed, &st, &sp))
            .map_err(|e| {
                *lock(&state) = CaptureState::Missing(format!("no thread: {e}"));
            })
            .ok();
        Capturer {
            device: device.to_string(),
            state,
            stop,
            thread,
        }
    }

    /// The device's state now.
    pub fn state(&self) -> CaptureState {
        lock(&self.state).clone()
    }

    /// Closes the device on a thread of its own and returns at once. Until that close has
    /// finished, no [`Capturer`] opens the same device (one started meanwhile waits,
    /// [`CaptureState::Starting`]).
    pub fn close_detached(self) {
        let key = self.device.clone();
        let device = key.clone();
        self.stop.store(true, Ordering::Release);
        closing_add(&key, 1);
        let closer = std::thread::Builder::new()
            .name("audio in close".into())
            .spawn(move || {
                drop(self);
                closing_add(&device, -1);
            });
        if let Err(e) = closer {
            // No thread to close it on: the failed spawn dropped the capturer, which closed
            // the device here.
            log::warn!("audio input: no thread to close a device on: {e}");
            closing_add(&key, -1);
        }
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Sleeps `d` in short steps; `false` when stopped meanwhile.
fn nap(d: Duration, stop: &AtomicBool) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Acquire) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20).min(end - Instant::now()));
    }
    !stop.load(Ordering::Acquire)
}

fn open(name: &str, feed: &Arc<Feed>) -> std::io::Result<Open> {
    if let Some(hz) = name.strip_prefix(TEST_SINE) {
        if unplugged(name) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{name}: unplugged"),
            ));
        }
        let hz: f64 = hz.parse().unwrap_or(1000.0);
        let stop = Arc::new(AtomicBool::new(false));
        let (f, s, n) = (feed.clone(), stop.clone(), name.to_string());
        {
            let mut open = lock(&SINES_OPEN);
            if open.iter().any(|n| n == name) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ResourceBusy,
                    format!("{name}: already open"),
                ));
            }
            open.push(name.to_string());
        }
        let t = std::thread::Builder::new()
            .name("test sine".into())
            .spawn(move || sine(&n, hz, &f, &s))
            .inspect_err(|_| lock(&SINES_OPEN).retain(|n| n != name))?;
        return Ok(Open::Sine(t, stop));
    }
    let f = feed.clone();
    let cfg = idn_audio::CaptureConfig {
        device: (!name.is_empty() && name != "default").then(|| name.to_string()),
        channels: Some(feed.channels() as u16),
        sample_rate: SAMPLE_RATE,
        ..idn_audio::CaptureConfig::default()
    };
    idn_audio::Capture::start(&cfg, move |block, _tc, _age| f.push_planar(&block.channels))
        .map(Open::Device)
}

/// The synthetic device: 5 ms blocks of a sine in real time, until stopped or unplugged.
fn sine(name: &str, hz: f64, feed: &Feed, stop: &AtomicBool) {
    let block = SAMPLE_RATE as usize / 200;
    let w = 2.0 * std::f64::consts::PI * hz / SAMPLE_RATE as f64;
    let start = Instant::now();
    let mut done = 0usize;
    while !stop.load(Ordering::Acquire) && !unplugged(name) {
        let x: Vec<f32> = (done..done + block)
            .map(|k| ((w * k as f64).sin() * 0.5) as f32)
            .collect();
        feed.push_planar(&vec![x; feed.channels()]);
        done += block;
        let due = start + Duration::from_secs_f64(done as f64 / SAMPLE_RATE as f64);
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        }
    }
}

/// The capture thread: open, watch, reopen.
fn run(name: &str, feed: &Arc<Feed>, state: &Mutex<CaptureState>, stop: &AtomicBool) {
    let mut said: Option<String> = None;
    while !stop.load(Ordering::Acquire) {
        // A close of the same device still under way finishes first.
        if !wait_closed(name, stop) {
            return;
        }
        let open = match open(name, feed) {
            Ok(o) => o,
            Err(e) => {
                let why = open_error(&e);
                if said.as_deref() != Some(&why) {
                    log::warn!("audio input {name:?}: {why}");
                    said = Some(why.clone());
                }
                *lock(state) = CaptureState::Missing(why);
                if !nap(RETRY, stop) {
                    return;
                }
                continue;
            }
        };
        if said.take().is_some() {
            log::info!("audio input {name:?}: open again");
        }
        *lock(state) = CaptureState::Running;
        let lost = loop {
            let now = match &open {
                Open::Device(c) => {
                    let s = c.status();
                    match s.state {
                        idn_audio::DeviceState::Running => CaptureState::Running,
                        idn_audio::DeviceState::Failing => CaptureState::Failing(s.text),
                        idn_audio::DeviceState::Lost => break Some(s.text),
                    }
                }
                Open::Sine(t, _) if t.is_finished() => break Some("unplugged".to_string()),
                Open::Sine(..) => CaptureState::Running,
            };
            *lock(state) = now;
            if !nap(Duration::from_millis(100), stop) {
                break None;
            }
        };
        match open {
            Open::Device(c) => drop(c),
            Open::Sine(t, s) => {
                s.store(true, Ordering::Release);
                let _ = t.join();
                if let Some(d) = slow_close(name) {
                    std::thread::sleep(d);
                }
                lock(&SINES_OPEN).retain(|n| n != name);
            }
        }
        let Some(why) = lost else {
            return;
        };
        log::warn!("audio input {name:?} lost: {why}");
        said = Some(why.clone());
        *lock(state) = CaptureState::Missing(why);
        if !nap(RETRY, stop) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(frames: usize) -> BlockCtx {
        BlockCtx {
            sample: 0,
            heard_at: Instant::now(),
            frames,
        }
    }

    fn ramp(from: usize, n: usize) -> Vec<Vec<f32>> {
        let x: Vec<f32> = (from..from + n).map(|i| i as f32).collect();
        vec![x.clone(), x]
    }

    /// The source waits for the block it mixes and its cushion, then plays the samples in
    /// order from the cushion's start; out of sound it is silent and fills the cushion again.
    #[test]
    fn a_feed_plays_after_its_cushion_in_order() {
        let feed = Feed::new(2);
        let mut src = FeedSource::new(feed.clone());
        let mut out = vec![0.0; 480 * 2];
        feed.push_planar(&ramp(0, 1000));
        src.render(&mut out, &ctx(480));
        assert!(out.iter().all(|v| *v == 0.0), "silent before the cushion");
        feed.push_planar(&ramp(1000, 400));
        out.fill(0.0);
        src.render(&mut out, &ctx(480));
        // 1400 queued: the last CUSHION + 480 (1200) are kept, from sample 200.
        assert_eq!(out[0], 200.0);
        assert_eq!(out[1], 200.0);
        assert_eq!(out[2 * 479], 679.0);
        out.fill(0.0);
        src.render(&mut out, &ctx(480));
        assert_eq!(out[0], 680.0);
        out.fill(0.0);
        src.render(&mut out, &ctx(480));
        assert_eq!(out[0], 1160.0);
        assert_eq!(out[2 * 239], 1399.0);
        assert_eq!(out[2 * 240], 0.0, "silent once out of sound");
        assert_eq!(src.underruns(), 1);
    }

    /// Sound that stays piled up beyond TRIM_ABOVE for a whole window is dropped back to the
    /// cushion (low latency stays low); a feed nobody plays keeps half a second at most.
    #[test]
    fn a_feed_stays_short() {
        let feed = Feed::new(1);
        feed.push_planar(&[vec![0.5; SAMPLE_RATE as usize]]);
        assert_eq!(lock(&feed.queue).len(), FEED_LIMIT);
        let mut src = FeedSource::new(feed.clone());
        let mut out = vec![0.0; 480];
        src.render(&mut out, &ctx(480));
        assert_eq!(src.held.len(), CUSHION);
        // 50 ms too much, kept all through the window: dropped at its end.
        feed.push_planar(&[vec![0.5; 2400]]);
        for i in 0..TRIM_WINDOW / 480 {
            feed.push_planar(&[vec![0.5; 480]]);
            src.render(&mut out, &ctx(480));
            if i + 2 < TRIM_WINDOW / 480 {
                assert_eq!(src.held.len(), CUSHION + 2400, "render {i}");
            }
        }
        assert_eq!(src.held.len(), CUSHION);
        assert_eq!(src.underruns(), 0);
    }

    /// A busy machine: the capture comes 12 ms late (then delivers what it owes at once), and
    /// the engine is held up 30 ms (then mixes four blocks at once to catch up). Neither
    /// leaves a gap or drops a sample: the 15 ms cushion is on top of the block mixed, and a
    /// burst is not trimmed.
    #[test]
    fn late_capture_and_an_engine_catching_up_leave_no_gap() {
        let feed = Feed::new(1);
        let mut src = FeedSource::new(feed.clone());
        let mut out = vec![0.0; 480];
        let mut heard: Vec<f32> = Vec::new();
        let (mut pushed, mut next_push, mut next_mix) = (0usize, 0u64, 0u64);
        for t in 0..2000u64 {
            // The engine first (the worst case), every 10 ms; held up from 1000 to 1030 ms.
            if !(1000..1030).contains(&t) {
                while next_mix <= t {
                    out.fill(0.0);
                    src.render(&mut out, &ctx(480));
                    heard.extend_from_slice(&out);
                    next_mix += 10;
                }
            }
            // The capture: 5 ms blocks of a ramp (from 1, so silence shows); held up from 500
            // to 512 ms.
            if !(500..512).contains(&t) {
                while next_push <= t {
                    let x: Vec<f32> = (pushed + 1..=pushed + 240).map(|v| v as f32).collect();
                    feed.push_planar(&[x]);
                    pushed += 240;
                    next_push += 5;
                }
            }
        }
        let first = heard.iter().position(|v| *v != 0.0).expect("heard");
        let played = &heard[first..];
        assert!(played.len() > SAMPLE_RATE as usize * 19 / 10);
        for (i, w) in played.windows(2).enumerate() {
            assert_eq!(
                w[1],
                w[0] + 1.0,
                "a gap or a drop at {i}: {} then {}",
                w[0],
                w[1]
            );
        }
        assert_eq!(src.underruns(), 0);
    }

    /// Meters are per channel, before any level, and start over when read.
    #[test]
    fn meters_read_the_device() {
        let feed = Feed::new(2);
        feed.push_planar(&[vec![0.5; 100], vec![0.0; 100]]);
        assert_eq!(feed.take_levels(), vec![-6.0, crate::dsp::METER_FLOOR_DB]);
        assert_eq!(
            feed.take_levels(),
            vec![crate::dsp::METER_FLOOR_DB, crate::dsp::METER_FLOOR_DB]
        );
    }

    /// The synthetic device runs, goes missing when unplugged and comes back when plugged in.
    #[test]
    fn a_device_comes_back_after_it_was_unplugged() {
        let name = "test-sine:440-unit";
        let feed = Feed::new(2);
        let cap = Capturer::start(name, feed.clone());
        let wait = |want: fn(&CaptureState) -> bool, what: &str| {
            let t = Instant::now();
            while !want(&cap.state()) {
                assert!(
                    t.elapsed() < Duration::from_secs(8),
                    "{what}: {:?}",
                    cap.state()
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(|s| *s == CaptureState::Running, "running");
        std::thread::sleep(Duration::from_millis(50));
        assert!(feed.take_levels()[0] > -8.0);
        test_unplug(name, true);
        wait(|s| matches!(s, CaptureState::Missing(_)), "missing");
        test_unplug(name, false);
        wait(|s| *s == CaptureState::Running, "back");
        drop(cap);
    }

    /// A slow close does not hold up its owner, and the same device opens again only once
    /// that close has finished (the synthetic device opens once at a time: an early open
    /// would fail as busy and go missing for RETRY).
    #[test]
    fn a_detached_close_finishes_before_the_device_opens_again() {
        let name = "test-sine:660-close";
        test_slow_close(name, Some(Duration::from_millis(400)));
        let first = Capturer::start(name, Feed::new(2));
        let t = Instant::now();
        while first.state() != CaptureState::Running {
            assert!(t.elapsed() < Duration::from_secs(8), "{:?}", first.state());
            std::thread::sleep(Duration::from_millis(10));
        }
        let t = Instant::now();
        first.close_detached();
        assert!(
            t.elapsed() < Duration::from_millis(100),
            "the close waited: {:?}",
            t.elapsed()
        );
        let second = Capturer::start(name, Feed::new(1));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(
            second.state(),
            CaptureState::Starting,
            "waits for the close"
        );
        let t = Instant::now();
        while second.state() != CaptureState::Running {
            assert!(
                !matches!(second.state(), CaptureState::Missing(_)),
                "opened before the close finished: {:?}",
                second.state()
            );
            assert!(t.elapsed() < Duration::from_secs(8), "{:?}", second.state());
            std::thread::sleep(Duration::from_millis(10));
        }
        test_slow_close(name, None);
        drop(second);
    }
}

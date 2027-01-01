//! Vesper Transept's **stream mix**: the sound the stream and the program's recordings
//! carry, mixed here from the sources the admins chose (`machine/transept.json`'s
//! `streamMix`, see `transept/sound.rs`), with the operators' faders, mutes and solos. The
//! room's mix (Vesper's sound card) is never changed by it. REST in `api/sound.rs`.
//!
//! - **Sources.** A camera's or input's embedded sound and a sound card come from the engine
//!   (`Switcher::tap_sound_tracks`: every program frame, the card as the engine's stream
//!   sound on channels 1–2, then each input's own sound, lined up with the program).
//!   Vesper's show sound comes from the display over IDN
//!   ([`Host::program_sound`](crate::Host::program_sound)), is queued here and taken a program
//!   frame's worth at a time ([`Timed`]): what is heard in the room with the screen's picture
//!   the program frame has ([`SHOWN_AGO`]), so a Vesper screen on program and its sound are
//!   together, whatever the sound output's latency is.
//! - **Mix.** Per program frame, on the engine's tap thread (it returns at once): each source
//!   × its fader (ramped over the frame, so a fader move never clicks), unless muted, summed,
//!   × the master; the result goes to every attached gateway as sound alone with the
//!   program frame's stamps ([`TranseptSound::attach`]). The gateways take the program's
//!   pictures without the engine's own sound ([`TranseptSound::running`]).
//! - **Solo** is for monitoring only: the monitor is the soloed sources after their faders
//!   (muted ones too), or the stream mix when nothing is soloed. The stream never changes with
//!   a solo. The monitor goes to the operators' headphones as 16-bit PCM over its own socket
//!   ([`TranseptSound::monitor`], `api/sound.rs`) and moves the `monitor` meter.
//! - **Meters.** Peak and RMS per source (after the fader, before mute), the master and the
//!   monitor, over the last 100 ms, sent as `transeptSoundLevels` at most
//!   [`protocol::TRANSEPT_SOUND_LEVELS_PER_SECOND`] a second, only while a level changes
//!   (whole dB) and only while the mix runs.
//! - **Watcher** (a thread): every [`PLAN_EVERY`] it plans the tap again
//!   ([`Transept::sound_plan`]) and taps again when the plan changed (another engine, the
//!   sources changed, a camera added or removed), and every 100 ms it sends the meters.
//! - **Mixed in Cantor.** While Vesper Cantor's desk runs on this server, the stream's sound
//!   is the desk's stream bus instead ([`crate::Desk`]: the desk's output tapped in
//!   process, queued here as Vesper's sound is and taken a program frame's worth at a time).
//!   The switch either way is a [`CANTOR_FADE`] crossfade between the two, with no restart;
//!   Transept's own mix keeps running underneath, so it is there at once when the desk stops:
//!   the frame the desk's queue runs dry in fades to it over what is left of the desk's sound,
//!   whether the desk is known to be gone or not ([`DeskBus`]). A stop shorter than the queue
//!   ([`PRIME`] and more) isn't heard. After a longer one the desk's sound is taken again once
//!   it came without a gap for [`HOLD`]; twice as long each time (up to [`HOLD_MOST`]) while
//!   it stops again within [`STEADY`], so a desk that falters doesn't go back and forth. A desk
//!   that starts is silent until its sources reach it: it is taken once it sounds, or after
//!   [`QUIET`].
//!   The vertical version takes the stream bus too while it follows program, else the desk bus
//!   an admin chose ([`Transept::cantor_vertical_bus`]). The strip shows and moves the desk's
//!   stream sends and the stream bus's fader ([`Transept::set_cantor_mix`]); its meters are
//!   the desk's channels' and the stream as taken; the monitor is the stream (solos are the
//!   desk's).

use crate::host::DeskTap;
use crate::transept::{SoundPlan, SoundRoute, SoundTap, Transept};
use idn_ffmpeg::gateway::Gateway;
use idn_open_protocol::api::TappedFrame;
use protocol::{
    ServerMessage, TRANSEPT_MONITOR_HEADER_LEN, TRANSEPT_MONITOR_SOLO,
    TRANSEPT_SOUND_LEVELS_PER_SECOND, TRANSEPT_SOUND_MIN_DB, TranseptMonitorHeader,
    TranseptSoundLevel, TranseptStreamMix,
};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use vesper_core::cantor::STREAM_BUS;
use vesper_core::lock;
use vesper_core::sound::SoundBlock;

/// How often the watcher plans the tap again.
pub const PLAN_EVERY: Duration = Duration::from_millis(500);
/// The rate of Vesper's audio bus (and of the stream's sound).
const RATE: usize = media::AUDIO_RATE as usize;
/// Monitor chunks kept for a slow socket (about half a second at 30 frames a second).
const MONITOR_QUEUE: usize = 16;
/// The desk's sound is taken once this much more than a frame is queued.
const PRIME: usize = RATE / 50;
/// The most that is kept queued beyond a frame, for a desk whose sound comes unevenly.
const RESERVE_MOST: usize = 4 * PRIME;
/// More than this queued beyond a frame is dropped (down to the reserve).
const MAX_AHEAD: usize = RATE * 3 / 20;
/// How long after a refusal the desk's buses are asked for again.
const TAP_AGAIN: Duration = Duration::from_secs(5);

/// How long the crossfade between Transept's own mix and Cantor's takes.
pub const CANTOR_FADE: Duration = Duration::from_millis(100);
/// The fade to Transept's own mix where the desk's sound stops, at the least (samples).
const FADE_OUT: usize = RATE / 100;
/// After it stopped, the desk's sound comes without a gap this long before it is taken again
/// (samples).
const HOLD: usize = RATE / 4;
const HOLD_MOST: usize = 4 * RATE;
/// A desk that was just tapped may be silent so long before it is taken all the same (samples).
const QUIET: usize = 3 * RATE;
/// Louder than this it sounds.
const SOUNDS: f32 = 1e-4;
/// Without a stop for so long, the next one is the first again (samples).
const STEADY: usize = 10 * RATE;

/// Stereo frames queued from a source that runs on its own clock (Cantor's desk), taken a
/// program frame's worth at a time.
///
/// A reserve is kept beyond a frame: what the two clocks drift apart is made up for by a
/// frame's sound taken a few samples longer or shorter, as Vesper's sound is ([`Timed::EASE`]).
/// Each time it runs dry all the same the reserve is a [`PRIME`] more, up to [`RESERVE_MOST`].
struct Fifo {
    buf: VecDeque<[f32; 2]>,
    primed: bool,
    /// So much more than a frame is kept queued.
    reserve: usize,
    /// The least that was left in this [`Fifo::LOOK`], and how much of that is over.
    low: usize,
    looked: usize,
    /// Taken slower (1) or faster (−1) than it comes.
    ease: isize,
}

impl Default for Fifo {
    fn default() -> Fifo {
        Fifo {
            buf: VecDeque::new(),
            primed: false,
            reserve: PRIME,
            low: usize::MAX,
            looked: 0,
            ease: 0,
        }
    }
}

impl Fifo {
    /// How often it is seen whether the reserve is kept (samples).
    const LOOK: usize = RATE / 2;

    fn push(&mut self, l: &[f32], r: &[f32]) {
        for (i, a) in l.iter().enumerate() {
            self.buf.push_back([*a, r.get(i).copied().unwrap_or(*a)]);
        }
        let over = self.buf.len().saturating_sub(RATE);
        self.buf.drain(..over);
    }

    /// `n` frames once enough is queued. Fewer: it ran dry (what was left), or not yet (none).
    fn take(&mut self, n: usize) -> Vec<[f32; 2]> {
        let ahead = self.buf.len().saturating_sub(n);
        if ahead > MAX_AHEAD {
            self.buf.drain(..ahead - self.reserve);
        }
        if !self.primed && self.buf.len() < n + self.reserve {
            return Vec::new();
        }
        self.primed = self.buf.len() >= n;
        if !self.primed {
            self.reserve = (self.reserve + PRIME).min(RESERVE_MOST);
            (self.low, self.looked, self.ease) = (usize::MAX, 0, 0);
            return self.buf.drain(..).collect();
        }
        let few = (n / Timed::EASE).max(1) as isize;
        let m = n.saturating_add_signed(-self.ease * few);
        let m = if m > self.buf.len() { n } else { m };
        let taken: Vec<_> = self.buf.drain(..m).collect();
        self.low = self.low.min(self.buf.len());
        self.looked += n;
        if self.looked >= Self::LOOK {
            let (low, kept) = (self.low, self.reserve);
            self.ease = match self.ease {
                0 if low < kept / 2 => 1,
                0 if low > kept * 3 / 2 => -1,
                1 if low >= kept => 0,
                -1 if low <= kept => 0,
                e => e,
            };
            (self.low, self.looked) = (usize::MAX, 0);
        }
        if m == n { taken } else { stretched(&taken, n) }
    }
}

/// One of the desk's buses, faded in and out over Transept's own mix.
#[derive(Default)]
struct DeskBus {
    queue: Fifo,
    /// How far the crossfade is: 0 Transept's own mix, 1 the desk's.
    x: f32,
    /// The last of the desk's sound that was taken (at most [`FADE_OUT`] and one).
    last: Vec<[f32; 2]>,
    /// Samples taken since the desk's sound was last missing.
    whole: usize,
    /// How many of them it takes until it is heard again.
    hold: usize,
    /// How much longer it is waited for to sound.
    quiet: usize,
}

impl DeskBus {
    /// Another tap feeds it from now on: what is queued is the old one's, and that it stops
    /// here says nothing about the new one.
    fn renew(&mut self) {
        self.queue = Fifo::default();
        self.hold = 0;
        self.whole = 0;
        self.quiet = QUIET;
    }

    /// Transept's own mix (`l`, `r`) of a frame, faded to or from the desk's sound (`on`: it is
    /// to be heard). Whether the desk's sound stopped in it.
    fn over(&mut self, l: &mut [f32], r: &mut [f32], on: bool) -> bool {
        if !on && self.x == 0.0 {
            self.renew();
            self.last.clear();
            return false;
        }
        let n = l.len();
        let mut desk = self.queue.take(n);
        let there = desk.len();
        let stopped = there < n && self.x > 0.0;
        self.last.extend(&desk);
        if there == n {
            self.whole += n;
            let sounds = desk.iter().flatten().any(|s| s.abs() > SOUNDS);
            self.quiet = if sounds {
                0
            } else {
                self.quiet.saturating_sub(n)
            };
            let to = if on && self.quiet == 0 && self.whole >= self.hold {
                1.0
            } else {
                0.0
            };
            let step = 1.0 / (RATE as f32 * CANTOR_FADE.as_secs_f32());
            self.mix(l, r, &desk, |x| {
                if to > x {
                    (x + step).min(to)
                } else {
                    (x - step).max(to)
                }
            });
        } else if stopped {
            if on && self.whole > 0 {
                self.hold = if self.hold == 0 || self.whole >= STEADY {
                    HOLD
                } else {
                    (2 * self.hold).min(HOLD_MOST)
                };
            }
            // Out over what is left. Where that is too short it goes on as it came, mirrored
            // about its last sample: neither a step nor a corner.
            let len = there.max(FADE_OUT).min(n);
            if let Some(&end) = self.last.last() {
                let before = self.last.iter().rev().skip(1).copied();
                let on = before.map(|b| [2.0 * end[0] - b[0], 2.0 * end[1] - b[1]]);
                desk.extend(on.chain(std::iter::repeat(end)).take(len - there));
            }
            let step = self.x / len as f32;
            self.mix(l, r, &desk, |x| (x - step).max(0.0));
            self.x = 0.0;
        }
        if there < n {
            self.whole = 0;
        }
        let over = self.last.len().saturating_sub(FADE_OUT + 1);
        self.last.drain(..over);
        stopped
    }

    fn mix(&mut self, l: &mut [f32], r: &mut [f32], desk: &[[f32; 2]], next: impl Fn(f32) -> f32) {
        for ((l, r), d) in l.iter_mut().zip(r).zip(desk) {
            self.x = next(self.x);
            *l = (*l * (1.0 - self.x) + d[0] * self.x).clamp(-1.0, 1.0);
            *r = (*r * (1.0 - self.x) + d[1] * self.x).clamp(-1.0, 1.0);
        }
    }
}

/// Vesper's sound, each sample with the time it is heard in the room.
///
/// The display sends it ahead of that by its output's latency (20 ms and more) and the program
/// frames come about a frame behind their time, so what a frame needs is there. The two run on
/// clocks of their own (a sound card, the program): what they drift apart is made up for by a
/// frame's sound taken a few samples longer or shorter ([`Timed::EASE`]), which nobody hears.
#[derive(Default)]
struct Timed {
    buf: VecDeque<[f32; 2]>,
    /// When the first of them is heard.
    at: Option<Instant>,
    /// Being brought back to its time.
    easing: bool,
    /// What was taken last was all there: the next sample follows on it.
    whole: bool,
    /// After a pause made while it sounded: so many samples until it is as loud as it was.
    soft: usize,
}

impl Timed {
    /// So far off its time (samples) is left alone; once it is eased, until [`Timed::GOOD`].
    const SLACK: i64 = RATE as i64 / 500;
    const GOOD: i64 = RATE as i64 / 4000;
    /// Further off than this it goes to its time at once: the sound began, its output changed
    /// or stood still, the display started again.
    const JUMP: i64 = RATE as i64 / 100;
    /// Eased by one sample in so many.
    const EASE: usize = 500;
    /// ... where it sounds, blended over so many samples: going on as it was into its new place.
    const BLEND: usize = RATE / 200;

    /// `b` ends or begins so many samples after `a` (negative: before it).
    fn samples(a: Instant, b: Instant) -> i64 {
        let d = |d: Duration| (d.as_secs_f64() * RATE as f64).round() as i64;
        match b.checked_duration_since(a) {
            Some(after) => d(after),
            None => -d(a - b),
        }
    }

    fn after(at: Instant, samples: usize) -> Instant {
        at + Duration::from_secs_f64(samples as f64 / RATE as f64)
    }

    fn push(&mut self, l: &[f32], r: &[f32], heard: Instant) {
        if let Some(at) = self.at {
            let gap = Timed::samples(Timed::after(at, self.buf.len()), heard);
            if gap.unsigned_abs() as usize > RATE {
                self.clear();
            } else if gap > Timed::JUMP {
                // Some of it is missing.
                (self.buf).extend(std::iter::repeat_n([0.0; 2], gap as usize));
            } else if gap < -Timed::JUMP {
                // Heard sooner than was said: the newer word counts.
                let keep = self.buf.len().saturating_sub(gap.unsigned_abs() as usize);
                self.buf.truncate(keep);
            }
        }
        // (By the newest block: the times follow the sound card's clock.)
        let before = Duration::from_secs_f64(self.buf.len() as f64 / RATE as f64);
        self.at = heard.checked_sub(before);
        self.buf.extend(l.iter().zip(r).map(|(l, r)| [*l, *r]));
        // Never more than a second, whatever happens to the program frames.
        self.drop_first(self.buf.len().saturating_sub(RATE));
    }

    fn drop_first(&mut self, n: usize) {
        let n = n.min(self.buf.len());
        self.buf.drain(..n);
        self.at = self.at.map(|at| Timed::after(at, n));
    }

    fn clear(&mut self) {
        *self = Timed::default();
    }

    /// The `n` samples heard from `from` on; silence for those that aren't there.
    fn take(&mut self, n: usize, from: Instant) -> Vec<[f32; 2]> {
        let Some(at) = self.at else {
            return vec![[0.0; 2]; n];
        };
        // How much later than asked for the first one is.
        let off = Timed::samples(from, at);
        self.easing = off.abs()
            > if self.easing {
                Timed::GOOD
            } else {
                Timed::SLACK
            };
        if off.abs() > Timed::JUMP {
            self.easing = false;
            let quiet = off.clamp(0, n as i64) as usize;
            // (What would have come now: it ends softly, or goes over into what comes instead. The
            // frames move against the sound when the site's clock takes over.)
            let on = if self.whole { Timed::BLEND } else { 0 };
            let on: Vec<_> = self.buf.iter().take(on).copied().collect();
            if quiet > 0 && self.whole {
                self.soft = Timed::BLEND;
            }
            self.drop_first(off.min(0).unsigned_abs() as usize);
            let mut out = vec![[0.0; 2]; quiet];
            out.extend(self.first(n - quiet));
            for (i, (s, o)) in out.iter_mut().zip(on).enumerate() {
                let x = Timed::part(i);
                *s = [0, 1].map(|c| if i < quiet { 0.0 } else { s[c] * x } + o[c] * (1.0 - x));
            }
            self.begins(&mut out[quiet..]);
            self.whole &= quiet < n;
            return out;
        }
        let mut out = if self.easing {
            // (Late: a little less than the frame's time is played in it, else a little more.)
            let few = (off.unsigned_abs() as usize).min((n / Timed::EASE).max(1));
            let m = if off > 0 { n - few } else { n + few };
            stretched(&self.first(m), n)
        } else {
            self.first(n)
        };
        self.begins(&mut out);
        out
    }

    /// The share of the new in sample `i` of a blend.
    fn part(i: usize) -> f32 {
        (i + 1) as f32 / (Timed::BLEND + 1) as f32
    }

    /// After a pause the sound begins softly.
    fn begins(&mut self, out: &mut [[f32; 2]]) {
        for s in out.iter_mut().take(self.soft) {
            *s = s.map(|v| v * Timed::part(Timed::BLEND - self.soft));
            self.soft -= 1;
        }
    }

    /// The first `n`, and silence where there are fewer.
    fn first(&mut self, n: usize) -> Vec<[f32; 2]> {
        let there = n.min(self.buf.len());
        let mut out: Vec<_> = self.buf.iter().take(there).copied().collect();
        out.resize(n, [0.0; 2]);
        self.whole = there == n;
        self.drop_first(there);
        out
    }
}

/// `x` played in the time of `n` samples (a few more or fewer than it has).
fn stretched(x: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let at = |i: isize, c: usize| x[i.clamp(0, x.len() as isize - 1) as usize][c];
    let step = x.len() as f64 / n as f64;
    let one = |i: usize| {
        let p = i as f64 * step;
        let (k, t) = (p as isize, p.fract() as f32);
        // (A cubic through the four around it.)
        [0, 1].map(|c| {
            let (a, b, d, e) = (at(k - 1, c), at(k, c), at(k + 1, c), at(k + 2, c));
            let (u, v) = (d - a, 2.0 * a - 5.0 * b + 4.0 * d - e);
            let w = 3.0 * (b - d) + e - a;
            b + 0.5 * t * (u + t * (v + t * w))
        })
    };
    (0..n).map(one).collect()
}

/// A Vesper screen's picture is on program so long after it was shown in the room, on average:
/// half a frame until the next program frame takes it, and its way here.
const SHOWN_AGO: Duration = Duration::from_millis(17);

/// A program frame's sound comes so long after the frame began, at the least. Measured at 25, 30,
/// 50 and 60 frames a second: 30 to 32 ms, whatever the rate; up to 36 on a slow machine.
const FRAME_LAG: Duration = Duration::from_millis(32);

/// When a program frame began, as an instant.
///
/// Its time stamp counts from some zero that can move (the machine's clock is set, the site's
/// clock takes over), so only what lies between stamps is used: the arrival of the least late
/// frames says where they are ([`FRAME_LAG`]), and all others are placed by their stamps. A frame
/// that comes late isn't moved by that, and no clock being set moves the sound for longer than a
/// moment: a stamp that steps on makes its frame the least late one, one that steps back is
/// seen as such, and whatever else happens, frames that all are [`FrameTimes::FAR`] late are on time
/// after [`FrameTimes::BELIEVED`].
#[derive(Default)]
struct FrameTimes {
    last: Option<FrameTime>,
    /// Since when all are far late, and the least of their `offset`s.
    far: Option<(Instant, i64)>,
}

#[derive(Clone, Copy)]
struct FrameTime {
    came: Instant,
    stamp: i64,
    /// The arrival of a frame that isn't late, less its stamp. Instants count from `zero`.
    offset: i64,
    zero: Instant,
}

impl FrameTimes {
    const FAR: i64 = 50 * Self::MS;
    const BELIEVED: Duration = Duration::from_millis(500);
    /// Stamps closer together than a frame by this much have stepped back.
    const BACK: i64 = 2 * Self::MS;
    /// `offset` grows by one part in so many, to follow clocks that run apart.
    const DRIFT: i64 = 1000;
    /// A stamp's unit is 100 ns.
    const MS: i64 = 10_000;

    /// When the frame stamped `stamp` began, its sound here `now`; frames are `period` apart.
    fn began(&mut self, stamp: i64, period: i64, now: Instant) -> Instant {
        let units = |d: Duration| (d.as_nanos() / 100) as i64;
        let zero = self.last.map_or(now, |l| l.zero);
        let this = units(now.saturating_duration_since(zero)).saturating_sub(stamp);
        let offset = match self.last {
            Some(l) if stamp.saturating_sub(l.stamp) >= period - Self::BACK => {
                let since = units(now.saturating_duration_since(l.came));
                this.min(l.offset.saturating_add(since / Self::DRIFT))
            }
            _ => this,
        };
        let late = this.saturating_sub(offset);
        let offset = if late > Self::FAR {
            let (since, least) = self.far.map_or((now, this), |(t, o)| (t, o.min(this)));
            let believed = now.saturating_duration_since(since) >= Self::BELIEVED;
            self.far = (!believed).then_some((since, least));
            if believed { least } else { offset }
        } else {
            self.far = None;
            offset
        };
        self.last = Some(FrameTime {
            came: now,
            stamp,
            offset,
            zero,
        });
        let late = Duration::from_nanos(this.saturating_sub(offset).max(0) as u64 * 100);
        now.checked_sub(late + FRAME_LAG).unwrap_or(now)
    }
}

/// One source's place in the running mix.
#[derive(Clone, Debug)]
struct Strip {
    id: String,
    route: SoundRoute,
    /// The fader's gain and the gain into the mix (0 when muted), as last set.
    fader: f32,
    bus: f32,
    solo: bool,
    /// The gains the last frame ended at (the ramps' start).
    cur_fader: f32,
    cur_bus: f32,
    meter: Meter,
}

/// A meter's peak and sum of squares since it was last read.
#[derive(Clone, Copy, Debug, Default)]
struct Meter {
    peak: f32,
    sum: f64,
    n: usize,
}

impl Meter {
    fn add(&mut self, l: f32, r: f32) {
        let m = l.abs().max(r.abs());
        self.peak = self.peak.max(m);
        self.sum += f64::from(l * l).max(f64::from(r * r));
        self.n += 1;
    }

    /// Peak and RMS in whole dBFS (at least the fader's floor); reset.
    fn take(&mut self) -> (f64, f64) {
        let db = |v: f64| {
            if v <= 0.0 {
                TRANSEPT_SOUND_MIN_DB
            } else {
                (20.0 * v.log10()).round().max(TRANSEPT_SOUND_MIN_DB)
            }
        };
        let rms = if self.n > 0 {
            (self.sum / self.n as f64).sqrt()
        } else {
            0.0
        };
        let out = (db(f64::from(self.peak)), db(rms));
        *self = Meter::default();
        out
    }
}

/// A gateway the mix goes to.
struct Sink {
    gw: Weak<Gateway>,
    /// Its first picture's timecode: it gets no sound from before that ([`TranseptSound::pictured`]).
    from: Option<i64>,
    /// Frames it was left out of since that picture; once it had sound it gets all.
    waited: u32,
    begun: bool,
}

impl Sink {
    /// At most so many frames are left out.
    const WAITS: u32 = 5;

    /// `gw` among them (those that are gone left out).
    fn add(sinks: &mut Vec<Sink>, gw: &Arc<Gateway>) {
        sinks.retain(|s| s.gw.strong_count() > 0);
        let gw = Arc::downgrade(gw);
        sinks.push(Sink {
            gw,
            from: None,
            waited: 0,
            begun: false,
        });
    }

    /// Those that get the sound of the program frame with `timecode`.
    fn ready(sinks: &mut Vec<Sink>, timecode: i64) -> Vec<Arc<Gateway>> {
        sinks.retain(|s| s.gw.strong_count() > 0);
        for s in sinks.iter_mut().filter(|s| !s.begun) {
            if let Some(from) = s.from {
                // (Should the timecodes step back just now, it doesn't wait for them.)
                s.waited += 1;
                s.begun = timecode >= from || s.waited > Sink::WAITS;
            }
        }
        (sinks.iter())
            .filter(|s| s.begun)
            .filter_map(|s| s.gw.upgrade())
            .collect()
    }
}

/// The running mix (behind one lock, taken once per program frame and per bus block).
#[derive(Default)]
struct Core {
    strips: Vec<Strip>,
    master: f32,
    cur_master: f32,
    master_meter: Meter,
    monitor_meter: Meter,
    /// Vesper's sound, waiting for program frames.
    vesper: Timed,
    /// When the program frames began.
    times: FrameTimes,
    /// The program's gateways (the streams and the recording).
    sinks: Vec<Sink>,
    /// A frame was mixed since the meters were last read.
    mixed: bool,
    /// A rate other than the bus's was seen (logged once).
    rate_warned: bool,
    /// The monitor's chunks for its sockets ([`TranseptSound::monitor`]); `None` in tests.
    monitor: Option<broadcast::Sender<Arc<Vec<u8>>>>,
    /// The next monitor chunk's first frame.
    monitor_seq: u64,
    /// The vertical version's gateways.
    vsinks: Vec<Sink>,
    /// Cantor's desk is tapped: the stream is its stream bus (faded to over [`CANTOR_FADE`]).
    cantor_on: bool,
    /// The desk's stream bus.
    desk: DeskBus,
    /// The vertical version takes its own desk bus ([`Core::desk_v`]), not the stream bus.
    vertical_own: bool,
    /// The desk bus the vertical version takes.
    desk_v: DeskBus,
    /// The desk's sound came at another rate than the bus's (logged once).
    desk_rate_warned: bool,
}

/// Vesper Transept's stream mix (see the module docs).
pub struct TranseptSound {
    transept: Arc<Transept>,
    events: broadcast::Sender<Arc<ServerMessage>>,
    core: Arc<Mutex<Core>>,
    /// The engine's tap and what it was planned from.
    tap: Mutex<Option<SoundTap>>,
    /// A tap runs: the gateways take their sound from here.
    running: Arc<AtomicBool>,
    /// The plan the engine last refused (not tried again until the plan changes).
    refused: Mutex<Option<SoundPlan>>,
    stop: Arc<AtomicBool>,
    started: OnceLock<()>,
    /// The desk's buses tapped while the stream is mixed in Cantor.
    bus_tap: Mutex<Option<Box<dyn DeskTap>>>,
    /// What Cantor's side was last made from: the desk's version, the vertical version's
    /// bus, and when the last tap was refused (tried again when one changes, or after
    /// [`TAP_AGAIN`]).
    cantor_seen: Mutex<Option<(u64, String, Option<Instant>)>>,
}

/// dB → gain (0 at or under the floor).
fn gain(db: f64) -> f32 {
    if db <= TRANSEPT_SOUND_MIN_DB {
        0.0
    } else {
        10f64.powf(db / 20.0) as f32
    }
}

impl TranseptSound {
    /// The stream mix of `transept`; nothing runs until [`TranseptSound::start`].
    pub fn new(transept: Arc<Transept>, events: broadcast::Sender<Arc<ServerMessage>>) -> Self {
        TranseptSound {
            transept,
            events,
            core: Arc::new(Mutex::new(Core {
                monitor: Some(broadcast::channel(MONITOR_QUEUE).0),
                ..Core::default()
            })),
            tap: Mutex::new(None),
            running: Arc::new(AtomicBool::new(false)),
            refused: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            started: OnceLock::new(),
            bus_tap: Mutex::new(None),
            cantor_seen: Mutex::new(None),
        }
    }

    /// The stream is mixed in Cantor now (its desk tapped).
    pub fn in_cantor(&self) -> bool {
        lock(&self.bus_tap).as_ref().is_some_and(|t| t.alive())
    }

    /// Follows Cantor (watcher thread, and after a strip move with `force`): taps the desk's
    /// buses while it runs (again when the desk, the vertical version's bus or the output
    /// patch changed), lets go of them when it stops, and shows the desk's stream bus in the
    /// status.
    pub fn follow_cantor(&self, force: bool) {
        let Some(cantor) = self.transept.desk().filter(|c| c.running()) else {
            if lock(&self.bus_tap).take().is_some() {
                tracing::info!("Transept sound: Cantor's desk stopped: Transept's own mix again");
            }
            *lock(&self.cantor_seen) = None;
            lock(&self.core).cantor_on = false;
            self.transept.set_cantor_mix(None);
            return;
        };
        // The vertical version takes the stream bus while it follows program (or isn't made).
        let separate = self.transept.vertical_mix().is_some() && !self.transept.vertical_follows();
        let vbus = if separate {
            self.transept.cantor_vertical_bus()
        } else {
            STREAM_BUS.to_string()
        };
        let mut buses = vec![STREAM_BUS.to_string()];
        if separate {
            buses.push(vbus.clone());
        }
        let version = cantor.version();
        let seen = lock(&self.cantor_seen).clone();
        let changed = seen
            .as_ref()
            .is_none_or(|(v, b, _)| *v != version || *b != vbus);
        let refused_before = seen.as_ref().and_then(|(_, _, r)| *r).filter(|_| !changed);
        let wait = refused_before.is_some_and(|t| t.elapsed() < TAP_AGAIN);
        let retap = {
            let t = lock(&self.bus_tap);
            match t.as_ref() {
                None => !wait,
                Some(t) => {
                    !t.alive()
                        || t.buses() != buses
                        || (changed && cantor.bus_outputs(&buses).as_deref() != Some(t.outputs()))
                }
            }
        };
        let mut refused = refused_before;
        if retap {
            // (Taken out of the lock first: releasing reads the desk.)
            let old = lock(&self.bus_tap).take();
            if let Some(old) = old {
                old.release();
            }
            {
                let mut c = lock(&self.core);
                c.desk.renew();
                c.desk_v.renew();
            }
            let core = self.core.clone();
            let blocks =
                Box::new(move |pairs: &[[&[f32]; 2]], rate| desk_block(&core, pairs, rate));
            match cantor.tap(&buses, blocks) {
                Ok(t) => {
                    tracing::info!(buses = ?t.buses(), outputs = ?t.outputs(), "Transept sound: the stream is mixed in Cantor");
                    *lock(&self.bus_tap) = Some(t);
                    refused = None;
                }
                Err(e) => {
                    if refused_before.is_none() {
                        tracing::warn!(
                            "Transept sound: Cantor's desk can't be taken for the stream: {}",
                            e.message
                        );
                    }
                    refused = Some(Instant::now());
                }
            }
        }
        let on = self.in_cantor();
        {
            let mut c = lock(&self.core);
            c.cantor_on = on;
            if on {
                // (Off, both fade out as they are.)
                c.vertical_own = separate;
            }
        }
        // Re-read the desk once since this side last changed, when asked, or on a new tap.
        // (A strip move refreshes with `force`; the desk's version moves with every change.)
        *lock(&self.cantor_seen) = Some((version, vbus.clone(), refused));
        if !on {
            self.transept.set_cantor_mix(None);
        } else if force || changed || retap {
            self.transept.set_cantor_mix(cantor.stream_view(&vbus));
        }
    }

    /// The desk's channels' meters for the strip (`desk:N`), while the stream is mixed in
    /// Cantor.
    fn desk_levels(&self) -> Vec<TranseptSoundLevel> {
        let Some(cantor) = self.transept.desk() else {
            return Vec::new();
        };
        let db = |v: f64| {
            if v.is_finite() {
                v.round().max(TRANSEPT_SOUND_MIN_DB)
            } else {
                TRANSEPT_SOUND_MIN_DB
            }
        };
        cantor
            .stream_meters()
            .into_iter()
            .map(|(id, peak, rms)| TranseptSoundLevel {
                id,
                peak: db(peak),
                rms: db(rms),
            })
            .collect()
    }

    /// The monitor's chunks (header + 16-bit PCM, one per program frame): the soloed sources,
    /// or the stream mix when none is soloed. Nothing while the mix doesn't run. A slow
    /// receiver loses the oldest chunks (`Lagged`), never holds up the mix.
    pub fn monitor(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        lock(&self.core)
            .monitor
            .as_ref()
            .map(broadcast::Sender::subscribe)
            .unwrap_or_else(|| broadcast::channel(1).1)
    }

    /// Starts the watcher and the reader of Vesper's sound. Once; later calls do nothing.
    pub fn start(self: &Arc<Self>) {
        if self.started.set(()).is_err() {
            return;
        }
        let (transept, core) = (Arc::downgrade(&self.transept), self.core.clone());
        let (stop, running) = (self.stop.clone(), self.running.clone());
        if let Err(e) = std::thread::Builder::new()
            .name("transept-vesper-sound".into())
            .spawn(move || read_vesper(&transept, &core, &stop, &running))
        {
            tracing::warn!("Transept sound: Vesper's sound can't be read: {e}");
        }
        let me = Arc::downgrade(self);
        let stop = self.stop.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("transept-sound".into())
            .spawn(move || watch(&me, &stop))
        {
            tracing::warn!("Transept sound: no watcher: {e}");
        }
    }

    /// Stops the watcher and the taps (the server's shutdown).
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.running.store(false, Ordering::Relaxed);
        lock(&self.tap).take();
        lock(&self.bus_tap).take();
    }

    /// The mix runs: the program's gateways take their sound from it (sent with
    /// [`TranseptSound::attach`]) and the engine's own sound is left out of the pictures.
    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Feeds `gw` the mixed sound, every program frame, until it is dropped.
    pub fn attach(&self, gw: &Arc<Gateway>) {
        Sink::add(&mut lock(&self.core).sinks, gw);
    }

    /// `gw` was given a program picture with `timecode`. The sound comes about a frame
    /// behind its picture, so what comes first belongs to a picture from before the gateway's
    /// first: it isn't given that, or its file would begin with sound a frame late.
    pub fn pictured(&self, gw: &Arc<Gateway>, timecode: i64) {
        let core = &mut *lock(&self.core);
        for s in core.sinks.iter_mut().chain(&mut core.vsinks) {
            if s.from.is_none() && s.gw.as_ptr() == Arc::as_ptr(gw) {
                s.from = Some(timecode);
            }
        }
    }

    /// Feeds the vertical version's `gw` its sound, every program frame, until it is dropped:
    /// the stream mix, or while mixed in Cantor with the vertical version switched on its
    /// own, the desk bus chosen for it.
    pub fn attach_vertical(&self, gw: &Arc<Gateway>) {
        Sink::add(&mut lock(&self.core).vsinks, gw);
    }

    /// The program's frame for a gateway: the picture without the engine's own sound while
    /// the mix runs (its sound comes from here), as it is otherwise. `None`: sound alone,
    /// which the mix replaces.
    pub fn picture_for_gateway<'a>(&self, f: &'a TappedFrame) -> Option<Cow<'a, TappedFrame>> {
        if !self.running() {
            return Some(Cow::Borrowed(f));
        }
        if f.width == 0 {
            return None;
        }
        let mut p = f.clone();
        p.audio.clear();
        Some(Cow::Owned(p))
    }

    /// Takes the stream mix's settings (after a REST change, at each new tap).
    pub fn apply(&self, mix: &TranseptStreamMix) {
        let mut core = lock(&self.core);
        core.master = if mix.master_muted {
            0.0
        } else {
            gain(mix.master_db)
        };
        for s in &mut core.strips {
            if let Some(m) = mix.sources.iter().find(|m| m.id == s.id) {
                s.fader = gain(m.level_db);
                s.bus = if m.muted { 0.0 } else { s.fader };
                s.solo = m.solo;
            }
        }
    }

    /// The meters since the last read (`None`: the mix didn't run).
    pub fn levels(&self) -> Option<Vec<TranseptSoundLevel>> {
        let mut core = lock(&self.core);
        if !std::mem::take(&mut core.mixed) {
            return None;
        }
        let mut out: Vec<TranseptSoundLevel> = core
            .strips
            .iter_mut()
            .map(|s| {
                let (peak, rms) = s.meter.take();
                TranseptSoundLevel {
                    id: s.id.clone(),
                    peak,
                    rms,
                }
            })
            .collect();
        let core = &mut *core;
        for (id, m) in [
            ("master", &mut core.master_meter),
            ("monitor", &mut core.monitor_meter),
        ] {
            let (peak, rms) = m.take();
            out.push(TranseptSoundLevel {
                id: id.into(),
                peak,
                rms,
            });
        }
        Some(out)
    }

    /// Taps the engine again when the plan changed (watcher thread).
    fn replan(&self) {
        let plan = self.transept.sound_plan();
        let same = lock(&self.tap).as_ref().map(|t| &t.plan) == plan.as_ref();
        if same && (plan.is_some() == self.running()) {
            return;
        }
        if plan.is_some() && *lock(&self.refused) == plan {
            return;
        }
        // The old tap ends before the strips change under it.
        lock(&self.tap).take();
        self.running.store(false, Ordering::Relaxed);
        let Some(plan) = plan else { return };
        {
            let mut core = lock(&self.core);
            let old: HashMap<String, Strip> =
                core.strips.drain(..).map(|s| (s.id.clone(), s)).collect();
            core.strips = plan
                .routes
                .iter()
                .map(|(id, route)| {
                    let mut s = old.get(id).cloned().unwrap_or(Strip {
                        id: id.clone(),
                        route: route.clone(),
                        fader: 1.0,
                        bus: 1.0,
                        solo: false,
                        cur_fader: 0.0,
                        cur_bus: 0.0,
                        meter: Meter::default(),
                    });
                    s.route = route.clone();
                    s
                })
                .collect();
        }
        self.apply(&self.transept.stream_mix());
        let core = self.core.clone();
        match self
            .transept
            .tap_stream_sound(plan.clone(), move |f| mix_frame(&core, f, Instant::now()))
        {
            Ok(tap) => {
                *lock(&self.tap) = Some(tap);
                *lock(&self.refused) = None;
                self.running.store(true, Ordering::Relaxed);
                tracing::info!(
                    sources = plan.routes.len(),
                    "Transept sound: the stream mix runs"
                );
            }
            Err(e) => {
                tracing::warn!(
                    "Transept sound: the engine's sound can't be tapped: {}",
                    e.message
                );
                *lock(&self.refused) = Some(plan);
            }
        }
    }
}

/// The watcher: plans every [`PLAN_EVERY`], sends the meters every 100 ms while they change.
fn watch(me: &Weak<TranseptSound>, stop: &AtomicBool) {
    let every = Duration::from_millis(1000 / u64::from(TRANSEPT_SOUND_LEVELS_PER_SECOND));
    let mut last_plan = Instant::now() - PLAN_EVERY;
    let mut sent: Option<Vec<TranseptSoundLevel>> = None;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(every);
        let Some(me) = me.upgrade() else { return };
        if last_plan.elapsed() >= PLAN_EVERY {
            last_plan = Instant::now();
            me.replan();
        }
        me.follow_cantor(false);
        let levels = me.levels().map(|mut l| {
            if me.in_cantor() {
                // Transept's own sources aren't on the strip while it shows the desk.
                l.retain(|x| x.id == "master" || x.id == "monitor");
                l.extend(me.desk_levels());
            }
            l
        });
        match levels {
            Some(levels) if sent.as_ref() != Some(&levels) => {
                sent = Some(levels.clone());
                let _ = me
                    .events
                    .send(Arc::new(ServerMessage::TranseptSoundLevels { levels }));
            }
            Some(_) => {}
            None => sent = None,
        }
    }
}

/// Reads Vesper's sound into the queue, while the mix runs.
fn read_vesper(
    transept: &Weak<Transept>,
    core: &Mutex<Core>,
    stop: &AtomicBool,
    running: &AtomicBool,
) {
    let mut sound = None;
    let mut b = SoundBlock::default();
    while !stop.load(Ordering::Relaxed) {
        if !running.load(Ordering::Relaxed) {
            if sound.take().is_some() {
                lock(core).vesper.clear();
            }
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        if sound.is_none() {
            let Some(t) = transept.upgrade() else { return };
            sound = t.program_sound();
        }
        let Some(from) = &mut sound else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if !from.next(Duration::from_millis(100), &mut b) {
            continue;
        }
        let heard = b.heard.unwrap_or_else(Instant::now);
        lock(core).vesper.push(&b.left, &b.right, heard);
    }
}

/// Mixes one program frame's sound, here `now`, and sends it to the gateways (engine thread).
fn mix_frame(core: &Mutex<Core>, f: &TappedFrame, now: Instant) {
    let n = f.audio.first().map_or(0, |c| c.len());
    if n == 0 {
        return;
    }
    let mut guard = lock(core);
    let c = &mut *guard;
    let rate_ok = f.sample_rate as usize == RATE;
    if !rate_ok && !c.rate_warned {
        c.rate_warned = true;
        tracing::warn!(
            rate = f.sample_rate,
            "Transept sound: the engine's sound isn't at Vesper's rate: Vesper's sound left out"
        );
    }
    // Vesper's share of this frame: what was heard with its picture.
    let vesper = rate_ok.then(|| {
        // (The timecode, not the timestamp: it runs on when the machine's clock is set.)
        let period = n as i64 * 10_000_000 / RATE as i64;
        let from = c.times.began(f.timecode, period, now);
        c.vesper
            .take(n, from.checked_sub(SHOWN_AGO).unwrap_or(from))
    });
    let ch = |k: usize, i: usize| {
        f.audio
            .get(k)
            .map_or(0.0, |v| v.get(i).copied().unwrap_or(0.0))
    };
    let mut out_l = vec![0f32; n];
    let mut out_r = vec![0f32; n];
    let mut solo_l = vec![0f32; n];
    let mut solo_r = vec![0f32; n];
    let any_solo = c.strips.iter().any(|s| s.solo);
    let step = 1.0 / n as f32;
    for s in &mut c.strips {
        let (f0, f1, b0, b1) = (s.cur_fader, s.fader, s.cur_bus, s.bus);
        for i in 0..n {
            let (l, r) = match &s.route {
                SoundRoute::Vesper => vesper.as_ref().map_or((0.0, 0.0), |v| (v[i][0], v[i][1])),
                SoundRoute::Channels(k) => (ch(*k, i), ch(*k + 1, i)),
                SoundRoute::Silent => (0.0, 0.0),
            };
            let t = (i + 1) as f32 * step;
            let g = f0 + (f1 - f0) * t;
            let b = b0 + (b1 - b0) * t;
            s.meter.add(l * g, r * g);
            out_l[i] += l * b;
            out_r[i] += r * b;
            if s.solo {
                solo_l[i] += l * g;
                solo_r[i] += r * g;
            }
        }
        s.cur_fader = f1;
        s.cur_bus = b1;
    }
    let (m0, m1) = (c.cur_master, c.master);
    for i in 0..n {
        let t = (i + 1) as f32 * step;
        let m = m0 + (m1 - m0) * t;
        out_l[i] = (out_l[i] * m).clamp(-1.0, 1.0);
        out_r[i] = (out_r[i] * m).clamp(-1.0, 1.0);
    }
    c.cur_master = m1;
    // Cantor's desk: its stream bus (and the vertical version's bus), crossfaded in or out.
    let desk_on = c.cantor_on && rate_ok;
    let v_out = (c.vertical_own && (desk_on || c.desk_v.x > 0.0)).then(|| {
        let (mut l, mut r) = (out_l.clone(), out_r.clone());
        c.desk_v.over(&mut l, &mut r, desk_on);
        (l, r)
    });
    if c.desk.over(&mut out_l, &mut out_r, desk_on) {
        tracing::info!("Transept sound: Cantor's sound stopped: Transept's own mix");
    }
    // Solos are the desk's while it mixes: the monitor is the stream.
    let any_solo = any_solo && !c.cantor_on;
    for i in 0..n {
        c.master_meter.add(out_l[i], out_r[i]);
        if any_solo {
            c.monitor_meter.add(solo_l[i], solo_r[i]);
        } else {
            c.monitor_meter.add(out_l[i], out_r[i]);
        }
    }
    c.mixed = true;
    let seq = c.monitor_seq;
    c.monitor_seq += n as u64;
    if let Some(tx) = c.monitor.as_ref().filter(|t| t.receiver_count() > 0) {
        let (l, r) = if any_solo {
            (&solo_l, &solo_r)
        } else {
            (&out_l, &out_r)
        };
        let _ = tx.send(Arc::new(monitor_chunk(any_solo, f.sample_rate, seq, l, r)));
    }
    let sinks = Sink::ready(&mut c.sinks, f.timecode);
    let vsinks = Sink::ready(&mut c.vsinks, f.timecode);
    if sinks.is_empty() && vsinks.is_empty() {
        return;
    }
    drop(guard);
    let sound = |l: Vec<f32>, r: Vec<f32>| {
        TappedFrame::sound(
            vec![l, r],
            f.sample_rate,
            f.frame_rate,
            f.timecode,
            f.timestamp,
        )
    };
    let frame = sound(out_l, out_r);
    let vframe = v_out.map(|(l, r)| sound(l, r));
    for gw in sinks {
        gw.send(&frame);
    }
    for gw in vsinks {
        gw.send(vframe.as_ref().unwrap_or(&frame));
    }
}

/// Queues a block of the desk's buses (the desk's output thread): the stream bus, then the
/// vertical version's bus when it has its own.
fn desk_block(core: &Mutex<Core>, pairs: &[[&[f32]; 2]], rate: u32) {
    let mut c = lock(core);
    if rate as usize != RATE {
        if !c.desk_rate_warned {
            c.desk_rate_warned = true;
            tracing::warn!(
                rate,
                "Transept sound: Cantor's desk isn't at Vesper's rate: left out"
            );
        }
        return;
    }
    let on = c.cantor_on;
    let c = &mut *c;
    for (bus, pair) in [&mut c.desk, &mut c.desk_v].into_iter().zip(pairs) {
        if !on && bus.x == 0.0 {
            // Not taken yet (the tap was just made) or no more: kept short.
            bus.queue.buf.clear();
        }
        bus.queue.push(pair[0], pair[1]);
    }
}

/// A monitor chunk: the header (the frames' own `rate`, which may not be Vesper's), then the
/// frames as 16-bit stereo (clipped).
fn monitor_chunk(solo: bool, rate: u32, sequence: u64, l: &[f32], r: &[f32]) -> Vec<u8> {
    let h = TranseptMonitorHeader {
        flags: if solo { TRANSEPT_MONITOR_SOLO } else { 0 },
        channels: 2,
        rate,
        sequence,
    };
    let mut out = Vec::with_capacity(TRANSEPT_MONITOR_HEADER_LEN + l.len() * 4);
    out.extend_from_slice(&h.to_bytes());
    let pcm = |v: f32| ((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for (a, b) in l.iter().zip(r) {
        out.extend_from_slice(&pcm(*a));
        out.extend_from_slice(&pcm(*b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(id: &str, route: SoundRoute, db: f64, muted: bool, solo: bool) -> Strip {
        let g = gain(db);
        Strip {
            id: id.into(),
            route,
            fader: g,
            bus: if muted { 0.0 } else { g },
            solo,
            cur_fader: g,
            cur_bus: if muted { 0.0 } else { g },
            meter: Meter::default(),
        }
    }

    fn frame(channels: Vec<Vec<f32>>) -> TappedFrame {
        TappedFrame::sound(channels, RATE as u32, (30, 1), 0, 0)
    }

    #[test]
    fn the_monitor_is_the_solo_else_the_mix() {
        let n = 1600;
        let (tx, mut rx) = broadcast::channel(4);
        let core = Mutex::new(Core {
            strips: vec![
                strip("card", SoundRoute::Channels(0), 0.0, false, false),
                strip("camera:a", SoundRoute::Channels(2), 0.0, true, true),
            ],
            master: 1.0,
            cur_master: 1.0,
            monitor: Some(tx),
            ..Core::default()
        });
        let f = frame(vec![
            vec![0.25; n],
            vec![0.25; n],
            vec![0.5; n],
            vec![0.5; n],
        ]);
        mix_frame(&core, &f, Instant::now());
        let c = rx.try_recv().unwrap();
        let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!(
            (h.flags, h.channels, h.rate, h.sequence),
            (TRANSEPT_MONITOR_SOLO, 2, 48_000, 0)
        );
        assert_eq!(pcm.len(), n * 4);
        // The soloed camera (muted in the stream): 0.5.
        assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), 16384);
        // Nothing soloed: the stream mix (the card alone, the camera muted).
        lock(&core).strips[1].solo = false;
        mix_frame(&core, &f, Instant::now());
        let c = rx.try_recv().unwrap();
        let (h, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!((h.flags, h.sequence), (0, n as u64));
        assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), 8192);
        // Program sound at another rate than Vesper's: the header says the samples' rate.
        let f = TappedFrame::sound(vec![vec![0.25; n], vec![0.25; n]], 44_100, (30, 1), 0, 0);
        mix_frame(&core, &f, Instant::now());
        let c = rx.try_recv().unwrap();
        let (h, _) = TranseptMonitorHeader::decode(&c).unwrap();
        assert_eq!(h.rate, 44_100);
    }

    /// A tone of `f` Hz, `n` samples of it from the `from`th on.
    fn tone(f: f32, level: f32, from: usize, n: usize) -> Vec<f32> {
        let turn = std::f32::consts::TAU * f / RATE as f32;
        (from..from + n)
            .map(|i| ((i % RATE) as f32 * turn).sin() * level)
            .collect()
    }

    /// The stream with the desk's tone (440 Hz, 0.5) over the own mix (the same tone, 0.125),
    /// frame by frame: `comes` says whether the desk sent anything in the frame's time.
    fn over_the_desk(frames: usize, comes: impl Fn(usize) -> bool) -> Vec<f32> {
        let (mut bus, mut out) = (DeskBus::default(), Vec::new());
        let queued = tone(440.0, 0.5, 0, PRIME);
        bus.queue.push(&queued, &queued);
        let mut sent = PRIME;
        for k in 0..frames {
            if comes(k) {
                // (It stood still: it goes on where it was.)
                let b = tone(440.0, 0.5, sent, N);
                bus.queue.push(&b, &b);
                sent += N;
            }
            let mut l = tone(440.0, 0.125, k * N, N);
            let mut r = l.clone();
            bus.over(&mut l, &mut r, true);
            out.extend(l);
        }
        out
    }

    /// The most a sample is off from where a tone of 440 Hz goes on from the two before.
    fn click(x: &[f32]) -> f32 {
        let c = 2.0 * (std::f32::consts::TAU * 440.0 / RATE as f32).cos();
        x.windows(3)
            .map(|w| (w[2] - (c * w[1] - w[0])).abs())
            .fold(0.0, f32::max)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| v.abs().max(m))
    }

    /// The desk's sound stops for good: the own mix within a frame of the queue's end, with
    /// neither a gap nor a click.
    #[test]
    fn a_desk_that_stops_fades_to_the_own_mix_at_once() {
        let out = over_the_desk(40, |k| k < 20);
        assert!(
            (peak(&out[10 * N..20 * N]) - 0.5).abs() < 0.01,
            "the desk's"
        );
        // (What was queued is played; it ends in frame 20.)
        assert!((peak(&out[21 * N..]) - 0.125).abs() < 0.01, "the own mix");
        assert!(click(&out) < 0.01, "a click of {}", click(&out));
        for w in out[N..].chunks(RATE / 220) {
            assert!(peak(w) > 0.1, "a gap");
        }
    }

    /// Whatever is left when it runs dry, a sample or nearly a frame.
    #[test]
    fn it_fades_out_over_what_is_left() {
        for left in [0, 1, 7, 200, FADE_OUT, N - 1] {
            let mut bus = DeskBus::default();
            let b = tone(440.0, 0.5, 0, 6 * N + left);
            bus.queue.push(&b, &b);
            let mut out = Vec::new();
            for k in 0..8 {
                if k == 0 {
                    bus.queue.primed = true;
                    bus.x = 1.0;
                }
                // (Not one that keeps it short.)
                let q = bus
                    .queue
                    .buf
                    .split_off((N + PRIME).min(bus.queue.buf.len()));
                let mut l = tone(440.0, 0.125, k * N, N);
                let mut r = l.clone();
                let stopped = bus.over(&mut l, &mut r, true);
                assert_eq!(stopped, k == 6, "{left} left, frame {k}");
                bus.queue.buf.extend(q);
                out.extend(l);
            }
            assert!(
                click(&out) < 0.03,
                "{left} left: a click of {}",
                click(&out)
            );
            assert!((peak(&out[7 * N..]) - 0.125).abs() < 0.01);
        }
    }

    /// A stop shorter than the queue isn't heard; one a little longer is one change to the own
    /// mix and one back, and a desk that falters all the time stays away for longer and longer.
    #[test]
    fn a_faltering_desk_does_not_go_back_and_forth() {
        let changes = |out: &[f32]| {
            let desk: Vec<bool> = out.chunks(N).map(|w| peak(w) > 0.3).collect();
            desk.windows(2).filter(|w| w[0] != w[1]).count()
        };
        let once = over_the_desk(60, |k| k != 30);
        // (The first frame is the fade to the desk.)
        assert_eq!(changes(&once[N..]), 2, "away and back");
        assert!(click(&once) < 0.01, "a click of {}", click(&once));
        let back = once.chunks(N).rposition(|w| peak(w) < 0.3).unwrap() - 30;
        assert!((8..=14).contains(&back), "back after {back} frames");
        // One frame missing in every 20, for 20 seconds: 30 times.
        let falters = over_the_desk(600, |k| k % 20 != 19);
        assert!(changes(&falters) <= 12, "{} changes", changes(&falters));
        assert!(click(&falters) < 0.02, "a click of {}", click(&falters));
    }

    /// A desk that starts silent isn't taken before it sounds, one that stays so after 3 s.
    #[test]
    fn a_desk_that_starts_is_taken_once_it_sounds() {
        for (sounds_at, taken_at) in [(15, 15), (1000, 90)] {
            let mut bus = DeskBus::default();
            bus.renew();
            bus.queue.push(&[0.0; PRIME], &[0.0; PRIME]);
            let mut peaks = Vec::new();
            for k in 0..110 {
                let b = tone(440.0, if k < sounds_at { 0.0 } else { 0.5 }, k * N, N);
                bus.queue.push(&b, &b);
                let mut l = tone(440.0, 0.125, k * N, N);
                let mut r = l.clone();
                bus.over(&mut l, &mut r, true);
                peaks.push(peak(&l));
            }
            let own = |p: &f32| (p - 0.125).abs() < 0.01;
            let first = peaks.iter().position(|p| !own(p)).unwrap();
            assert!(first.abs_diff(taken_at) <= 1, "taken at {first}");
        }
    }

    /// The desk's clock runs apart from the program's by a thousandth, far more than any two do:
    /// for two minutes its sound neither stops nor clicks.
    #[test]
    fn a_desk_on_its_own_clock_never_runs_dry() {
        for apart in [-0.001, 0.001] {
            let mut bus = DeskBus::default();
            let mut sent = 0;
            let mut before = vec![0.0; 2];
            for k in 0..30 * 120 {
                let due = ((k + 1) as f64 * N as f64 * (1.0 + apart)) as usize + PRIME;
                let b = tone(440.0, 0.5, sent, due - sent);
                sent = due;
                bus.queue.push(&b, &b);
                let mut l = vec![0.0; N];
                let mut r = l.clone();
                assert!(
                    !bus.over(&mut l, &mut r, true),
                    "{apart}: stopped, frame {k}"
                );
                if k == 5 {
                    before = l[N - 2..].to_vec();
                } else if k > 5 {
                    before.extend(l);
                    let off = click(&before);
                    assert!(off < 0.02, "{apart}: a click of {off}, frame {k}");
                    before.drain(..N);
                }
            }
        }
    }

    /// The desk let go of while its sound is there: the usual fade.
    #[test]
    fn letting_go_of_the_desk_is_a_fade() {
        let mut bus = DeskBus::default();
        let mut out = Vec::new();
        for k in 0..20 {
            let b = tone(440.0, 0.5, k * N, if k == 0 { N + PRIME } else { N });
            bus.queue.push(&b, &b);
            let mut l = vec![0.0; N];
            let mut r = l.clone();
            bus.over(&mut l, &mut r, k < 10);
            out.extend(l);
        }
        assert!(peak(&out[10 * N..11 * N]) > 0.4);
        assert!(peak(&out[11 * N..12 * N]) > 0.2, "not cut off");
        assert_eq!(peak(&out[14 * N..]), 0.0);
    }

    /// The stream mixed in Cantor, the desk's sound not there: Transept's own mix, not silence.
    #[test]
    fn a_dry_desk_leaves_transept_s_own_mix() {
        let n = 1600;
        let core = Mutex::new(Core {
            strips: vec![strip("card", SoundRoute::Channels(0), 0.0, false, false)],
            master: 1.0,
            cur_master: 1.0,
            cantor_on: true,
            vertical_own: true,
            ..Core::default()
        });
        let card = vec![0.5f32; n];
        let f = frame(vec![card.clone(), card]);
        mix_frame(&core, &f, Instant::now());
        assert_eq!(lock(&core).master_meter.take().0, -6.0, "the own mix");
        // The desk's sound queued: the stream is the desk's, once it is faded to.
        let quiet = vec![0.25f32; n + PRIME];
        for _ in 0..5 {
            desk_block(&core, &[[&quiet, &quiet]], RATE as u32);
            lock(&core).master_meter.take();
            mix_frame(&core, &f, Instant::now());
        }
        assert_eq!(lock(&core).master_meter.take().0, -12.0, "the desk's");
    }

    #[test]
    fn gains_and_meters() {
        assert_eq!(gain(TRANSEPT_SOUND_MIN_DB), 0.0);
        assert!((gain(-6.0) - 0.501).abs() < 0.01);
        let mut m = Meter::default();
        for _ in 0..100 {
            m.add(0.5, -0.25);
        }
        assert_eq!(m.take(), (-6.0, -6.0));
        assert_eq!(m.take(), (TRANSEPT_SOUND_MIN_DB, TRANSEPT_SOUND_MIN_DB));
    }

    #[test]
    fn mixes_levels_mutes_and_solos() {
        let n = 1600;
        let core = Mutex::new(Core {
            strips: vec![
                // The card at 0 dB, a camera at −6 dB muted but soloed, Vesper at 0 dB.
                strip("card", SoundRoute::Channels(0), 0.0, false, false),
                strip("camera:a", SoundRoute::Channels(2), -6.0, true, true),
                strip("vesper", SoundRoute::Vesper, 0.0, false, false),
            ],
            master: 1.0,
            cur_master: 1.0,
            ..Core::default()
        });
        // Vesper's queue: more than a frame, from the frame's time on.
        let (now, more) = (Instant::now(), vec![0.25f32; n + PRIME]);
        lock(&core)
            .vesper
            .push(&more, &more, now - FRAME_LAG - SHOWN_AGO);
        let card = vec![0.25f32; n];
        let cam = vec![0.5f32; n];
        let f = frame(vec![card.clone(), card, cam.clone(), cam]);
        mix_frame(&core, &f, now);
        let mut c = lock(&core);
        assert!(c.mixed);
        // The master: the card and Vesper (the camera is muted): 0.5 → −6 dBFS.
        assert_eq!(c.master_meter.take().0, -6.0);
        // The monitor: the soloed camera after its fader: 0.5 × 0.5 → −12 dBFS.
        assert_eq!(c.monitor_meter.take().0, -12.0);
        // Its meter moves though muted.
        assert_eq!(c.strips[1].meter.take().0, -12.0);
        assert_eq!(c.vesper.buf.len(), PRIME, "a frame's worth taken");
    }

    /// A sound whose samples say when they are heard: the milliseconds since `t0`, over 1000.
    fn saw(from_ms: f64, samples: usize) -> Vec<f32> {
        let ms = |i: usize| from_ms + i as f64 * 1000.0 / RATE as f64;
        (0..samples).map(|i| (ms(i) / 1000.0) as f32).collect()
    }

    const N: usize = RATE / 30;
    const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 30);

    /// A gateway gets no sound of program frames from before its first picture.
    #[test]
    fn a_gateway_s_sound_begins_with_its_first_picture() {
        let Some((ff, _)) = media::sending::encoder_for(idn_open_protocol::codec::Codec::H264)
        else {
            eprintln!("SKIPPED: no H.264 encoder on this machine");
            return;
        };
        let gw = Arc::new(Gateway::new(ff));
        let mut sinks = Vec::new();
        Sink::add(&mut sinks, &gw);
        assert!(Sink::ready(&mut sinks, 1000).is_empty(), "no picture yet");
        sinks[0].from = Some(2000);
        assert!(Sink::ready(&mut sinks, 1999).is_empty(), "from before it");
        assert_eq!(Sink::ready(&mut sinks, 2000).len(), 1);
        assert_eq!(Sink::ready(&mut sinks, 5).len(), 1, "stamps that step back");
        drop(gw);
        assert!(Sink::ready(&mut sinks, 3000).is_empty());
        assert!(sinks.is_empty(), "gone");
        // Stepped back between its first picture and its first sound: not for long.
        let Some((ff, _)) = media::sending::encoder_for(idn_open_protocol::codec::Codec::H264)
        else {
            return;
        };
        let gw = Arc::new(Gateway::new(ff));
        Sink::add(&mut sinks, &gw);
        sinks[0].from = Some(2000);
        let left_out = (0..).take_while(|t| Sink::ready(&mut sinks, *t).is_empty());
        assert_eq!(left_out.count() as u32, Sink::WAITS);
    }

    /// However far ahead of its time the sound comes (the output's latency), a frame has what is
    /// heard while it is shown.
    #[test]
    fn a_frame_has_the_sound_heard_at_its_time() {
        let t0 = Instant::now();
        for latency in [20u64, 60, 150] {
            let mut q = Timed::default();
            let mut sent = 0;
            for k in 0..30u32 {
                // (A frame is mixed about a frame after its time.)
                let from = t0 + FRAME * k;
                let due = from + FRAME + Duration::from_millis(latency);
                while t0 + Duration::from_millis(10 * (sent + 1)) <= due {
                    let b = saw(10.0 * sent as f64, 480);
                    q.push(&b, &b, t0 + Duration::from_millis(10 * sent));
                    sent += 1;
                }
                let got = q.take(N, from);
                let want = f64::from(k) / 30.0;
                for i in [0, N - 1] {
                    let want = want + i as f64 / RATE as f64;
                    let off = (f64::from(got[i][0]) - want) * 1000.0;
                    assert!(off.abs() < 0.1, "{latency} ms, frame {k}: {off} ms off");
                }
            }
        }
    }

    /// The stream mix of Vesper's sound for 10 s, 30 frames a second: per frame how far its sound
    /// is off its place (ms) and how much of it is silent (ms). `stamp` moves the stamp of the
    /// frame that begins at so many seconds, `late` says how late (ms) it comes.
    fn streamed(stamp: impl Fn(f64) -> f64, late: impl Fn(u32) -> f64) -> Vec<(f64, f64)> {
        let (tx, mut rx) = broadcast::channel(4);
        let core = Mutex::new(Core {
            strips: vec![strip("vesper", SoundRoute::Vesper, 0.0, false, false)],
            master: 1.0,
            cur_master: 1.0,
            monitor: Some(tx),
            ..Core::default()
        });
        let t0 = Instant::now();
        // The sound says the time (over a second) and is never silent.
        let says = |t: f64| (0.1 + 0.8 * t.rem_euclid(1.0)) as f32;
        let (mut sent, mut out, mut came) = (0u32, Vec::new(), 0.0f64);
        for k in 0..300u32 {
            let begins = 1.0 + f64::from(k) / 30.0;
            // (Frames come one after the other, however late.)
            came = came.max(begins + FRAME_LAG.as_secs_f64() + late(k) / 1000.0);
            while f64::from(sent) * 0.01 <= came + 0.02 {
                let from = f64::from(sent) * 0.01;
                let b: Vec<f32> = (0..480)
                    .map(|i| says(from + f64::from(i) / RATE as f64))
                    .collect();
                lock(&core)
                    .vesper
                    .push(&b, &b, t0 + Duration::from_secs_f64(from));
                sent += 1;
            }
            let mut f = frame(vec![vec![0.0; N]; 2]);
            f.timecode = ((1_798_000_000.0 + stamp(begins)) * 1e7) as i64 + (begins * 1e7) as i64;
            mix_frame(&core, &f, t0 + Duration::from_secs_f64(came));
            let c = rx.try_recv().unwrap();
            let (_, pcm) = TranseptMonitorHeader::decode(&c).unwrap();
            let left = pcm
                .chunks(4)
                .map(|b| f64::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0);
            let (mut off, mut silent) = (0.0f64, 0);
            for (i, v) in left.enumerate() {
                if v < 0.05 {
                    silent += 1;
                    continue;
                }
                let want = begins - SHOWN_AGO.as_secs_f64() + i as f64 / RATE as f64;
                let d = (v - 0.1) / 0.8 - want.rem_euclid(1.0);
                let d = (d + 0.5).rem_euclid(1.0) - 0.5;
                // (Where the second turns, a resampled value lies anywhere between.)
                if want.rem_euclid(1.0) > 0.01 && want.rem_euclid(1.0) < 0.99 && d.abs() > off.abs()
                {
                    off = d;
                }
            }
            out.push((off * 1000.0, f64::from(silent) * 1000.0 / RATE as f64));
        }
        out
    }

    /// Some jitter as of a busy machine: most frames 0 to 8 ms late, some 30, now and then one 150.
    fn busy(k: u32) -> f64 {
        let r = k.wrapping_mul(2_654_435_761) >> 16;
        match r % 100 {
            0 => 150.0,
            1..=9 => 30.0,
            r => f64::from(r % 9),
        }
    }

    /// Frames that come late by all sorts of times: the sound stays where it is.
    #[test]
    fn late_frames_do_not_move_the_sound() {
        let all = streamed(|_| 0.0, |k| if k < 5 { f64::from(k) } else { busy(k) });
        for (k, (off, silent)) in all.into_iter().enumerate() {
            // (The first frames say where the time stamps are; what they were off is eased.)
            let most = if k < 60 { 9.0 } else { 1.0 };
            assert!(off.abs() < most, "frame {k}: {off} ms off");
            assert!(k == 0 || silent == 0.0, "frame {k}: silent {silent} ms");
        }
    }

    /// The clock the time stamps come from is set, by little or a lot: the sound goes on, and is
    /// within 10 ms of its place after a quarter of a second, in it after 5 s (eased). No more
    /// of it is lost than the frames right after the step are late.
    #[test]
    fn a_clock_that_is_set_does_not_silence_or_move_the_sound() {
        const STEP: usize = 120;
        for step in [
            0.02, 0.04, 0.3, 5.0, 3600.0, -0.02, -0.04, -0.3, -5.0, -3600.0,
        ] {
            // (On time, and at places of the jitter around its longest delay.)
            let at = (0..200_000).find(|k| busy(k + 15) == 150.0).unwrap();
            for from in
                std::iter::once(None).chain([1, 8, 13, 14, 15, 16, 22].map(|i| Some(at + i)))
            {
                let late = |k: u32| match from {
                    Some(from) if k as usize > STEP - 30 => busy(from + k - STEP as u32),
                    _ => 0.0,
                };
                // (After one that is very late those that waited behind it are late too.)
                let waits =
                    |k: u32| (0..8).map(move |j| late(k - j) - f64::from(j) * 1000.0 / 30.0);
                let here = (0..8)
                    .flat_map(|i| waits(STEP as u32 + i))
                    .fold(0.0, f64::max);
                let all = streamed(|t| if t < 5.0 { 0.0 } else { step }, late);
                let quiet: f64 = all[1..].iter().map(|f| f.1).sum();
                assert!(
                    quiet <= here + 1.0,
                    "{step} s, {here} ms late: silent {quiet} ms"
                );
                let last = |ms: f64| all.iter().rposition(|f| f.0.abs() > ms).unwrap_or(0);
                assert!(
                    last(10.5) < STEP + 8,
                    "{step} s, {here} ms late: {}",
                    last(10.5)
                );
                assert!(
                    last(2.5) < STEP + 150,
                    "{step} s, {here} ms late: {}",
                    last(2.5)
                );
            }
        }
    }

    /// Frames that from now on all come later than the constant says: in their place again after
    /// half a second, not silent.
    #[test]
    fn frames_that_all_come_later_are_believed() {
        let all = streamed(|_| 0.0, |k| if k < 120 { 0.0 } else { 800.0 });
        let quiet: f64 = all[10..].iter().map(|f| f.1).sum();
        assert!(quiet <= 1700.0, "silent for {quiet} ms");
        assert!(all[180..].iter().all(|f| f.1 == 0.0), "{all:?}");
    }

    /// A sound card 200 ppm fast, for two minutes: never far from its time, nothing missing and
    /// no step in it.
    #[test]
    fn a_drifting_sound_card_is_followed_without_a_step() {
        let t0 = Instant::now();
        let (mut q, mut sent, fast) = (Timed::default(), 0u64, 1.0002);
        // Left tells the time, right is a tone: a step in it would bend it more than it bends.
        let turn = std::f32::consts::TAU * 440.0 / RATE as f32;
        let tone = |i: u64| ((i % RATE as u64) as f32 * turn).sin() * 0.5;
        let mut before = Vec::new();
        for k in 0..30 * 120u32 {
            let from = t0 + FRAME * k;
            let due = (from + FRAME - t0).as_secs_f64() + 0.02;
            while (sent + 1) as f64 * 0.01 / fast <= due {
                // (The samples count the card's own time.)
                let l = saw(10.0 * sent as f64, 480);
                let r: Vec<f32> = (0..480).map(|i| tone(sent * 480 + i)).collect();
                q.push(
                    &l,
                    &r,
                    t0 + Duration::from_secs_f64(sent as f64 * 0.01 / fast),
                );
                sent += 1;
            }
            let got = q.take(N, from);
            let off = f64::from(got[0][0]) / fast - f64::from(k) / 30.0;
            assert!(off.abs() < 0.0025, "frame {k}: {off} s off");
            before.extend(got.iter().map(|s| s[1]));
            for w in before.windows(3) {
                let bend = (w[0] - 2.0 * w[1] + w[2]).abs();
                assert!(bend < 1.2 * 0.5 * turn * turn, "frame {k}: bent by {bend}");
            }
            before.drain(..before.len() - 2);
        }
    }

    /// The frames move against the sound, as when the site's clock takes over: it is in its new
    /// place at once, and neither the way there nor a pause before it is a click.
    #[test]
    fn frames_that_move_do_not_click() {
        let t0 = Instant::now();
        let turn = std::f32::consts::TAU * 740.0 / RATE as f32;
        for moved in [-50i64, -40, -33, -14, -11, 11, 14, 33, 50] {
            // (Wherever in the tone it happens.)
            for phase in 0..16 {
                let tone = |i: usize| (i as f32 * turn + phase as f32 * 0.4).sin() * 0.5;
                let mut q = Timed::default();
                for b in 0..100 {
                    let x: Vec<f32> = (0..480).map(|i| tone(b * 480 + i)).collect();
                    q.push(&x, &x, t0 + Duration::from_millis(10 * b as u64));
                }
                let mut out = Vec::new();
                for k in 0..20u32 {
                    let by = if k < 10 { 0 } else { moved };
                    let from = Duration::from_millis((100 + by) as u64) + FRAME * k;
                    out.extend(q.take(N, t0 + from).iter().map(|s| s[0]));
                }
                let clicks = out.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs());
                let most = clicks.fold(0.0, f32::max);
                assert!(most < 0.01, "{moved} ms, phase {phase}: {most}");
                let last = q.at.unwrap().duration_since(t0).as_secs_f64();
                let due = 0.1 + moved as f64 / 1000.0 + 20.0 / 30.0;
                // (After a pause of a whole frame the last 7 ms of 40 are eased.)
                let near = if moved == -40 { 0.007 } else { 0.0025 };
                assert!(
                    (last - due).abs() < near,
                    "{moved} ms: at {last}, not {due}"
                );
            }
        }
    }

    /// The display away and back, an output that stood still, one that got faster: silence where
    /// there is nothing, and the sound at its time from then on.
    #[test]
    fn a_hole_is_silent_and_the_sound_comes_back_at_its_time() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let put = |q: &mut Timed, from: u64, to: u64| {
            for ms in (from..to).step_by(10) {
                let b = saw(ms as f64, 480);
                q.push(&b, &b, at(ms));
            }
        };
        let mut q = Timed::default();
        assert_eq!(q.take(480, t0), vec![[0.0; 2]; 480], "nothing yet");
        // The first sound is only heard later than this frame.
        put(&mut q, 100, 200);
        assert_eq!(q.take(480, at(20)), vec![[0.0; 2]; 480]);
        let got = q.take(480, at(100));
        assert!((got[479][0] - 0.11).abs() < 0.0005, "{}", got[479][0]);
        // A hole of 100 ms, then sound again.
        put(&mut q, 300, 400);
        // (Blended over 5 ms where it goes on elsewhere.)
        assert_eq!(q.take(480, at(250))[479], [0.0; 2]);
        assert!((q.take(480, at(350))[479][0] - 0.36).abs() < 0.0005);
        // Run dry, and back after more than a second.
        q.take(RATE / 10, at(360));
        assert_eq!(q.take(480, at(460))[0], [0.0; 2]);
        put(&mut q, 2000, 2100);
        assert!((q.take(480, at(2050))[479][0] - 2.06).abs() < 0.0005);
        // Heard 30 ms sooner than said before: the newer word.
        put(&mut q, 2070, 2200);
        assert!((q.take(480, at(2120))[479][0] - 2.13).abs() < 0.0005);
        // Frames that stopped for long: at most a second is kept.
        put(&mut q, 2200, 5000);
        assert!(q.buf.len() <= RATE);
        assert!((q.take(480, at(4900))[479][0] - 4.91).abs() < 0.0005);
    }
}

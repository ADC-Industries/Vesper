//! A screen's sound on a sound card (plan §3, "Audio out"; optional, off by default): the
//! source's sound, as it arrives, on the screen's `MosaicSound` device (an HDMI output, a
//! card's line out) at its level, through the `audio` crate (`idn-audio`: ALSA, WASAPI).
//!
//! - One [`audio::AudioEngine`] per sound card ([`SoundOut`]), shared by the screens playing
//!   on it (each screen one source of that engine's mix, its level and mute as the source's).
//! - The source's receiver hands every sound block to the rings of the screens playing it
//!   ([`Ring::push`]: stereo, at the source's rate). The engine thread reads a ring
//!   ([`RingSource`]), resampled to the bus rate by linear interpolation at a rate nudged by up
//!   to ±[`MAX_CORRECTION`] to keep about [`TARGET`] buffered, so the sender's and the card's
//!   clocks never drift apart audibly. Empty (a gap, a lost source), it is silent and waits for
//!   [`TARGET`] again. It never blocks the engine thread (`try_lock` only).
//! - Not done here: a wall's group delay (frame sync is lane D5's) and lip sync finer than
//!   the buffer (the sound is played as it arrives, about [`TARGET`] after it).

use audio::{AudioEngine, BlockCtx, EngineConfig, SourceParams};
use output::LiveSound;
use protocol::mosaic::MosaicSound;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// The sound kept buffered, seconds.
pub const TARGET: f64 = 0.08;
/// Sound beyond this is dropped (a stalled card, a burst), seconds.
pub const MAX_BUFFER: f64 = 0.5;
/// The largest rate correction.
pub const MAX_CORRECTION: f64 = 0.005;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[derive(Default)]
struct RingInner {
    rate: u32,
    frames: VecDeque<[f32; 2]>,
    dropped: u64,
}

/// A screen's sound on its way from the receiver to the sound card (see the module docs).
#[derive(Default)]
pub struct Ring {
    inner: Mutex<RingInner>,
}

impl Ring {
    /// A block of the source's sound arrived (the receiver's thread): kept as stereo (a mono
    /// source on both sides, the first two channels of more).
    pub fn push(&self, s: &LiveSound) {
        if s.sample_rate == 0 || s.channels.is_empty() {
            return;
        }
        let left = &s.channels[0];
        let right = s.channels.get(1).unwrap_or(left);
        let mut r = lock(&self.inner);
        if r.rate != s.sample_rate {
            r.frames.clear();
            r.rate = s.sample_rate;
        }
        r.frames
            .extend(left.iter().zip(right.iter()).map(|(l, r)| [*l, *r]));
        let max = (MAX_BUFFER * s.sample_rate as f64) as usize;
        if r.frames.len() > max {
            let extra = r.frames.len() - max;
            r.frames.drain(..extra);
            r.dropped += extra as u64;
        }
    }

    /// Frames buffered and their rate.
    pub fn buffered(&self) -> (usize, u32) {
        let r = lock(&self.inner);
        (r.frames.len(), r.rate)
    }
}

/// Reads a [`Ring`] on the engine thread, resampled to the bus rate (see the module docs).
pub struct RingSource {
    ring: Arc<Ring>,
    /// Fractional read position into the ring's first frames.
    pos: f64,
    /// Playing (else waiting for [`TARGET`] buffered).
    playing: bool,
}

impl RingSource {
    /// Reads `ring`.
    pub fn new(ring: Arc<Ring>) -> RingSource {
        RingSource {
            ring,
            pos: 0.0,
            playing: false,
        }
    }
}

impl audio::Source for RingSource {
    fn channels(&self) -> usize {
        2
    }

    fn render(&mut self, out: &mut [f32], ctx: &BlockCtx) -> bool {
        let Ok(mut r) = self.ring.inner.try_lock() else {
            // The receiver is pushing: silence for this block rather than waiting.
            return true;
        };
        if r.rate == 0 {
            return true;
        }
        let rate = r.rate as f64;
        let target = TARGET * rate;
        if !self.playing {
            if (r.frames.len() as f64) < target {
                return true;
            }
            self.playing = true;
            self.pos = 0.0;
        }
        // Steer towards the target: more buffered, read a little faster.
        let error = (r.frames.len() as f64 - target) / target;
        let correction = (error * MAX_CORRECTION).clamp(-MAX_CORRECTION, MAX_CORRECTION);
        let step = rate / audio::SAMPLE_RATE as f64 * (1.0 + correction);
        for f in 0..ctx.frames {
            let i = self.pos as usize;
            if i + 1 >= r.frames.len() {
                // Ran dry: silence until it fills again.
                self.playing = false;
                r.frames.clear();
                self.pos = 0.0;
                return true;
            }
            let k = (self.pos - i as f64) as f32;
            let (a, b) = (r.frames[i], r.frames[i + 1]);
            out[f * 2] = a[0] + (b[0] - a[0]) * k;
            out[f * 2 + 1] = a[1] + (b[1] - a[1]) * k;
            self.pos += step;
        }
        let used = (self.pos as usize).min(r.frames.len());
        r.frames.drain(..used);
        self.pos -= used as f64;
        true
    }
}

/// The box's sound cards (`GET sound/devices`), as the `audio` crate lists them, unopened.
pub fn devices() -> protocol::MosaicSoundDevices {
    protocol::MosaicSoundDevices {
        devices: audio::device::cards()
            .into_iter()
            .map(|c| protocol::MosaicSoundDevice {
                id: c.id,
                name: c.name,
                channels: c.channels,
                default: c.default,
            })
            .collect(),
    }
}

/// The sound cards in use, one engine each, shared by the screens playing on them.
#[derive(Default)]
pub struct SoundOut {
    engines: Mutex<HashMap<String, Weak<AudioEngine>>>,
    ids: AtomicU64,
}

impl SoundOut {
    /// No card open yet.
    pub fn new() -> Arc<SoundOut> {
        Arc::new(SoundOut {
            engines: Mutex::default(),
            ids: AtomicU64::new(1),
        })
    }

    /// The engine playing on `device`, started when none is.
    fn engine(&self, device: &str) -> Arc<AudioEngine> {
        let mut engines = lock(&self.engines);
        engines.retain(|_, w| w.strong_count() > 0);
        if let Some(e) = engines.get(device).and_then(Weak::upgrade) {
            return e;
        }
        let e = Arc::new(AudioEngine::start(EngineConfig {
            device: device.to_string(),
            ..Default::default()
        }));
        let st = e.status();
        match &st.detail {
            Some(why) => tracing::warn!(device, "sound card: {why}"),
            None => tracing::info!(device, open = %st.open, "sound card open"),
        }
        engines.insert(device.to_string(), Arc::downgrade(&e));
        e
    }

    /// Plays `ring` on `sound`'s device at its level.
    pub fn play(&self, sound: &MosaicSound, ring: Arc<Ring>) -> ScreenSound {
        let engine = self.engine(&sound.device);
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        engine.add_source(id, Box::new(RingSource::new(ring)), params(sound), 0.05);
        ScreenSound {
            engine,
            id,
            sound: sound.clone(),
        }
    }
}

fn params(sound: &MosaicSound) -> SourceParams {
    SourceParams {
        gain_db: sound.volume_db.clamp(-60.0, 12.0) as f64,
        muted: sound.mute,
        ..Default::default()
    }
}

/// A screen's sound playing (dropping it fades it out).
pub struct ScreenSound {
    engine: Arc<AudioEngine>,
    id: u64,
    sound: MosaicSound,
}

impl ScreenSound {
    /// The settings it plays with.
    pub fn sound(&self) -> &MosaicSound {
        &self.sound
    }

    /// A new level or mute on the same device (another device: play anew).
    pub fn set_level(&mut self, sound: &MosaicSound) {
        self.engine.set_params(self.id, params(sound));
        self.sound = sound.clone();
    }

    /// Why the card can't play, if it can't.
    pub fn problem(&self) -> Option<String> {
        self.engine.status().detail
    }
}

impl Drop for ScreenSound {
    fn drop(&mut self) {
        self.engine.remove_source(self.id, 0.05);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::Source;
    use std::time::Instant;

    fn block(rate: u32, frames: usize, v: f32) -> LiveSound {
        LiveSound {
            sample_rate: rate,
            timecode: 0,
            channels: vec![vec![v; frames]],
        }
    }

    fn ctx(frames: usize) -> BlockCtx {
        BlockCtx {
            sample: 0,
            heard_at: Instant::now(),
            frames,
        }
    }

    #[test]
    fn waits_for_the_buffer_then_plays_mono_on_both_sides() {
        let ring = Arc::new(Ring::default());
        let mut src = RingSource::new(ring.clone());
        let mut out = vec![0.0; 480 * 2];
        ring.push(&block(48_000, 1000, 0.5));
        src.render(&mut out, &ctx(480));
        assert!(out.iter().all(|s| *s == 0.0), "under the target: silent");
        ring.push(&block(48_000, 4000, 0.5));
        src.render(&mut out, &ctx(480));
        assert!(out.iter().all(|s| (*s - 0.5).abs() < 1e-6), "both sides");
        let (left, _) = ring.buffered();
        assert!((4000..=4600).contains(&left), "about a block read: {left}");
    }

    #[test]
    fn resamples_another_rate_and_goes_silent_when_dry() {
        let ring = Arc::new(Ring::default());
        let mut src = RingSource::new(ring.clone());
        // 44.1 kHz: 4410 frames are 100 ms, a little more than the target.
        ring.push(&block(44_100, 4410, 0.25));
        let mut out = vec![0.0; 480 * 2];
        src.render(&mut out, &ctx(480));
        assert!((out[0] - 0.25).abs() < 1e-6);
        let (left, rate) = ring.buffered();
        assert_eq!(rate, 44_100);
        // 480 bus frames at 48 kHz are about 441 source frames.
        assert!((3960..=3975).contains(&left), "read {}", 4410 - left);
        let mut long = vec![0.0; 48_000 * 2];
        src.render(&mut long, &ctx(48_000));
        assert_eq!(long[long.len() - 1], 0.0, "dry: silent");
        assert_eq!(ring.buffered().0, 0);
    }

    #[test]
    fn a_stalled_card_doesnt_queue_sound_without_end() {
        let ring = Ring::default();
        for _ in 0..100 {
            ring.push(&block(48_000, 4800, 0.1));
        }
        assert_eq!(ring.buffered().0, (MAX_BUFFER * 48_000.0) as usize);
    }
}

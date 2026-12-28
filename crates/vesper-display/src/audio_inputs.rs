//! The audio inputs' devices and their place in the mix.

use crate::data::ShowData;
use audio::capture::{CaptureState, Capturer, Feed, FeedSource};
use audio::{AudioEngine, Route, SourceParams};
use model::{AudioInput, AudioInputId, InputSource};
use protocol::{AudioInputDeviceState, AudioInputLevels};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
pub use vesper_core::change::{ConfigError, check_revision, revision};
pub use vesper_show::audio_inputs::*;

/// Fade when an input is turned on or off, seconds.
pub const FADE: f64 = 0.05;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The mixer parameters of an input: its document's level (or `level_db`), mute and routes.
pub fn params_of(input: &AudioInput, level_db: Option<f64>) -> SourceParams {
    let a = &input.audio;
    SourceParams {
        group: crate::sound::GROUP_INPUTS,
        gain_db: level_db
            .unwrap_or(a.volume_db)
            .clamp(crate::sound::MIN_DB, crate::sound::MAX_DB),
        muted: a.muted,
        routes: a
            .channels
            .iter()
            .map(|r| Route {
                source: r.source,
                dest: r.dest,
                gain_db: r.gain_db,
                muted: r.muted,
            })
            .collect(),
    }
}

/// Channels to capture for an input: up to the highest one its routes read (two, as a
/// stereo pair, without routes).
pub fn channels_of(input: &AudioInput) -> usize {
    input
        .audio
        .channels
        .iter()
        .map(|r| r.source as usize + 1)
        .max()
        .unwrap_or(2)
        .clamp(1, audio::MAX_CHANNELS)
}

static SOURCE_ID: AtomicU64 = AtomicU64::new(1 << 59);

struct Running {
    device: String,
    channels: usize,
    feed: Arc<Feed>,
    capturer: Capturer,
    /// Its engine source ID (new for each device opened).
    source: u64,
    /// The parameters it plays with while it is in the mix.
    mixed: Option<SourceParams>,
}

/// The inputs' devices and their place in the mix (see the [module docs](self)).
#[derive(Default)]
pub struct Runtime {
    running: Mutex<HashMap<AudioInputId, Running>>,
}

impl Runtime {
    /// Keeps a device open for every input of `data` bound to one, with the channels its
    /// routes read: a device or channel change opens it again (out of the mix until the
    /// next [`Runtime::sync`]); an input that is gone or unbound closes its device.
    pub fn configure(&self, engine: &AudioEngine, data: &ShowData) {
        let want: HashMap<AudioInputId, (String, usize)> = data
            .audio_inputs
            .iter()
            .filter_map(|i| match binding_of(data, i.id)? {
                InputSource::Device { name } => Some((i.id, (name.clone(), channels_of(i)))),
                _ => None,
            })
            .collect();
        let mut running = lock(&self.running);
        let stale: Vec<AudioInputId> = running
            .iter()
            .filter(|(id, r)| {
                want.get(id)
                    .is_none_or(|(d, c)| *d != r.device || *c != r.channels)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some(r) = running.remove(&id) {
                if r.mixed.is_some() {
                    engine.remove_source(r.source, FADE);
                }
                // Closed on a thread of its own (a slow device must not hold up the show
                // actor); the same device, opened again below with other channels, waits for
                // that close (see `Capturer::close_detached`).
                r.capturer.close_detached();
            }
        }
        for (id, (device, channels)) in want {
            running.entry(id).or_insert_with(|| {
                let feed = Feed::new(channels);
                Running {
                    capturer: Capturer::start(&device, feed.clone()),
                    device,
                    channels,
                    feed,
                    source: SOURCE_ID.fetch_add(1, Ordering::Relaxed),
                    mixed: None,
                }
            });
        }
    }

    /// Puts the inputs that are on in `live` into the mix with their parameters, and takes the
    /// others out (faded over [`FADE`]).
    pub fn sync(
        &self,
        engine: &AudioEngine,
        data: &ShowData,
        live: &HashMap<AudioInputId, LiveInput>,
    ) {
        let mut running = lock(&self.running);
        for (id, r) in running.iter_mut() {
            let want = live.get(id).filter(|l| l.on).and_then(|l| {
                let doc = data.audio_inputs.iter().find(|i| i.id == *id)?;
                Some(params_of(doc, l.level_db))
            });
            match (&r.mixed, want) {
                (None, Some(p)) => {
                    engine.add_source(
                        r.source,
                        Box::new(FeedSource::new(r.feed.clone())),
                        p.clone(),
                        FADE,
                    );
                    r.mixed = Some(p);
                }
                (Some(old), Some(p)) if *old != p => {
                    engine.set_params(r.source, p.clone());
                    r.mixed = Some(p);
                }
                (Some(_), None) => {
                    engine.remove_source(r.source, FADE);
                    r.mixed = None;
                }
                _ => {}
            }
        }
    }

    /// The inputs' devices and why they don't run.
    pub fn devices_now(
        &self,
    ) -> std::collections::BTreeMap<AudioInputId, (AudioInputDeviceState, Option<String>)> {
        (lock(&self.running).iter())
            .map(|(id, r)| {
                let state = match r.capturer.state() {
                    CaptureState::Starting => (AudioInputDeviceState::Starting, None),
                    CaptureState::Running => (AudioInputDeviceState::Running, None),
                    CaptureState::Failing(w) => (AudioInputDeviceState::Failing, Some(w)),
                    CaptureState::Missing(w) => (AudioInputDeviceState::Missing, Some(w)),
                };
                (*id, state)
            })
            .collect()
    }

    /// The meters of the inputs whose device runs (their peaks start over).
    pub fn levels(&self) -> Vec<AudioInputLevels> {
        let running = lock(&self.running);
        let mut out: Vec<AudioInputLevels> = running
            .iter()
            .filter(|(_, r)| {
                matches!(
                    r.capturer.state(),
                    CaptureState::Running | CaptureState::Failing(_)
                )
            })
            .map(|(id, r)| AudioInputLevels {
                id: *id,
                levels: r.feed.take_levels(),
            })
            .collect();
        out.sort_by_key(|l| l.id.0);
        out
    }

    /// The capture devices of this machine, for `GET /audio-input-devices`.
    pub fn devices() -> Vec<protocol::AudioInputDeviceInfo> {
        audio::capture::input_devices()
            .into_iter()
            .map(|d| protocol::AudioInputDeviceInfo {
                name: d.name,
                description: d.description,
                channels: d.channels,
                default: d.default,
                busy: d.busy,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::ChannelRoute;

    #[test]
    fn channels_follow_the_routes() {
        let mut i = AudioInput::default();
        assert_eq!(channels_of(&i), 2);
        i.audio.channels = vec![
            ChannelRoute {
                source: 2,
                dest: 0,
                ..ChannelRoute::default()
            },
            ChannelRoute {
                source: 2,
                dest: 1,
                ..ChannelRoute::default()
            },
        ];
        assert_eq!(channels_of(&i), 3);
        let p = params_of(&i, Some(-200.0));
        assert_eq!(p.gain_db, crate::sound::MIN_DB);
        assert_eq!(p.group, crate::sound::GROUP_INPUTS);
        assert_eq!(p.routes.len(), 2);
    }
}

//! Audio inputs: live sound of the machine's capture devices, mixed into the program bus.
//!
//! - **Documents** (`/audio-inputs`): a logical input ("Pastor's mic", `portable/audioInput`:
//!   name, level, mute, channel routes) and this machine's binding of it
//!   (`machine/audioInputBinding`: a capture device, `{"type": "device", "name"}`, a name from
//!   `GET /audio-input-devices`). Planned here against the current [`ShowData`] like the video
//!   inputs ([`crate::inputs`]); the show actor persists and swaps them in. IDN sources are not
//!   offered for audio inputs (a live source's sound plays with it on the video-input layer).
//! - **Devices** ([`Runtime::configure`]): every bound input's device is kept open (through
//!   [`audio::capture::Capturer`]) whether the input is on or off, so turning it on is
//!   immediate and Oriel's meter shows the device's sound before anyone turns it on. A device
//!   that is missing, unplugged or taken is `missing` with why in the state's
//!   `audio.inputs`, tried again every 2 s, and back on its own when it returns. A device
//!   no longer wanted closes on a thread of its own, never on the show actor.
//! - **On, off, level** ([`LiveInput`] in [`crate::show::ShowState::audio_inputs`]): audio
//!   input actions and the `audioInput` command turn an input on or off and set its level (the
//!   document's level until one is set). An input whose `mode` is On is turned on when the
//!   server starts and when its document is loaded or changed to On ([`mode_on`]); Off does
//!   nothing, and AutoOn / AutoOff (tied to video inputs) are stored but not supported yet
//!   (Off). An input turned on stays on until it is turned off,
//!   or until the audio layer is cleared (`clearAll`, a clear of the audio layer or of
//!   everything, a clear group with those targets), as audio cues are. Delayed actions wait in
//!   `ShowState::pending` and are cancelled as other actions are (see [`crate::show`]).
//! - **Mixing** ([`Runtime::sync`]): an input that is on plays through a
//!   [`audio::capture::FeedSource`] in the group [`crate::sound::GROUP_INPUTS`] (its own fader:
//!   `setVolume` / `setMute` with `target: "audioInputs"`), with its level, mute and channel
//!   routes, faded in and out over [`FADE`]. Latency: see [`audio::capture`] (about 40 ms
//!   from the microphone to a sound card's output).

use crate::config::{body_object, decode, not_found, put};
use crate::data::ShowData;
use crate::store::DocWrite;
use audio::capture::{CaptureState, Capturer, Feed, FeedSource};
use audio::{AudioEngine, Route, SourceParams};
use model::{
    AudioInput, AudioInputBinding, AudioInputId, DocumentKind, InputSource, sort_key_between,
};
use protocol::{
    ApiError, AudioInputDeviceState, AudioInputEntry, AudioInputLevels, AudioInputState,
    DocumentChange, ErrorCode,
};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
pub use vesper_core::change::{ConfigError, check_revision, revision};

/// Longest input name, characters.
pub const MAX_NAME: usize = 64;
/// Fade when an input is turned on or off, seconds.
pub const FADE: f64 = 0.05;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- documents ----------------------------------------------------------------------------------

/// A change of the audio inputs.
#[derive(Clone, Debug)]
pub enum AudioInputOp {
    /// `POST /audio-inputs` (partial JSON, optional `source`).
    Create(Value),
    /// `PUT /audio-inputs/{id}` (the whole input; `source` absent / `null` = unbound).
    Update {
        /// The input.
        id: AudioInputId,
        /// Body.
        body: Value,
        /// `If-Match` revision.
        if_match: Option<String>,
    },
    /// `DELETE /audio-inputs/{id}` (the input and its binding).
    Delete {
        /// The input.
        id: AudioInputId,
        /// `If-Match` revision.
        if_match: Option<String>,
    },
}

/// What a successful change returns.
#[derive(Clone, Debug)]
pub enum AudioInputResult {
    /// The created / updated input.
    Input(Box<AudioInputEntry>),
    /// The input was deleted.
    Deleted,
}

/// A validated change, ready to persist and apply.
#[derive(Debug)]
pub struct AudioInputPlan {
    /// Inputs after the change.
    pub audio_inputs: Vec<AudioInput>,
    /// Bindings after the change.
    pub bindings: Vec<AudioInputBinding>,
    /// Files to write / delete, in order.
    pub writes: Vec<DocWrite>,
    /// `documentChanged` events to send once applied.
    pub changes: Vec<(DocumentKind, uuid::Uuid, DocumentChange)>,
    /// The response.
    pub result: AudioInputResult,
}

/// This box's binding of `input` (`None`: unbound).
pub fn binding_of(data: &ShowData, input: AudioInputId) -> Option<&InputSource> {
    data.audio_input_bindings
        .iter()
        .find(|b| b.input == input)
        .map(|b| &b.source)
        .filter(|s| **s != InputSource::Unknown)
}

/// An input with its binding and revision.
pub fn entry(input: &AudioInput, source: Option<&InputSource>) -> AudioInputEntry {
    AudioInputEntry {
        revision: revision(&(input, source)),
        input: input.clone(),
        source: source.cloned(),
    }
}

/// Every input of this box, in order, with its binding.
pub fn entries(data: &ShowData) -> Vec<AudioInputEntry> {
    data.audio_inputs
        .iter()
        .map(|v| entry(v, binding_of(data, v.id)))
        .collect()
}

/// A free "Microphone N" name.
fn next_name(data: &ShowData) -> String {
    (1..)
        .map(|n| format!("Microphone {n}"))
        .find(|n| {
            !data
                .audio_inputs
                .iter()
                .any(|v| v.name.trim().eq_ignore_ascii_case(n))
        })
        .expect("a free name")
}

/// Takes `source` out of a body: `None` when absent or `null` (unbound); a capture device only.
fn take_source(m: &mut serde_json::Map<String, Value>) -> Result<Option<InputSource>, ApiError> {
    let Some(v) = m.remove("source").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let s: InputSource = serde_json::from_value(v)
        .map_err(|e| ApiError::invalid("source", format!("not a source: {e}")))?;
    let InputSource::Device { name } = s else {
        return Err(ApiError::invalid(
            "source",
            "an audio input takes a capture device of this machine (`{\"type\": \"device\", \"name\"}`), or null to unbind",
        ));
    };
    let t = name.trim();
    if t.is_empty() || t.chars().count() > crate::inputs::MAX_SOURCE {
        return Err(ApiError::invalid(
            "source",
            format!(
                "give a device name (1–{} characters)",
                crate::inputs::MAX_SOURCE
            ),
        ));
    }
    Ok(Some(InputSource::Device { name: t.into() }))
}

/// An input's name (trimmed), level and channel routes checked (a create, an update, and
/// an imported input: [`crate::look_import`]).
pub(crate) fn check(v: &mut AudioInput) -> Result<(), ApiError> {
    v.name = v.name.trim().to_string();
    if v.name.is_empty() || v.name.chars().count() > MAX_NAME {
        return Err(ApiError::invalid(
            "name",
            format!("give the input a name (1–{MAX_NAME} characters)"),
        ));
    }
    let db = v.audio.volume_db;
    if !db.is_finite() || !(crate::sound::MIN_DB..=crate::sound::MAX_DB).contains(&db) {
        return Err(ApiError::invalid(
            "audio.volumeDb",
            "the level must be −96 – 12 dB",
        ));
    }
    if let Some(r) = v.audio.channels.iter().find(|r| {
        r.source as usize >= audio::MAX_CHANNELS || r.dest as usize >= audio::MAX_CHANNELS
    }) {
        return Err(ApiError::invalid(
            "audio.channels",
            format!(
                "channel {} → {}: channels are 0 – {}",
                r.source,
                r.dest,
                audio::MAX_CHANNELS - 1
            ),
        ));
    }
    Ok(())
}

/// The binding writes for `input` going from `old` to `new`.
fn bind(
    input: AudioInputId,
    old: Option<&InputSource>,
    new: Option<InputSource>,
    plan: &mut AudioInputPlan,
) -> Result<(), ConfigError> {
    if old == new.as_ref() {
        return Ok(());
    }
    let stored = plan.bindings.iter().any(|b| b.input == input);
    plan.bindings.retain(|b| b.input != input);
    let kind = DocumentKind::AudioInputBinding;
    match new {
        Some(source) => {
            let b = AudioInputBinding {
                input,
                source,
                ..AudioInputBinding::default()
            };
            plan.writes.push(put(&b)?);
            let change = if stored {
                DocumentChange::Changed
            } else {
                DocumentChange::Added
            };
            plan.changes.push((kind, input.0, change));
            plan.bindings.push(b);
        }
        None if stored => {
            plan.writes
                .push(DocWrite::delete::<AudioInputBinding>(input.0));
            plan.changes.push((kind, input.0, DocumentChange::Removed));
        }
        None => {}
    }
    Ok(())
}

/// Plans a change (no side effects).
pub fn plan(data: &ShowData, op: AudioInputOp) -> Result<AudioInputPlan, ConfigError> {
    let mut p = AudioInputPlan {
        audio_inputs: data.audio_inputs.clone(),
        bindings: data.audio_input_bindings.clone(),
        writes: Vec::new(),
        changes: Vec::new(),
        result: AudioInputResult::Deleted,
    };
    let revised = |id: AudioInputId, if_match: &Option<String>| {
        let old = data.audio_inputs.iter().find(|v| v.id == id);
        let src = binding_of(data, id);
        check_revision(
            old.map(|v| (v, src)).as_ref(),
            |(v, s)| serde_json::to_value(entry(v, *s)).unwrap_or_default(),
            if_match,
            "this audio input",
        )?;
        let old = old.ok_or_else(|| not_found("audio input", id.0))?;
        Ok::<_, ConfigError>((old, src))
    };
    p.result = match op {
        AudioInputOp::Create(body) => {
            let mut m = body_object(body)?;
            let id = match m.get("id").and_then(Value::as_str) {
                Some(s) => s
                    .parse::<uuid::Uuid>()
                    .map_err(|_| ApiError::invalid("id", "id must be a UUID"))?,
                None => uuid::Uuid::new_v4(),
            };
            if data.audio_inputs.iter().any(|v| v.id.0 == id) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("audio input {id} already exists"),
                )
                .into());
            }
            if m.get("name")
                .and_then(Value::as_str)
                .is_none_or(|n| n.trim().is_empty())
            {
                m.insert("name".into(), Value::String(next_name(data)));
            }
            if !m.contains_key("sortKey") {
                let last = data.audio_inputs.iter().map(|v| v.sort_key.as_str()).max();
                m.insert(
                    "sortKey".into(),
                    Value::String(sort_key_between(last, None)),
                );
            }
            m.remove("import");
            let source = take_source(&mut m)?;
            let mut v: AudioInput = decode(m, id, "audio input")?;
            check(&mut v)?;
            p.writes.push(put(&v)?);
            p.changes
                .push((DocumentKind::AudioInput, v.id.0, DocumentChange::Added));
            p.audio_inputs.push(v.clone());
            bind(v.id, None, source.clone(), &mut p)?;
            AudioInputResult::Input(Box::new(entry(&v, source.as_ref())))
        }
        AudioInputOp::Update { id, body, if_match } => {
            let (old, old_source) = revised(id, &if_match)?;
            let mut m = body_object(body)?;
            let source = take_source(&mut m)?;
            let mut v: AudioInput = decode(m, id.0, "audio input")?;
            if v.sort_key.is_empty() {
                v.sort_key = old.sort_key.clone();
            }
            check(&mut v)?;
            if v != *old {
                p.writes.push(put(&v)?);
                p.changes
                    .push((DocumentKind::AudioInput, v.id.0, DocumentChange::Changed));
            }
            if let Some(slot) = p.audio_inputs.iter_mut().find(|x| x.id == id) {
                *slot = v.clone();
            }
            bind(id, old_source, source.clone(), &mut p)?;
            AudioInputResult::Input(Box::new(entry(&v, source.as_ref())))
        }
        AudioInputOp::Delete { id, if_match } => {
            revised(id, &if_match)?;
            // The binding goes first: an interrupted delete leaves an unbound input, never a
            // binding of nothing.
            if data.audio_input_bindings.iter().any(|b| b.input == id) {
                p.writes.push(DocWrite::delete::<AudioInputBinding>(id.0));
                p.changes.push((
                    DocumentKind::AudioInputBinding,
                    id.0,
                    DocumentChange::Removed,
                ));
                p.bindings.retain(|b| b.input != id);
            }
            p.writes.push(DocWrite::delete::<AudioInput>(id.0));
            p.changes
                .push((DocumentKind::AudioInput, id.0, DocumentChange::Removed));
            p.audio_inputs.retain(|v| v.id != id);
            AudioInputResult::Deleted
        }
    };
    Ok(p)
}

// ---- live state ---------------------------------------------------------------------------------

/// An audio input in the show ([`crate::show::ShowState::audio_inputs`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LiveInput {
    /// In the mix.
    pub on: bool,
    /// The level an action set, dB (`None`: the document's).
    pub level_db: Option<f64>,
}

/// The inputs whose mode is On (they start when the server starts, and when their document
/// is loaded or changed to On). Off does nothing; AutoOn and AutoOff (tied to video inputs)
/// are kept in the document but not supported yet: they count as Off.
pub fn mode_on(data: &ShowData) -> std::collections::HashSet<AudioInputId> {
    data.audio_inputs
        .iter()
        .filter(|i| i.mode == model::AudioInputMode::On)
        .map(|i| i.id)
        .collect()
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

// ---- the devices --------------------------------------------------------------------------------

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

    /// The protocol view of every input, in order.
    pub fn states(
        &self,
        data: &ShowData,
        live: &HashMap<AudioInputId, LiveInput>,
    ) -> Vec<AudioInputState> {
        let running = lock(&self.running);
        data.audio_inputs
            .iter()
            .map(|i| {
                let l = live.get(&i.id).copied().unwrap_or_default();
                let (device, detail) = match running.get(&i.id).map(|r| r.capturer.state()) {
                    None => (AudioInputDeviceState::Unbound, None),
                    Some(CaptureState::Starting) => (AudioInputDeviceState::Starting, None),
                    Some(CaptureState::Running) => (AudioInputDeviceState::Running, None),
                    Some(CaptureState::Failing(w)) => (AudioInputDeviceState::Failing, Some(w)),
                    Some(CaptureState::Missing(w)) => (AudioInputDeviceState::Missing, Some(w)),
                };
                AudioInputState {
                    id: i.id,
                    on: l.on,
                    level_db: l
                        .level_db
                        .unwrap_or(i.audio.volume_db)
                        .clamp(crate::sound::MIN_DB, crate::sound::MAX_DB),
                    device,
                    detail,
                }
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

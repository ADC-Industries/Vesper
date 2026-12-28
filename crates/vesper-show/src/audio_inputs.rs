//! The audio inputs of the show state; their devices are `vesper-display`'s.

use crate::data::ShowData;
use model::{AudioInputId, InputSource};
use protocol::{AudioInputDeviceState, AudioInputState};
use std::collections::HashMap;
pub use vesper_core::change::{ConfigError, check_revision, revision};

/// This box's binding of `input` (`None`: unbound).
pub fn binding_of(data: &ShowData, input: AudioInputId) -> Option<&InputSource> {
    data.audio_input_bindings
        .iter()
        .find(|b| b.input == input)
        .map(|b| &b.source)
        .filter(|s| **s != InputSource::Unknown)
}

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

/// The protocol view of every input of `data`, in order; `devices`: what the display says of
/// their devices ([`Runtime::devices_now`]).
pub fn states(
    data: &ShowData,
    live: &HashMap<AudioInputId, LiveInput>,
    devices: &std::collections::BTreeMap<AudioInputId, (AudioInputDeviceState, Option<String>)>,
) -> Vec<AudioInputState> {
    (data.audio_inputs.iter())
        .map(|i| {
            let l = live.get(&i.id).copied().unwrap_or_default();
            let (device, detail) =
                (devices.get(&i.id).cloned()).unwrap_or((AudioInputDeviceState::Unbound, None));
            AudioInputState {
                id: i.id,
                on: l.on,
                level_db: l
                    .level_db
                    .unwrap_or(i.audio.volume_db)
                    .clamp(crate::playout::MIN_DB, crate::playout::MAX_DB),
                device,
                detail,
            }
        })
        .collect()
}

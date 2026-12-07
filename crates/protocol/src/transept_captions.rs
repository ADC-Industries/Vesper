//! Transept's **captions** (`/api/v1/transept/captions`, capability `transeptCaptions`): lines
//! put into the stream's and the recordings' video as CEA-608 closed captions, shown in the
//! picture as a band over every scene, or both. The lines come from Vesper's live captions
//! (the same transcription the screens show) and from an operator typing one. Admins set them
//! up; operators turn them on and off and type lines. See the README, "Captions".

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Roll-up lines shown in the picture, at most.
pub const TRANSEPT_CAPTION_LINES_MAX: u8 = 3;

/// The longest quiet time before captions clear, seconds (0: never).
pub const TRANSEPT_CAPTION_CLEAR_MAX_S: u32 = 60;

/// The longest line an operator types, characters.
pub const TRANSEPT_CAPTION_TEXT_MAX: usize = 200;

/// Where captions go when they are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptCaptionsMode {
    /// Not set up: captions can't be turned on.
    #[default]
    Off,
    /// Closed captions (CEA-608) in the stream's and the recordings' video.
    Closed,
    /// Shown in the picture, a band over every scene.
    Picture,
    /// Both.
    Both,
}

impl TranseptCaptionsMode {
    /// Closed captions go into the video.
    pub fn closed(self) -> bool {
        matches!(self, Self::Closed | Self::Both)
    }

    /// Captions are drawn in the picture.
    pub fn picture(self) -> bool {
        matches!(self, Self::Picture | Self::Both)
    }
}

/// Where the lines come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptCaptionsSource {
    /// Vesper's live captions (their final lines), and lines an operator types.
    #[default]
    Vesper,
    /// Only lines an operator types.
    Manual,
}

/// The captions' setup (admins), kept with Transept's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCaptions {
    /// Where captions go when they are on.
    pub mode: TranseptCaptionsMode,
    /// Where the lines come from.
    pub source: TranseptCaptionsSource,
    /// Roll-up lines shown in the picture (1–[`TRANSEPT_CAPTION_LINES_MAX`]). Closed captions
    /// are always two roll-up rows (the engine's).
    pub lines: u8,
    /// Seconds without a new line before the captions clear, in the picture and in the
    /// closed captions (0: never; at most [`TRANSEPT_CAPTION_CLEAR_MAX_S`]).
    pub clear_after_s: u32,
}

impl Default for TranseptCaptions {
    fn default() -> Self {
        TranseptCaptions {
            mode: TranseptCaptionsMode::Off,
            source: TranseptCaptionsSource::Vesper,
            lines: 2,
            clear_after_s: 6,
        }
    }
}

/// The captions now, in the Transept status (`TranseptStatus::captions`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCaptionsStatus {
    /// The setup.
    pub settings: TranseptCaptions,
    /// Turned on by an operator (kept across restarts; nothing goes out while the mode is
    /// `off`).
    pub on: bool,
    /// The lines on now, oldest first (at most `settings.lines`; empty after
    /// `clearAfterS` quiet seconds, or while captions are off).
    #[serde(default)]
    pub lines: Vec<String>,
    /// The last line sent (kept after the lines clear; absent before the first one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_line: Option<String>,
    /// Why captions in the picture can't be shown (the engine refused the layer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// `PUT /api/v1/transept/captions/on` (operators): captions on or off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptCaptionsOn {
    /// On (`true`) or off.
    pub on: bool,
}

/// `POST /api/v1/transept/captions/line` (operators): a line typed, 1–
/// [`TRANSEPT_CAPTION_TEXT_MAX`] characters, without control characters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCaptionLine {
    /// The line.
    pub text: String,
}

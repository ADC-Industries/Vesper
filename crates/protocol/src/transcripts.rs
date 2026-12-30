//! **Transcripts of recordings** (`/api/v1/transcripts`, capability `transcripts`): the speech
//! of a recording in the media library written out with its times, made by the server itself
//! and only when a person asks. See the README, "Transcripts of recordings".

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The language that means "whichever is spoken" (the speech model tells).
pub const TRANSCRIPT_LANGUAGE_AUTO: &str = "auto";

/// `GET /transcripts`: what this server can do now, and what it is making.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptsStatus {
    /// Transcripts can be made here (kept ones can be read either way).
    pub available: bool,
    /// Why not, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Why nothing is made right now (a service is on, …), in a sentence: a new one is refused
    /// and those under way are paused until it is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub busy: Option<String>,
    /// The speech models, and which are on this server.
    pub models: Vec<TranscriptModel>,
    /// The languages to offer (any other code the speech model knows works too).
    pub languages: Vec<TranscriptLanguage>,
    /// The model being downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub download: Option<TranscriptDownload>,
    /// Why the last download ended without its model, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub download_problem: Option<String>,
    /// The transcripts being made and waiting, in their order, then the last ones ended.
    pub jobs: Vec<TranscriptJob>,
}

/// A speech model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptModel {
    /// Its name (`small.en`).
    pub name: String,
    /// Its download, MB.
    pub size_mb: u32,
    /// What it suits, in a few words.
    pub note: String,
    /// It understands English only.
    pub english_only: bool,
    /// It is on this server.
    pub installed: bool,
}

/// A language to offer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptLanguage {
    /// Its code (`en`).
    pub code: String,
    /// Its name in English.
    pub name: String,
}

/// A speech model on its way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptDownload {
    /// The model.
    pub model: String,
    /// Bytes here so far.
    pub downloaded: u64,
    /// Its size, bytes (when known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub size: Option<u64>,
}

/// Where a transcript being made is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranscriptJobState {
    /// Its turn hasn't come.
    Queued,
    /// Under way (paused while [`TranscriptsStatus::busy`]).
    Running,
    /// Made.
    Done,
    /// It couldn't be made.
    Failed,
    /// Stopped by a person.
    Cancelled,
}

/// A transcript being made, or the end of one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptJob {
    /// Its number (from 1 at each start of the server).
    pub job: u64,
    /// The media library's item.
    pub item: String,
    /// The track it is of (null: a recording's whole sound, a file's first sound track).
    #[serde(default)]
    pub track: Option<u32>,
    /// The language asked for (`auto` until one was heard).
    pub language: String,
    /// The speech model.
    pub model: String,
    /// Where it is.
    pub state: TranscriptJobState,
    /// How far through, 0 to 1.
    pub progress: f32,
    /// The last of the text so far.
    #[serde(default)]
    pub text: String,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `GET /transcripts/items/{item}`: a sound, video or recording of the media library, as its
/// transcripts go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptItem {
    /// The media library's id.
    pub item: String,
    /// Its title.
    pub title: String,
    /// A multitrack recording of the desk (else a sound or video file).
    pub recording: bool,
    /// Its length, seconds (null: not known).
    #[serde(default)]
    pub seconds: Option<f64>,
    /// A recording's tracks, or the sound tracks of a file with several, for a transcript of
    /// one of them. A file's first one's is kept with `track` null.
    #[serde(default)]
    pub tracks: Vec<TranscriptTrack>,
    /// The transcripts kept.
    #[serde(default)]
    pub kept: Vec<TranscriptKept>,
    /// Why none can be made of it, in a sentence (a video without sound, a picture).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// A track of a recording, or a file's sound track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptTrack {
    /// Its number here (not its desk channel).
    pub track: u32,
    /// Its name (a file's that says none: its language or number, "Track 2: Spanish").
    pub name: String,
}

/// A transcript kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptKept {
    /// The track it is of (null: a recording's whole sound, a file's first sound track).
    #[serde(default)]
    pub track: Option<u32>,
    /// Its language.
    pub language: String,
}

/// `POST /transcripts/items/{item}/transcript`: make one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MakeTranscript {
    /// The language spoken (`en` when absent; `auto`: the speech model tells).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub language: Option<String>,
    /// The speech model (absent: the best one on this server for the language).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    /// One track (absent: a recording's whole sound, a file's first sound track).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub track: Option<u32>,
    /// Made anew although one is kept, which it replaces.
    #[serde(default)]
    #[ts(optional, as = "Option<bool>")]
    pub again: bool,
}

/// `GET /transcripts/items/{item}/transcript`: a transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecordingTranscript {
    /// The media library's item.
    pub item: String,
    /// The track it is of (null: a recording's whole sound, a file's first sound track).
    #[serde(default)]
    pub track: Option<u32>,
    /// The language it was heard in.
    pub language: String,
    /// The speech model that made it.
    pub model: String,
    /// When it was made (ms since 1970).
    pub made_ms: i64,
    /// Its lines, in order.
    pub lines: Vec<TranscriptLine>,
}

/// A line of a transcript and where it is in the sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptLine {
    /// Where it starts, ms.
    pub start_ms: u64,
    /// Where it ends, ms.
    pub end_ms: u64,
    /// The words.
    pub text: String,
}

/// `GET /transcripts/items/{item}/sound`: its sound to listen to on the client's computer, in
/// pieces (`…/sound/{index}`, each a sound file of its own: Ogg Opus or WAV).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSound {
    /// Its length, seconds.
    pub seconds: f64,
    /// A piece's length, seconds (the last one ends with the sound).
    pub piece_seconds: f64,
    /// How many pieces.
    pub pieces: u32,
}

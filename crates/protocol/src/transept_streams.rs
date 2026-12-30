//! Vesper Transept's **streams and recording** (`/api/v1/transept/streams`, `…/recording`,
//! `…/recordings`): the program sent live to RTMP, RTMPS and SRT destinations (a YouTube or
//! Facebook preset, or any server), and recorded to the server's disk, the cameras on their
//! own beside it (ISO) if asked. See the README, "Transept" ▸ "Streams" and "Recording".
//!
//! A destination's **stream key** is a secret: it is written (`PutTranseptDestination::key`)
//! but never read back; a destination says only whether it has one and its last 4 characters.

use crate::{RecordingContainer, StreamEncoder};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// At most this many stream destinations on one box.
pub const TRANSEPT_MAX_DESTINATIONS: usize = 16;

/// Where a destination sends: fills in its ingest URLs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StreamService {
    /// Any RTMP, RTMPS or SRT server: the URL as given.
    #[default]
    Custom,
    /// YouTube Live over RTMPS: `url` defaults to its primary ingest
    /// ([`YOUTUBE_INGEST`]) and `backupUrl`, when `backup` is on, to its backup ingest
    /// ([`YOUTUBE_BACKUP_INGEST`]); the stream key from YouTube Studio.
    YouTube,
    /// Facebook Live over RTMPS: `url` defaults to [`FACEBOOK_INGEST`]; the stream key from
    /// Facebook's Live Producer.
    Facebook,
}

/// YouTube's primary RTMPS ingest (the key is appended as `/KEY`).
pub const YOUTUBE_INGEST: &str = "rtmps://a.rtmps.youtube.com:443/live2";
/// YouTube's backup RTMPS ingest.
pub const YOUTUBE_BACKUP_INGEST: &str = "rtmps://b.rtmps.youtube.com:443/live2?backup=1";
/// Facebook's RTMPS ingest.
pub const FACEBOOK_INGEST: &str = "rtmps://live-api-s.facebook.com:443/rtmp";

/// How good a stream or recording is. The bit rate follows the program format: the
/// numbers below are for 1920 × 1080 at 30 fps, scaled by the picture's size, and by 1.5
/// above 30 fps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StreamQuality {
    /// A slow upload: streams 3 Mbit/s, recordings 8.
    Low,
    /// Streams 4.5 Mbit/s, recordings 12.
    #[default]
    Standard,
    /// Streams 6 Mbit/s, recordings 20.
    High,
    /// Streams 9 Mbit/s, recordings 40.
    Best,
}

/// A stream destination as `GET` gives it (never its key).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptDestination {
    /// UUID.
    pub id: String,
    /// Its name ("YouTube", "Church website").
    pub name: String,
    /// The service it is (fills in its URLs).
    pub service: StreamService,
    /// The ingest URL, `rtmp://`, `rtmps://` or `srt://` (an SRT URL's query values are
    /// shown as `***`).
    pub url: String,
    /// A second ingest it is sent to at the same time (a platform's backup ingest), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub backup_url: Option<String>,
    /// It has a stream key.
    pub key_set: bool,
    /// The key's last 4 characters, to tell keys apart (only when the key is longer than 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key_hint: Option<String>,
    /// How good it is (its bit rate).
    pub quality: StreamQuality,
    /// The bit rate goes down while the upload can't keep up and back up after a good minute
    /// (never under 1.5 Mbit/s).
    pub adaptive: bool,
    /// Ticked for **Go live**: `POST /transept/streams/live` without a list starts these.
    pub selected: bool,
    /// Which picture it sends: the program, or the vertical version (absent: the program).
    #[serde(default, skip_serializing_if = "crate::StreamMix::is_main")]
    #[ts(optional, as = "Option<crate::StreamMix>")]
    pub mix: crate::StreamMix,
}

/// `POST /api/v1/transept/streams/destinations`, `PUT …/{id}` (admins): a destination,
/// whole but for its key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptDestination {
    /// Its name.
    pub name: String,
    /// The service it is (fills in its URLs).
    #[serde(default)]
    pub service: StreamService,
    /// The ingest URL; absent or empty for YouTube and Facebook: their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
    /// Send to a backup ingest too: YouTube's own, or `backupUrl`.
    #[serde(default)]
    pub backup: bool,
    /// The backup ingest's URL (YouTube: absent for its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub backup_url: Option<String>,
    /// The stream key: absent keeps the one kept (a `PUT` to the same server), `""` removes
    /// it. RTMP(S): appended to the URL as `/KEY`; SRT: sent as the URL's `streamid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub key: Option<String>,
    /// How good it is (its bit rate).
    #[serde(default)]
    pub quality: StreamQuality,
    /// The bit rate follows the connection (see `TranseptDestination::adaptive`).
    #[serde(default = "yes")]
    pub adaptive: bool,
    /// Ticked for Go live.
    #[serde(default = "yes")]
    pub selected: bool,
    /// Which picture it sends: the program, or the vertical version (absent: the program).
    #[serde(default, skip_serializing_if = "crate::StreamMix::is_main")]
    #[ts(optional, as = "Option<crate::StreamMix>")]
    pub mix: crate::StreamMix,
}

fn yes() -> bool {
    true
}

/// How recordings are made. `PUT /api/v1/transept/recording/settings` (admins) takes it;
/// it applies from the next recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct TranseptRecordingSettings {
    /// The file type.
    pub container: RecordingContainer,
    /// How good it is (its bit rate).
    pub quality: StreamQuality,
    /// An absolute folder on the server; absent: `recordings/transept` in its data folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<String>,
    /// The file names' start, followed by the date and time: `Transept 2026-12-06 10-30-00.mp4`.
    pub name: String,
    /// A new file every this many minutes (`0`: never; at most 1440), each from a keyframe:
    /// `name-2.mp4`, `name-3.mp4`, …
    pub split_minutes: u32,
    /// A new file every this many MB (`0`: never).
    pub split_mb: u32,
    /// Cameras (and the inputs of `isoInputs`) recorded on their own beside the program (ISO),
    /// lined up with it: `… - Cam 1.mp4`.
    pub iso: bool,
    /// The cameras left out of it, by ID: every other one is recorded, one added later too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub iso_without: Vec<String>,
    /// The other video inputs recorded too, by ID: Vesper screens and network sources
    /// ([`crate::TranseptInputSource::is_video`]). None by default.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub iso_inputs: Vec<String>,
    /// Going live starts the recording when none runs.
    pub auto_record: bool,
    /// A recording doesn't start with less free space than this (GB) or than 15 minutes of
    /// it would take, and stops when the disk falls under half of this.
    pub min_free_gb: f64,
    /// The vertical version recorded beside the program (while it is on), lined up with it:
    /// `… - Vertical.mp4`.
    pub vertical: bool,
}

impl Default for TranseptRecordingSettings {
    fn default() -> Self {
        TranseptRecordingSettings {
            container: RecordingContainer::Mp4,
            quality: StreamQuality::High,
            folder: None,
            name: "Transept".into(),
            split_minutes: 0,
            split_mb: 0,
            iso: false,
            iso_without: Vec::new(),
            iso_inputs: Vec::new(),
            auto_record: false,
            min_free_gb: 5.0,
            vertical: false,
        }
    }
}

/// `GET /api/v1/transept/streams`: the destinations, the recording settings, where
/// recordings go and what encodes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStreamsSettings {
    /// Every destination, in the order they were added.
    pub destinations: Vec<TranseptDestination>,
    /// How recordings are made.
    pub recording: TranseptRecordingSettings,
    /// The folder recordings go to now (the setting, or the default).
    pub recordings_folder: String,
    /// The H.264 encoder streams and recordings use: the GPU's, else the CPU's (`None`: this
    /// box can't encode H.264, nothing can start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub encoder: Option<StreamEncoder>,
}

/// What a stream (or a recording) is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptStreamState {
    /// Opening its connection (or file).
    #[default]
    Connecting,
    /// Sending (recording).
    Live,
    /// Its connection failed; connecting again shortly (`error` says why).
    Reconnecting,
    /// A recording that couldn't be written; it isn't tried again.
    Failed,
}

/// How a stream or recording is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptHealth {
    /// Fine.
    #[default]
    Ok,
    /// Live but struggling: lowered bit rate, skipped pictures, dropped packets, a slow
    /// upload (`problem` says which).
    Warning,
    /// Not sending: reconnecting or failed.
    Error,
}

/// One ingest of a stream (its main one, or its backup).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptIngestStatus {
    /// What it is doing.
    pub state: TranseptStreamState,
    /// Why, while reconnecting or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// How it is doing.
    pub health: TranseptHealth,
    /// What is wrong while `health` isn't `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Sent over the last seconds (kbit/s, sound and pictures).
    pub sent_kbps: u32,
    /// The video bit rate encoded now, and the one asked for (lower while adapting).
    pub video_kbps: u32,
    /// The video bit rate asked for (kbit/s).
    pub target_kbps: u32,
    /// Packets dropped because the connection was too slow.
    pub dropped: u64,
    /// Pictures the encoder skipped because it couldn't keep up.
    pub skipped_pictures: u64,
    /// Times it had to connect again.
    pub reconnects: u32,
    /// Bytes written (sent).
    pub bytes: u64,
}

/// A destination that is live (or connecting).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStreamStatus {
    /// The destination's ID and name.
    pub destination: String,
    /// Its name.
    pub name: String,
    /// When it started (ms since the Unix epoch) and how long it has run (s).
    pub started_ms: u64,
    /// How long it has run (s).
    pub duration_s: u64,
    /// The main ingest.
    #[serde(flatten)]
    pub main: TranseptIngestStatus,
    /// The backup ingest, when it sends to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub backup: Option<TranseptIngestStatus>,
    /// What encodes it ("VA-API", "OpenH264 (CPU)").
    pub encoder: String,
    /// Which picture it sends: the program, or the vertical version (absent: the program).
    #[serde(default, skip_serializing_if = "crate::StreamMix::is_main")]
    #[ts(optional, as = "Option<crate::StreamMix>")]
    pub mix: crate::StreamMix,
}

/// A camera or another input recorded on its own (ISO).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptIsoStatus {
    /// The camera's ID (empty: not a camera).
    pub camera: String,
    /// The input's ID, when it isn't a camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input: Option<String>,
    /// Its name.
    pub name: String,
    /// The file's name (in the recording's folder).
    pub file: String,
    /// What it is doing.
    pub state: TranseptStreamState,
    /// Why, while reconnecting or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Bytes written (sent).
    pub bytes: u64,
    /// Pictures left out of it: so that the stream keeps up ([`TranseptIsoPictures`]), or
    /// because it couldn't keep up itself. Its sound and its timing go on.
    #[serde(default)]
    pub skipped_pictures: u64,
}

/// How many pictures the files of cameras and inputs on their own (ISO) take now. The stream
/// comes first: while the machine can't keep up with the program's streams and recording, they
/// take fewer, a step at a time, and more again once it can.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptIsoPictures {
    /// Every one.
    #[default]
    All,
    /// Every second one.
    Half,
    /// None: their sound alone.
    None,
}

/// The recording in progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptRecordingStatus {
    /// Its folder and the program's file name (the first part's, when split).
    pub folder: String,
    /// The file's name.
    pub file: String,
    /// What it is doing.
    pub state: TranseptStreamState,
    /// Why, while reconnecting or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// How it is doing.
    pub health: TranseptHealth,
    /// What is wrong while `health` isn't `ok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Paused: nothing is written until resumed.
    pub paused: bool,
    /// When it started (ms since the Unix epoch).
    pub started_ms: u64,
    /// Time recorded (s), paused time not counted.
    pub duration_s: u64,
    /// Bytes written (sent).
    pub bytes: u64,
    /// The video bit rate encoded now (kbit/s).
    pub video_kbps: u32,
    /// Pictures the encoder skipped because it couldn't keep up.
    pub skipped_pictures: u64,
    /// What encodes it ("VA-API", "OpenH264 (CPU)").
    pub encoder: String,
    /// The cameras and inputs recorded on their own.
    #[serde(default)]
    pub isos: Vec<TranseptIsoStatus>,
    /// How many pictures those take now.
    #[serde(default)]
    pub iso_pictures: TranseptIsoPictures,
    /// The vertical version's file, when it is recorded (its `camera` is empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub vertical: Option<TranseptIsoStatus>,
}

/// The recordings folder's disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptDiskStatus {
    /// The folder.
    pub folder: String,
    /// Free bytes (`None`: couldn't be read, such as a folder not made yet on a missing disk).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub free_bytes: Option<u64>,
    /// What an hour of recording with the settings takes (the program, plus each camera and
    /// input recorded on its own), estimated from the bit rates.
    pub bytes_per_hour: u64,
    /// The least free space a recording starts with (the setting, or 15 minutes of it if more).
    pub needed_bytes: u64,
    /// How long recording can go on (s): the free space, less the half of `minFreeGb` where a
    /// recording stops, at the running recording's own rate once it has run
    /// [`TRANSEPT_DISK_RATE_AFTER_S`] s (`atCurrentRate`), else at `bytesPerHour` (absent: the
    /// free space unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seconds_left: Option<u64>,
    /// `secondsLeft` is at the running recording's own rate.
    #[serde(default)]
    pub at_current_rate: bool,
    /// Under [`TRANSEPT_DISK_LOW_S`] of recording left, or less free than `neededBytes`.
    #[serde(default)]
    pub low: bool,
}

/// `TranseptDiskStatus.low` under this much recording time left (s): ten minutes.
pub const TRANSEPT_DISK_LOW_S: u64 = 600;

/// A recording's own rate counts for the time left once it has run this long (s).
pub const TRANSEPT_DISK_RATE_AFTER_S: u64 = 30;

/// An alert: a stream or recording that has been in trouble for a few seconds; for a minute
/// after camera recordings took fewer pictures, that they take all again (level `ok`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptAlert {
    /// `warning` or `error`; `ok`: it is over.
    pub level: TranseptHealth,
    /// What it concerns: a destination's ID, or `recording`.
    pub about: String,
    /// What is wrong.
    pub text: String,
    /// When it began (ms since the Unix epoch).
    pub since_ms: u64,
}

/// `GET /api/v1/transept/streams/status`, and the `transeptStreamsChanged` event's body.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStreamsStatus {
    /// The destinations that are live or connecting.
    pub streams: Vec<TranseptStreamStatus>,
    /// How recordings are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recording: Option<TranseptRecordingStatus>,
    /// The recordings folder's disk.
    pub disk: TranseptDiskStatus,
    /// Problems that have lasted a few seconds.
    #[serde(default)]
    pub alerts: Vec<TranseptAlert>,
    /// Something streams or records: the program format can't change.
    pub busy: bool,
}

/// `POST /api/v1/transept/streams/live`, `…/stop` (operators): which destinations (absent:
/// live, every `selected` one; stop, every one live).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptGoLive {
    /// Every destination, in the order they were added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub destinations: Option<Vec<String>>,
}

/// `POST /api/v1/transept/recording/pause` (operators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptPause {
    /// Paused: nothing is written until resumed.
    pub paused: bool,
}

/// One file of `GET /api/v1/transept/recordings`, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptRecordingFile {
    /// Its name.
    pub name: String,
    /// Bytes written (sent).
    pub bytes: u64,
    /// Last written (ms since the Unix epoch).
    pub modified_ms: u64,
    /// Its length (s; `None` while it is being written or when it can't be read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub duration_s: Option<f64>,
    /// Being written now.
    pub recording: bool,
}

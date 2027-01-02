//! Vesper Transept's **streams and recording**: the switcher's program sent live to RTMP,
//! RTMPS and SRT destinations and recorded to the server's disk, cameras and other video inputs
//! on their own beside it (ISO) if asked. The REST routes are in `api/streams.rs`.
//!
//! - **How.** IDN's FFmpeg gateway (`idn_ffmpeg::gateway`), fed in this process: one
//!   [`Gateway`] for the program, tapped from the engine ([`Transept::tap`] with
//!   [`Feed::Program`]: every composed frame; its sound is the stream mix's, see
//!   [`crate::sound`], the engine's own while that doesn't run), holds every live
//!   destination (its main and backup ingest) and the program's recording. Destinations with
//!   the same settings share one encode; an adaptive one has its own (its bit rate follows its
//!   connection, never under [`ADAPTIVE_FLOOR_MBPS`]); the recording has its own rate, so its
//!   own encode. The gateway reconnects each destination on its own thread, so one dead
//!   server never holds up the others. Each camera or input on its own is a gateway of its own
//!   fed by [`Feed::Camera`] or [`Feed::Input`] (the engine's `tap_input`: every program frame,
//!   stamped as the program, so the files line up). The program's gateway and tap exist only
//!   while something streams or records.
//! - **Which are on their own:** every camera but those left out
//!   ([`TranseptRecordingSettings::iso_without`]: a new camera is recorded), and the other
//!   inputs chosen ([`TranseptRecordingSettings::iso_inputs`]). Chosen as the recording starts: a
//!   camera added later is in the next one; one removed ends in its file there. One whose
//!   engine input is replaced (a camera changed, the display started again) goes on in the same
//!   file.
//! - **The stream comes first** ([`crate::give_way`]): while the machine can't keep up, the
//!   files on their own take fewer pictures.
//! - **Start times:** all gateways count from one [`StartClock`]. Every file says when its first
//!   picture was (`creation_time`, and a timecode: the time of day here), by the program frame
//!   it belongs to: two files' timecodes are apart by the frames between their first pictures.
//!   Each part of a split file says its own.
//! - **Encoder.** The machine's H.264 encoder: the GPU's, else the CPU's (OpenH264, else
//!   libx264 on Linux), as [`media::sending::encoder_for`] picks it for screen recordings;
//!   its name is reported with each stream and recording. A GPU encoder that fails at run time
//!   is replaced by the CPU's inside the library (IDN Beta46), which the status can't see.
//! - **Format.** Streams and recordings take the program's size and rate (the gateway's size
//!   is the output's); their bit rate is the quality preset's, scaled to the format
//!   ([`video_mbps`]). While anything streams or records the program format can't change
//!   (`PUT /transept/format` answers `409`, [`TranseptStreams::busy`]).
//! - **The engine.** Transept turned off (or the server stopping) stops every stream and the
//!   recording (files finished). An engine started again (a restart) is tapped again by the
//!   watcher within a second (a short gap in the stream, the same file); while the setting is
//!   on but no engine runs (a restart on its way, a start that failed) they are kept.
//! - **Kept** in [`SETTINGS_FILE`] (`machine/transept-streams.json`, readable by the server's
//!   account only, written atomically): the destinations with their **stream keys** and the
//!   recording settings. It is not part of settings backups (`machine/transept.json` is; this
//!   file is never listed there). Keys are never sent back (a destination says only that it
//!   has one, and its last 4 characters), never logged and never audited; an SRT URL's query
//!   values (passphrase, stream ID) are shown as `***`. A key is kept on an edit only while the
//!   URL names the same server.
//! - **Disk.** A recording refuses to start with less free space than its minimum or than
//!   15 minutes of it would take (`507`); while it runs the watcher reads the disk every 5 s
//!   (without the lock) and stops it under half the minimum.
//! - **Watcher** (a thread, once a second while anything runs): taps an engine started again,
//!   reads the disk, works out health and alerts (a problem lasting [`ALERT_AFTER`]), and sends
//!   `transeptStreamsChanged`.
//! - **Not Vesper's screen gateways.** Screen recording and streaming ([`crate::gateways`],
//!   `/api/v1/streaming`) are separate, though in the same program: they record a Vesper
//!   screen with its own targets and settings (`machine/streaming.json`); this records the
//!   switcher's program. Sharing the targets would make one key list serve two products with
//!   different live states; only the URL and key helpers are shared.

use crate::again::{Again, Running};
use crate::give_way::{self, GiveWay, Load, Sent};
use crate::sound::TranseptSound;
use crate::transept::{Feed, FrameTap, Transept};
use idn_ffmpeg::Ffmpeg;
use idn_ffmpeg::gateway::{
    AddOptions, Container, Destination, DestinationStatus, Gateway, StartClock, State,
    StreamSettings,
};
use idn_open_protocol::codec::Codec;
use media::sending::{
    encoder_for, file_safe, name_of, server_of, srt_has_hidden_value, stamp, unredact_srt,
    written_to,
};
use protocol::{
    ApiError, ErrorCode, FACEBOOK_INGEST, PutTranseptDestination, RecordingContainer,
    ServerMessage, StreamCodec, StreamEncoder, StreamMix, StreamQuality, StreamService,
    TRANSEPT_DISK_LOW_S, TRANSEPT_DISK_RATE_AFTER_S, TRANSEPT_MAX_DESTINATIONS, TranseptAlert,
    TranseptDestination, TranseptDiskStatus, TranseptFormat, TranseptHealth, TranseptIngestStatus,
    TranseptIsoPictures, TranseptIsoStatus, TranseptRecordingFile, TranseptRecordingSettings,
    TranseptRecordingStatus, TranseptResolution, TranseptStreamState, TranseptStreamStatus,
    TranseptStreamsSettings, TranseptStreamsStatus, YOUTUBE_BACKUP_INGEST, YOUTUBE_INGEST,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;
use vesper_core::lock;

/// Where the destinations (with their keys) and the recording settings are kept, under the
/// data folder. Owner-only; never in settings backups.
pub const SETTINGS_FILE: &str = "machine/transept-streams.json";
/// The default recordings folder, under the data folder.
pub const RECORDINGS_DIR: &str = "recordings/transept";
/// An adaptive stream's bit rate never goes under this (Mbit/s).
pub const ADAPTIVE_FLOOR_MBPS: f64 = 1.5;
/// A problem lasting this long is an alert.
pub const ALERT_AFTER: Duration = Duration::from_secs(5);
/// After streams went on by themselves ([`crate::again`]) their problems are no alerts for so
/// long: an SRT server that still holds the dead connection refuses the first try.
const AGAIN_CALM: Duration = Duration::from_secs(15);
/// The longest name of a destination.
const MAX_NAME: usize = 64;
/// How often the watcher looks while anything runs.
const TICK: Duration = Duration::from_secs(1);
/// How often it looks for inputs recorded on their own that moved ([`Transept::is_stale`]): a
/// stop of half a second and more would be cut out of their files, and the rest be early.
const MOVED: Duration = Duration::from_millis(200);
/// How often it reads the recordings disk while recording.
const DISK_EVERY: Duration = Duration::from_secs(5);
/// How long an auto-record that didn't start stays an alert.
const NOTE_FOR: Duration = Duration::from_secs(120);
/// How long it is said that the files on their own have every picture again.
const RESTORED_FOR: Duration = Duration::from_secs(60);
/// Recordings listed at most.
const MAX_LISTED: usize = 500;
/// The audio bit rate of streams and recordings (kbit/s).
const AUDIO_KBPS: u32 = 160;

/// What [`SETTINGS_FILE`] holds (keys included).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    destinations: Vec<StoredDestination>,
    recording: TranseptRecordingSettings,
}

/// A destination as kept: with its key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredDestination {
    id: String,
    name: String,
    #[serde(default)]
    service: StreamService,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default)]
    quality: StreamQuality,
    #[serde(default)]
    adaptive: bool,
    #[serde(default)]
    selected: bool,
    #[serde(default, skip_serializing_if = "StreamMix::is_main")]
    mix: StreamMix,
}

/// The program's gateway and the tap feeding it.
struct Program {
    gw: Arc<Gateway>,
    tap: FrameTap,
    ff: Arc<Ffmpeg>,
    encoder: String,
    fed: Arc<Fed>,
}

/// The pictures the engine gave.
struct Fed {
    /// When the last one came (or the gateway was made, or tapped again).
    last: Mutex<Instant>,
    pictures: AtomicU64,
}

impl Default for Fed {
    fn default() -> Fed {
        Fed {
            last: Mutex::new(Instant::now()),
            pictures: AtomicU64::new(0),
        }
    }
}

/// A destination that is live.
struct Live {
    destination: String,
    name: String,
    /// The program's gateway or the vertical version's.
    mix: StreamMix,
    main: u64,
    backup: Option<u64>,
    started: Instant,
    started_ms: u64,
}

/// A camera, an input or the vertical version recorded on its own.
struct Iso {
    feed: Feed,
    name: String,
    file: String,
    /// `None`: it couldn't start, `error` says why.
    run: Option<IsoRun>,
    error: Option<String>,
}

/// Its gateway, the destination and the tap feeding it.
struct IsoRun {
    gw: Arc<Gateway>,
    dest: u64,
    /// `None`: what it was fed by is no more.
    tap: Option<FrameTap>,
    /// The pictures the taps before this one went without.
    skipped: u64,
}

impl IsoRun {
    /// The pictures left out before its encoder.
    fn skipped(&self) -> u64 {
        self.skipped + self.tap.as_ref().map_or(0, FrameTap::skipped_pictures)
    }
}

/// The folder whose disk is shown: `recording`'s while one runs, else the settings' one.
fn disk_folder(recording: Option<&Path>, settings: impl FnOnce() -> PathBuf) -> PathBuf {
    recording.map_or_else(settings, Path::to_path_buf)
}

/// The recording in progress.
struct Recording {
    folder: PathBuf,
    file: PathBuf,
    dest: u64,
    started: Instant,
    started_ms: u64,
    paused_since: Option<Instant>,
    paused_for: Duration,
    min_free: u64,
    isos: Vec<Iso>,
    /// The vertical version's file, when it is recorded (its gateway fed by
    /// [`Feed::Vertical`]; `camera` empty).
    vertical: Option<Iso>,
}

impl Recording {
    fn recorded(&self) -> Duration {
        let paused = self.paused_for + self.paused_since.map_or(Duration::ZERO, |p| p.elapsed());
        self.started.elapsed().saturating_sub(paused)
    }
}

#[derive(Default)]
struct Inner {
    stored: Stored,
    program: Option<Program>,
    /// The vertical version's gateway and tap, while a destination sends it.
    vertical: Option<Program>,
    live: Vec<Live>,
    recording: Option<Recording>,
    /// Gateway destinations whose dropped packets grew at the last look, and their count then.
    dropped: HashMap<u64, u64>,
    dropping: HashSet<u64>,
    /// Problems by what they concern: since when (and since when in ms).
    trouble: HashMap<String, (Instant, u64)>,
    /// A note shown as an alert for a while (an auto-record that didn't start).
    note: Option<(String, Instant, u64)>,
    /// The recordings disk's free bytes at the last reading.
    free: Option<u64>,
    disk_read: Option<Instant>,
    /// When streams went on by themselves.
    again_at: Option<Instant>,
    /// How many pictures the files on their own take.
    give: GiveWay,
    /// Since when that is what it is (ms), once it was fewer.
    given: Option<(Instant, u64)>,
    sent: Option<TranseptStreamsStatus>,
}

/// A recording's length as read: its size and time written then, and the length (s).
type Known = (u64, u64, Option<f64>);

/// Transept's streams and recording (see the module docs).
pub struct TranseptStreams {
    data_dir: PathBuf,
    transept: Arc<Transept>,
    /// The stream mix: the program's gateway takes its sound from it.
    sound: Arc<TranseptSound>,
    events: broadcast::Sender<Arc<ServerMessage>>,
    /// Serializes changes (starts, stops, settings, the watcher's re-taps and disk stops).
    ops: Mutex<()>,
    inner: Mutex<Inner>,
    /// Recordings' lengths, by file, size and time written.
    durations: Mutex<HashMap<PathBuf, Known>>,
    stopped: AtomicBool,
    /// What the next start goes on from, should this program end by itself.
    again: Arc<Again>,
    /// What the timecodes of all files count from.
    starts: Arc<StartClock>,
}

/// What streams (to these destinations) or records, in words; `None` when nothing does.
pub fn busy_words<'a>(live: impl Iterator<Item = &'a str>, recording: bool) -> Option<String> {
    let live: Vec<&str> = live.collect();
    let live = (!live.is_empty()).then(|| format!("live to {}", live.join(", ")));
    let what: Vec<String> = live
        .into_iter()
        .chain(recording.then(|| "recording".into()))
        .collect();
    (!what.is_empty()).then(|| what.join(", "))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, msg)
}

fn conflict(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Conflict, msg)
}

fn field(mut e: ApiError, f: &str) -> ApiError {
    e.field = Some(f.into());
    e
}

/// A stream's (`recording` false) or recording's video bit rate for `q` at `format` (Mbit/s):
/// the preset's 1080p30 rate scaled by the picture's size, and by 1.5 above 30 fps.
pub fn video_mbps(q: StreamQuality, format: TranseptFormat, recording: bool) -> f64 {
    let base = match (q, recording) {
        (StreamQuality::Low, false) => 3.0,
        (StreamQuality::Standard, false) => 4.5,
        (StreamQuality::High, false) => 6.0,
        (StreamQuality::Best, false) => 9.0,
        (StreamQuality::Low, true) => 8.0,
        (StreamQuality::Standard, true) => 12.0,
        (StreamQuality::High, true) => 20.0,
        (StreamQuality::Best, true) => 40.0,
    };
    let (w, h) = format.resolution.size();
    let (n, d) = format.fps.fraction();
    let size = (w * h) as f64 / (1920.0 * 1080.0);
    let rate = if n as f64 / d as f64 > 31.0 { 1.5 } else { 1.0 };
    let cap = if recording { 100.0 } else { 50.0 };
    (base * size * rate).clamp(1.0, cap)
}

/// What an hour of a `mbps` video stream with its sound takes (bytes).
fn bytes_per_hour(mbps: f64) -> u64 {
    ((mbps * 1e6 + AUDIO_KBPS as f64 * 1e3) / 8.0 * 3600.0) as u64
}

/// The last 4 characters of a key longer than 8.
fn key_hint(key: &str) -> Option<String> {
    let n = key.chars().count();
    (n > 8).then(|| key.chars().skip(n - 4).collect())
}

/// An SRT URL's query values hidden.
fn shown_url(url: &str) -> String {
    if url.starts_with("srt://") {
        media::sending::redact_srt(url)
    } else {
        url.to_string()
    }
}

fn public(d: &StoredDestination) -> TranseptDestination {
    let key = d.key.as_deref().filter(|k| !k.is_empty());
    TranseptDestination {
        id: d.id.clone(),
        name: d.name.clone(),
        service: d.service,
        url: shown_url(&d.url),
        backup_url: d.backup_url.as_deref().map(shown_url),
        key_set: key.is_some(),
        key_hint: key.and_then(key_hint),
        quality: d.quality,
        adaptive: d.adaptive,
        selected: d.selected,
        mix: d.mix,
    }
}

/// The URL an ingest is sent to: the key appended (`/KEY` for RTMP(S), the `streamid` of an
/// SRT URL). Secret: never logged.
fn send_url(url: &str, key: Option<&str>) -> String {
    let Some(k) = key.map(str::trim).filter(|k| !k.is_empty()) else {
        return url.to_string();
    };
    if url.starts_with("srt://") {
        let sep = if url.contains('?') { '&' } else { '?' };
        format!("{url}{sep}streamid={k}")
    } else {
        format!("{}/{k}", url.trim_end_matches('/'))
    }
}

fn destination_of(url: String) -> Destination {
    if url.starts_with("srt://") {
        Destination::Srt(url)
    } else {
        Destination::Rtmp(url)
    }
}

fn check_url(url: &str, what: &str) -> Result<(), ApiError> {
    let ok = ["rtmp://", "rtmps://", "srt://"]
        .iter()
        .any(|s| url.starts_with(s));
    if !ok || url.len() < 10 || url.chars().any(char::is_whitespace) {
        return Err(field(
            bad(format!("{what} must be an rtmp://, rtmps:// or srt:// URL")),
            if what == "url" { "url" } else { "backupUrl" },
        ));
    }
    Ok(())
}

/// A URL from a client: an SRT URL's hidden values (`***`) taken from the kept one when it
/// names the same server, else refused.
fn given_url(url: &str, kept: Option<&str>, what: &str) -> Result<String, ApiError> {
    let url = url.trim();
    check_url(url, what)?;
    if !srt_has_hidden_value(url) {
        return Ok(url.to_string());
    }
    let restored = kept
        .filter(|k| server_of(k) == server_of(url))
        .map(|k| unredact_srt(url, k));
    match restored {
        Some(u) if !srt_has_hidden_value(&u) => Ok(u),
        _ => Err(field(
            bad("the SRT URL still has hidden values (***): type the whole URL again"),
            if what == "url" { "url" } else { "backupUrl" },
        )),
    }
}

/// A destination made from a client's `put` (`kept`: the one it replaces).
fn checked(
    id: String,
    put: PutTranseptDestination,
    kept: Option<&StoredDestination>,
) -> Result<StoredDestination, ApiError> {
    let name = put.name.trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(field(bad("name must be 1–64 characters"), "name"));
    }
    let given = put.url.as_deref().map(str::trim).filter(|u| !u.is_empty());
    let url = match (given, put.service) {
        (Some(u), _) => given_url(u, kept.map(|k| k.url.as_str()), "url")?,
        (None, StreamService::YouTube) => YOUTUBE_INGEST.into(),
        (None, StreamService::Facebook) => FACEBOOK_INGEST.into(),
        (None, StreamService::Custom) => return Err(field(bad("url is needed"), "url")),
    };
    let given_backup = put
        .backup_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty());
    let backup_url = match (put.backup, given_backup, put.service) {
        (false, _, _) => None,
        (true, Some(u), _) => Some(given_url(
            u,
            kept.and_then(|k| k.backup_url.as_deref()),
            "backupUrl",
        )?),
        (true, None, StreamService::YouTube) => Some(YOUTUBE_BACKUP_INGEST.into()),
        (true, None, _) => {
            return Err(field(
                bad("backupUrl is needed for a backup ingest"),
                "backupUrl",
            ));
        }
    };
    let key = match put.key {
        Some(k) if k.trim().is_empty() => None,
        Some(k) => {
            if k.trim().chars().any(char::is_whitespace) || k.chars().count() > 512 {
                return Err(field(
                    bad("the stream key has spaces in it or is too long"),
                    "key",
                ));
            }
            Some(k.trim().to_string())
        }
        // Kept only while the URL names the same server.
        None => kept
            .filter(|k| server_of(&k.url) == server_of(&url))
            .and_then(|k| k.key.clone()),
    };
    Ok(StoredDestination {
        id,
        name,
        service: put.service,
        url,
        backup_url,
        key,
        quality: put.quality,
        adaptive: put.adaptive,
        selected: put.selected,
        mix: put.mix,
    })
}

fn check_recording(r: &TranseptRecordingSettings) -> Result<(), ApiError> {
    let name = r.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(field(bad("name must be 1–64 characters"), "name"));
    }
    if r.split_minutes > 24 * 60 {
        return Err(field(
            bad("splitMinutes must be at most 1440"),
            "splitMinutes",
        ));
    }
    if r.split_mb > 1_000_000 {
        return Err(field(bad("splitMb must be at most 1000000"), "splitMb"));
    }
    if !(0.0..=10_000.0).contains(&r.min_free_gb) {
        return Err(field(bad("minFreeGb must be 0–10000"), "minFreeGb"));
    }
    if let Some(f) = &r.folder
        && !f.trim().is_empty()
        && !Path::new(f.trim()).is_absolute()
    {
        return Err(field(bad("folder must be an absolute path"), "folder"));
    }
    Ok(())
}

fn container_of(c: RecordingContainer) -> (Container, &'static str) {
    match c {
        RecordingContainer::Mp4 => (Container::Mp4, "mp4"),
        RecordingContainer::Mkv => (Container::Mkv, "mkv"),
    }
}

/// An ingest's state, error, health and the problem.
fn ingest(s: &DestinationStatus, dropping: bool) -> TranseptIngestStatus {
    let (state, error) = match &s.state {
        // Opening its connection again after one failed (the gateway goes `Retrying` →
        // `Connecting` → `Retrying` on each try): still not sending, so still reconnecting.
        // As plain `Connecting` it read as healthy between tries, and a dead ingest's
        // problem started over at each try, never lasting long enough to be an alert.
        State::Connecting | State::Done if s.reconnects > 0 => {
            (TranseptStreamState::Reconnecting, None)
        }
        State::Connecting | State::Done => (TranseptStreamState::Connecting, None),
        State::Live => (TranseptStreamState::Live, None),
        State::Retrying(m) => (TranseptStreamState::Reconnecting, Some(m.clone())),
        State::Failed(m) => (TranseptStreamState::Failed, Some(m.clone())),
    };
    let (health, problem) = match state {
        TranseptStreamState::Reconnecting => (
            TranseptHealth::Error,
            Some(format!(
                "not sending: connecting again ({})",
                error.as_deref().unwrap_or("its last try failed")
            )),
        ),
        TranseptStreamState::Failed => (
            TranseptHealth::Error,
            Some(error.clone().unwrap_or_else(|| "failed".into())),
        ),
        TranseptStreamState::Connecting => (TranseptHealth::Ok, None),
        TranseptStreamState::Live => {
            let mut why = Vec::new();
            if s.lag_ms > 1000 {
                why.push("the upload can't keep up".to_string());
            }
            if s.adaptive && s.video_kbps + 50 < s.target_kbps {
                why.push(format!(
                    "bit rate lowered to {:.1} Mbit/s for a slow upload",
                    s.video_kbps as f64 / 1000.0
                ));
            }
            if s.skipping {
                why.push("the encoder is skipping pictures".into());
            }
            if dropping {
                why.push("packets dropped".into());
            }
            if why.is_empty() {
                (TranseptHealth::Ok, None)
            } else {
                (TranseptHealth::Warning, Some(why.join("; ")))
            }
        }
    };
    TranseptIngestStatus {
        state,
        error,
        health,
        problem,
        sent_kbps: s.sent_kbps,
        video_kbps: s.video_kbps,
        target_kbps: s.target_kbps,
        dropped: s.dropped,
        skipped_pictures: s.skipped_pictures,
        reconnects: s.reconnects,
        bytes: s.bytes,
    }
}

fn worse(a: TranseptHealth, b: TranseptHealth) -> TranseptHealth {
    let rank = |h| match h {
        TranseptHealth::Ok => 0,
        TranseptHealth::Warning => 1,
        TranseptHealth::Error => 2,
    };
    if rank(b) > rank(a) { b } else { a }
}

impl TranseptStreams {
    /// The streams of a data folder, with its saved settings (none when the file is missing
    /// or unreadable). Start its watcher with [`TranseptStreams::start`].
    pub(crate) fn load(
        data_dir: &Path,
        transept: Arc<Transept>,
        sound: Arc<TranseptSound>,
        events: broadcast::Sender<Arc<ServerMessage>>,
        again: Arc<Again>,
    ) -> Self {
        let path = data_dir.join(SETTINGS_FILE);
        let stored = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!(
                    "{} is not readable ({e}): no Transept destinations",
                    path.display()
                );
                Stored::default()
            }),
            Err(_) => Stored::default(),
        };
        TranseptStreams {
            data_dir: data_dir.to_path_buf(),
            transept,
            sound,
            events,
            ops: Mutex::new(()),
            inner: Mutex::new(Inner {
                stored,
                ..Inner::default()
            }),
            durations: Mutex::new(HashMap::new()),
            stopped: AtomicBool::new(false),
            again,
            starts: Arc::default(),
        }
    }

    /// Starts the watcher thread (it ends with the server).
    pub fn start(self: &Arc<Self>) {
        let me = Arc::downgrade(self);
        let r = std::thread::Builder::new()
            .name("transept-streams".into())
            .spawn(move || watch(me));
        if let Err(e) = r {
            tracing::warn!("Transept streams: no watcher: {e}");
        }
    }

    fn save(&self, stored: &Stored) -> Result<(), ApiError> {
        let path = self.data_dir.join(SETTINGS_FILE);
        let io = |e: std::io::Error| {
            ApiError::new(
                ErrorCode::Internal,
                format!("saving the stream settings: {e}"),
            )
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let bytes = serde_json::to_vec_pretty(stored)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        // The stream keys: readable by the server's account only, from the first byte.
        vesper_core::fs::write_atomic_private(&path, &bytes).map_err(io)
    }

    fn folder_of(&self, r: &TranseptRecordingSettings) -> PathBuf {
        match r.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => PathBuf::from(f),
            None => self.data_dir.join(RECORDINGS_DIR),
        }
    }

    fn format(&self) -> TranseptFormat {
        let st = self.transept.status();
        st.running_format.unwrap_or(st.format)
    }

    /// `GET /transept/streams`.
    pub fn settings(&self) -> TranseptStreamsSettings {
        let encoder = encoder_for(Codec::H264).map(|(_, label)| StreamEncoder {
            codec: StreamCodec::H264,
            label,
        });
        let g = lock(&self.inner);
        TranseptStreamsSettings {
            destinations: g.stored.destinations.iter().map(public).collect(),
            recording: g.stored.recording.clone(),
            recordings_folder: self.folder_of(&g.stored.recording).display().to_string(),
            encoder,
        }
    }

    /// `POST /transept/streams/destinations`.
    pub fn add_destination(
        &self,
        put: PutTranseptDestination,
    ) -> Result<TranseptDestination, ApiError> {
        let _ops = lock(&self.ops);
        let mut stored = lock(&self.inner).stored.clone();
        if stored.destinations.len() >= TRANSEPT_MAX_DESTINATIONS {
            return Err(conflict(format!(
                "at most {TRANSEPT_MAX_DESTINATIONS} destinations"
            )));
        }
        let d = checked(uuid::Uuid::new_v4().to_string(), put, None)?;
        let out = public(&d);
        stored.destinations.push(d);
        self.save(&stored)?;
        lock(&self.inner).stored = stored;
        Ok(out)
    }

    /// `PUT /transept/streams/destinations/{id}`: `409` while it is live.
    pub fn update_destination(
        &self,
        id: &str,
        put: PutTranseptDestination,
    ) -> Result<TranseptDestination, ApiError> {
        let _ops = lock(&self.ops);
        let (mut stored, live) = {
            let g = lock(&self.inner);
            (g.stored.clone(), g.live.iter().any(|l| l.destination == id))
        };
        let i = stored
            .destinations
            .iter()
            .position(|d| d.id == id)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such destination"))?;
        if live {
            return Err(conflict("it is live: stop it before changing it"));
        }
        let d = checked(id.to_string(), put, Some(&stored.destinations[i]))?;
        let out = public(&d);
        stored.destinations[i] = d;
        self.save(&stored)?;
        lock(&self.inner).stored = stored;
        Ok(out)
    }

    /// `DELETE /transept/streams/destinations/{id}`: `409` while it is live.
    pub fn delete_destination(&self, id: &str) -> Result<(), ApiError> {
        let _ops = lock(&self.ops);
        let (mut stored, live) = {
            let g = lock(&self.inner);
            (g.stored.clone(), g.live.iter().any(|l| l.destination == id))
        };
        let before = stored.destinations.len();
        stored.destinations.retain(|d| d.id != id);
        if stored.destinations.len() == before {
            return Err(ApiError::new(ErrorCode::NotFound, "no such destination"));
        }
        if live {
            return Err(conflict("it is live: stop it before removing it"));
        }
        self.save(&stored)?;
        lock(&self.inner).stored = stored;
        Ok(())
    }

    /// `PUT /transept/recording/settings`: from the next recording.
    pub fn set_recording(
        &self,
        mut r: TranseptRecordingSettings,
    ) -> Result<TranseptStreamsSettings, ApiError> {
        check_recording(&r)?;
        r.name = r.name.trim().to_string();
        r.folder = r
            .folder
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty());
        // (Only what there is: what is gone is nobody's choice any more.)
        let st = self.transept.status();
        r.iso_without = (st.cameras.iter())
            .map(|c| c.camera.id.clone())
            .filter(|id| r.iso_without.contains(id))
            .collect();
        r.iso_inputs = (st.inputs.iter())
            .filter(|i| i.input.source.is_video())
            .map(|i| i.input.id.clone())
            .filter(|id| r.iso_inputs.contains(id))
            .collect();
        {
            let _ops = lock(&self.ops);
            let mut stored = lock(&self.inner).stored.clone();
            stored.recording = r;
            self.save(&stored)?;
            lock(&self.inner).stored = stored;
        }
        Ok(self.settings())
    }

    /// Something streams or records (the program format can't change).
    pub fn busy(&self) -> bool {
        let g = lock(&self.inner);
        !g.live.is_empty() || g.recording.is_some()
    }

    /// The running engine has given what streams or records no picture for `limit`.
    pub fn hangs(&self, limit: Duration) -> bool {
        let generation = self.transept.generation();
        let g = lock(&self.inner);
        (g.program.as_ref())
            .is_some_and(|p| p.tap.generation == generation && lock(&p.fed.last).elapsed() > limit)
    }

    /// What streams or records, in words ("live to Main, recording"); `None` when nothing does.
    pub fn busy_with(&self) -> Option<String> {
        let g = lock(&self.inner);
        busy_words(
            g.live.iter().map(|l| l.name.as_str()),
            g.recording.is_some(),
        )
    }

    /// The program's gateway, made and tapped if there is none (`ops` held).
    fn program(&self) -> Result<(Arc<Gateway>, Arc<Ffmpeg>), ApiError> {
        self.gateway(StreamMix::Main)
    }

    /// A mix's gateway (the program's, or the vertical version's), made and tapped if there
    /// is none (`ops` held): `409` the vertical version isn't made.
    fn gateway(&self, mix: StreamMix) -> Result<(Arc<Gateway>, Arc<Ffmpeg>), ApiError> {
        {
            let g = lock(&self.inner);
            if let Some(p) = slot(&g, mix) {
                return Ok((p.gw.clone(), p.ff.clone()));
            }
        }
        if mix == StreamMix::Vertical && self.transept.vertical_mix().is_none() {
            return Err(conflict(
                "the vertical version is off: turn it on in Config ▸ Output first",
            ));
        }
        let (ff, encoder) = encoder_for(Codec::H264)
            .ok_or_else(|| conflict("this server has no H.264 encoder: nothing can be sent"))?;
        let gw = self.new_gateway(&ff);
        let fed: Arc<Fed> = Arc::default();
        let tap = match mix {
            StreamMix::Main => self.tap_program(&gw, &fed)?,
            StreamMix::Vertical => self.tap_vertical(&gw)?,
        };
        // Both carry the stream mix (each program frame's mix, stamped as that frame; the
        // vertical version's frames are made from the same program frames); mixed in Cantor,
        // the vertical version's may be a desk bus of its own.
        match mix {
            StreamMix::Main => self.sound.attach(&gw),
            StreamMix::Vertical => self.sound.attach_vertical(&gw),
        }
        let p = Program {
            gw: gw.clone(),
            tap,
            ff: ff.clone(),
            encoder,
            fed,
        };
        let mut g = lock(&self.inner);
        match mix {
            StreamMix::Main => g.program = Some(p),
            StreamMix::Vertical => g.vertical = Some(p),
        }
        Ok((gw, ff))
    }

    /// A gateway whose files line up with the others'.
    fn new_gateway(&self, ff: &Arc<Ffmpeg>) -> Arc<Gateway> {
        Arc::new(Gateway::with_start_clock(ff.clone(), self.starts.clone()))
    }

    /// Taps the program's pictures for `gw`: its sound is the stream mix's
    /// ([`TranseptSound::attach`]) while that runs, the engine's own otherwise.
    fn tap_program(&self, gw: &Arc<Gateway>, fed: &Arc<Fed>) -> Result<FrameTap, ApiError> {
        let (feed, sound, fed) = (gw.clone(), self.sound.clone(), fed.clone());
        *lock(&fed.last) = Instant::now();
        self.transept.tap(Feed::Program, move |f| {
            *lock(&fed.last) = Instant::now();
            if f.width > 0 {
                fed.pictures.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(p) = sound.picture_for_gateway(f) {
                feed.send(&p);
                sound.pictured(&feed, p.timecode);
            }
        })
    }

    /// Taps the vertical version's pictures for `gw`, its sound the stream mix's as for
    /// program ([`Self::tap_program`]).
    fn tap_vertical(&self, gw: &Arc<Gateway>) -> Result<FrameTap, ApiError> {
        let (feed, sound) = (gw.clone(), self.sound.clone());
        self.transept.tap(Feed::Vertical, move |f| {
            if let Some(p) = sound.picture_for_gateway(f) {
                feed.send(&p);
                sound.pictured(&feed, p.timecode);
            }
        })
    }

    /// Lets each mix's gateway go when nothing uses it (`ops` held): its tap first.
    fn release_program(&self) {
        let gone = {
            let mut g = lock(&self.inner);
            let main_used =
                g.recording.is_some() || g.live.iter().any(|l| l.mix == StreamMix::Main);
            let vertical_used = g.live.iter().any(|l| l.mix == StreamMix::Vertical);
            let p = if main_used { None } else { g.program.take() };
            let v = if vertical_used {
                None
            } else {
                g.vertical.take()
            };
            [p, v]
        };
        for p in gone.into_iter().flatten() {
            drop(p.tap);
            p.gw.close(Duration::from_secs(3));
        }
    }

    /// `POST /transept/streams/live`: the destinations named (absent: every selected one)
    /// sent live; one already live is left as it is. Starts the recording too when
    /// `autoRecord` is set and none runs (a recording that can't start doesn't stop the
    /// streams: it is an alert).
    pub fn go_live(&self, ids: Option<Vec<String>>) -> Result<TranseptStreamsStatus, ApiError> {
        self.send_live(ids, true)
    }

    /// Destination `id`, live when the switcher ended by itself, is again; its name. (The
    /// recording is as it was then, whatever `autoRecord` says.)
    pub(crate) fn live_again(&self, id: &str) -> Result<String, ApiError> {
        lock(&self.inner).again_at = Some(Instant::now());
        let st = self.send_live(Some(vec![id.to_owned()]), false)?;
        let name = st.streams.into_iter().find(|s| s.destination == id);
        Ok(name.map_or_else(String::new, |s| s.name))
    }

    fn send_live(
        &self,
        ids: Option<Vec<String>>,
        may_record: bool,
    ) -> Result<TranseptStreamsStatus, ApiError> {
        {
            let _ops = lock(&self.ops);
            let (dests, auto) = {
                let g = lock(&self.inner);
                let all = &g.stored.destinations;
                let chosen: Vec<StoredDestination> = match &ids {
                    Some(ids) => {
                        let mut v = Vec::new();
                        for id in ids {
                            let d = all.iter().find(|d| &d.id == id).ok_or_else(|| {
                                ApiError::new(ErrorCode::NotFound, format!("no destination {id}"))
                            })?;
                            v.push(d.clone());
                        }
                        v
                    }
                    None => all.iter().filter(|d| d.selected).cloned().collect(),
                };
                if chosen.is_empty() {
                    return Err(bad("no destination is chosen"));
                }
                let chosen: Vec<StoredDestination> = chosen
                    .into_iter()
                    .filter(|d| !g.live.iter().any(|l| l.destination == d.id))
                    .collect();
                (
                    chosen,
                    may_record && g.stored.recording.auto_record && g.recording.is_none(),
                )
            };
            for d in &dests {
                let keyless = d.key.as_deref().is_none_or(str::is_empty);
                if keyless && d.service != StreamService::Custom {
                    return Err(bad(format!("{} has no stream key", d.name)));
                }
            }
            if !dests.is_empty() {
                let format = self.format();
                let mut started: Vec<(Arc<Gateway>, Live)> = Vec::new();
                for d in &dests {
                    let r = self.gateway(d.mix).and_then(|(gw, _)| {
                        start_one(&gw, d, mix_format(format, d.mix))
                            .map(|l| (gw, l))
                            .map_err(|e| conflict(format!("cannot stream to {}: {e}", d.name)))
                    });
                    match r {
                        Ok(x) => started.push(x),
                        Err(e) => {
                            for (gw, l) in &started {
                                remove_live(gw, l);
                            }
                            self.release_program();
                            return Err(e);
                        }
                    }
                }
                let started: Vec<Live> = started.into_iter().map(|(_, l)| l).collect();
                tracing::info!(
                    destinations = ?dests.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
                    "Transept: live"
                );
                lock(&self.inner).live.extend(started);
            }
            if auto && let Err(e) = self.start_recording_locked() {
                tracing::warn!(
                    "Transept: the recording didn't start with the stream: {}",
                    e.message
                );
                lock(&self.inner).note = Some((
                    format!("The recording didn't start: {}", e.message),
                    Instant::now(),
                    now_ms(),
                ));
            }
        }
        Ok(self.publish())
    }

    /// `POST /transept/streams/stop`: the destinations named (absent: every live one) stopped.
    pub fn stop_streams(
        &self,
        ids: Option<Vec<String>>,
    ) -> Result<TranseptStreamsStatus, ApiError> {
        {
            let _ops = lock(&self.ops);
            let (gone, gw) = {
                let mut g = lock(&self.inner);
                if let Some(ids) = &ids {
                    for id in ids {
                        if !g.stored.destinations.iter().any(|d| &d.id == id) {
                            return Err(ApiError::new(
                                ErrorCode::NotFound,
                                format!("no destination {id}"),
                            ));
                        }
                    }
                }
                let (gone, keep): (Vec<Live>, Vec<Live>) = std::mem::take(&mut g.live)
                    .into_iter()
                    .partition(|l| ids.as_ref().is_none_or(|ids| ids.contains(&l.destination)));
                g.live = keep;
                (gone, gateways(&g))
            };
            for l in &gone {
                if let Some(gw) = gw.get(&l.mix) {
                    remove_live(gw, l);
                }
            }
            if !gone.is_empty() {
                tracing::info!(count = gone.len(), "Transept: streams stopped");
            }
            self.release_program();
        }
        Ok(self.publish())
    }

    /// `POST /transept/recording/start`: `409` already recording or Transept off, `507` too
    /// little free space.
    pub fn start_recording(&self) -> Result<TranseptStreamsStatus, ApiError> {
        {
            let _ops = lock(&self.ops);
            self.start_recording_locked()?;
        }
        Ok(self.publish())
    }

    fn start_recording_locked(&self) -> Result<(), ApiError> {
        let settings = {
            let g = lock(&self.inner);
            if g.recording.is_some() {
                return Err(conflict("already recording"));
            }
            g.stored.recording.clone()
        };
        if self.transept.generation() == 0 {
            return Err(conflict("Transept is off on this server: turn it on first"));
        }
        let format = self.format();
        let folder = self.folder_of(&settings);
        std::fs::create_dir_all(&folder).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the recordings folder can't be made: {e}"),
            )
        })?;
        let own = self.on_their_own(&settings);
        let record_vertical = settings.vertical && self.transept.vertical_mix().is_some();
        let needed = needed_bytes(&settings, format, own.len() + usize::from(record_vertical));
        if let Ok(space) = vesper_core::disk::space(&folder) {
            lock(&self.inner).free = Some(space.available);
            if space.available < needed {
                return Err(ApiError::new(
                    ErrorCode::InsufficientStorage,
                    format!(
                        "only {:.1} GB free on the recordings disk: a recording needs at least {:.1} GB",
                        space.available as f64 / 1e9,
                        needed as f64 / 1e9
                    ),
                ));
            }
        }
        let (container, ext) = container_of(settings.container);
        let base = format!("{} {}", file_safe(&settings.name), stamp());
        let mut stem = base.clone();
        let mut n = 2;
        while folder.join(format!("{stem}.{ext}")).exists() {
            stem = format!("{base} ({n})");
            n += 1;
        }
        let file = folder.join(format!("{stem}.{ext}"));
        let rate = video_mbps(settings.quality, format, true);
        let stream_settings = StreamSettings {
            codec: Codec::H264,
            video_mbps: rate,
            audio_kbps: AUDIO_KBPS,
            ..StreamSettings::default()
        };
        let (gw, ff) = self.program()?;
        let dest = match gw.add_with(
            Destination::File(file.clone(), container),
            stream_settings.clone(),
            false,
        ) {
            Ok(d) => d,
            Err(e) => {
                self.release_program();
                return Err(conflict(format!("cannot record: {e}")));
            }
        };
        let (split_s, split_mb) = (settings.split_minutes as u64 * 60, settings.split_mb as u64);
        if split_s > 0 || split_mb > 0 {
            gw.set_split(dest, split_s, split_mb);
        }
        let split = (split_s, split_mb);
        let isos: Vec<Iso> = (own.into_iter())
            .map(|(feed, name)| {
                let file = format!("{stem} - {}.{ext}", file_safe(&name));
                let to = Destination::File(folder.join(&file), container);
                self.record_own(&ff, feed, name, file, to, &stream_settings, split)
            })
            .collect();
        // The vertical version beside it, at its own size's rate.
        let vertical = record_vertical.then(|| {
            let file = format!("{stem} - Vertical.{ext}");
            let settings = StreamSettings {
                video_mbps: video_mbps(
                    settings.quality,
                    mix_format(format, StreamMix::Vertical),
                    true,
                ),
                ..stream_settings.clone()
            };
            let to = Destination::File(folder.join(&file), container);
            let name = "Vertical".to_owned();
            self.record_own(&ff, Feed::Vertical, name, file, to, &settings, split)
        });
        tracing::info!(file = %file.display(), isos = isos.len(), vertical = vertical.is_some(), "Transept: recording");
        let mut g = lock(&self.inner);
        g.recording = Some(Recording {
            folder,
            file,
            dest,
            started: Instant::now(),
            started_ms: now_ms(),
            paused_since: None,
            paused_for: Duration::ZERO,
            min_free: (settings.min_free_gb * 1e9) as u64,
            isos,
            vertical,
        });
        g.disk_read = Some(Instant::now());
        g.give = GiveWay::default();
        g.given = None;
        Ok(())
    }

    /// What `r` records on its own: each camera and input with its name (none unless it says
    /// so at all).
    fn on_their_own(&self, r: &TranseptRecordingSettings) -> Vec<(Feed, String)> {
        if !r.iso {
            return Vec::new();
        }
        let st = self.transept.status();
        let cameras = (st.cameras.into_iter())
            .map(|c| c.camera)
            .filter(|c| !r.iso_without.contains(&c.id))
            .map(|c| (Feed::Camera(c.id), c.name));
        let inputs = (st.inputs.into_iter())
            .map(|i| i.input)
            .filter(|i| i.source.is_video() && r.iso_inputs.contains(&i.id))
            .map(|i| (Feed::Input(i.id), i.name));
        cameras.chain(inputs).collect()
    }

    /// `feed` recorded into `to`, called `file`; one that can't be says why.
    #[allow(clippy::too_many_arguments)]
    fn record_own(
        &self,
        ff: &Arc<Ffmpeg>,
        feed: Feed,
        name: String,
        file: String,
        to: Destination,
        settings: &StreamSettings,
        split: (u64, u64),
    ) -> Iso {
        let (run, error) = match self.start_own(ff, &feed, to, settings, split) {
            Ok(r) => (Some(r), None),
            Err(e) => {
                tracing::warn!("Transept: {name} isn't recorded on its own: {e}");
                (None, Some(e))
            }
        };
        Iso {
            feed,
            name,
            file,
            run,
            error,
        }
    }

    /// `feed` on a gateway of its own.
    fn start_own(
        &self,
        ff: &Arc<Ffmpeg>,
        feed: &Feed,
        to: Destination,
        settings: &StreamSettings,
        (split_s, split_mb): (u64, u64),
    ) -> Result<IsoRun, String> {
        let gw = self.new_gateway(ff);
        let dest = gw
            .add_with(to, settings.clone(), false)
            .map_err(|e| e.to_string())?;
        if split_s > 0 || split_mb > 0 {
            gw.set_split(dest, split_s, split_mb);
        }
        let tap = self.tap_own(feed, &gw).map_err(|e| e.message)?;
        if *feed == Feed::Vertical {
            // The vertical version carries the stream mix, as program does (mixed in
            // Cantor, maybe a desk bus of its own).
            self.sound.attach_vertical(&gw);
        }
        Ok(IsoRun {
            gw,
            dest,
            tap: Some(tap),
            skipped: 0,
        })
    }

    /// Taps `feed` for `gw`.
    fn tap_own(&self, feed: &Feed, gw: &Arc<Gateway>) -> Result<FrameTap, ApiError> {
        if *feed == Feed::Vertical {
            return self.tap_vertical(gw);
        }
        let gw = gw.clone();
        self.transept.tap(feed.clone(), move |f| gw.send(f))
    }

    /// `POST /transept/recording/stop`: the files finished. `409` when not recording.
    pub fn stop_recording(&self) -> Result<TranseptStreamsStatus, ApiError> {
        {
            let _ops = lock(&self.ops);
            if !self.stop_recording_locked() {
                return Err(conflict("not recording"));
            }
        }
        Ok(self.publish())
    }

    /// Stops the recording (`ops` held); whether there was one.
    fn stop_recording_locked(&self) -> bool {
        let (rec, gw) = {
            let mut g = lock(&self.inner);
            (g.recording.take(), g.program.as_ref().map(|p| p.gw.clone()))
        };
        let Some(rec) = rec else { return false };
        // (Finishing a file takes a while: none goes on meanwhile.)
        let mut own = Vec::new();
        for iso in rec.isos.into_iter().chain(rec.vertical) {
            if let Some(mut run) = iso.run {
                let skipped = run.skipped();
                if skipped > 0 {
                    tracing::info!(name = %iso.name, skipped, "Transept: pictures left out of a recording on its own");
                }
                drop(run.tap.take());
                own.push(run.gw);
            }
        }
        let mut file = rec.file.clone();
        if let Some(gw) = gw {
            file = written_to(&file, gw.status().iter().find(|s| s.id == rec.dest));
            gw.remove(rec.dest);
            finished(&gw, rec.dest, Duration::from_secs(5));
        }
        for gw in own {
            gw.close(Duration::from_secs(3));
        }
        tracing::info!(file = %file.display(), "Transept: recording stopped");
        self.release_program();
        true
    }

    /// `POST /transept/recording/pause`: pauses or resumes the recording (its ISOs too): one
    /// file, the paused part not in it. `409` when not recording.
    pub fn pause_recording(&self, paused: bool) -> Result<TranseptStreamsStatus, ApiError> {
        {
            let _ops = lock(&self.ops);
            let mut g = lock(&self.inner);
            let gw = g.program.as_ref().map(|p| p.gw.clone());
            let rec = g
                .recording
                .as_mut()
                .ok_or_else(|| conflict("not recording"))?;
            match (paused, rec.paused_since) {
                (true, None) => rec.paused_since = Some(Instant::now()),
                (false, Some(p)) => {
                    rec.paused_for += p.elapsed();
                    rec.paused_since = None;
                }
                _ => {}
            }
            if let Some(gw) = gw {
                gw.set_paused(rec.dest, paused);
            }
            for iso in rec.isos.iter().chain(&rec.vertical) {
                if let Some(run) = &iso.run {
                    run.gw.set_paused(run.dest, paused);
                }
            }
        }
        Ok(self.publish())
    }

    /// Stops everything (`ops` held): streams closed, files finished.
    fn stop_all_locked(&self) {
        let (live, gw) = {
            let mut g = lock(&self.inner);
            (std::mem::take(&mut g.live), gateways(&g))
        };
        for l in &live {
            if let Some(gw) = gw.get(&l.mix) {
                remove_live(gw, l);
            }
        }
        if !self.stop_recording_locked() {
            self.release_program();
        }
    }

    /// Stops everything for good (the server's shutdown; blocking).
    pub fn shutdown(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        let _ops = lock(&self.ops);
        self.stop_all_locked();
    }

    /// `GET /transept/streams/status`: the disk read afresh (off the lock).
    pub fn status(&self) -> TranseptStreamsStatus {
        let folder = self.disk_folder(&lock(&self.inner));
        let free = vesper_core::disk::space(&folder).ok().map(|s| s.available);
        let mut g = lock(&self.inner);
        // (Kept only while the folder is still the one read: a recording may have started.)
        if free.is_some() && self.disk_folder(&g) == folder {
            g.free = free;
        }
        self.build(&g)
    }

    /// The folder whose disk the status shows: the running recording's, else the settings'.
    fn disk_folder(&self, g: &Inner) -> PathBuf {
        disk_folder(g.recording.as_ref().map(|r| r.folder.as_path()), || {
            self.folder_of(&g.stored.recording)
        })
    }

    /// The status from what the gateways say now.
    fn build(&self, g: &Inner) -> TranseptStreamsStatus {
        let format = self.format();
        let gw_status: HashMap<u64, DestinationStatus> = [StreamMix::Main, StreamMix::Vertical]
            .into_iter()
            .filter_map(|m| slot(g, m).map(|p| (m, p)))
            .flat_map(|(m, p)| p.gw.status().into_iter().map(move |s| (dkey(m, s.id), s)))
            .collect();
        let encoder_of =
            |mix: StreamMix| slot(g, mix).map(|p| p.encoder.clone()).unwrap_or_default();
        let encoder = encoder_of(StreamMix::Main);
        let of_mix = |mix: StreamMix, id: u64| {
            let k = dkey(mix, id);
            gw_status
                .get(&k)
                .map(|s| ingest(s, g.dropping.contains(&k)))
                .unwrap_or_default()
        };
        let of = |id: u64| of_mix(StreamMix::Main, id);
        let streams: Vec<TranseptStreamStatus> = g
            .live
            .iter()
            .map(|l| TranseptStreamStatus {
                destination: l.destination.clone(),
                name: l.name.clone(),
                started_ms: l.started_ms,
                duration_s: l.started.elapsed().as_secs(),
                main: of_mix(l.mix, l.main),
                backup: l.backup.map(|b| of_mix(l.mix, b)),
                encoder: encoder_of(l.mix),
                mix: l.mix,
            })
            .collect();
        let recording = g.recording.as_ref().map(|r| {
            let s = of(r.dest);
            let isos: Vec<TranseptIsoStatus> = r.isos.iter().map(iso_status).collect();
            let vertical = r.vertical.as_ref().map(iso_status);
            let mut health = s.health;
            let mut problem = s.problem.clone();
            if let Some(i) = (isos.iter()).find(|i| i.state == TranseptStreamState::Failed) {
                health = worse(health, TranseptHealth::Warning);
                problem.get_or_insert_with(|| format!("{} isn't being recorded", i.name));
            }
            if vertical
                .as_ref()
                .is_some_and(|v| v.state == TranseptStreamState::Failed)
            {
                health = worse(health, TranseptHealth::Warning);
                problem.get_or_insert_with(|| "the vertical version isn't being recorded".into());
            }
            TranseptRecordingStatus {
                folder: r.folder.display().to_string(),
                file: name_of(&written_to(
                    &r.file,
                    gw_status.get(&dkey(StreamMix::Main, r.dest)),
                )),
                state: s.state,
                error: s.error.clone(),
                health,
                problem,
                paused: r.paused_since.is_some(),
                started_ms: r.started_ms,
                duration_s: r.recorded().as_secs(),
                bytes: s.bytes,
                video_kbps: s.video_kbps,
                skipped_pictures: s.skipped_pictures,
                encoder: encoder.clone(),
                isos,
                iso_pictures: g.give.taking(),
                vertical,
            }
        });
        let settings = &g.stored.recording;
        let cams = self.on_their_own(settings).len()
            + usize::from(settings.vertical && self.transept.vertical_mix().is_some());
        let per_hour =
            bytes_per_hour(video_mbps(settings.quality, format, true)) * (1 + cams as u64);
        let disk = TranseptDiskStatus {
            folder: self.disk_folder(g).display().to_string(),
            free_bytes: g.free,
            bytes_per_hour: per_hour,
            needed_bytes: needed_bytes(settings, format, cams),
            ..TranseptDiskStatus::default()
        };
        let disk = with_time_left(disk, settings.min_free_gb, recording.as_ref());
        let mut alerts = Vec::new();
        let mut trouble = |about: &str, health: TranseptHealth, text: Option<&String>| {
            if health == TranseptHealth::Ok {
                return;
            }
            let calm =
                about != "recording" && g.again_at.is_some_and(|at| at.elapsed() < AGAIN_CALM);
            if let Some((since, since_ms)) = g.trouble.get(about)
                && since.elapsed() >= ALERT_AFTER
                && !calm
            {
                alerts.push(TranseptAlert {
                    level: health,
                    about: about.to_string(),
                    text: text.cloned().unwrap_or_default(),
                    since_ms: *since_ms,
                });
            }
        };
        for s in &streams {
            let h = worse(
                s.main.health,
                s.backup.as_ref().map_or(TranseptHealth::Ok, |b| b.health),
            );
            let text = s
                .main
                .problem
                .clone()
                .or(s
                    .backup
                    .as_ref()
                    .and_then(|b| b.problem.as_ref().map(|p| format!("backup ingest: {p}"))))
                .map(|p| format!("{}: {p}", s.name));
            trouble(&s.destination, h, text.as_ref());
        }
        if let Some(r) = &recording {
            let text = r.problem.as_ref().map(|p| format!("Recording: {p}"));
            trouble("recording", r.health, text.as_ref());
        }
        if let Some(r) = &recording
            && let Some((at, since_ms)) = g.given
            && (r.iso_pictures != TranseptIsoPictures::All || at.elapsed() < RESTORED_FOR)
        {
            let (level, text) = given_words(r.iso_pictures, !streams.is_empty());
            alerts.push(TranseptAlert {
                level,
                about: "recording".into(),
                text,
                since_ms,
            });
        }
        if let Some((text, at, at_ms)) = &g.note
            && at.elapsed() < NOTE_FOR
        {
            alerts.push(TranseptAlert {
                level: TranseptHealth::Warning,
                about: "recording".into(),
                text: text.clone(),
                since_ms: *at_ms,
            });
        }
        TranseptStreamsStatus {
            busy: !streams.is_empty() || recording.is_some(),
            streams,
            recording,
            disk,
            alerts,
        }
    }

    /// Sends `transeptStreamsChanged` when the status differs from the last one sent; the
    /// status.
    fn publish(&self) -> TranseptStreamsStatus {
        let mut g = lock(&self.inner);
        let running = Running {
            live: g.live.iter().map(|l| l.destination.clone()).collect(),
            recording: g.recording.is_some(),
            paused: (g.recording.as_ref()).is_some_and(|r| r.paused_since.is_some()),
            black: (self.transept.status().switcher).is_some_and(|s| s.ftb),
        };
        self.again.keep(running);
        let now = self.build(&g);
        if g.sent.as_ref() != Some(&now) {
            g.sent = Some(now.clone());
            let _ = self
                .events
                .send(Arc::new(ServerMessage::TranseptStreamsChanged {
                    streams: now.clone(),
                }));
        }
        now
    }

    /// One look of the watcher: an engine started again tapped, an engine gone stops
    /// everything, the disk, health and alerts, the event.
    fn tick(&self) {
        if !self.busy() {
            let mut g = lock(&self.inner);
            g.trouble.clear();
            g.dropped.clear();
            g.dropping.clear();
            // The disk while idle too (other writers fill it), every [`DISK_EVERY`].
            let folder = g
                .disk_read
                .is_none_or(|t| t.elapsed() >= DISK_EVERY)
                .then(|| self.disk_folder(&g));
            drop(g);
            if let Some(folder) = folder {
                let free = vesper_core::disk::space(&folder).ok().map(|s| s.available);
                let mut g = lock(&self.inner);
                g.disk_read = Some(Instant::now());
                if free.is_some() && self.disk_folder(&g) == folder {
                    g.free = free;
                }
            }
            self.publish();
            return;
        }
        let generation = self.transept.generation();
        {
            let _ops = lock(&self.ops);
            if generation == 0 {
                // Turned off: everything stops. Enabled but not running (a restart on its
                // way, a start that failed): kept, tapped again once it runs.
                if !self.transept.status().enabled {
                    tracing::warn!(
                        "Transept was turned off: its streams and recording were stopped"
                    );
                    self.stop_all_locked();
                }
            } else {
                self.tap_again();
            }
        }
        // The disk, off the locks.
        let disk = {
            let g = lock(&self.inner);
            g.recording
                .as_ref()
                .filter(|_| g.disk_read.is_none_or(|t| t.elapsed() >= DISK_EVERY))
                .map(|r| (r.folder.clone(), r.min_free))
        };
        if let Some((folder, min_free)) = disk {
            let free = vesper_core::disk::space(&folder).ok().map(|s| s.available);
            {
                let mut g = lock(&self.inner);
                g.disk_read = Some(Instant::now());
                if free.is_some() {
                    g.free = free;
                }
            }
            if let Some(free) = free
                && free < min_free / 2
            {
                let _ops = lock(&self.ops);
                if self.stop_recording_locked() {
                    tracing::warn!(
                        free,
                        "the Transept recordings disk is nearly full: recording stopped"
                    );
                    lock(&self.inner).note = Some((
                        format!(
                            "Recording stopped: only {:.1} GB left on the recordings disk",
                            free as f64 / 1e9
                        ),
                        Instant::now(),
                        now_ms(),
                    ));
                }
            }
        }
        self.look_at_load();
        // Dropped packets since the last look, and how long each problem has lasted.
        {
            let mut g = lock(&self.inner);
            let statuses: Vec<(u64, u64)> = [StreamMix::Main, StreamMix::Vertical]
                .into_iter()
                .filter_map(|m| slot(&g, m).map(|p| (m, p.gw.status())))
                .flat_map(|(m, st)| st.into_iter().map(move |s| (dkey(m, s.id), s.dropped)))
                .collect();
            let mut dropping = HashSet::new();
            let mut dropped = HashMap::new();
            for (k, n) in statuses {
                if g.dropped.get(&k).is_some_and(|d| n > *d) {
                    dropping.insert(k);
                }
                dropped.insert(k, n);
            }
            g.dropping = dropping;
            g.dropped = dropped;
            let st = self.build(&g);
            let mut bad: Vec<String> = st
                .streams
                .iter()
                .filter(|s| {
                    s.main.health != TranseptHealth::Ok
                        || s.backup
                            .as_ref()
                            .is_some_and(|b| b.health != TranseptHealth::Ok)
                })
                .map(|s| s.destination.clone())
                .collect();
            if st
                .recording
                .as_ref()
                .is_some_and(|r| r.health != TranseptHealth::Ok)
            {
                bad.push("recording".into());
            }
            g.trouble.retain(|k, _| bad.contains(k));
            for k in bad {
                g.trouble
                    .entry(k)
                    .or_insert_with(|| (Instant::now(), now_ms()));
            }
        }
        self.publish();
    }

    /// The files on their own take fewer pictures while the program can't keep up, and more
    /// again after ([`GiveWay`]).
    fn look_at_load(&self) {
        let rate = {
            let (n, d) = self.format().fps.fraction();
            f64::from(n) / f64::from(d)
        };
        let mut g = lock(&self.inner);
        let Some(rec) = g.recording.as_ref().filter(|r| !r.isos.is_empty()) else {
            return;
        };
        let sent = |s: &DestinationStatus, file: bool| Sent {
            skipped: s.skipped_pictures,
            file: file.then_some((s.lag_ms, s.disk_cuts)),
        };
        let mut load = Load::default();
        for m in [StreamMix::Main, StreamMix::Vertical] {
            for s in slot(&g, m).iter().flat_map(|p| p.gw.status()) {
                let file = m == StreamMix::Main && s.id == rec.dest;
                load.sent.insert(dkey(m, s.id), sent(&s, file));
            }
        }
        if let Some(v) = rec.vertical.as_ref().and_then(|v| v.run.as_ref()) {
            for s in v.gw.status() {
                load.sent.insert(u64::MAX, sent(&s, true));
            }
        }
        load.pictures =
            (g.program.as_ref()).map(|p| (p.fed.pictures.load(Ordering::Relaxed), rate));
        let Some((taking, why)) = g.give.look(Instant::now(), load) else {
            return;
        };
        g.given = Some((Instant::now(), now_ms()));
        for run in (g.recording.iter().flat_map(|r| &r.isos)).filter_map(|i| i.run.as_ref()) {
            if let Some(t) = &run.tap {
                t.set_level(give_way::level(taking));
            }
        }
        match why {
            Some(why) => tracing::warn!(
                pictures = ?taking,
                "Transept: recordings of cameras and inputs on their own take fewer pictures so that the stream keeps up: {why}"
            ),
            None => tracing::info!(
                pictures = ?taking,
                "Transept: recordings of cameras and inputs on their own take more pictures again"
            ),
        }
    }

    /// Something recorded on its own is another input of the engine by now.
    fn moved(&self) -> bool {
        let g = lock(&self.inner);
        (g.recording.iter().flat_map(|r| &r.isos)).any(|i| self.is_stale(i))
    }

    fn is_stale(&self, i: &Iso) -> bool {
        let tap = i.run.as_ref().and_then(|r| r.tap.as_ref());
        tap.is_some_and(|t| self.transept.is_stale(t, &i.feed))
    }

    /// Taps again what gives no more pictures: the engine was started again since, or an input
    /// of it is another one (`ops` held).
    fn tap_again(&self) {
        let mut g = lock(&self.inner);
        let mut again = false;
        for mix in [StreamMix::Main, StreamMix::Vertical] {
            let (p, feed) = match mix {
                StreamMix::Main => (g.program.as_mut(), Feed::Program),
                StreamMix::Vertical => (g.vertical.as_mut(), Feed::Vertical),
            };
            let Some(p) = p.filter(|p| self.transept.is_stale(&p.tap, &feed)) else {
                continue;
            };
            let gw = p.gw.clone();
            let tap = match mix {
                StreamMix::Main => self.tap_program(&gw, &p.fed),
                StreamMix::Vertical => self.tap_vertical(&gw),
            };
            match tap {
                Ok(t) => {
                    p.tap = t;
                    again = true;
                }
                Err(e) => tracing::warn!(
                    "Transept streams: the {} can't be tapped again: {}",
                    if mix == StreamMix::Main {
                        "program"
                    } else {
                        "vertical version"
                    },
                    e.message
                ),
            }
        }
        if again {
            // (The pictures missed meanwhile are no sign of a slow machine.)
            g.give.forget();
        }
        let level = give_way::level(g.give.taking());
        let Some(r) = g.recording.as_mut() else {
            return;
        };
        for iso in r.isos.iter_mut().chain(r.vertical.as_mut()) {
            if !self.is_stale(iso) {
                continue;
            }
            let Some(run) = iso.run.as_mut() else {
                continue;
            };
            match self.tap_own(&iso.feed, &run.gw) {
                Ok(t) => {
                    if iso.feed != Feed::Vertical {
                        t.set_level(level);
                    }
                    run.skipped = run.skipped();
                    run.tap = Some(t);
                    iso.error = None;
                    tracing::info!(name = %iso.name, "Transept: a recording on its own goes on from its new input");
                }
                Err(e) => {
                    if e.code == ErrorCode::NotFound {
                        // (Removed: it isn't coming back.)
                        run.skipped = run.skipped();
                        run.tap = None;
                    }
                    iso.error = Some(e.message);
                }
            }
        }
        if again {
            tracing::info!("Transept streams: the engine started again, tapped again");
        }
    }

    /// `GET /transept/recordings`: the recordings folder's MP4 and MKV files, newest first.
    pub fn recordings(&self) -> Vec<TranseptRecordingFile> {
        let (folder, writing) = {
            let g = lock(&self.inner);
            let folder = self.folder_of(&g.stored.recording);
            // The files being written: the program's (and its parts) and the ISOs'.
            let writing: Vec<String> = g
                .recording
                .as_ref()
                .map(|r| {
                    let mut v: Vec<String> = r
                        .isos
                        .iter()
                        .chain(&r.vertical)
                        .map(|i| iso_status(i).file)
                        .collect();
                    let st = g.program.as_ref().map(|p| p.gw.status());
                    let st = st.iter().flatten().find(|s| s.id == r.dest);
                    if let Some(stem) = written_to(&r.file, st).file_stem() {
                        v.push(stem.to_string_lossy().into_owned());
                    }
                    v
                })
                .unwrap_or_default();
            (folder, writing)
        };
        let Ok(rd) = std::fs::read_dir(&folder) else {
            return Vec::new();
        };
        let mut files: Vec<(PathBuf, String, u64, u64)> = rd
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let ext = path.extension()?.to_str()?.to_ascii_lowercase();
                if ext != "mp4" && ext != "mkv" {
                    return None;
                }
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as u64);
                let name = path.file_name()?.to_string_lossy().into_owned();
                Some((path, name, meta.len(), modified))
            })
            .collect();
        files.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
        files.truncate(MAX_LISTED);
        let mut cache = lock(&self.durations);
        files
            .into_iter()
            .map(|(path, name, bytes, modified_ms)| {
                let recording = writing.iter().any(|w| name.starts_with(w.as_str()));
                let duration_s = if recording {
                    None
                } else {
                    match cache.get(&path) {
                        Some((b, m, d)) if *b == bytes && *m == modified_ms => *d,
                        _ => {
                            let d = ::media::probe(&path).ok().and_then(|i| i.duration);
                            cache.insert(path.clone(), (bytes, modified_ms, d));
                            d
                        }
                    }
                };
                TranseptRecordingFile {
                    name,
                    bytes,
                    modified_ms,
                    duration_s,
                    recording,
                }
            })
            .collect()
    }
}

/// How a file recorded on its own (a camera, an input, the vertical version) is doing.
fn iso_status(i: &Iso) -> TranseptIsoStatus {
    let st = (i.run.as_ref()).and_then(|r| r.gw.status().into_iter().find(|s| s.id == r.dest));
    let ing = st.as_ref().map(|s| ingest(s, false));
    let (camera, input) = match &i.feed {
        Feed::Camera(id) => (id.clone(), None),
        Feed::Input(id) => (String::new(), Some(id.clone())),
        _ => (String::new(), None),
    };
    TranseptIsoStatus {
        camera,
        input,
        name: i.name.clone(),
        file: name_of(&written_to(Path::new(&i.file), st.as_ref())),
        state: ing
            .as_ref()
            .map_or(TranseptStreamState::Failed, |x| x.state),
        error: i
            .error
            .clone()
            .or(ing.as_ref().and_then(|x| x.error.clone())),
        bytes: ing.as_ref().map_or(0, |x| x.bytes),
        skipped_pictures: ing.map_or(0, |x| x.skipped_pictures)
            + i.run.as_ref().map_or(0, IsoRun::skipped),
    }
}

/// What the operators are told of the files on their own taking `now`, once they took fewer
/// (`streaming`: something is live); level `Ok`: it is over.
fn given_words(now: TranseptIsoPictures, streaming: bool) -> (TranseptHealth, String) {
    let first = if streaming {
        "the stream keeps up"
    } else {
        "the program's recording keeps up"
    };
    match now {
        TranseptIsoPictures::All => (
            TranseptHealth::Ok,
            "Camera recordings have every picture again".into(),
        ),
        TranseptIsoPictures::Half => (
            TranseptHealth::Warning,
            format!("Camera recordings use fewer pictures so {first}"),
        ),
        TranseptIsoPictures::None => (
            TranseptHealth::Warning,
            format!("Camera recordings take only sound for now so {first}"),
        ),
    }
}

/// A mix's gateway slot.
fn slot(g: &Inner, mix: StreamMix) -> Option<&Program> {
    match mix {
        StreamMix::Main => g.program.as_ref(),
        StreamMix::Vertical => g.vertical.as_ref(),
    }
}

/// The gateways there are, by mix.
fn gateways(g: &Inner) -> HashMap<StreamMix, Arc<Gateway>> {
    [StreamMix::Main, StreamMix::Vertical]
        .into_iter()
        .filter_map(|m| slot(g, m).map(|p| (m, p.gw.clone())))
        .collect()
}

/// The format a mix is sent at (for its bit rate): the program's, or the vertical version's
/// size at the program's rate.
fn mix_format(format: TranseptFormat, mix: StreamMix) -> TranseptFormat {
    match mix {
        StreamMix::Main => format,
        StreamMix::Vertical => TranseptFormat {
            resolution: TranseptResolution::Vertical1080,
            fps: format.fps,
        },
    }
}

/// A gateway destination's key in the dropped-packet counts: the vertical version's
/// gateway numbers its destinations on its own, so its keys are set apart.
fn dkey(mix: StreamMix, id: u64) -> u64 {
    match mix {
        StreamMix::Main => id,
        StreamMix::Vertical => id | (1 << 63),
    }
}

/// `disk` with how long recording can go on (see [`TranseptDiskStatus::seconds_left`]): the
/// free space less the half of `min_free_gb` where a recording stops, at the running
/// recording's own rate (every file it writes, while not paused) once it has run
/// [`TRANSEPT_DISK_RATE_AFTER_S`], else at `bytes_per_hour`; `low` under
/// [`TRANSEPT_DISK_LOW_S`] or under `needed_bytes`.
fn with_time_left(
    mut disk: TranseptDiskStatus,
    min_free_gb: f64,
    rec: Option<&TranseptRecordingStatus>,
) -> TranseptDiskStatus {
    let Some(free) = disk.free_bytes else {
        return disk;
    };
    let written = rec.map_or(0, |r| {
        r.bytes
            + r.isos.iter().map(|i| i.bytes).sum::<u64>()
            + r.vertical.as_ref().map_or(0, |v| v.bytes)
    });
    let current =
        rec.is_some_and(|r| !r.paused && r.duration_s >= TRANSEPT_DISK_RATE_AFTER_S && written > 0);
    let per_second = if current {
        written as f64 / rec.map_or(1, |r| r.duration_s) as f64
    } else {
        disk.bytes_per_hour as f64 / 3600.0
    };
    let reserve = (min_free_gb.max(0.0) * 1e9 / 2.0) as u64;
    let usable = free.saturating_sub(reserve);
    disk.seconds_left = (per_second > 0.0).then(|| (usable as f64 / per_second) as u64);
    disk.at_current_rate = current;
    disk.low =
        free < disk.needed_bytes || disk.seconds_left.is_some_and(|s| s < TRANSEPT_DISK_LOW_S);
    disk
}

/// The least free space a recording starts with: the minimum set, or 15 minutes of it.
fn needed_bytes(r: &TranseptRecordingSettings, format: TranseptFormat, isos: usize) -> u64 {
    let hour = bytes_per_hour(video_mbps(r.quality, format, true)) * (1 + isos as u64);
    ((r.min_free_gb * 1e9) as u64).max(hour / 4)
}

/// Adds a destination's ingests to the program's gateway.
fn start_one(gw: &Gateway, d: &StoredDestination, format: TranseptFormat) -> std::io::Result<Live> {
    let settings = StreamSettings {
        codec: Codec::H264,
        video_mbps: video_mbps(d.quality, format, false),
        audio_kbps: AUDIO_KBPS,
        ..StreamSettings::default()
    };
    let opts = AddOptions {
        adaptive_floor_mbps: d.adaptive.then_some(ADAPTIVE_FLOOR_MBPS),
        ..AddOptions::default()
    };
    let key = d.key.as_deref();
    let main = gw.add_opts(
        destination_of(send_url(&d.url, key)),
        settings.clone(),
        opts.clone(),
    )?;
    let backup = match &d.backup_url {
        Some(b) => match gw.add_opts(destination_of(send_url(b, key)), settings, opts) {
            Ok(id) => Some(id),
            Err(e) => {
                gw.remove(main);
                return Err(e);
            }
        },
        None => None,
    };
    Ok(Live {
        destination: d.id.clone(),
        name: d.name.clone(),
        mix: d.mix,
        main,
        backup,
        started: Instant::now(),
        started_ms: now_ms(),
    })
}

/// Waits (at most `timeout`) until destination `id`, removed, is finished: a recording's
/// last packets written and its file closed. `Gateway::remove` returns at once, and a stop
/// that answered before the file was whole let a reader find it half written.
fn finished(gw: &Gateway, id: u64, timeout: Duration) {
    let end = Instant::now() + timeout;
    let t0 = Instant::now();
    while Instant::now() < end {
        let done = gw
            .status()
            .iter()
            .find(|s| s.id == id)
            .is_none_or(|s| matches!(s.state, State::Done | State::Failed(_)));
        if done {
            tracing::debug!(
                waited_ms = t0.elapsed().as_millis() as u64,
                "Transept: recording finished"
            );
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    tracing::warn!(id, "Transept: a recording took over {timeout:?} to finish");
}

fn remove_live(gw: &Gateway, l: &Live) {
    gw.remove(l.main);
    if let Some(b) = l.backup {
        gw.remove(b);
    }
}

/// The watcher (see the module docs): once a second until the server stops.
fn watch(me: Weak<TranseptStreams>) {
    let mut ticked = Instant::now();
    loop {
        std::thread::sleep(MOVED);
        let Some(s) = me.upgrade() else { return };
        if s.stopped.load(Ordering::Relaxed) {
            return;
        }
        if ticked.elapsed() >= TICK {
            ticked = Instant::now();
            s.tick();
        } else if s.moved() {
            let _ops = lock(&s.ops);
            s.tap_again();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{TranseptFrameRate, TranseptResolution};

    fn put(name: &str, service: StreamService) -> PutTranseptDestination {
        PutTranseptDestination {
            name: name.into(),
            service,
            adaptive: true,
            selected: true,
            ..PutTranseptDestination::default()
        }
    }

    /// While a recording runs, its folder's disk is shown, whatever the settings say now
    /// (changed mid-recording); else the settings' folder.
    #[test]
    fn the_disk_shown_is_the_running_recording_s() {
        let settings = || PathBuf::from("/settings-now");
        assert_eq!(
            disk_folder(Some(Path::new("/recording")), settings),
            PathBuf::from("/recording")
        );
        assert_eq!(disk_folder(None, settings), PathBuf::from("/settings-now"));
    }

    #[test]
    fn the_disk_says_how_long_recording_can_go_on() {
        const GB: u64 = 1_000_000_000;
        let disk = |free: Option<u64>| TranseptDiskStatus {
            folder: "/rec".into(),
            free_bytes: free,
            bytes_per_hour: 3600 * 1_000_000, // 1 MB/s
            needed_bytes: GB,
            ..TranseptDiskStatus::default()
        };
        // Not recording: at the settings' rate, the half of the minimum kept back.
        let d = with_time_left(disk(Some(11 * GB)), 2.0, None);
        assert_eq!(d.seconds_left, Some(10_000));
        assert!(!d.at_current_rate && !d.low);
        // Unknown free space: nothing worked out.
        let d = with_time_left(disk(None), 2.0, None);
        assert_eq!((d.seconds_left, d.low), (None, false));
        // A recording past its first half minute: its own rate (4 MB/s over every file).
        let mut rec = TranseptRecordingStatus {
            duration_s: 100,
            bytes: 300_000_000,
            isos: vec![TranseptIsoStatus {
                bytes: 100_000_000,
                ..TranseptIsoStatus::default()
            }],
            ..TranseptRecordingStatus::default()
        };
        let d = with_time_left(disk(Some(11 * GB)), 2.0, Some(&rec));
        assert_eq!(d.seconds_left, Some(2_500));
        assert!(d.at_current_rate && !d.low);
        // Under ten minutes left: low.
        let d = with_time_left(disk(Some(3 * GB)), 2.0, Some(&rec));
        assert_eq!(d.seconds_left, Some(500));
        assert!(d.low);
        // Paused, or too young to tell: the settings' rate again.
        rec.paused = true;
        let d = with_time_left(disk(Some(11 * GB)), 2.0, Some(&rec));
        assert_eq!((d.seconds_left, d.at_current_rate), (Some(10_000), false));
        rec.paused = false;
        rec.duration_s = TRANSEPT_DISK_RATE_AFTER_S - 1;
        let d = with_time_left(disk(Some(11 * GB)), 2.0, Some(&rec));
        assert!(!d.at_current_rate);
        // Less free than a recording needs to start: low whatever the time.
        let slow = TranseptDiskStatus {
            bytes_per_hour: 3600,
            ..disk(Some(GB / 2))
        };
        let d = with_time_left(slow, 0.0, None);
        assert!(d.seconds_left.unwrap() > TRANSEPT_DISK_LOW_S && d.low);
    }

    #[test]
    fn youtube_fills_in_its_ingests_and_hides_the_key() {
        let mut p = put("YouTube", StreamService::YouTube);
        p.backup = true;
        p.key = Some("abcd-efgh-ijkl-mnop".into());
        let d = checked("1".into(), p, None).unwrap();
        assert_eq!(d.url, YOUTUBE_INGEST);
        assert_eq!(d.backup_url.as_deref(), Some(YOUTUBE_BACKUP_INGEST));
        let shown = public(&d);
        assert!(shown.key_set);
        assert_eq!(shown.key_hint.as_deref(), Some("mnop"));
        let text = serde_json::to_string(&shown).unwrap();
        assert!(!text.contains("abcd-efgh"), "{text}");
        assert_eq!(
            send_url(&d.url, d.key.as_deref()),
            format!("{YOUTUBE_INGEST}/abcd-efgh-ijkl-mnop")
        );
        assert_eq!(
            send_url(d.backup_url.as_deref().unwrap(), d.key.as_deref()),
            format!("{YOUTUBE_BACKUP_INGEST}/abcd-efgh-ijkl-mnop")
        );
    }

    #[test]
    fn a_dead_ingest_stays_in_trouble_between_tries() {
        let st = |state, reconnects| DestinationStatus {
            id: 1,
            target: "srt://127.0.0.1:9".into(),
            state,
            encode: 0,
            bytes: 0,
            reconnects,
            dropped: 0,
            disk_cuts: 0,
            skipped_pictures: 0,
            skipping: false,
            sound_move_us: 0,
            sound_left_out: 0,
            sound_moved: 0,
            paused: false,
            adaptive: false,
            target_kbps: 0,
            video_kbps: 0,
            sent_kbps: 0,
            lag_ms: 0,
            via: None,
            start: None,
        };
        let first = ingest(&st(State::Connecting, 0), false);
        assert_eq!(first.state, TranseptStreamState::Connecting);
        assert_eq!(first.health, TranseptHealth::Ok);
        let retrying = ingest(&st(State::Retrying("refused".into()), 1), false);
        assert_eq!(retrying.health, TranseptHealth::Error);
        let again = ingest(&st(State::Connecting, 1), false);
        assert_eq!(again.state, TranseptStreamState::Reconnecting);
        assert_eq!(again.health, TranseptHealth::Error);
        assert!(again.problem.is_some());
    }

    #[test]
    fn short_keys_have_no_hint() {
        assert_eq!(key_hint("12345678"), None);
        assert_eq!(key_hint("123456789"), Some("6789".into()));
    }

    #[test]
    fn an_srt_key_is_its_stream_id_and_query_values_are_hidden() {
        let mut p = put("Site", StreamService::Custom);
        p.url = Some("srt://127.0.0.1:9000?passphrase=secret123456".into());
        p.key = Some("stream-one".into());
        let d = checked("1".into(), p, None).unwrap();
        assert_eq!(
            send_url(&d.url, d.key.as_deref()),
            "srt://127.0.0.1:9000?passphrase=secret123456&streamid=stream-one"
        );
        let shown = public(&d);
        assert_eq!(shown.url, "srt://127.0.0.1:9000?passphrase=***");
        // The shown URL sent back keeps the kept passphrase; another server's doesn't.
        let mut again = put("Site", StreamService::Custom);
        again.url = Some(shown.url.clone());
        let d2 = checked("1".into(), again.clone(), Some(&d)).unwrap();
        assert_eq!(d2.url, d.url);
        assert_eq!(d2.key, d.key, "same server: the key is kept");
        again.url = Some("srt://127.0.0.2:9000?passphrase=***".into());
        assert!(checked("1".into(), again, Some(&d)).is_err());
    }

    #[test]
    fn a_key_is_kept_only_for_the_same_server() {
        let mut p = put("Custom", StreamService::Custom);
        p.url = Some("rtmp://127.0.0.1/live".into());
        p.key = Some("k-123456789".into());
        let d = checked("1".into(), p, None).unwrap();
        let mut same = put("Custom", StreamService::Custom);
        same.url = Some("rtmp://127.0.0.1/other".into());
        assert_eq!(checked("1".into(), same, Some(&d)).unwrap().key, d.key);
        let mut moved = put("Custom", StreamService::Custom);
        moved.url = Some("rtmp://127.0.0.9/live".into());
        assert_eq!(checked("1".into(), moved, Some(&d)).unwrap().key, None);
        let mut cleared = put("Custom", StreamService::Custom);
        cleared.url = Some("rtmp://127.0.0.1/live".into());
        cleared.key = Some(String::new());
        assert_eq!(checked("1".into(), cleared, Some(&d)).unwrap().key, None);
    }

    #[test]
    fn destinations_are_checked() {
        assert!(checked("1".into(), put("", StreamService::YouTube), None).is_err());
        assert!(checked("1".into(), put("No URL", StreamService::Custom), None).is_err());
        let mut p = put("Bad", StreamService::Custom);
        p.url = Some("http://example.invalid/live".into());
        assert_eq!(
            checked("1".into(), p, None).unwrap_err().field.as_deref(),
            Some("url")
        );
        let mut p = put("Backup", StreamService::Facebook);
        p.backup = true;
        assert_eq!(
            checked("1".into(), p, None).unwrap_err().field.as_deref(),
            Some("backupUrl")
        );
        let mut p = put("Spaces", StreamService::YouTube);
        p.key = Some("a b".into());
        assert_eq!(
            checked("1".into(), p, None).unwrap_err().field.as_deref(),
            Some("key")
        );
    }

    #[test]
    fn bit_rates_follow_the_format() {
        let f = |resolution, fps| TranseptFormat { resolution, fps };
        let hd = f(TranseptResolution::Hd1080, TranseptFrameRate::Fps30);
        assert_eq!(video_mbps(StreamQuality::Standard, hd, false), 4.5);
        assert_eq!(video_mbps(StreamQuality::High, hd, true), 20.0);
        let hd60 = f(TranseptResolution::Hd1080, TranseptFrameRate::Fps5994);
        assert_eq!(video_mbps(StreamQuality::High, hd60, false), 9.0);
        let small = f(TranseptResolution::Hd720, TranseptFrameRate::Fps30);
        assert!(video_mbps(StreamQuality::Standard, small, false) < 4.5);
        let uhd = f(TranseptResolution::Uhd2160, TranseptFrameRate::Fps60);
        assert_eq!(video_mbps(StreamQuality::Best, uhd, false), 50.0);
        assert_eq!(
            video_mbps(StreamQuality::Low, small, false),
            3.0 * (1280.0 * 720.0) / (1920.0 * 1080.0)
        );
    }

    #[test]
    fn a_recording_needs_its_minimum_or_a_quarter_hour() {
        let mut r = TranseptRecordingSettings {
            min_free_gb: 0.0,
            ..TranseptRecordingSettings::default()
        };
        let hd = TranseptFormat::default();
        let quarter = bytes_per_hour(20.0) / 4;
        assert_eq!(needed_bytes(&r, hd, 0), quarter);
        assert_eq!(needed_bytes(&r, hd, 2), bytes_per_hour(20.0) * 3 / 4);
        r.min_free_gb = 100.0;
        assert_eq!(needed_bytes(&r, hd, 0), 100_000_000_000);
    }

    #[test]
    fn recording_settings_are_checked() {
        let ok = TranseptRecordingSettings::default();
        assert!(check_recording(&ok).is_ok());
        for bad in [
            TranseptRecordingSettings {
                name: " ".into(),
                ..ok.clone()
            },
            TranseptRecordingSettings {
                split_minutes: 2000,
                ..ok.clone()
            },
            TranseptRecordingSettings {
                min_free_gb: -1.0,
                ..ok.clone()
            },
            TranseptRecordingSettings {
                folder: Some("relative/dir".into()),
                ..ok.clone()
            },
        ] {
            assert!(check_recording(&bad).is_err(), "{bad:?}");
        }
    }
}

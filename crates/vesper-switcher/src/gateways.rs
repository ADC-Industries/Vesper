//! Recording and streaming a Vesper screen through IDN's gateway (`idn_ffmpeg::gateway`): see
//! `docs/RECORD-STREAM-PLAN.md`. (Transept's program has its own: [`crate::streams`].)
//!
//! - **Jobs.** The recording and each running stream target is a job with a [`Gateway`] of
//!   its own (one encode each; stopping one closes its gateway and waits for the file's
//!   trailer or the stream's last packets, so nothing else is disturbed).
//! - **Feeds.** Every screen that has jobs has one [`feed`], which gives them its pictures and
//!   the program sound, whatever becomes of the program that shows and plays them. The feed
//!   stops when the screen's last job goes.
//! - **Disk.** A recording refuses to start under `minFreeGb` free in its folder; while it
//!   runs, it is checked every 5 s and stopped (a warning notice) under half of that. The
//!   check runs on a thread of its own, one at a time, without the gateways' lock (a stalled
//!   network folder blocks only that thread); the status shows its last reading. Starting
//!   and splitting the recording make, name and open its files without the gateways' lock
//!   too (one at a time per folder: a second start or split there meanwhile is refused as
//!   busy, "the recordings folder is not answering"), so a stalled folder holds up only that
//!   request and that folder, never the status, the streams, the settings or a start in
//!   another folder.
//! - **The end.** [`Gateways::shutdown`] finishes the files and closes the streams. What a
//!   crash ended goes on at the next start ([`crate::again`]).
//! - **Secrets.** Stream keys and SRT URLs are kept in `machine/streaming.json` (owner-only
//!   on Unix; not in settings backups) and never logged or sent back: status and logs use
//!   the target's name and the gateway's redacted description.

mod feed;

use crate::again::{Again, Screens, WentOn};
use crate::host::{Host, ScreenInfo};
use feed::{Feed, HOLD};
use idn_ffmpeg::gateway::{Bits, Container, Destination, Gateway, State, StreamSettings};
use idn_open_protocol::codec::Codec;
use media::sending::{
    encoder_for, file_safe, name_of, redact_srt, server_of, srt_has_hidden_value, stamp,
    unredact_srt, written_to,
};
use model::ScreenId;
use protocol::{
    ApiError, ErrorCode, GatewayState, RecordingContainer, RecordingSettings, RecordingStatus,
    StreamCodec, StreamEncoder, StreamKind, StreamStatus, StreamTarget, StreamingSettings,
    StreamingStatus,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::watch;
use vesper_core::lock;

/// Longest name of a stream target.
const MAX_NAME: usize = 64;
/// Where the settings are kept, under the data folder.
pub const SETTINGS_FILE: &str = "machine/streaming.json";
/// The default recordings folder, under the data folder.
pub const RECORDINGS_DIR: &str = "recordings";
/// Most stream targets.
pub const MAX_TARGETS: usize = 16;

/// The key of the notice that a full disk ended the recording.
const DISK_NOTICE: &str = "recording-disk";
/// How long the end of the program waits for the recording's file.
const FINISH: Duration = Duration::from_secs(10);

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, msg)
}

fn conflict(msg: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Conflict, msg)
}

fn no_target() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "no such target")
}

/// Whether a screen is recorded and streamed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Busy {
    pub recording: bool,
    pub streaming: bool,
}

/// What `machine/streaming.json` holds (keys included).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    recording: RecordingSettings,
    targets: Vec<StreamTarget>,
}

/// The recording in progress.
struct Recording {
    screen: ScreenId,
    gw: Arc<Gateway>,
    /// What each part is encoded with (a split's new part too).
    settings: StreamSettings,
    dest: u64,
    folder: PathBuf,
    file: PathBuf,
    part: u32,
    /// Bytes of the parts closed by a split.
    bytes_before: u64,
    started: Instant,
    started_at: u64,
    min_free: u64,
    /// Free bytes in `folder` at the last disk check.
    free: Arc<AtomicU64>,
}

/// A stream target that is running.
struct Stream {
    screen: ScreenId,
    gw: Arc<Gateway>,
    dest: u64,
    name: String,
    started: Instant,
    started_at: u64,
}

#[derive(Default)]
struct Inner {
    stored: Stored,
    recording: Option<Recording>,
    streams: HashMap<String, Stream>,
    feeds: HashMap<ScreenId, Feed>,
    /// The program ends: nothing starts any more.
    stopped: bool,
}

/// The box's recording and streams of its screens.
pub struct Gateways {
    me: Weak<Gateways>,
    data_dir: PathBuf,
    /// The server ([`Gateways::start`]).
    host: OnceLock<Arc<dyn Host>>,
    again: Arc<Again>,
    busy: watch::Sender<Busy>,
    inner: Mutex<Inner>,
    /// The folders a start or split is using right now (without `inner`): one at a time per
    /// folder, so a folder that stopped answering holds up only itself (R1-1).
    files: Mutex<Vec<PathBuf>>,
}

/// A recordings folder claimed by a start or split ([`Gateways::claim_folder`]); released
/// when dropped.
struct FolderClaim<'a> {
    claims: &'a Mutex<Vec<PathBuf>>,
    folder: PathBuf,
}

impl Drop for FolderClaim<'_> {
    fn drop(&mut self) {
        let mut c = lock(self.claims);
        if let Some(i) = c.iter().position(|f| *f == self.folder) {
            c.swap_remove(i);
        }
    }
}

/// The answer to a start or split while another one still waits on the same folder.
fn folder_busy() -> ApiError {
    conflict(
        "the recordings folder is not answering: a start or split there is still waiting on it",
    )
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn codec_of(c: StreamCodec) -> Codec {
    match c {
        StreamCodec::H264 => Codec::H264,
        StreamCodec::Hevc => Codec::Hevc,
        StreamCodec::Av1 => Codec::Av1,
    }
}

fn stream_codec(c: Codec) -> StreamCodec {
    match c {
        Codec::H264 => StreamCodec::H264,
        Codec::Hevc => StreamCodec::Hevc,
        Codec::Av1 => StreamCodec::Av1,
    }
}

/// H.264 was chosen because what plays it takes H.264: it stays that, 8 bits, where the library
/// would make HEVC of a program with more. The others keep the program's depth.
fn bits_of(c: Codec) -> Bits {
    match c {
        Codec::H264 => Bits::Eight,
        Codec::Hevc | Codec::Av1 => Bits::Auto,
    }
}

/// Every codec this box encodes, and with what.
pub fn encoders() -> Vec<StreamEncoder> {
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .filter_map(|c| {
            encoder_for(c).map(|(_, label)| StreamEncoder {
                codec: stream_codec(c),
                label,
            })
        })
        .collect()
}

/// A target as clients see it: no key, SRT query values hidden.
fn public_target(t: &StreamTarget) -> StreamTarget {
    StreamTarget {
        key: None,
        has_key: t.key.as_deref().is_some_and(|k| !k.is_empty()),
        url: match t.kind {
            StreamKind::Srt => redact_srt(&t.url),
            StreamKind::Rtmp => t.url.clone(),
        },
        ..t.clone()
    }
}

/// The URL a target sends to (the key appended for RTMP). Secret.
fn send_url(t: &StreamTarget) -> String {
    match (t.kind, t.key.as_deref().filter(|k| !k.is_empty())) {
        (StreamKind::Rtmp, Some(k)) => format!("{}/{}", t.url.trim_end_matches('/'), k.trim()),
        _ => t.url.clone(),
    }
}

fn check_rates(mbps: f64, kbps: u32, max_mbps: f64, max_kbps: u32) -> Result<(), ApiError> {
    if !(0.5..=max_mbps).contains(&mbps) {
        return Err(bad(format!("videoMbps must be 0.5–{max_mbps}")));
    }
    if !(64..=max_kbps).contains(&kbps) {
        return Err(bad(format!("audioKbps must be 64–{max_kbps}")));
    }
    Ok(())
}

fn check_recording(r: &RecordingSettings) -> Result<(), ApiError> {
    check_rates(r.video_mbps, r.audio_kbps, 100.0, 512)?;
    if r.split_minutes > 24 * 60 {
        return Err(bad("splitMinutes must be at most 1440"));
    }
    if !(0.0..=10_000.0).contains(&r.min_free_gb) {
        return Err(bad("minFreeGb must be 0–10000"));
    }
    if let Some(f) = &r.folder
        && !f.trim().is_empty()
        && !Path::new(f.trim()).is_absolute()
    {
        return Err(bad("folder must be an absolute path"));
    }
    Ok(())
}

fn check_target(t: &StreamTarget) -> Result<(), ApiError> {
    let name = t.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(bad("name must be 1–64 characters"));
    }
    let url = t.url.trim();
    let ok = match t.kind {
        StreamKind::Rtmp => url.starts_with("rtmp://") || url.starts_with("rtmps://"),
        StreamKind::Srt => url.starts_with("srt://"),
    };
    if !ok || url.len() < 10 || url.chars().any(char::is_whitespace) {
        return Err(bad(match t.kind {
            StreamKind::Rtmp => "url must be an rtmp:// or rtmps:// URL",
            StreamKind::Srt => "url must be an srt://host:port URL",
        }));
    }
    if t.kind == StreamKind::Srt && srt_has_hidden_value(url) {
        // An edited copy of the shown URL (its passphrase and stream ID hidden as `***`): saving
        // it would replace the real values with `***`.
        return Err(bad(
            "the SRT URL still has hidden values (***): type the whole URL again, with its passphrase and stream ID",
        ));
    }
    if t.key
        .as_deref()
        .is_some_and(|k| k.chars().any(char::is_whitespace))
    {
        return Err(bad("the stream key has spaces in it"));
    }
    check_rates(t.video_mbps, t.audio_kbps, 50.0, 320)
}

fn map_state(s: &State) -> (GatewayState, Option<String>) {
    match s {
        State::Connecting => (GatewayState::Connecting, None),
        State::Live => (GatewayState::Live, None),
        State::Retrying(m) => (GatewayState::Retrying, Some(m.clone())),
        State::Failed(m) => (GatewayState::Failed, Some(m.clone())),
        State::Done => (GatewayState::Idle, None),
    }
}

impl Gateways {
    /// Runs a capture action's operation (Record / Stream).
    pub fn run(&self, op: &model::CaptureOperation) -> Result<(), ApiError> {
        use model::CaptureOperation as Op;
        let targets = |target: &Option<String>| -> Vec<String> {
            match target {
                Some(t) => vec![t.clone()],
                None => self.settings().targets.into_iter().map(|t| t.id).collect(),
            }
        };
        let mut why = Vec::new();
        let mut failed = |r: Result<(), ApiError>| why.extend(r.err().map(|e| e.message));
        match op {
            Op::StartRecording => failed(self.start_recording(None).map(drop)),
            Op::StopRecording => failed(self.stop_recording()),
            Op::StartStream { target } => {
                for t in targets(target) {
                    failed(self.start_stream(&t, None).map(drop));
                }
            }
            Op::StopStream { target } => {
                for t in targets(target) {
                    let stopped = self.stop_stream(&t);
                    // Stopping every stream: a target that isn't streaming is fine.
                    if target.is_some() {
                        failed(stopped);
                    }
                }
            }
            Op::StopAll => {
                let _ = self.stop_recording();
                for t in targets(&None) {
                    let _ = self.stop_stream(&t);
                }
            }
            Op::Unknown => why.push("unknown operation".into()),
        }
        if why.is_empty() {
            Ok(())
        } else {
            Err(conflict(why.join("; ")))
        }
    }

    /// The gateways of a data folder, with its saved settings. What runs is kept in `again`.
    pub(crate) fn load(data_dir: &Path, again: Arc<Again>) -> Arc<Gateways> {
        let path = data_dir.join(SETTINGS_FILE);
        let stored = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!(
                    "{} could not be read ({e}); recording and streaming settings start empty",
                    path.display()
                );
                Stored::default()
            }),
            Err(_) => Stored::default(),
        };
        Arc::new_cyclic(|me| Gateways {
            me: me.clone(),
            data_dir: data_dir.to_path_buf(),
            host: OnceLock::new(),
            again,
            busy: watch::Sender::default(),
            inner: Mutex::new(Inner {
                stored,
                ..Inner::default()
            }),
            files: Mutex::new(Vec::new()),
        })
    }

    /// Gives them the server, whose screens they are.
    pub(crate) fn start(&self, host: Arc<dyn Host>) {
        let _ = self.host.set(host);
    }

    fn screens(&self) -> Vec<ScreenInfo> {
        self.host.get().map(|h| h.screens()).unwrap_or_default()
    }

    /// Whether anything is recorded or streamed, and each change of it.
    pub fn busy(&self) -> watch::Receiver<Busy> {
        self.busy.subscribe()
    }

    /// What runs changed: kept for a start after a crash, and told.
    fn changed(&self) {
        // (Under the lock: of two changes the later one is kept.)
        let g = lock(&self.inner);
        let mut streams: Vec<_> = (g.streams.iter())
            .map(|(id, s)| (id.clone(), s.screen))
            .collect();
        streams.sort();
        let busy = Busy {
            recording: g.recording.is_some(),
            streaming: !streams.is_empty(),
        };
        self.again.keep_screens(Screens {
            recording: g.recording.as_ref().map(|r| r.screen),
            streams,
        });
        self.busy
            .send_if_modified(|b| std::mem::replace(b, busy) != busy);
    }

    /// Goes on with what a crash ended: the streams, and the recording in a new file.
    pub(crate) fn go_on(&self, was: &Screens) -> WentOn {
        let failed = |what: &str, e: ApiError| {
            tracing::warn!("a screen's {what} wasn't started again: {}", e.message);
        };
        let mut w = WentOn::default();
        // (A recording has nobody waiting for it; a stream's viewers wait.)
        for (id, screen) in &was.streams {
            match self.start_stream(id, Some(*screen)) {
                Ok(s) => {
                    let name = s.streams.into_iter().find(|s| s.id == *id);
                    w.live.push(name.map(|s| s.name).unwrap_or_default());
                }
                Err(e) => {
                    failed("stream", e);
                    w.not_live += 1;
                }
            }
        }
        if let Some(screen) = was.recording {
            let started = self.start_recording(Some(screen));
            w.records = Some(started.is_ok());
            if let Err(e) = started {
                failed("recording", e);
            }
        }
        w
    }

    fn save(&self, stored: &Stored) -> Result<(), ApiError> {
        let path = self.data_dir.join(SETTINGS_FILE);
        let io = |e: std::io::Error| {
            ApiError::new(ErrorCode::Internal, format!("saving the settings: {e}"))
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let bytes = serde_json::to_vec_pretty(stored)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        // The stream keys: readable by the server's account only, from the first byte.
        vesper_core::fs::write_atomic_private(&path, &bytes).map_err(io)?;
        Ok(())
    }

    fn folder_of(&self, r: &RecordingSettings) -> PathBuf {
        match r.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => PathBuf::from(f),
            None => self.data_dir.join(RECORDINGS_DIR),
        }
    }

    /// `GET /streaming`.
    pub fn settings(&self) -> StreamingSettings {
        let g = lock(&self.inner);
        StreamingSettings {
            recording: g.stored.recording.clone(),
            targets: g.stored.targets.iter().map(public_target).collect(),
            recordings_folder: self.folder_of(&g.stored.recording).display().to_string(),
            encoders: encoders(),
        }
    }

    /// `PUT /streaming/recording`: applies to the next recording (a running one keeps its
    /// settings).
    pub fn set_recording(&self, mut r: RecordingSettings) -> Result<StreamingSettings, ApiError> {
        check_recording(&r)?;
        r.folder = r
            .folder
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty());
        {
            let mut g = lock(&self.inner);
            let mut next = g.stored.clone();
            next.recording = r;
            self.save(&next)?;
            g.stored = next;
        }
        Ok(self.settings())
    }

    /// `POST /streaming/targets`.
    pub fn add_target(&self, mut t: StreamTarget) -> Result<StreamTarget, ApiError> {
        t.id = format!("t{}", uuid::Uuid::new_v4().simple());
        t.name = t.name.trim().to_string();
        t.url = t.url.trim().to_string();
        t.key = t
            .key
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
            // An SRT target has no stream key (its secrets are in its URL, R1-2).
            .filter(|_| t.kind != StreamKind::Srt);
        check_target(&t)?;
        let mut g = lock(&self.inner);
        if g.stored.targets.len() >= MAX_TARGETS {
            return Err(bad(format!("at most {MAX_TARGETS} targets")));
        }
        let mut next = g.stored.clone();
        next.targets.push(t.clone());
        self.save(&next)?;
        g.stored = next;
        Ok(public_target(&t))
    }

    /// `PUT /streaming/targets/{id}`: `key` absent keeps the saved key while the server
    /// (scheme, host and port) stays the same, `""` clears it; an SRT URL's query values sent
    /// back hidden (`***`) keep the saved ones on the same server. For another server the
    /// secrets are entered again: an RTMP target with a saved key needs `key` (a new key, or
    /// `""` to save it without one), hidden SRT values are refused (they never leave the box
    /// for a server nobody entered them for). A running stream keeps going with its old
    /// settings until restarted.
    pub fn update_target(&self, id: &str, mut t: StreamTarget) -> Result<StreamTarget, ApiError> {
        let mut g = lock(&self.inner);
        let Some(i) = g.stored.targets.iter().position(|x| x.id == id) else {
            return Err(no_target());
        };
        let old = &g.stored.targets[i];
        t.id = old.id.clone();
        t.name = t.name.trim().to_string();
        t.url = t.url.trim().to_string();
        let same_server = t.kind == old.kind && server_of(&t.url) == server_of(&old.url);
        if t.kind == StreamKind::Srt {
            if same_server {
                t.url = unredact_srt(&t.url, &old.url);
            }
            if srt_has_hidden_value(&t.url) {
                return Err(bad(
                    "enter the SRT passphrase and stream ID again: they are kept only for the same server",
                ));
            }
        }
        let had_key = old.key.as_deref().is_some_and(|k| !k.is_empty());
        t.key = match t.key {
            None if same_server => old.key.clone(),
            // Never dropped without a word (H05-1): the key is typed again, or cleared.
            None if had_key && t.kind == StreamKind::Rtmp => {
                return Err(bad(
                    "enter the stream key again for the new server (or remove it): it is kept only for the same server",
                ));
            }
            None => None,
            Some(k) => Some(k.trim().to_string()).filter(|k| !k.is_empty()),
        };
        // An SRT target has no stream key (its secrets are in its URL, R1-2).
        if t.kind == StreamKind::Srt {
            t.key = None;
        }
        check_target(&t)?;
        let mut next = g.stored.clone();
        next.targets[i] = t.clone();
        self.save(&next)?;
        g.stored = next;
        Ok(public_target(&t))
    }

    /// `DELETE /streaming/targets/{id}` (a running stream is stopped first).
    pub fn delete_target(&self, id: &str) -> Result<(), ApiError> {
        if lock(&self.inner).streams.contains_key(id) {
            self.stop_stream(id)?;
        }
        let mut g = lock(&self.inner);
        let Some(i) = g.stored.targets.iter().position(|x| x.id == id) else {
            return Err(no_target());
        };
        let mut next = g.stored.clone();
        next.targets.remove(i);
        self.save(&next)?;
        g.stored = next;
        Ok(())
    }

    /// The screen to use: `asked`, else the setting's, else the first one that is on; it must
    /// be on.
    fn pick_screen(
        screens: &[ScreenInfo],
        asked: Option<ScreenId>,
        setting: Option<ScreenId>,
    ) -> Result<ScreenInfo, ApiError> {
        let want = asked.or(setting);
        let mut on = screens.iter().filter(|s| s.on);
        let picked = match want {
            Some(id) => on.find(|s| s.id == id),
            None => on.next(),
        };
        match picked {
            Some(s) => Ok(s.clone()),
            None if want.is_some() => Err(bad("that screen isn't running (missing or disabled)")),
            None => Err(conflict("there is no screen to record or stream")),
        }
    }

    /// Adds `gw` to `screen`'s feed, starting it when it's the first job there.
    fn attach(
        &self,
        inner: &mut Inner,
        screen: ScreenId,
        gw: &Arc<Gateway>,
    ) -> Result<(), ApiError> {
        if inner.stopped {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the server is stopping",
            ));
        }
        if let Some(f) = inner.feeds.get(&screen) {
            f.add(gw);
            return Ok(());
        }
        let host = self
            .host
            .get()
            .ok_or_else(|| ApiError::new(ErrorCode::Unavailable, "the server is still starting"))?;
        let f = Feed::start(host, screen, self.me.clone())?;
        f.add(gw);
        inner.feeds.insert(screen, f);
        Ok(())
    }

    /// Takes `gw` out of `screen`'s feed; returns the feed to shut down when it was the last.
    fn detach(inner: &mut Inner, screen: ScreenId, gw: &Arc<Gateway>) -> Option<Feed> {
        if inner.feeds.get(&screen)?.remove(gw) {
            inner.feeds.remove(&screen)
        } else {
            None
        }
    }

    fn new_gateway(codec: StreamCodec) -> Result<(Arc<Gateway>, Codec), ApiError> {
        let c = codec_of(codec);
        let Some((ff, _)) = encoder_for(c) else {
            return Err(conflict(format!("this box has no {} encoder", c.name())));
        };
        let gw = Arc::new(Gateway::new(ff));
        gw.set_rate(media::AUDIO_RATE);
        Ok((gw, c))
    }

    /// A free file name in `folder` for a recording of `screen_name`.
    fn file_name(folder: &Path, screen_name: &str, container: RecordingContainer) -> PathBuf {
        let ext = match container {
            RecordingContainer::Mp4 => "mp4",
            RecordingContainer::Mkv => "mkv",
        };
        #[cfg(test)]
        tests::in_folder();
        let base = format!("{} {}", file_safe(screen_name), stamp());
        let mut p = folder.join(format!("{base}.{ext}"));
        let mut n = 2;
        while p.exists() {
            p = folder.join(format!("{base} ({n}).{ext}"));
            n += 1;
        }
        p
    }

    /// `POST /recording/start`.
    pub fn start_recording(&self, screen: Option<ScreenId>) -> Result<StreamingStatus, ApiError> {
        let busy = || conflict("already recording");
        let (r, folder) = {
            let g = lock(&self.inner);
            if g.recording.is_some() {
                return Err(busy());
            }
            let r = g.stored.recording.clone();
            let folder = self.folder_of(&r);
            (r, folder)
        };
        // One start or split at a time per folder (two would pick the same file name); a
        // start in another folder goes ahead, and the last check below keeps it to one
        // recording.
        let _files = self.claim_folder(&folder).ok_or_else(folder_busy)?;
        // The folder is made and measured without the lock (a slow network folder).
        std::fs::create_dir_all(&folder).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("cannot create the recordings folder: {e}"),
            )
        })?;
        let min_free = (r.min_free_gb * 1e9) as u64;
        let measured = vesper_core::disk::space(&folder).map(|s| s.available).ok();
        let free = measured.unwrap_or(u64::MAX);
        if free < min_free {
            return Err(ApiError::new(
                ErrorCode::InsufficientStorage,
                format!(
                    "only {:.1} GB free in the recordings folder (at least {:.1} GB needed)",
                    free as f64 / 1e9,
                    r.min_free_gb
                ),
            ));
        }
        // The file is named and opened without the lock too (H05-2).
        let screen = Self::pick_screen(&self.screens(), screen, r.screen)?;
        let (gw, codec) = Self::new_gateway(r.codec)?;
        let container = match r.container {
            RecordingContainer::Mp4 => Container::Mp4,
            RecordingContainer::Mkv => Container::Mkv,
        };
        let file = Self::file_name(&folder, &screen.name, r.container);
        let settings = StreamSettings {
            codec,
            video_mbps: r.video_mbps,
            audio_kbps: r.audio_kbps,
            bits: bits_of(codec),
            ..StreamSettings::default()
        };
        let dest = gw
            .add_with(
                Destination::File(file.clone(), container),
                settings.clone(),
                false,
            )
            .map_err(|e| conflict(format!("cannot record: {e}")))?;
        if r.split_minutes > 0 {
            gw.set_split(dest, u64::from(r.split_minutes) * 60, 0);
        }
        {
            let mut g = lock(&self.inner);
            let attached = match &g.recording {
                Some(_) => Err(busy()),
                None => self.attach(&mut g, screen.id, &gw),
            };
            if let Err(e) = attached {
                drop(g);
                gw.close(Duration::from_secs(1));
                return Err(e);
            }
            tracing::info!(screen = %screen.name, file = %file.display(), "recording started");
            g.recording = Some(Recording {
                screen: screen.id,
                gw,
                settings,
                dest,
                folder,
                file,
                part: 1,
                bytes_before: 0,
                started: Instant::now(),
                started_at: unix_ms(),
                min_free,
                free: Arc::new(AtomicU64::new(measured.unwrap_or(0))),
            });
        }
        self.changed();
        Ok(self.status())
    }

    /// `POST /recording/stop`: the file is finished (trailer written) before this returns.
    pub fn stop_recording(&self) -> Result<(), ApiError> {
        self.stop_recording_of(None)
    }

    /// Stops the recording (only the one encoded by `only`, when given).
    fn stop_recording_of(&self, only: Option<&Weak<Gateway>>) -> Result<(), ApiError> {
        let rec = {
            let mut g = lock(&self.inner);
            let wanted = |r: &Recording| only.is_none_or(|w| std::ptr::eq(w.as_ptr(), &*r.gw));
            let Some(rec) = g.recording.take_if(|r| wanted(r)) else {
                return Err(conflict("not recording"));
            };
            rec
        };
        self.changed();
        // (What is shown now is on its way: it belongs in the file.)
        std::thread::sleep(HOLD);
        let feed = Self::detach(&mut lock(&self.inner), rec.screen, &rec.gw);
        if let Some(f) = feed {
            f.shutdown();
        }
        let st = rec.gw.status();
        let file = written_to(&rec.file, st.iter().find(|s| s.id == rec.dest));
        rec.gw.close(Duration::from_secs(5));
        tracing::info!(file = %file.display(), "recording stopped");
        Ok(())
    }

    /// `POST /recording/split`: closes the file and goes on in a new one.
    pub fn split_recording(&self) -> Result<StreamingStatus, ApiError> {
        self.split_with(|screen| name_in(&self.screens(), screen))?;
        Ok(self.status())
    }

    /// Splits the recording (`screen_name`: the name of its screen). The new file is named
    /// and opened, and the old one closed, without the gateways' lock (H05-2: a stalled
    /// network folder holds up only this request).
    fn split_with(&self, screen_name: impl FnOnce(ScreenId) -> String) -> Result<(), ApiError> {
        let not_recording = || conflict("not recording");
        let (gw, screen, folder, settings, container, split_s) = {
            let g = lock(&self.inner);
            let split_s = u64::from(g.stored.recording.split_minutes) * 60;
            let rec = g.recording.as_ref().ok_or_else(not_recording)?;
            let container = if rec.file.extension().is_some_and(|e| e == "mkv") {
                (Container::Mkv, RecordingContainer::Mkv)
            } else {
                (Container::Mp4, RecordingContainer::Mp4)
            };
            (
                rec.gw.clone(),
                rec.screen,
                rec.folder.clone(),
                rec.settings.clone(),
                container,
                split_s,
            )
        };
        let _files = self.claim_folder(&folder).ok_or_else(folder_busy)?;
        let file = Self::file_name(&folder, &screen_name(screen), container.1);
        let dest = gw
            .add_with(
                Destination::File(file.clone(), container.0),
                settings,
                false,
            )
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("cannot split: {e}")))?;
        if split_s > 0 {
            gw.set_split(dest, split_s, 0);
        }
        let closed = {
            let mut g = lock(&self.inner);
            match g.recording.as_mut() {
                // Still the same recording (not stopped meanwhile).
                Some(rec) if Arc::ptr_eq(&rec.gw, &gw) => {
                    let old = gw
                        .status()
                        .into_iter()
                        .find(|s| s.id == rec.dest)
                        .map(|s| s.bytes)
                        .unwrap_or(0);
                    let closed = std::mem::replace(&mut rec.dest, dest);
                    rec.file = file;
                    rec.part += 1;
                    rec.bytes_before += old;
                    Some(closed)
                }
                _ => None,
            }
        };
        match closed {
            Some(old) => {
                gw.remove(old);
                Ok(())
            }
            None => {
                gw.remove(dest);
                Err(not_recording())
            }
        }
    }

    /// Claims `folder` for a start or split, `None` while another one still uses it.
    fn claim_folder(&self, folder: &Path) -> Option<FolderClaim<'_>> {
        let mut c = lock(&self.files);
        if c.iter().any(|f| f == folder) {
            return None;
        }
        c.push(folder.to_path_buf());
        Some(FolderClaim {
            claims: &self.files,
            folder: folder.to_path_buf(),
        })
    }

    /// `POST /streaming/targets/{id}/start`.
    pub fn start_stream(
        &self,
        id: &str,
        screen: Option<ScreenId>,
    ) -> Result<StreamingStatus, ApiError> {
        let screens = self.screens();
        {
            let mut g = lock(&self.inner);
            if g.streams.contains_key(id) {
                return Err(conflict("that target is already streaming"));
            }
            let Some(t) = g.stored.targets.iter().find(|t| t.id == id).cloned() else {
                return Err(no_target());
            };
            if t.kind == StreamKind::Rtmp && !t.key.as_deref().is_some_and(|k| !k.is_empty()) {
                return Err(bad("the target has no stream key"));
            }
            let screen = Self::pick_screen(&screens, screen, t.screen)?;
            let (gw, codec) = Self::new_gateway(t.codec)?;
            let dest = match t.kind {
                StreamKind::Rtmp => Destination::Rtmp(send_url(&t)),
                StreamKind::Srt => Destination::Srt(send_url(&t)),
            };
            let shown = dest.describe();
            let settings = StreamSettings {
                codec,
                video_mbps: t.video_mbps,
                audio_kbps: t.audio_kbps,
                bits: bits_of(codec),
                ..StreamSettings::default()
            };
            let dest = gw
                .add_with(dest, settings, false)
                .map_err(|e| conflict(format!("cannot stream: {e}")))?;
            self.attach(&mut g, screen.id, &gw)?;
            tracing::info!(target = %t.name, to = %shown, screen = %screen.name, "stream started");
            g.streams.insert(
                id.to_string(),
                Stream {
                    screen: screen.id,
                    gw,
                    dest,
                    name: t.name.clone(),
                    started: Instant::now(),
                    started_at: unix_ms(),
                },
            );
        }
        self.changed();
        Ok(self.status())
    }

    /// `POST /streaming/targets/{id}/stop`.
    pub fn stop_stream(&self, id: &str) -> Result<(), ApiError> {
        let (s, feed) = {
            let mut g = lock(&self.inner);
            let Some(s) = g.streams.remove(id) else {
                return Err(conflict("that target isn't streaming"));
            };
            let feed = Self::detach(&mut g, s.screen, &s.gw);
            (s, feed)
        };
        self.changed();
        if let Some(f) = feed {
            f.shutdown();
        }
        s.gw.close(Duration::from_secs(2));
        tracing::info!(target = %s.name, "stream stopped");
        Ok(())
    }

    /// `GET /streaming/status`.
    pub fn status(&self) -> StreamingStatus {
        // (Asked for without the lock: a program that has just started waits for the server.)
        let screens = match *self.busy.borrow() {
            Busy {
                recording: false, ..
            } => Vec::new(),
            _ => self.screens(),
        };
        let g = lock(&self.inner);
        let recording = g.recording.as_ref().map(|r| {
            let st = r.gw.status();
            let d = st.iter().find(|s| s.id == r.dest);
            let (state, detail) = d.map(|d| map_state(&d.state)).unwrap_or_default();
            // Bytes of the parts the gateway itself split off are in its status too.
            let bytes: u64 = r.bytes_before + st.iter().map(|s| s.bytes).sum::<u64>();
            RecordingStatus {
                screen: r.screen,
                screen_name: name_in(&screens, r.screen),
                file: name_of(&written_to(&r.file, d)),
                state,
                detail,
                started_at: r.started_at,
                seconds: r.started.elapsed().as_secs_f64(),
                bytes,
                part: r.part,
                video_kbps: d.map(|d| d.video_kbps).unwrap_or(0),
                skipped_pictures: d.map(|d| d.skipped_pictures).unwrap_or(0),
                dropped: d.map(|d| d.dropped).unwrap_or(0),
                free_bytes: r.free.load(Ordering::Relaxed),
            }
        });
        let mut streams: Vec<StreamStatus> = g
            .streams
            .iter()
            .map(|(id, s)| {
                let st = s.gw.status();
                let d = st.iter().find(|x| x.id == s.dest);
                let (state, detail) = d.map(|d| map_state(&d.state)).unwrap_or_default();
                StreamStatus {
                    id: id.clone(),
                    name: s.name.clone(),
                    screen: s.screen,
                    state,
                    detail,
                    started_at: s.started_at,
                    seconds: s.started.elapsed().as_secs_f64(),
                    bytes: d.map(|d| d.bytes).unwrap_or(0),
                    sent_kbps: d.map(|d| d.sent_kbps).unwrap_or(0),
                    video_kbps: d.map(|d| d.video_kbps).unwrap_or(0),
                    reconnects: d.map(|d| d.reconnects).unwrap_or(0),
                    dropped: d.map(|d| d.dropped).unwrap_or(0),
                    skipped_pictures: d.map(|d| d.skipped_pictures).unwrap_or(0),
                    lag_ms: d.map(|d| d.lag_ms).unwrap_or(0),
                }
            })
            .collect();
        streams.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        StreamingStatus { recording, streams }
    }

    /// What the disk check of `screen`'s recording needs: its folder, minimum, the free
    /// space reading to update and its gateway.
    fn disk_watch(
        &self,
        screen: ScreenId,
    ) -> Option<(PathBuf, u64, Arc<AtomicU64>, Weak<Gateway>)> {
        let g = lock(&self.inner);
        let r = g.recording.as_ref().filter(|r| r.screen == screen)?;
        Some((
            r.folder.clone(),
            r.min_free,
            r.free.clone(),
            Arc::downgrade(&r.gw),
        ))
    }

    /// Stops everything (blocking): files finished, streams closed.
    pub fn shutdown(&self) {
        let (rec, streams) = {
            let mut g = lock(&self.inner);
            g.stopped = true;
            (g.recording.take(), std::mem::take(&mut g.streams))
        };
        if rec.is_some() {
            std::thread::sleep(HOLD);
        }
        let feeds = std::mem::take(&mut lock(&self.inner).feeds);
        for f in feeds.into_values() {
            f.shutdown();
        }
        // (Side by side: a dead server takes none of the file's time.)
        std::thread::scope(|s| {
            for t in streams.values() {
                s.spawn(|| t.gw.close(Duration::from_secs(2)));
            }
            if let Some(r) = &rec {
                r.gw.close(FINISH);
            }
        });
        self.changed();
    }

    /// Stops a recording on `screen` whose disk is running out (under half its minimum). The
    /// disk is measured without the gateways' lock (a stalled network folder blocks only this
    /// thread).
    fn check_disk(me: &Weak<Gateways>, screen: ScreenId) {
        let watched = me.upgrade().and_then(|g| g.disk_watch(screen));
        let Some((folder, min_free, free_now, gw)) = watched else {
            return;
        };
        let Ok(space) = vesper_core::disk::space(&folder) else {
            return;
        };
        let free = space.available;
        free_now.store(free, Ordering::Relaxed);
        if free >= min_free / 2 {
            return;
        }
        let Some(g) = me.upgrade() else { return };
        if g.stop_recording_of(Some(&gw)).is_err() {
            return;
        }
        tracing::warn!(
            free,
            "the recordings disk is nearly full: recording stopped"
        );
        if let Some(host) = g.host.get() {
            let left = free as f64 / 1e9;
            host.notice(
                DISK_NOTICE,
                format!("Recording stopped: only {left:.1} GB left on the recordings disk"),
            );
        }
    }
}

fn name_in(screens: &[ScreenInfo], id: ScreenId) -> String {
    let s = screens.iter().find(|s| s.id == id);
    s.map(|s| s.name.clone()).unwrap_or_default()
}

impl Drop for Gateways {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use idn_open_protocol::api::TappedFrame;
    use idn_open_protocol::shq::{Fourcc, Plane};

    /// Set by a test: the next [`Gateways::file_name`] waits for it (a stalled folder).
    static STALLED: Mutex<Option<std::sync::mpsc::Receiver<()>>> = Mutex::new(None);

    /// Called where a recording's folder is first used.
    pub fn in_folder() {
        let stalled = lock(&STALLED).take();
        if let Some(rx) = stalled {
            let _ = rx.recv();
        }
    }

    /// H05-2: a split whose recordings folder stalls (a network share that stopped
    /// answering) holds up only that request: the status, settings and streams answer
    /// meanwhile, and the split finishes once the folder answers.
    #[test]
    fn a_stalled_split_does_not_hold_the_gateways() {
        let Ok((gw, codec)) = Gateways::new_gateway(StreamCodec::H264) else {
            eprintln!("no H.264 encoder on this machine: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("vesper-split-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gws = Gateways::load(&dir, Arc::new(Again::new(&dir)));
        let settings = StreamSettings {
            codec,
            ..StreamSettings::default()
        };
        let first = dir.join("first.mp4");
        let dest = gw
            .add_with(
                Destination::File(first.clone(), Container::Mp4),
                settings.clone(),
                false,
            )
            .unwrap();
        lock(&gws.inner).recording = Some(Recording {
            screen: ScreenId(uuid::Uuid::from_u128(1)),
            gw: gw.clone(),
            settings,
            dest,
            folder: dir.clone(),
            file: first,
            part: 1,
            bytes_before: 0,
            started: Instant::now(),
            started_at: 0,
            min_free: 0,
            free: Arc::new(AtomicU64::new(0)),
        });
        let (go, stalled) = std::sync::mpsc::channel();
        *lock(&STALLED) = Some(stalled);
        let split = std::thread::spawn({
            let gws = gws.clone();
            move || gws.split_with(|_| "Screen".into())
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while lock(&STALLED).is_some() {
            assert!(
                Instant::now() < deadline,
                "the split never reached its folder"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // The split waits in the folder: the gateways answer meanwhile.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn({
            let gws = gws.clone();
            move || {
                let _ = gws.settings();
                let _ = tx.send(gws.stop_stream("none").is_err());
            }
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(true),
            "the gateways' lock was held by the split"
        );
        // A second split meanwhile is refused as busy, truthfully.
        let e = gws.split_with(|_| "Screen".into()).unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains("not answering"), "{}", e.message);
        // R1-1: only that folder is held: a start in another folder may go ahead.
        assert!(gws.claim_folder(&dir).is_none());
        let other = dir.join("elsewhere");
        let claim = gws.claim_folder(&other).expect("another folder is free");
        drop(claim);
        assert!(gws.claim_folder(&other).is_some(), "released when dropped");
        go.send(()).unwrap();
        split.join().unwrap().unwrap();
        assert_eq!(lock(&gws.inner).recording.as_ref().unwrap().part, 2);
        assert!(
            gws.claim_folder(&dir).is_some(),
            "the split released its folder"
        );
        gws.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name taken between the pick and the first picture: what is there stays, and the
    /// recording's name is the one it is written under.
    #[test]
    fn a_taken_name_is_left_alone_and_the_written_one_told() {
        let Ok((gw, codec)) = Gateways::new_gateway(StreamCodec::H264) else {
            eprintln!("no H.264 encoder on this machine: skipped");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let asked = dir.path().join("Screen.mp4");
        std::fs::write(&asked, b"an earlier recording").unwrap();
        let settings = StreamSettings {
            codec,
            ..StreamSettings::default()
        };
        let to = Destination::File(asked.clone(), Container::Mp4);
        let id = gw.add_with(to, settings, false).unwrap();
        let (w, h) = (320, 180);
        let plane = |width: usize| Plane {
            width,
            height: h,
            data: vec![90; width * h],
        };
        let planes = Arc::new(vec![plane(w), plane(w / 2), plane(w / 2)]);
        let written = |gw: &Gateway| {
            let st = gw.status();
            written_to(&asked, st.iter().find(|s| s.id == id))
        };
        for n in 0..150i64 {
            let tc = n * 10_000_000 / 30;
            let f = TappedFrame::picture(
                Fourcc::Shq2,
                w,
                h,
                planes.clone(),
                (30, 1),
                tc,
                16_000_000_000_000_000 + tc,
            );
            gw.send(&f);
            if n > 30 && written(&gw) != asked {
                break;
            }
            std::thread::sleep(Duration::from_millis(33));
        }
        let file = written(&gw);
        gw.close(Duration::from_secs(5));
        assert_eq!(name_of(&file), "Screen (2).mp4");
        assert!(std::fs::metadata(&file).unwrap().len() > 0);
        assert_eq!(std::fs::read(&asked).unwrap(), b"an earlier recording");
    }

    #[test]
    fn rtmp_keys_are_appended_and_never_shown() {
        let t = StreamTarget {
            name: "Platform".into(),
            url: "rtmp://192.0.2.5/live/".into(),
            key: Some("made-up-key-123".into()),
            ..StreamTarget::default()
        };
        assert_eq!(send_url(&t), "rtmp://192.0.2.5/live/made-up-key-123");
        let p = public_target(&t);
        assert!(p.key.is_none() && p.has_key);
        assert!(!serde_json::to_string(&p).unwrap().contains("made-up-key"));
    }

    /// R1-2: an SRT target never keeps a stream key (a key typed before switching the form
    /// to SRT is not saved with it).
    #[test]
    fn srt_targets_keep_no_key() {
        let dir = std::env::temp_dir().join(format!("vesper-srt-key-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let gws = Gateways::load(&dir, Arc::new(Again::new(&dir)));
        let t = StreamTarget {
            name: "Link".into(),
            kind: StreamKind::Srt,
            url: "srt://192.0.2.5:9000".into(),
            key: Some("made-up-key".into()),
            ..StreamTarget::default()
        };
        let added = gws.add_target(t.clone()).unwrap();
        assert!(!added.has_key);
        let updated = gws.update_target(&added.id, t).unwrap();
        assert!(!updated.has_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn targets_are_checked() {
        let mut t = StreamTarget {
            name: "X".into(),
            url: "http://192.0.2.5/live".into(),
            ..StreamTarget::default()
        };
        assert!(check_target(&t).is_err());
        t.url = "rtmps://192.0.2.5/live".into();
        assert!(check_target(&t).is_ok());
        t.kind = StreamKind::Srt;
        assert!(check_target(&t).is_err());
        t.url = "srt://192.0.2.5:9000".into();
        assert!(check_target(&t).is_ok());
        t.video_mbps = 0.0;
        assert!(check_target(&t).is_err());
    }
}

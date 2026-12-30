//! Transcripts of recordings: the speech of a sound or a desk recording in the media library
//! written out with its times, on this machine, and only when a person asks for one (nothing
//! here ever starts one by itself).
//!
//! - **Who does what.** IDN's media library keeps the jobs and the transcripts (beside what they
//!   are of, gone with it) and reads the sound; IDN's transcriber (`idn_captions::Transcriber`)
//!   runs whisper in the captions worker, the `vesper` binary itself, on the CPU at the lowest
//!   priority, one job at a time. All of it is the control program's: nothing runs in the
//!   desk, the display or the switcher program, nor waits for one. Vesper gives the library that transcriber
//!   ([`Hub::bind`], `MediaLibrary::set_transcriber`) and adds what follows.
//! - **Never during a service** ([`busy`]): while a service is on ([`crate::service_on`]), Vesper
//!   records or streams, the Cantor desk records, or live captions listen, a new transcript is
//!   refused and the ones under way pause: whisper is given no more sound ([`Gate`], in front of
//!   each job's sound), so it finishes the half minute it has and then does nothing until that
//!   is over, and goes on from there. (The gate is in front of the transcriber, so a request that
//!   reaches the library another way waits too.)
//! - **Models** are the captions' ([`captions::models_dir`]), downloaded only when a person asks
//!   ([`Hub::download`]); a service starting stops a download.
//! - **What can have one**: the desk's recordings, and every sound and video file IDN's media
//!   worker reads (MP3, M4A, MP4, …; WAV and Ogg Opus also without it), of any of its sound
//!   tracks. A file without sound is refused in plain words ([`plain`]).
//! - **Listening**: for the client's own computer, a piece at a time ([`sound`], [`piece`]);
//!   nothing plays in the room. A recording's pieces are the library's own player's, a file's
//!   are decoded by the media worker, so any computer plays them, a video's sound too.

use crate::{Shared, captions, lock};
use idn_common::media_worker::{self, Listen, SoundReader};
use idn_library::server::LibraryServer;
use idn_library::transcripts::{CANCELLED, Pcm, TranscribeJob, Transcriber, TranscriberModel};
use protocol::{
    ApiError, ErrorCode, MakeTranscript, RecordingTranscript, TranscriptDownload, TranscriptItem,
    TranscriptJob, TranscriptJobState, TranscriptKept, TranscriptLanguage, TranscriptLine,
    TranscriptModel, TranscriptSound, TranscriptTrack, TranscriptsStatus,
};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// How long an answer of [`busy`] holds for the jobs under way.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How often a paused job looks whether it was stopped.
const NAP: Duration = Duration::from_millis(200);

const SERVICE: &str = "A service is on. Transcripts wait until it is over: an hour after the last cue, or 10 minutes once the screens are cleared.";
const RECORDS: &str = "Vesper is recording or streaming. Transcripts wait until it stops.";
const DESK: &str = "Cantor | Live is recording. Transcripts wait until it stops.";
const CAPTIONS: &str = "Live captions are on. Transcripts wait until they are turned off.";

/// Why nothing is transcribed now, in a sentence (`None`: go on). Of a program that is away
/// what it said last counts: a recording, a stream and the captions go on as it is started
/// again. Asks no other program, so it answers at once.
pub fn busy(sh: &Shared) -> Option<&'static str> {
    let screens = sh.switcher.screens();
    if crate::service_on::on(sh) {
        Some(SERVICE)
    } else if screens.recording || screens.streaming {
        Some(RECORDS)
    } else if sh.cantor.is_recording() {
        Some(DESK)
    } else if sh.display.status().captions_listen {
        Some(CAPTIONS)
    } else {
        None
    }
}

/// How transcripts are made ([`crate::ServerConfig::transcripts`]).
#[derive(Clone, Default)]
pub struct TranscriptsOptions {
    /// Tests: this in place of whisper.
    #[doc(hidden)]
    pub transcriber: Option<Arc<dyn Transcriber>>,
}

impl std::fmt::Debug for TranscriptsOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranscriptsOptions")
            .field("transcriber", &self.transcriber.is_some())
            .finish()
    }
}

/// The transcripts' hub (see the [module docs](self)).
pub struct Hub {
    models_dir: PathBuf,
    /// What writes speech out, or why there is none.
    engine: Result<Arc<dyn Transcriber>, String>,
    gate: Arc<Gate>,
    shared: OnceLock<Weak<Shared>>,
    download: Mutex<Download>,
}

#[derive(Default)]
struct Download {
    now: Option<TranscriptDownload>,
    stop: Arc<AtomicBool>,
    problem: Option<String>,
}

impl Hub {
    /// The hub of the data folder at `root`: whisper in the worker program live captions use.
    pub fn new(
        root: &Path,
        options: &TranscriptsOptions,
        captions: &captions::CaptionsOptions,
    ) -> Hub {
        let models_dir = captions::models_dir(root);
        let engine = match &options.transcriber {
            Some(t) => Ok(t.clone()),
            None => whisper(&models_dir, captions).inspect_err(|e| {
                tracing::warn!("transcripts can't be made here: {e}");
            }),
        };
        Hub {
            models_dir,
            engine,
            gate: Arc::new(Gate::default()),
            shared: OnceLock::new(),
            download: Mutex::default(),
        }
    }

    /// Ties the hub to its server and gives the media library its transcriber.
    pub fn bind(&self, shared: &Arc<Shared>) {
        let weak = Arc::downgrade(shared);
        let _ = self.shared.set(weak.clone());
        self.gate
            .look(move || weak.upgrade().and_then(|s| busy(&s)));
        if let Ok(engine) = &self.engine {
            shared.library.set_transcriber(Arc::new(Gated {
                inner: engine.clone(),
                gate: self.gate.clone(),
                jobs: Mutex::default(),
            }));
        }
    }

    /// The server stops: a paused job lets go of its sound, a download ends.
    pub fn stop(&self) {
        self.gate.closed.store(true, Ordering::Relaxed);
        lock(&self.download).stop.store(true, Ordering::Relaxed);
    }

    fn models(&self) -> Vec<TranscriptModel> {
        let here = self.engine.as_ref().map(|e| e.models()).unwrap_or_default();
        idn_captions::MODEL_LIST
            .iter()
            .map(|(name, mb, note)| TranscriptModel {
                name: name.to_string(),
                size_mb: *mb,
                note: note.to_string(),
                english_only: !hears(name, "es"),
                installed: here.iter().any(|m| m.name == *name),
            })
            .collect()
    }

    /// `GET /transcripts`.
    pub fn status(&self, sh: &Shared) -> TranscriptsStatus {
        let lib = library(sh);
        let problem = match (&self.engine, &lib) {
            (Err(e), _) => Some(format!(
                "Speech recognition doesn't run on this server: {e}"
            )),
            (_, Err(e)) => Some(e.message.clone()),
            _ => None,
        };
        let jobs = lib
            .ok()
            .and_then(|l| l.local(&json!({"op": "transcript_jobs"})).ok())
            .map(|v| jobs_of(&v))
            .unwrap_or_default();
        let d = lock(&self.download);
        TranscriptsStatus {
            available: problem.is_none(),
            problem,
            busy: busy(sh).map(str::to_string),
            models: self.models(),
            languages: idn_captions::LANGUAGES
                .iter()
                .map(|(code, name)| TranscriptLanguage {
                    code: code.to_string(),
                    name: name.to_string(),
                })
                .collect(),
            download: d.now.clone(),
            download_problem: d.problem.clone(),
            jobs,
        }
    }

    /// Asks for a transcript of `item`, for the person `by`: its job, or `None` when one is kept
    /// already. `409` while a service is on, or without a speech model for the language.
    pub fn make(
        &self,
        sh: &Shared,
        item: &str,
        ask: &MakeTranscript,
        by: &str,
    ) -> Result<Option<TranscriptJob>, ApiError> {
        let lib = library(sh)?;
        self.engine.as_ref().map_err(|e| {
            conflict(format!(
                "speech recognition doesn't run on this server: {e}"
            ))
        })?;
        let what = item_of(&lib, item)?;
        if let Some(p) = &what.problem {
            return Err(conflict(p.clone()));
        }
        here(sh, item)?;
        if let Some(why) = busy(sh) {
            return Err(conflict(why));
        }
        let lang = ask
            .language
            .as_deref()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| "en".into());
        let models = self.models();
        if let Some(m) = &ask.model {
            if !models.iter().any(|x| x.name == *m && x.installed) {
                return Err(conflict(format!(
                    "the speech model {m} isn't on this server yet: download it first"
                )));
            }
        } else if !models.iter().any(|m| m.installed && takes(&m.name, &lang)) {
            return Err(conflict(
                "no speech model for this language is on this server yet: download one first",
            ));
        }
        let mut v = json!({
            "op": "transcribe", "id": item, "language": lang, "again": ask.again,
            "as": {"role": "operator", "user": by},
        });
        let kind = lib.item(item).map(|i| i.kind).unwrap_or_default();
        if let Some(m) = &ask.model {
            v["model"] = json!(m);
        }
        if let Some(t) = part(&what, ask.track) {
            v["track"] = json!(t);
        }
        let r = lib
            .local(&v)
            .map_err(|e| conflict(plain(&e, None, &kind)))?;
        Ok(job_of(&r["job"]))
    }

    /// Fetches the speech model `name` (one at a time; [`Hub::status`] tells how far).
    pub fn download(&self, sh: &Shared, name: &str) -> Result<(), ApiError> {
        if idn_captions::model_file(name).is_none() {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("there is no speech model called {name}"),
            ));
        }
        if let Some(why) = busy(sh) {
            return Err(conflict(why));
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut d = lock(&self.download);
            if let Some(now) = &d.now {
                return if now.model == name {
                    Ok(())
                } else {
                    Err(conflict(format!(
                        "the speech model {} is being downloaded: wait for it or stop it first",
                        now.model
                    )))
                };
            }
            *d = Download {
                now: Some(TranscriptDownload {
                    model: name.into(),
                    downloaded: 0,
                    size: None,
                }),
                stop: stop.clone(),
                problem: None,
            };
        }
        let (weak, dir, name) = (
            self.shared.get().cloned().unwrap_or_default(),
            self.models_dir.clone(),
            name.to_string(),
        );
        let spawned = std::thread::Builder::new()
            .name("speech-model".into())
            .spawn(move || fetch(&weak, &dir, &name, &stop));
        if let Err(e) = spawned {
            lock(&self.download).now = None;
            return Err(ApiError::new(ErrorCode::Internal, e.to_string()));
        }
        Ok(())
    }

    /// Stops the download of `name`, if it is under way.
    pub fn stop_download(&self, name: &str) {
        let d = lock(&self.download);
        if d.now.as_ref().is_some_and(|n| n.model == name) {
            d.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether model `name` takes a request for `lang` (`auto`: any does).
fn takes(name: &str, lang: &str) -> bool {
    lang == protocol::TRANSCRIPT_LANGUAGE_AUTO || hears(name, lang)
}

fn hears(name: &str, lang: &str) -> bool {
    idn_captions::model_speaks(name, lang)
}

/// IDN's transcriber as Vesper runs it: like live captions on the CPU (half the CPUs at the
/// lowest priority, in the worker), never on the GPU, which may draw the screens.
fn whisper(dir: &Path, o: &captions::CaptionsOptions) -> Result<Arc<dyn Transcriber>, String> {
    let mut cfg = idn_captions::TranscribeConfig::new(dir.to_path_buf());
    cfg.engine.priority = idn_captions::Priority::Lowest;
    cfg.engine.gpu = false;
    cfg.engine.threads = captions::whisper_threads(false);
    cfg.engine.worker = o.worker.clone();
    Ok(Arc::new(idn_captions::Transcriber::start(cfg)?))
}

/// The download of model `name` into `dir`, on its own thread.
fn fetch(shared: &Weak<Shared>, dir: &Path, name: &str, stop: &Arc<AtomicBool>) {
    let mut served = false;
    let mut looked = Instant::now();
    let r = std::fs::create_dir_all(dir)
        .map_err(|e| format!("cannot create {}: {e}", dir.display()))
        .and_then(|()| {
            idn_captions::ensure_model_stop(
                dir,
                name,
                &mut |n, size| {
                    let Some(sh) = shared.upgrade() else {
                        stop.store(true, Ordering::Relaxed);
                        return;
                    };
                    if looked.elapsed() >= LOOK_EVERY {
                        looked = Instant::now();
                        if busy(&sh).is_some() {
                            served = true;
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                    let mut d = lock(&sh.transcripts.download);
                    if let Some(now) = d.now.as_mut() {
                        now.downloaded = n;
                        now.size = size.filter(|s| *s > 0);
                    }
                },
                stop,
            )
        });
    let Some(sh) = shared.upgrade() else { return };
    let mut d = lock(&sh.transcripts.download);
    d.now = None;
    d.problem = match r {
        Ok(_) => {
            tracing::info!(model = %name, "transcripts: speech model downloaded");
            None
        }
        Err(_) if served => Some(
            "The download stopped because a service or recording started. Start it again afterwards."
                .into(),
        ),
        Err(e) if e == idn_captions::STOPPED => None,
        Err(e) => {
            tracing::warn!(model = %name, "transcripts: the speech model wasn't downloaded: {e}");
            Some(format!("The speech model couldn't be downloaded: {e}"))
        }
    };
}

// ---- the gate ------------------------------------------------------------------------------

type Look = Box<dyn Fn() -> Option<&'static str> + Send + Sync>;

/// Holds the jobs' sound back while the server is [`busy`].
#[derive(Default)]
struct Gate {
    look: OnceLock<Look>,
    /// The last look, and whether it said wait.
    seen: Mutex<Option<(Instant, bool)>>,
    closed: AtomicBool,
}

impl Gate {
    fn look(&self, f: impl Fn() -> Option<&'static str> + Send + Sync + 'static) {
        let _ = self.look.set(Box::new(f));
    }

    fn shut(&self) -> bool {
        let mut seen = lock(&self.seen);
        match *seen {
            Some((at, shut)) if at.elapsed() < LOOK_EVERY => shut,
            _ => {
                let shut = self.look.get().is_some_and(|f| f().is_some());
                *seen = Some((Instant::now(), shut));
                shut
            }
        }
    }

    /// Returns once nothing is on any more; an error for a job stopped meanwhile.
    fn pass(&self, stop: &AtomicBool) -> io::Result<()> {
        loop {
            if stop.load(Ordering::Relaxed) || self.closed.load(Ordering::Relaxed) {
                return Err(io::Error::other(CANCELLED));
            }
            if !self.shut() {
                return Ok(());
            }
            std::thread::sleep(NAP);
        }
    }
}

/// A job's sound behind the gate.
struct Held {
    pcm: Box<dyn Pcm>,
    gate: Arc<Gate>,
    stop: Arc<AtomicBool>,
}

impl Pcm for Held {
    fn rate(&self) -> u32 {
        self.pcm.rate()
    }

    fn fill(&mut self, out: &mut [f32]) -> io::Result<usize> {
        self.gate.pass(&self.stop)?;
        self.pcm.fill(out)
    }
}

/// The transcriber the library is given: `inner` with every job's sound behind the gate.
struct Gated {
    inner: Arc<dyn Transcriber>,
    gate: Arc<Gate>,
    /// The jobs not ended: their number and what stops their wait at the gate.
    jobs: Mutex<Vec<(u64, Weak<AtomicBool>)>>,
}

impl Transcriber for Gated {
    fn models(&self) -> Vec<TranscriberModel> {
        self.inner.models()
    }

    fn resolve(&self, language: &str, model: Option<&str>) -> Result<(String, String), String> {
        self.inner.resolve(language, model)
    }

    fn submit(&self, mut job: TranscribeJob) -> Result<u64, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(&stop);
        let (gate, open, held) = (self.gate.clone(), job.source, stop.clone());
        job.source = Box::new(move || {
            gate.pass(&held)?;
            Ok(Box::new(Held {
                pcm: open()?,
                gate,
                stop: held,
            }))
        });
        let done = job.done;
        job.done = Box::new(move |r| {
            // Stopped while it waited at the gate: a stop, not a sound that can't be read.
            let stopped = stop.load(Ordering::Relaxed);
            done(r.map_err(|e| if stopped { CANCELLED.into() } else { e }))
        });
        let id = self.inner.submit(job)?;
        let mut jobs = lock(&self.jobs);
        jobs.retain(|(_, w)| w.strong_count() > 0);
        jobs.push((id, weak));
        Ok(id)
    }

    fn cancel(&self, id: u64) -> bool {
        // The transcriber first, so the job's end is its stop's.
        let was = self.inner.cancel(id);
        for (_, w) in lock(&self.jobs).iter().filter(|(j, _)| *j == id) {
            if let Some(stop) = w.upgrade() {
                stop.store(true, Ordering::Relaxed);
            }
        }
        was
    }
}

// ---- the library's side --------------------------------------------------------------------

fn conflict(why: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Conflict, why)
}

/// The media library on this server.
fn library(sh: &Shared) -> Result<Arc<LibraryServer>, ApiError> {
    sh.library.server().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            sh.library
                .problem()
                .unwrap_or_else(|| "This server has no media library.".into()),
        )
    })
}

fn track_json(track: Option<u32>) -> Value {
    track.map_or(json!("mix"), |t| json!(t))
}

fn track_of(v: &Value) -> Option<u32> {
    let n = v.as_u64().or_else(|| v.as_str()?.parse().ok())?;
    u32::try_from(n).ok()
}

fn job_of(v: &Value) -> Option<TranscriptJob> {
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let state = match v["state"].as_str()? {
        "queued" => TranscriptJobState::Queued,
        "running" => TranscriptJobState::Running,
        "done" => TranscriptJobState::Done,
        "cancelled" => TranscriptJobState::Cancelled,
        _ => TranscriptJobState::Failed,
    };
    Some(TranscriptJob {
        job: v["job"].as_u64()?,
        item: text("id"),
        track: track_of(&v["track"]),
        language: text("language"),
        model: text("model"),
        state,
        progress: v["progress"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32,
        text: text("text"),
        error: (state == TranscriptJobState::Failed)
            .then(|| plain(&text("error"), v["code"].as_str(), "")),
    })
}

fn jobs_of(v: &Value) -> Vec<TranscriptJob> {
    v["jobs"]
        .as_array()
        .map(|a| a.iter().filter_map(job_of).collect())
        .unwrap_or_default()
}

fn languages(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether item kind `kind` is a file that may have sound.
fn a_file_to_hear(kind: &str) -> bool {
    matches!(kind, "sound" | "video")
}

/// Why no transcript can be made of `it`, by what it is (`None`: it can, as far as is known).
fn unreadable(it: &idn_library::Item) -> Option<String> {
    if it.kind == idn_library::recording::KIND {
        return None;
    }
    if !a_file_to_hear(&it.kind) {
        return Some("Transcripts can be made of sounds, videos and recordings only.".into());
    }
    (it.audio_tracks == Some(0)).then(|| no_sound(&it.kind).into())
}

fn no_sound(kind: &str) -> &'static str {
    if kind == "video" {
        "This video has no sound, so there is nothing to write out."
    } else {
        "There is no sound in this file, so there is nothing to write out."
    }
}

/// IDN's refusal or failure `e` (its code `code`, when it gave one) about an item of kind
/// `kind`, for people.
fn plain(e: &str, code: Option<&str>, kind: &str) -> String {
    if e.contains(media_worker::NO_SOUND) {
        return no_sound(kind).into();
    }
    let known = idn_common::code::with_code(json!({"error": e}));
    match code.or_else(|| known["code"].as_str()) {
        Some("no_media_worker") => {
            tracing::warn!("transcripts: {e}");
            let mut why = crate::codex::previews::WORKER_MISSING.to_string();
            why[..1].make_ascii_uppercase();
            why + "."
        }
        // (A job that failed on a damaged file says it in words only, with the file's place.)
        c if c == Some("unsupported") || e.starts_with("the file can't be read") => {
            tracing::info!("transcripts: {e}");
            "This file can't be read: it is damaged, or of a kind Vesper doesn't know.".into()
        }
        _ => e.to_string(),
    }
}

/// A file's sound track by what the file says of it: its name, else its language, else its
/// number.
fn track_name(k: u32, language: Option<&str>, title: Option<&str>) -> String {
    if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) {
        return title.to_string();
    }
    let number = format!("Track {}", k + 1);
    let Some(l) = language.filter(|l| !l.is_empty() && *l != "und") else {
        return number;
    };
    // (`en`, or mostly the start of its English name: `eng`, `spa`, `ger`.)
    let l = l.to_lowercase();
    let known = idn_captions::LANGUAGES
        .iter()
        .find(|(code, name)| *code == l || l.len() == 3 && name.to_lowercase().starts_with(&l));
    format!("{number}: {}", known.map_or(l.as_str(), |(_, name)| name))
}

fn item_of(lib: &LibraryServer, id: &str) -> Result<TranscriptItem, ApiError> {
    let it = lib.item(id).ok_or_else(|| {
        ApiError::new(
            ErrorCode::NotFound,
            "this recording isn't in the media library any more",
        )
    })?;
    let recording = it.kind == idn_library::recording::KIND;
    let kept = |track: Option<u32>, l: Vec<String>| {
        l.into_iter()
            .map(move |language| TranscriptKept { track, language })
    };
    let mut out = TranscriptItem {
        item: it.id.clone(),
        title: it.title.clone(),
        recording,
        seconds: it.duration,
        tracks: Vec::new(),
        kept: kept(None, it.transcripts.clone()).collect(),
        problem: unreadable(&it),
    };
    // A file with several sound tracks: the first one's transcripts are the item's own.
    for (k, t) in it.sound_tracks.iter().enumerate() {
        let k = k as u32;
        out.tracks.push(TranscriptTrack {
            track: k,
            name: track_name(k, t.language.as_deref(), t.title.as_deref()),
        });
        if k > 0 {
            out.kept.extend(kept(Some(k), t.transcripts.clone()));
        }
    }
    if let Some(v) = &it.recording {
        out.seconds = v["seconds"].as_f64().or(out.seconds);
        for (k, t) in v["tracks"].as_array().into_iter().flatten().enumerate() {
            let k = k as u32;
            out.tracks.push(TranscriptTrack {
                track: k,
                name: t["name"].as_str().unwrap_or_default().to_string(),
            });
            out.kept.extend(kept(Some(k), languages(&t["transcripts"])));
        }
    }
    Ok(out)
}

/// The languages item `id` has a transcript in, of the whole or of a track.
pub(crate) fn languages_kept(lib: &LibraryServer, id: &str) -> Vec<String> {
    let kept = item_of(lib, id).map(|i| i.kept).unwrap_or_default();
    let mut l: Vec<String> = kept.into_iter().map(|k| k.language).collect();
    l.sort();
    l.dedup();
    l
}

/// `GET /transcripts/items/{item}`.
pub fn item(sh: &Shared, id: &str) -> Result<TranscriptItem, ApiError> {
    item_of(&*library(sh)?, id)
}

/// Track `track` of `it` as its transcripts are kept: a file's first sound track is `None`.
fn part(it: &TranscriptItem, track: Option<u32>) -> Option<u32> {
    track.filter(|t| it.recording || *t > 0)
}

/// The request `op` about `item`'s part `track` in `language`.
fn about(op: &str, it: &TranscriptItem, track: Option<u32>, language: Option<&str>) -> Value {
    let mut v = json!({"op": op, "id": it.item});
    if it.recording {
        v["track"] = track_json(track);
    } else if let Some(t) = part(it, track) {
        v["track"] = json!(t);
    }
    if let Some(l) = language {
        v["language"] = json!(l);
    }
    v
}

/// The transcript kept of `id` (its track `track`, else the whole) in `language` (else the first
/// one), with the item's title. `404` when there is none.
pub fn read(
    sh: &Shared,
    id: &str,
    track: Option<u32>,
    language: Option<&str>,
) -> Result<(String, RecordingTranscript), ApiError> {
    let lib = library(sh)?;
    let it = item_of(&lib, id)?;
    let none = || {
        ApiError::new(
            ErrorCode::NotFound,
            "there is no transcript of this recording yet",
        )
    };
    let v = lib
        .local(&about("transcript", &it, track, language))
        .map_err(|_| none())?;
    let track = part(&it, track);
    let t = idn_library::Transcript::from_json(&v["transcript"]).ok_or_else(none)?;
    Ok((
        it.title,
        RecordingTranscript {
            item: it.item,
            track,
            language: t.language,
            model: t.model,
            made_ms: t.made_ms,
            lines: t
                .segments
                .into_iter()
                .map(|s| TranscriptLine {
                    start_ms: s.start_ms,
                    end_ms: s.end_ms,
                    text: s.text.trim().to_string(),
                })
                .filter(|l| !l.text.is_empty())
                .collect(),
        },
    ))
}

/// Deletes the transcripts of `id`'s track `track` (else of the whole) in `language` (else all).
pub fn remove(
    sh: &Shared,
    id: &str,
    track: Option<u32>,
    language: Option<&str>,
) -> Result<TranscriptItem, ApiError> {
    let lib = library(sh)?;
    let it = item_of(&lib, id)?;
    lib.local(&about("transcript_remove", &it, track, language))
        .map_err(conflict)?;
    item_of(&lib, id)
}

/// Stops job `job`.
pub fn cancel(sh: &Shared, job: u64) -> Result<(), ApiError> {
    library(sh)?
        .local(&json!({"op": "transcript_cancel", "job": job}))
        .map(|_| ())
        .map_err(|e| ApiError::new(ErrorCode::NotFound, e))
}

// ---- listening -----------------------------------------------------------------------------

/// A piece of a file's sound: its length, seconds, and its samples a second (mono, 16 bits:
/// speech, half a megabyte).
const PIECE_SECONDS: u32 = 10;
const PIECE_RATE: u32 = 24_000;
/// How long the media worker has to open a file and for each stretch of its sound.
const PIECE_LIMIT: Duration = Duration::from_secs(30);

/// Recording `id` as the library's own browser player is told of it.
fn play(lib: &LibraryServer, id: &str) -> Result<Value, ApiError> {
    lib.recording_play(&json!({"id": id, "mode": "mix"}), "")
        .map_err(conflict)
}

fn gone() -> ApiError {
    ApiError::new(
        ErrorCode::NotFound,
        "there is no such piece of the recording",
    )
}

/// The file of item `id` is on this server; one that is only in the cloud is asked back, and
/// the person told so.
fn here(sh: &Shared, id: &str) -> Result<(), ApiError> {
    if !sh.library.copying(id) {
        return Ok(());
    }
    sh.library.bring_first(&[id.to_string()]);
    Err(conflict(
        "This file isn't on the server right now. It is on its way back: try again once it is here.",
    ))
}

/// The sound of the file `id`, its sound track `track` (else the first), from `from_ms` on.
fn file_sound(
    sh: &Shared,
    lib: &LibraryServer,
    id: &str,
    track: Option<u32>,
    from_ms: u64,
    to_ms: Option<u64>,
) -> Result<SoundReader, ApiError> {
    let it = lib.item(id).ok_or_else(gone)?;
    if let Some(why) = unreadable(&it) {
        return Err(conflict(why));
    }
    here(sh, id)?;
    let what = Listen {
        path: sh.library.resolve(&it.id).map_err(conflict)?,
        stream: track.unwrap_or(0) as usize,
        from_ms,
        to_ms,
        rate: PIECE_RATE,
    };
    SoundReader::open(&what, PIECE_LIMIT, Arc::default()).map_err(|e| {
        let code = idn_common::code::code_of(&e).as_str();
        conflict(plain(&e.to_string(), Some(code), &it.kind))
    })
}

/// `GET /transcripts/items/{item}/sound`.
pub fn sound(sh: &Shared, id: &str) -> Result<TranscriptSound, ApiError> {
    let lib = library(sh)?;
    let it = item_of(&lib, id)?;
    if !it.recording {
        let seconds = match it.seconds {
            Some(s) if s > 0.0 => s,
            // Not looked at yet: as the file says it.
            _ => {
                let ms = file_sound(sh, &lib, id, None, 0, None)?.length_ms();
                ms.unwrap_or(0) as f64 / 1000.0
            }
        };
        return Ok(TranscriptSound {
            seconds,
            piece_seconds: PIECE_SECONDS.into(),
            pieces: ((seconds * 1000.0) as u32).div_ceil(PIECE_SECONDS * 1000),
        });
    }
    let v = play(&lib, id)?;
    let ms = |k: &str| v[k].as_f64().unwrap_or(0.0) / 1000.0;
    Ok(TranscriptSound {
        seconds: ms("durationMs"),
        piece_seconds: ms("segmentMs"),
        pieces: v["segments"].as_u64().unwrap_or(0) as u32,
    })
}

/// Piece `index` of the sound of `id` (its track `track`, else a recording's whole and a file's
/// first): a sound file of its own, Ogg Opus of a recording, WAV of a file.
pub fn piece(
    sh: &Shared,
    id: &str,
    track: Option<u32>,
    index: u32,
) -> Result<idn_web::Response, ApiError> {
    let lib = library(sh)?;
    if !item_of(&lib, id)?.recording {
        let s = sound(sh, id)?;
        if index >= s.pieces {
            return Err(gone());
        }
        let from_ms = u64::from(index) * u64::from(PIECE_SECONDS) * 1000;
        let len_ms = ((s.seconds * 1000.0) as u64 - from_ms).min(u64::from(PIECE_SECONDS) * 1000);
        let mut r = file_sound(sh, &lib, id, track, from_ms, Some(from_ms + len_ms))?;
        // (A video whose sound ends before its picture: silence to the piece's end.)
        let mut pcm = vec![0f32; (len_ms * u64::from(PIECE_RATE) / 1000) as usize];
        r.read(&mut pcm).map_err(|e| {
            let code = idn_common::code::code_of(&e).as_str();
            conflict(plain(&e.to_string(), Some(code), ""))
        })?;
        return Ok(idn_web::Response::new("200 OK", "audio/wav", wav(&pcm)));
    }
    let v = play(&lib, id)?;
    // The links' start, `/lib/TOKEN/VERSION`, from any of them.
    let link = v["urls"]["segment"].as_str().ok_or_else(gone)?;
    let start = link.split('/').take(4).collect::<Vec<_>>().join("/");
    let part = track.map_or("mix".to_string(), |t| t.to_string());
    lib.play_answer(&idn_web::Request {
        method: "GET".into(),
        path: format!("{start}/{part}/{index}.opus"),
        query: String::new(),
        headers: Default::default(),
        body: Vec::new(),
        peer: std::net::Ipv4Addr::LOCALHOST.into(),
        tls: false,
    })
    .ok_or_else(gone)
}

/// `pcm` (mono at [`PIECE_RATE`]) as a WAV file of 16 bits.
fn wav(pcm: &[f32]) -> Vec<u8> {
    let bytes = pcm.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + bytes as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + bytes).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        b.extend_from_slice(&v.to_le_bytes()); // PCM, mono
    }
    b.extend_from_slice(&PIECE_RATE.to_le_bytes());
    b.extend_from_slice(&(PIECE_RATE * 2).to_le_bytes());
    for v in [2u16, 16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&bytes.to_le_bytes());
    for s in pcm {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}

// ---- files ---------------------------------------------------------------------------------

/// A pause this long starts a new paragraph of the plain text, ms.
const PARAGRAPH_PAUSE: u64 = 2_000;
/// A paragraph this long ends with its sentence, characters.
const PARAGRAPH_LONG: usize = 600;

/// The transcript as plain text to read: paragraphs, no times.
pub fn text(lines: &[TranscriptLine]) -> String {
    let mut out = String::new();
    let (mut long, mut end) = (0, None::<u64>);
    for l in lines {
        if let Some(end) = end {
            let sentence = out.ends_with(['.', '?', '!', '…']);
            if l.start_ms.saturating_sub(end) >= PARAGRAPH_PAUSE
                || (long >= PARAGRAPH_LONG && sentence)
            {
                out.push_str("\n\n");
                long = 0;
            } else {
                out.push(' ');
            }
        }
        out.push_str(&l.text);
        long += l.text.chars().count();
        end = Some(l.end_ms);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The transcript as SubRip subtitles.
pub fn srt(lines: &[TranscriptLine]) -> String {
    let at = |ms: u64| {
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            // (A blank line would end the subtitle.)
            let text = l.text.split_whitespace().collect::<Vec<_>>().join(" ");
            format!(
                "{}\n{} --> {}\n{text}\n\n",
                i + 1,
                at(l.start_ms),
                at(l.end_ms.max(l.start_ms + 1)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start_ms: u64, end_ms: u64, text: &str) -> TranscriptLine {
        TranscriptLine {
            start_ms,
            end_ms,
            text: text.into(),
        }
    }

    #[test]
    fn a_transcript_as_text_and_as_subtitles() {
        let lines = [
            line(0, 1500, "Good morning."),
            line(1600, 3000, "Welcome."),
            line(6000, 3_723_004, "Please sit\n\ndown."),
        ];
        assert_eq!(
            text(&lines[..2]),
            "Good morning. Welcome.\n",
            "one paragraph"
        );
        assert!(
            text(&lines).starts_with("Good morning. Welcome.\n\nPlease sit"),
            "a pause starts another"
        );
        assert_eq!(
            srt(&lines),
            "1\n00:00:00,000 --> 00:00:01,500\nGood morning.\n\n\
             2\n00:00:01,600 --> 00:00:03,000\nWelcome.\n\n\
             3\n00:00:06,000 --> 01:02:03,004\nPlease sit down.\n\n"
        );
        assert_eq!((text(&[]), srt(&[])), (String::new(), String::new()));
        let long = "word ".repeat(150);
        let t = text(&[line(0, 9, &format!("{}end.", long)), line(10, 20, "Next.")]);
        assert!(t.contains("end.\n\nNext."));
    }

    #[test]
    fn why_a_file_cant_be_written_out_in_plain_words() {
        let said = plain(media_worker::NO_SOUND, Some("unsupported"), "video");
        assert!(said.starts_with("This video has no sound"), "{said}");
        let said = plain("no such codec", Some("unsupported"), "sound");
        assert!(said.starts_with("This file can't be read"), "{said}");
        let said = plain(
            "the file can't be read: opening /a/b.mp3: no",
            None,
            "sound",
        );
        assert!(
            said.starts_with("This file can't") && !said.contains("/a"),
            "{said}"
        );
        let said = plain("(idn-codec: not found)", Some("no_media_worker"), "sound");
        assert!(said.starts_with("A part of Vesper"), "{said}");
        assert_eq!(
            plain("the queue is full", None, "sound"),
            "the queue is full"
        );
    }

    #[test]
    fn a_files_sound_tracks_have_names() {
        assert_eq!(track_name(0, Some("eng"), Some("Speaker")), "Speaker");
        assert_eq!(track_name(1, Some("spa"), None), "Track 2: Spanish");
        assert_eq!(track_name(1, Some("en"), Some(" ")), "Track 2: English");
        assert_eq!(track_name(2, Some("und"), None), "Track 3");
        assert_eq!(track_name(2, Some("qaa"), None), "Track 3: qaa");
    }

    #[test]
    fn a_piece_is_a_wav_file() {
        let w = wav(&[0.0, 1.0, -1.0]);
        assert_eq!(w.len(), 44 + 6);
        assert_eq!(&w[40..44], &6u32.to_le_bytes());
        assert_eq!(&w[46..48], &32767i16.to_le_bytes());
    }

    struct Tone(usize);
    impl Pcm for Tone {
        fn rate(&self) -> u32 {
            16_000
        }
        fn fill(&mut self, out: &mut [f32]) -> io::Result<usize> {
            let n = out.len().min(self.0);
            self.0 -= n;
            Ok(n)
        }
    }

    /// The sound waits while something is on, goes on afterwards, and lets a stopped job go.
    #[test]
    fn the_gate_holds_the_sound_back() {
        let on = Arc::new(AtomicBool::new(true));
        let gate = Arc::new(Gate::default());
        let look = on.clone();
        gate.look(move || look.load(Ordering::Relaxed).then_some(SERVICE));
        let stop = Arc::new(AtomicBool::new(false));
        // What a read of a job's sound on its own thread answers (the sound is made there).
        let read = || {
            let (gate, stop) = (gate.clone(), stop.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut h = Held {
                    pcm: Box::new(Tone(100)),
                    gate,
                    stop,
                };
                tx.send(h.fill(&mut [0.0; 64]).map_err(|e| e.to_string()))
            });
            rx
        };
        let rx = read();
        assert!(rx.recv_timeout(Duration::from_millis(600)).is_err(), "held");
        on.store(false, Ordering::Relaxed);
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Ok(64));

        on.store(true, Ordering::Relaxed);
        *lock(&gate.seen) = None;
        let rx = read();
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err(), "held");
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(CANCELLED.to_string())
        );
    }
}

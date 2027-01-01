//! Vesper Transept, the livestream switcher, inside the server: IDN's `idn-switcher` engine
//! (the `idn_switcher` library), owned here while the Transept setting is on: **PTZ cameras**
//! and the **switcher core** (scenes, program and preview, transitions, fade to black, the
//! program format; `docs/TRANSEPT-PLAN.md` lists what comes next).
//!
//! - **Kept** in `machine/transept.json` (machine-local, written atomically): the setting
//!   (`enabled`) and the cameras: name, the network source of their picture (an IDN or
//!   NDI®-compatible source name, or none), their control (network, or VISCA over IP / TCP /
//!   UDP at an address and port) and the names of presets 1–16. Also the scenes (one per
//!   camera for now, made, renamed and removed with it; their IDs kept), the next transition,
//!   the program format (absent: the default) and the scenes last on program and preview (put
//!   back at the engine's next start). The file is in the box's settings backups (secrets
//!   never: the Codex's `backups::vesper::TRANSEPT_SECRETS`); a restore that writes it has
//!   the server take it at once and restart the engine ([`Transept::reload_restored`]).
//! - **The engine** starts when the setting is turned on (and at the server's start while it is
//!   on), stops when it is turned off or the server stops (dropping the `Switcher` stops its
//!   threads and withdraws its source), and restarts on request. A failed start is the
//!   status's `problem`, never a panic. Each camera is an input of the engine (its network
//!   source, or a black colour when it has none) with its control set
//!   (`Switcher::set_camera`); a camera that can't be set up (network control without a
//!   source, a control the engine refuses) has state `error` and its reason.
//! - **Scenes** are what go on the buses (the engine takes only scenes there): each is an
//!   engine scene input (`Source::Scene`) whose layers (`scene_items`) show its camera's input
//!   full frame (black while the camera has none). A camera changed is set up again under
//!   its scene, which stays (on air too): the scene is turned black, the camera's input
//!   replaced, then the scene shows the new input.
//! - **The program** is announced on the network (`HOST (Transept)`,
//!   `Switcher::publish_program(true)`) while there is a scene to put on it, and taken out of
//!   the source lists while there is none (the engine starts unannounced). The preview bus is
//!   sent too (`preview_output`, `HOST (Transept Preview)`), and the multiview while a
//!   Transept app receives it as IDN media (`multiview_output` at run time): see [`media`].
//!   The video socket's previews come from this process ([`Transept::tap`],
//!   [`Transept::multiview_jpeg`]).
//! - **The program format** is a setting (admins), applied by restarting the engine. Its
//!   default is 1920 × 1080 at 30 fps where the engine is handed the renderer's GPU device,
//!   else 1280 × 720 at 30 fps.
//! - **GPU:** the engine composites on the renderer's wgpu device
//!   (`SwitcherConfig::gpu_device`, [`render::process_device`]): the process keeps its one
//!   device (see the `render` crate's docs). Without a hardware device (a software adapter,
//!   as in headless tests) it composites on the CPU (`gpu: false`). The engine falls back to
//!   the CPU by itself for a device it can't use; the status's `compositor` says which.
//! - **The machine's IDN Node** (when this server has one): handed to the engine (`node`,
//!   and its `secure_config` as `secure`), so inputs and the program use the site's
//!   encryption and the switcher is a routable receiver.
//! - **Discovery:** announced on mDNS as the server is and browsing the site's discovery
//!   server while this box is in another server's site.
//! - **Moves** (`Switcher::ptz`) run off the status lock, so a camera slow to answer never
//!   holds up the others. A camera's status is what Vesper saw and what the engine reads of a
//!   VISCA camera's replies (its state's `inputs[].camera`: `reply` and `answering`, read by a
//!   watcher thread, see below): `online` after a command went out and while the
//!   camera answers, `unreachable` with the error when one couldn't be sent or a VISCA camera
//!   left one unanswered for its reply timeout (over UDP too). A recalled preset's `movingTo`
//!   clears when the camera's reply says `done`, at the next move, or after
//!   [`protocol::TRANSEPT_MOVING_SECONDS`] (a backstop: a network camera doesn't say).
//! - **The watcher** (a thread per engine) waits on the engine's state changes
//!   (`Switcher::wait_change`, at most [`WATCH_EVERY`], so a camera's silence is still seen)
//!   and reads its state (at most every [`READ_GAP`]): the cameras' replies, the buses, the
//!   transition and the T-bar, fade to black, whether the program is announced and the
//!   compositor. The scenes on program and preview are kept when they change.
//! - **Events:** `transeptChanged` with the whole [`TranseptStatus`] whenever it differs from
//!   the last one sent.
//!
//! - **The vertical version** (a second mix, 1080 × 1920, with its own buses, transition and
//!   framing of every scene) is in [`vertical`].
//! - **The stream mix** (the sound sources of the stream and recordings, their levels) is
//!   kept here and tapped from the engine in [`sound`]; mixed in [`crate::sound`].
//! - **The library** (inputs besides cameras, scenes made here, layers, global layers,
//!   titles, the multiview's layout) is in [`library`]; the **rundowns** in [`rundowns`]; the
//!   **captions** (closed captions in the stream, a band in the picture) in [`captions`].
//!
//! The REST routes are in `api/cameras.rs`, `api/library.rs`,
//! `api/rundowns.rs` and `api/captions.rs`.

mod captions;
mod documents;
mod library;
mod media;
mod multiview;
mod rundowns;
mod sound;
mod thumbs;
mod vertical;

pub use captions::CAPTIONS_GLOBAL;
pub use documents::{DocChange, Documents};
pub use library::{GLOBAL_LAYER_BASE, check_scene_doc, check_title_doc};
pub use media::{MediaHold, MediaSource};
pub use sound::{SoundPlan, SoundRoute, SoundTap};
pub use thumbs::{SceneThumb, THUMB_REFRESH, THUMB_SETTLE, THUMB_WIDTH};

use crate::host::{Discovery, Host, ScreenPlace};
use idn_open_protocol::api::TappedFrame;
use idn_open_protocol::secure::SecureConfig;
use idn_switcher::scene::{self, ItemSource};
use idn_switcher::{Direction, InputTap, Kind, Source, Switcher, SwitcherConfig, Ycc, ptz};
use protocol::{
    ApiError, CameraControl, CameraFocus, CameraModel, CameraMove, CameraPreset, CameraReplyState,
    CameraState, CameraStatus, ErrorCode, LayerSource, PutTranseptCamera, SceneLayer,
    ServerMessage, SwitcherStatus, TRANSEPT_MAX_CAMERAS, TRANSEPT_MOVING_SECONDS, TRANSEPT_PRESETS,
    TRANSEPT_REPLY_TIMEOUT_MS, TRANSEPT_REPLY_TIMEOUT_RANGE_MS, TRANSEPT_TRANSITION_RANGE_MS,
    TRANSEPT_WIPE_SOFT_MAX, TranseptCamera, TranseptCameraEntry, TranseptFormat, TranseptFrameRate,
    TranseptInput, TranseptResolution, TranseptScene, TranseptStatus, TranseptTransition,
    TransitionKind, ViscaTransport,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use vesper_core::lock;

/// Where the setting and the cameras are kept, under the data folder (machine-local).
pub const SETTINGS_FILE: &str = "machine/transept.json";

/// The engine's program name: on the network as `HOST (Transept)`.
pub const PROGRAM_NAME: &str = "Transept";
pub use vertical::MIX_NAME as VERTICAL_NAME;

/// The program format by default where the engine composites on the GPU.
pub const GPU_FORMAT: TranseptFormat = TranseptFormat {
    resolution: TranseptResolution::Hd1080,
    fps: TranseptFrameRate::Fps30,
};

/// The program format by default where it composites on the CPU.
pub const CPU_FORMAT: TranseptFormat = TranseptFormat {
    resolution: TranseptResolution::Hd720,
    fps: TranseptFrameRate::Fps30,
};

/// The longest the watcher waits for a change of the engine's state before reading it anyway
/// (a camera's silence doesn't change the state's version).
pub const WATCH_EVERY: Duration = Duration::from_millis(250);

/// The shortest time between two reads of the engine's state (a running transition changes
/// it every frame).
pub const READ_GAP: Duration = Duration::from_millis(40);

/// What is kept in [`SETTINGS_FILE`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    cameras: Vec<TranseptCamera>,
    #[serde(default)]
    scenes: Vec<TranseptScene>,
    /// Inputs besides the cameras ([`library`]).
    #[serde(default)]
    inputs: Vec<TranseptInput>,
    /// Layers over every scene ([`library`]).
    #[serde(default)]
    global_layers: Vec<SceneLayer>,
    /// The rundowns ([`rundowns`]).
    #[serde(default)]
    rundowns: Vec<protocol::TranseptRundown>,
    /// The captions' setup ([`captions`]).
    #[serde(default)]
    captions: protocol::TranseptCaptions,
    /// Captions turned on by an operator.
    #[serde(default)]
    captions_on: bool,
    #[serde(default)]
    transition: TranseptTransition,
    /// Absent: the default ([`GPU_FORMAT`] or [`CPU_FORMAT`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    format: Option<TranseptFormat>,
    /// The scenes last on program and preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview: Option<String>,
    /// The vertical version: on or off, its transition and its buses ([`vertical`]).
    #[serde(default)]
    vertical: vertical::Kept,
    /// The stream mix ([`sound`]).
    #[serde(default)]
    stream_mix: protocol::TranseptStreamMix,
    /// The order of the scenes on this box, by ID ([`documents`]: the scenes made here are
    /// the collection's documents).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scene_order: Vec<String>,
    /// Layers of the collection's scenes an operator showed or hid here, where that differs
    /// from the documents (scene ID → layer → shown).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    shown: std::collections::BTreeMap<String, std::collections::BTreeMap<u32, bool>>,
    /// The collection's titles' live text here, where it differs from the documents (title ID
    /// → text, subtext).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    title_text: std::collections::BTreeMap<String, [String; 2]>,
    /// The multiview's layout chosen ([`multiview`]).
    #[serde(default, skip_serializing_if = "is_all")]
    multiview_layout: protocol::MultiviewLayout,
}

fn is_all(l: &protocol::MultiviewLayout) -> bool {
    *l == protocol::MultiviewLayout::All
}

/// The encryption of what is sent by this machine: its Node's; while a Node that is to be
/// there (`awaited`) isn't, `waiting` (every receiver refused); without one, none.
pub fn secure_of(
    node: Option<&Arc<idn_open_protocol::node::Node>>,
    awaited: bool,
    waiting: impl FnOnce() -> SecureConfig,
) -> Option<SecureConfig> {
    match node {
        Some(n) => Some(n.secure_config()),
        None => awaited.then(waiting),
    }
}

/// What can be tapped for its pictures in this process ([`Transept::tap`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Feed {
    /// The program, every frame it sends.
    Program,
    /// A scene by its ID, every program frame at full size (the preview: the scene on
    /// preview, `SwitcherStatus::preview`; tap again when it changes).
    Scene(String),
    /// A camera's input by the camera's ID, every program frame at full size.
    Camera(String),
    /// Another input by its ID, likewise.
    Input(String),
    /// The vertical version's output, every frame it sends (while it is made).
    Vertical,
    /// A scene's vertical framing by the scene's ID, every program frame at full size (the
    /// vertical preview: the scene on the vertical version's preview).
    VerticalScene(String),
}

/// A running tap ([`Transept::tap`]); drop it to stop. It ends with the engine it was made
/// on: tap again when [`Transept::generation`] moves on.
pub struct FrameTap {
    tap: TapKind,
    /// The engine it taps ([`Transept::generation`]).
    pub generation: u64,
    /// The engine's input it taps (`None`: an output).
    input: Option<u32>,
}

enum TapKind {
    Output(#[allow(dead_code)] idn_open_protocol::api::Tap),
    Input(InputTap),
}

impl FrameTap {
    /// How many of the pictures it gives from now on (an output's: always every one).
    pub fn set_level(&self, level: idn_switcher::TapLevel) {
        if let TapKind::Input(t) = &self.tap {
            t.set_level(level);
        }
    }

    /// The pictures it went without so far.
    pub fn skipped_pictures(&self) -> u64 {
        match &self.tap {
            TapKind::Input(t) => t.skipped_pictures(),
            TapKind::Output(_) => 0,
        }
    }
}

/// The running engine and the input each camera and scene is.
struct Engine {
    sw: Switcher,
    /// Its number ([`Transept::generation`]).
    generation: u64,
    /// Its outputs take no receiver: the machine's IDN Node wasn't there at the start
    /// ([`Transept::node_came`]).
    waits_for_node: AtomicBool,
    /// The format it runs at.
    format: TranseptFormat,
    /// Camera ID → its input.
    inputs: Mutex<HashMap<String, u32>>,
    /// Scene ID → its scene input.
    scenes: Mutex<HashMap<String, u32>>,
    /// Input ID (the library's inputs) → its input.
    extra: Mutex<HashMap<String, u32>>,
    /// Screen inputs' feeding threads, by input ID.
    feeds: Mutex<HashMap<String, library::FeedThread>>,
    /// The vertical version's mix and its number ([`Transept::vertical_mix`]), while made.
    mix: Mutex<Option<(u32, u64)>>,
    /// The vertical version made follows program (`add_following_mix`).
    mix_follows: AtomicBool,
    /// Scene ID → its vertical framing's scene input.
    vscenes: Mutex<HashMap<String, u32>>,
    /// The program announced as last asked ([`Switcher::publish_program`]).
    publish_asked: AtomicBool,
    /// The T-bar's last move reached the end and completed its transition ([`Transept::tbar`]:
    /// letting go there runs no second one).
    tbar_done: AtomicBool,
    /// Ends the watcher (see [`shut`]).
    watch_stop: AtomicBool,
    /// When the watcher last came round.
    seen: Mutex<Instant>,
    watcher: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Stops an engine taken out of the status: its watcher ended first (so the engine is let go
/// here, not on the watcher's thread), then the engine dropped (its threads stopped).
fn shut(engine: Option<Arc<Engine>>) {
    let Some(engine) = engine else { return };
    engine.watch_stop.store(true, Ordering::Relaxed);
    let watcher = lock(&engine.watcher).take();
    if let Some(w) = watcher {
        let _ = w.join();
    }
    let feeds: Vec<library::FeedThread> = lock(&engine.feeds).drain().map(|(_, f)| f).collect();
    for f in feeds {
        f.end();
    }
    drop(engine);
}

/// What Vesper saw of one camera.
#[derive(Clone, Debug, Default)]
struct Live {
    /// Why it can't be moved as set (until it is set up again).
    setup_error: Option<String>,
    /// The last command went out (`Some(true)`), or couldn't be sent (`Some(false)`).
    sent: Option<bool>,
    last_error: Option<String>,
    /// A VISCA camera answers (the engine's `answering`; `None`: not known, or not VISCA).
    answering: Option<bool>,
    /// A VISCA camera's last reply, with an error's code.
    reply: Option<(CameraReplyState, Option<u8>)>,
    moving_to: Option<u8>,
    /// The recall `moving_to` is for (from [`Transept::recalls`], never reset): a timer
    /// clears `moving_to` only for its own recall.
    recall_no: u64,
    /// When that recall was sent: a `done` reply after it clears `moving_to`.
    recall_at: Option<Instant>,
    last_preset: Option<u8>,
}

/// What the engine's state says of the buses and the transition (scene IDs).
#[derive(Clone, Debug, Default, PartialEq)]
struct Buses {
    program: Option<String>,
    preview: Option<String>,
    running: bool,
    position: f32,
    ftb: bool,
    ftb_level: f32,
}

#[derive(Default)]
struct Inner {
    doc: Doc,
    engine: Option<Arc<Engine>>,
    problem: Option<String>,
    live: HashMap<String, Live>,
    /// The engine announces its program (its state's `published`).
    program_published: bool,
    /// The buses as last read from the engine's state.
    buses: Buses,
    /// The engine started but its scenes and buses aren't back on it yet: it can't be operated
    /// ([`status_of`]), and the video takes the kept preview as the one coming
    /// ([`Transept::preview_scene`]).
    starting: bool,
    /// The vertical version's buses as last read (scene IDs).
    vbuses: Buses,
    /// Tally as last read from the engine's state ([`tally_of`]).
    tally: protocol::TranseptTally,
    /// Why the vertical version isn't made while enabled.
    vertical_problem: Option<String>,
    /// The state's `compositor`.
    compositor: Option<String>,
    /// The last engine was handed a GPU device (the default format follows it).
    gpu: bool,
    /// Why a library input shows nothing (input ID → the reason), on the running engine.
    input_problems: HashMap<String, String>,
    /// The running engine's multiview layout ([`Transept::refresh_multiview`]).
    multiview: Vec<protocol::MultiviewTile>,
    /// Where the show is in the active rundown ([`rundowns`]).
    rundown: rundowns::RundownLive,
    /// The captions' lines and their title on the engine ([`captions`]).
    captions: captions::CaptionsLive,
    sent: Option<TranseptStatus>,
    /// What [`SETTINGS_FILE`] held when last read or written here: the watcher keeps the
    /// buses only while the file still holds it (a settings restore wrote another one, which
    /// [`Transept::reload_restored`] takes next).
    kept: Option<Vec<u8>>,
    /// The collection's scenes and titles as the library last took or wrote them
    /// ([`documents`]); `None`: the library works from the settings file alone (not on a
    /// server, before its start, or its scenes and titles not moved into the collection yet).
    known: Option<Documents>,
    /// The stream mix while Vesper Cantor mixes it ([`sound`]; `None`: Transept's own).
    cantor_mix: Option<protocol::TranseptCantorMix>,
}

/// What the config lock guards beyond serializing changes.
#[derive(Default)]
struct Config {
    /// The server stopped: the engine never starts again (a start still on its way, such as
    /// the server's own start on its blocking thread, finds this and does nothing).
    stopped: bool,
}

/// Vesper Transept in the server (see the module docs).
pub struct Transept {
    root: PathBuf,
    events: broadcast::Sender<Arc<ServerMessage>>,
    /// Serializes changes: the document, the engine's start and stop, its inputs.
    config: Mutex<Config>,
    inner: Mutex<Inner>,
    /// Numbers recalls (see [`Live::recall_no`]).
    recalls: AtomicU64,
    /// Numbers engine starts ([`Transept::generation`]).
    generations: AtomicU64,
    /// Vesper's screens and media library, lent at the server's start ([`Transept::set_host`]).
    host: OnceLock<Arc<dyn Host>>,
    /// Itself, for threads that outlive a call (set at the first engine start).
    weak: OnceLock<Weak<Transept>>,
    /// The server is stopping ([`Transept::stop`]): for the video's reason.
    stopping: AtomicBool,
    /// Scene thumbnails kept ([`thumbs`]).
    thumbs: thumbs::Thumbs,
    /// The previews' IDN sources held by Transept apps ([`media`]).
    media: media::Media,
}

impl Transept {
    /// Reads the kept setting and cameras (none, off, when the file is missing or unreadable).
    /// The engine isn't started here: see [`Transept::start_saved`].
    pub fn load(root: &Path, events: broadcast::Sender<Arc<ServerMessage>>) -> Self {
        let path = root.join(SETTINGS_FILE);
        let (doc, kept, synced) = read_doc(&path);
        let t = Transept {
            root: root.to_path_buf(),
            events,
            config: Mutex::new(Config::default()),
            inner: Mutex::new(Inner {
                doc: doc.clone(),
                kept,
                ..Inner::default()
            }),
            recalls: AtomicU64::new(0),
            generations: AtomicU64::new(0),
            host: OnceLock::new(),
            weak: OnceLock::new(),
            stopping: AtomicBool::new(false),
            thumbs: thumbs::Thumbs::default(),
            media: media::Media::default(),
        };
        // Scenes made for cameras kept without them: kept now, so their IDs stay.
        if synced
            && path.exists()
            && let Err(e) = t.save(&doc)
        {
            tracing::warn!("Transept: {}", e.message);
        }
        t
    }

    /// Starts the engine if the setting is on (the server's start; blocking).
    pub fn start_saved(self: &Arc<Self>, discovery: &Discovery) {
        let c = lock(&self.config);
        // The scenes and titles are the collection's documents ([`documents`]).
        let file = lock(&self.inner).doc.clone();
        let (doc, known) = self.with_documents(file);
        if known.is_some() {
            {
                let mut inner = lock(&self.inner);
                inner.doc = doc.clone();
                inner.known = known;
            }
            if self.root.join(SETTINGS_FILE).exists()
                && let Err(e) = self.save_file(&doc)
            {
                tracing::warn!("Transept: {}", e.message);
            }
        }
        // (Somebody may have turned it on meanwhile.)
        let start = {
            let inner = lock(&self.inner);
            inner.doc.enabled && inner.engine.is_none()
        };
        if start {
            self.start_engine(&c, discovery);
        }
        self.publish();
    }

    /// Stops the engine for good, keeping the setting (the server's shutdown; blocking): no
    /// start after this one runs it again.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let mut c = lock(&self.config);
        c.stopped = true;
        let engine = self.take_engine();
        shut(engine);
    }

    /// The setting, the engine and every camera with its status.
    pub fn status(&self) -> TranseptStatus {
        status_of(&lock(&self.inner))
    }

    /// One camera with its status.
    pub fn camera(&self, id: &str) -> Result<TranseptCameraEntry, ApiError> {
        let inner = lock(&self.inner);
        let c = find(&inner.doc, id)?;
        Ok(entry_of(&inner, c))
    }

    /// Turns the setting on or off: saved, the engine started or stopped (blocking).
    pub fn set_enabled(
        self: &Arc<Self>,
        enabled: bool,
        discovery: &Discovery,
    ) -> Result<TranseptStatus, ApiError> {
        let c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        doc.enabled = enabled;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        if enabled {
            if lock(&self.inner).engine.is_none() {
                self.start_engine(&c, discovery);
            }
        } else {
            let engine = self.take_engine();
            lock(&self.inner).problem = None;
            shut(engine);
        }
        self.publish();
        Ok(self.status())
    }

    /// Stops the engine and starts it again with the kept cameras (blocking); `409` while the
    /// setting is off.
    pub fn restart(self: &Arc<Self>, discovery: &Discovery) -> Result<TranseptStatus, ApiError> {
        let c = lock(&self.config);
        if !lock(&self.inner).doc.enabled {
            return Err(off());
        }
        let engine = self.take_engine();
        shut(engine);
        self.start_engine(&c, discovery);
        self.publish();
        Ok(self.status())
    }

    /// The engine runs and its outputs wait for the machine's IDN Node.
    pub fn waits_for_node(&self) -> bool {
        lock(&self.inner)
            .engine
            .as_ref()
            .is_some_and(|e| e.waits_for_node.load(Ordering::Relaxed))
    }

    /// The machine's IDN Node came after the engine's start: its outputs take the Node's
    /// encryption and let receivers in, nothing that runs interrupted. Not taken (IDN's log
    /// says why): they go on waiting, and the next look tries again.
    pub fn node_came(&self, node: Arc<idn_open_protocol::node::Node>) {
        let Some(engine) = lock(&self.inner).engine.clone() else {
            return;
        };
        engine.sw.attach_node(node);
        let waits = engine.sw.waits_for_node();
        engine.waits_for_node.store(waits, Ordering::Relaxed);
        drop(engine);
        if !waits {
            tracing::info!("Transept: this machine's IDN Node is there: the outputs are open");
        }
        self.publish();
    }

    /// Takes [`SETTINGS_FILE`] as a settings restore wrote it (blocking): the running engine
    /// stopped (its buses not kept: the file's are the restored ones), the setting, cameras,
    /// scenes, transition and format read again (a missing file: off, none), and the engine
    /// started again when the restored setting is on. Settings the same as the running ones
    /// (the buses aside) leave the engine running as it is. Nothing once the server stopped.
    pub fn reload_restored(self: &Arc<Self>, discovery: impl FnOnce() -> Discovery) {
        let c = lock(&self.config);
        if c.stopped {
            return;
        }
        let path = self.root.join(SETTINGS_FILE);
        let (doc, kept, mut synced) = read_doc(&path);
        // With the collection's scenes and titles (those a restored file from before still
        // holds moved there).
        let had = doc.clone();
        let (doc, known) = self.with_documents(doc);
        synced |= known.is_some() && doc != had;
        {
            let mut inner = lock(&self.inner);
            let unbussed = |d: &Doc| Doc {
                program: None,
                preview: None,
                ..d.clone()
            };
            if unbussed(&inner.doc) == unbussed(&doc) && inner.engine.is_some() == doc.enabled {
                inner.kept = kept;
                tracing::info!("Transept: settings restored, the same as running: not restarted");
                return;
            }
        }
        let engine = lock(&self.inner).engine.take();
        shut(engine);
        {
            let mut inner = lock(&self.inner);
            inner.doc = doc.clone();
            inner.kept = kept;
            inner.known = known;
            inner.problem = None;
            inner.live.clear();
            inner.buses = Buses::default();
            inner.tally = protocol::TranseptTally::default();
        }
        if synced
            && path.exists()
            && let Err(e) = self.save(&doc)
        {
            tracing::warn!("Transept: {}", e.message);
        }
        if doc.enabled {
            self.publish();
            self.start_engine(&c, &discovery());
        }
        tracing::info!(
            enabled = doc.enabled,
            cameras = doc.cameras.len(),
            "Transept: settings restored"
        );
        self.publish();
    }

    /// The engine runs, and its watcher hasn't come round for `limit`: it hangs.
    pub fn hangs(&self, limit: Duration) -> bool {
        let inner = lock(&self.inner);
        let on = inner.engine.as_ref().filter(|_| !inner.starting);
        on.is_some_and(|e| {
            !e.watch_stop.load(Ordering::Relaxed)
                && lock(&e.watcher).is_some()
                && lock(&e.seen).elapsed() > limit
        })
    }

    /// The server is stopping (its shutdown began).
    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Adds a camera under `id` (a new UUID, made by the caller so its audit entry has it;
    /// blocking).
    pub fn add(&self, id: &str, put: PutTranseptCamera) -> Result<TranseptCameraEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.cameras.len() >= TRANSEPT_MAX_CAMERAS {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("at most {TRANSEPT_MAX_CAMERAS} cameras"),
            ));
        }
        if find(&doc, id).is_ok() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("there is a camera {id} already"),
            ));
        }
        let camera = checked(&doc, id, put, None)?;
        doc.cameras.push(camera.clone());
        sync_scenes(&mut doc);
        // Scenes from the collection naming a camera of this name show it now.
        let relinked = self.relink(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc.clone();
        self.attach_now(&camera);
        if let Some(s) = doc.scenes.iter().find(|s| s.camera.as_deref() == Some(id)) {
            self.attach_scene_now(s);
        }
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine
            && relinked
        {
            self.resend_all(&engine);
        }
        self.publish_program_now();
        self.refresh_multiview();
        self.publish();
        self.camera(id)
    }

    /// Changes a camera, whole (blocking): its engine input is set up again, unless only
    /// `keep_connected` changed (its picture may be on air).
    pub fn update(
        &self,
        id: &str,
        put: PutTranseptCamera,
    ) -> Result<TranseptCameraEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = index(&doc, id)?;
        let camera = checked(&doc, id, put, Some(&doc.cameras[i]))?;
        let old = std::mem::replace(&mut doc.cameras[i], camera.clone());
        let on = camera.keep_connected;
        if on != old.keep_connected
            && camera
                == (TranseptCamera {
                    keep_connected: on,
                    ..old
                })
            && self.keep_now(&camera)
        {
            self.save(&doc)?;
            lock(&self.inner).doc = doc;
            self.publish();
            return self.camera(id);
        }
        sync_scenes(&mut doc);
        // (Renamed: scenes from the collection naming a camera of its new name show it.)
        self.relink(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc.clone();
        // Its scene stays (on air too): black while the camera's input is replaced.
        let scenes: Vec<&TranseptScene> =
            doc.scenes.iter().filter(|s| shows_camera(s, id)).collect();
        self.blank_scenes_now(&scenes);
        self.detach_now(id);
        self.attach_now(&camera);
        for s in scenes {
            self.attach_scene_now(s);
        }
        // Its preset inputs follow the new input; global layers showing it are sent again.
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.reattach_presets(&engine, id);
            self.resend_all(&engine);
        }
        self.refresh_multiview();
        self.publish();
        self.camera(id)
    }

    /// Removes a camera (blocking).
    pub fn remove(&self, id: &str) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = index(&doc, id)?;
        self.camera_in_use(&doc, id, &doc.cameras[i].name)?;
        doc.cameras.remove(i);
        let before: Vec<String> = doc.scenes.iter().map(|s| s.id.clone()).collect();
        sync_scenes(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc.clone();
        for gone in before
            .iter()
            .filter(|b| !doc.scenes.iter().any(|s| &s.id == *b))
        {
            self.detach_scene_now(gone);
        }
        self.detach_now(id);
        lock(&self.inner).live.remove(id);
        self.publish_program_now();
        self.refresh_multiview();
        self.publish();
        Ok(())
    }

    /// Names a preset (blocking).
    pub fn rename_preset(
        &self,
        id: &str,
        number: u8,
        name: &str,
    ) -> Result<TranseptCameraEntry, ApiError> {
        check_preset(number)?;
        let name = preset_name(name, "name")?;
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = index(&doc, id)?;
        let p = &mut doc.cameras[i].presets[usize::from(number - 1)];
        p.name = name;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        self.camera(id)
    }

    /// Moves a camera (blocking): `404` no such camera, `409` Transept off or the camera not
    /// controllable, `503` the command couldn't be sent (the status says so too).
    pub fn move_camera(&self, id: &str, m: CameraMove) -> Result<TranseptCameraEntry, ApiError> {
        let mv = match m {
            CameraMove::Drive { pan, tilt, speed } => {
                let s = finite(speed.unwrap_or(1.0), "speed")?.clamp(0.0, 1.0);
                ptz::Move::Drive {
                    pan: finite(pan, "pan")?.clamp(-1.0, 1.0) * s,
                    tilt: finite(tilt, "tilt")?.clamp(-1.0, 1.0) * s,
                }
            }
            CameraMove::Zoom { speed } => ptz::Move::Zoom(finite(speed, "speed")?.clamp(-1.0, 1.0)),
            CameraMove::Focus { focus, speed } => {
                let s = finite(speed.unwrap_or(1.0), "speed")?.clamp(0.0, 1.0);
                match focus {
                    CameraFocus::Auto => ptz::Move::AutoFocus,
                    CameraFocus::Near => ptz::Move::Focus(-s),
                    CameraFocus::Far => ptz::Move::Focus(s),
                    CameraFocus::Stop => ptz::Move::Focus(0.0),
                }
            }
            CameraMove::Stop => ptz::Move::Stop,
            CameraMove::Home => ptz::Move::Home,
        };
        self.send(id, mv).map(|(entry, _)| entry)
    }

    /// Recalls preset `number` (1–16) at `speed` (0–1; blocking); errors as
    /// [`Transept::move_camera`].
    pub fn recall(
        self: &Arc<Self>,
        id: &str,
        number: u8,
        speed: Option<f32>,
    ) -> Result<TranseptCameraEntry, ApiError> {
        check_preset(number)?;
        let speed = finite(speed.unwrap_or(1.0), "speed")?.clamp(0.0, 1.0);
        let (r, no) = self.send(
            id,
            ptz::Move::Recall {
                preset: number,
                speed,
            },
        )?;
        // Cleared again after a while unless another recall came since (or the camera said
        // it is done).
        let (me, id) = (Arc::downgrade(self), id.to_string());
        let _ = std::thread::Builder::new()
            .name("transept-moving".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_secs(TRANSEPT_MOVING_SECONDS));
                let Some(me) = me.upgrade() else { return };
                {
                    let mut inner = lock(&me.inner);
                    match inner.live.get_mut(&id) {
                        Some(l) if l.recall_no == no => l.moving_to = None,
                        _ => return,
                    }
                }
                me.publish();
            });
        Ok(r)
    }

    /// Stores where the camera is as preset `number` (1–16; blocking); errors as
    /// [`Transept::move_camera`].
    pub fn store(&self, id: &str, number: u8) -> Result<TranseptCameraEntry, ApiError> {
        check_preset(number)?;
        self.send(id, ptz::Move::Store { preset: number })
            .map(|(entry, _)| entry)
    }

    /// Puts a scene on preview (blocking): `404` no such scene, `409` Transept off or the
    /// engine refused (the reason).
    pub fn set_preview(&self, scene: &str) -> Result<SwitcherStatus, ApiError> {
        let (engine, input) = self.scene_input(scene)?;
        let r = engine.sw.preview(input);
        self.after(&engine, r)
    }

    /// Puts a scene straight on program, a cut (blocking); errors as
    /// [`Transept::set_preview`].
    pub fn set_program(&self, scene: &str) -> Result<SwitcherStatus, ApiError> {
        let (engine, input) = self.scene_input(scene)?;
        let r = engine.sw.program(input);
        self.after(&engine, r)
    }

    /// Swaps program and preview at once (blocking); `409` Transept off or refused.
    pub fn cut(&self) -> Result<SwitcherStatus, ApiError> {
        let engine = self.engine()?;
        engine.tbar_done.store(false, Ordering::Relaxed);
        let r = engine.sw.cut();
        if r.is_ok() {
            self.rundown_took();
        }
        self.after(&engine, r)
    }

    /// Runs the transition from where it is to its end (blocking); `409` Transept off or
    /// refused.
    pub fn take(&self) -> Result<SwitcherStatus, ApiError> {
        let engine = self.engine()?;
        engine.tbar_done.store(false, Ordering::Relaxed);
        let r = engine.sw.auto();
        if r.is_ok() {
            self.rundown_took();
        }
        self.after(&engine, r)
    }

    /// Moves the T-bar to `position` (0–1; 1 completes the transition); let go (`release`),
    /// the transition runs to its end from halfway on and goes back to 0 short of it
    /// (blocking).
    pub fn tbar(&self, position: f32, release: bool) -> Result<SwitcherStatus, ApiError> {
        let position = finite(position, "position")?.clamp(0.0, 1.0);
        let engine = self.engine()?;
        // Whether the last move reached the end and completed (taken whatever this one is).
        let done = engine.tbar_done.swap(false, Ordering::Relaxed);
        if release && position >= 1.0 && done && !under_way(&engine.sw.state()) {
            // A drag that reached the end already completed its transition: letting go there
            // must not run another one from the reset bar. (A release at the end from a bar
            // that didn't get there, as a control surface's single post, still takes.)
            return self.after(&engine, Ok(()));
        }
        let r = if !release || position >= 1.0 {
            engine.sw.tbar(position)
        } else if position >= 0.5 {
            engine.sw.tbar(position).and_then(|()| engine.sw.auto())
        } else {
            engine.sw.tbar(0.0)
        };
        if r.is_ok() && !release && position >= 1.0 {
            engine.tbar_done.store(true, Ordering::Relaxed);
        }
        if r.is_ok() && (position >= 1.0 || (release && position >= 0.5)) {
            self.rundown_took();
        }
        self.after(&engine, r)
    }

    /// Fades the program to black or back: `on` (absent: the other way from now; blocking).
    pub fn ftb(&self, on: Option<bool>) -> Result<SwitcherStatus, ApiError> {
        let engine = self.engine()?;
        let now = engine.sw.state()["ftb"]["on"].as_bool().unwrap_or(false);
        let r = if on.is_none_or(|on| on != now) {
            engine.sw.ftb()
        } else {
            Ok(())
        };
        self.after(&engine, r)
    }

    /// Sets the next transition (blocking): checked (`400` with the field), handed to the
    /// engine while it runs, and saved only once the engine took it (a refused setting is
    /// neither saved nor published).
    pub fn set_transition(
        &self,
        mut t: TranseptTransition,
    ) -> Result<TranseptTransition, ApiError> {
        let _c = lock(&self.config);
        let (mut doc, engine) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.engine.clone())
        };
        checked_transition(&doc, &mut t)?;
        let to_engine = |t: &TranseptTransition, engine: &Engine| -> Result<(), ApiError> {
            let pattern = t
                .pattern
                .as_ref()
                .and_then(|p| lock(&engine.extra).get(p).copied());
            if t.kind == TransitionKind::Luma && pattern.is_none() {
                return Err(not_on_engine("pattern input"));
            }
            let (kind, secs) = engine_transition(t, pattern);
            engine.sw.transition(kind, secs).map_err(refused)
        };
        if let Some(engine) = &engine {
            to_engine(&t, engine)?;
        }
        if doc.transition == t {
            return Ok(t);
        }
        let before = std::mem::replace(&mut doc.transition, t.clone());
        if let Err(e) = self.save(&doc) {
            // Not saved: the engine goes back to the stored transition.
            if let Some(engine) = &engine {
                let _ = to_engine(&before, engine);
            }
            return Err(e);
        }
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(t)
    }

    /// Sets the program format (`None`: the default; blocking): saved, and the engine
    /// restarted in it while it runs at another.
    pub fn set_format(
        self: &Arc<Self>,
        format: Option<TranseptFormat>,
        discovery: &Discovery,
    ) -> Result<TranseptStatus, ApiError> {
        let c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        doc.format = format;
        self.save(&doc)?;
        let want = format.unwrap_or(default_format(discovery.gpu.is_some()));
        let running = {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            inner.engine.as_ref().map(|e| e.format)
        };
        if running.is_some_and(|f| f != want) {
            let engine = self.take_engine();
            shut(engine);
            self.start_engine(&c, discovery);
        }
        self.publish();
        Ok(self.status())
    }

    /// Taps `feed`'s pictures in this process (for the UI's video): `f` gets every frame
    /// ([`Feed`] says which), on a thread of the engine's, and must return at once. `404` no
    /// such scene or camera, `409` Transept off or the engine refused. The tap ends with
    /// its engine (a restart, the setting turned off): see [`FrameTap::generation`].
    pub fn tap(
        &self,
        feed: Feed,
        f: impl Fn(&TappedFrame) + Send + Sync + 'static,
    ) -> Result<FrameTap, ApiError> {
        let (engine, input) = {
            let inner = lock(&self.inner);
            let engine = inner.engine.clone().ok_or_else(off)?;
            let input = match &feed {
                Feed::Program => None,
                Feed::Scene(id) => {
                    find_scene(&inner.doc, id)?;
                    let input = lock(&engine.scenes).get(id).copied();
                    Some(input.ok_or_else(|| not_on_engine("scene"))?)
                }
                Feed::Camera(id) => {
                    find(&inner.doc, id)?;
                    let input = lock(&engine.inputs).get(id).copied();
                    Some(input.ok_or_else(|| not_on_engine("camera"))?)
                }
                Feed::Input(id) => {
                    library::find_input(&inner.doc, id)?;
                    let input = lock(&engine.extra).get(id).copied();
                    Some(input.ok_or_else(|| not_on_engine("input"))?)
                }
                Feed::Vertical => None,
                Feed::VerticalScene(id) => {
                    find_scene(&inner.doc, id)?;
                    let input = lock(&engine.vscenes).get(id).copied();
                    Some(input.ok_or_else(|| not_on_engine("vertical scene"))?)
                }
            };
            (engine, input)
        };
        let tap = match (&feed, input) {
            (Feed::Vertical, _) => {
                let mix = lock(&engine.mix).map(|(m, _)| m);
                let mix = mix.ok_or_else(vertical::not_made)?;
                TapKind::Output(engine.sw.tap_mix(mix, f).map_err(refused)?)
            }
            (_, None) => TapKind::Output(engine.sw.program_output().tap(f)),
            (_, Some(i)) => TapKind::Input(engine.sw.tap_input(i, f).map_err(refused)?),
        };
        Ok(FrameTap {
            tap,
            generation: engine.generation,
            input,
        })
    }

    /// `tap` of `feed` gives no more pictures: another engine runs, or `feed` is another input
    /// of it by now (a camera changed, a screen's source moved). Not when `feed` is gone.
    pub fn is_stale(&self, tap: &FrameTap, feed: &Feed) -> bool {
        let Some(engine) = lock(&self.inner).engine.clone() else {
            return false;
        };
        let now = match feed {
            Feed::Camera(id) => lock(&engine.inputs).get(id).copied(),
            Feed::Input(id) => lock(&engine.extra).get(id).copied(),
            _ => tap.input,
        };
        tap.generation != engine.generation || (now.is_some() && now != tap.input)
    }

    /// The engine's multiview as a JPEG (960 × 540: preview and program across the top,
    /// every input and scene below); asking keeps it drawn for 5 s. `None` while the engine
    /// isn't running or until the first one is drawn.
    pub fn multiview_jpeg(&self) -> Option<Arc<Vec<u8>>> {
        let engine = lock(&self.inner).engine.clone()?;
        engine.sw.multiview_jpeg()
    }

    /// The running engine's number: it moves on at each start (`0`: none running). A tap
    /// made on an engine ends with it.
    pub fn generation(&self) -> u64 {
        lock(&self.inner)
            .engine
            .as_ref()
            .map_or(0, |e| e.generation)
    }

    /// The scene on preview as last read from the engine (`None`: none, or the engine isn't
    /// running), for the video's preview tap ([`crate::video`]).
    pub fn preview_scene(&self) -> Option<String> {
        let inner = lock(&self.inner);
        inner.engine.as_ref()?;
        if inner.starting {
            // Being put back on a starting engine: not "nothing on preview" meanwhile.
            return inner.doc.preview.clone();
        }
        inner.buses.preview.clone()
    }

    /// The running engine (`409` Transept off).
    fn engine(&self) -> Result<Arc<Engine>, ApiError> {
        lock(&self.inner).engine.clone().ok_or_else(off)
    }

    /// The running engine and a scene's input: `404` no such scene, `409` Transept off or
    /// the scene not on the engine.
    fn scene_input(&self, scene: &str) -> Result<(Arc<Engine>, u32), ApiError> {
        let inner = lock(&self.inner);
        find_scene(&inner.doc, scene)?;
        let engine = inner.engine.clone().ok_or_else(off)?;
        let input = lock(&engine.scenes).get(scene).copied();
        let input = input.ok_or_else(|| not_on_engine("scene"))?;
        Ok((engine, input))
    }

    /// After a switcher command: the engine's state read and taken (so the answer has the
    /// command's effect), then the switcher, or the engine's refusal (`409`).
    fn after(
        &self,
        engine: &Arc<Engine>,
        r: Result<(), String>,
    ) -> Result<SwitcherStatus, ApiError> {
        let read_at = Instant::now();
        let state = engine.sw.state();
        self.take_state(&Arc::downgrade(engine), &state, read_at);
        self.publish();
        r.map_err(refused)?;
        self.status().switcher.ok_or_else(off)
    }

    /// Keeps the scenes on program and preview when they changed (from the watcher; skipped
    /// while a change holds the config lock, and tried again at the next read).
    fn keep_buses(&self) {
        let _c = match self.config.try_lock() {
            Ok(c) => c,
            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        self.keep_buses_held();
    }

    /// Takes the running engine out to stop it (the config lock held): its buses read from
    /// its state and kept first, so the next start puts back what was on them even when the
    /// watcher hadn't kept them yet (a switch just before a restart or a format change).
    fn take_engine(&self) -> Option<Arc<Engine>> {
        let engine = lock(&self.inner).engine.clone()?;
        let read_at = Instant::now();
        let state = engine.sw.state();
        self.take_state(&Arc::downgrade(&engine), &state, read_at);
        self.keep_buses_held();
        let engine = lock(&self.inner).engine.take();
        if !self.stopping() {
            // (Nobody presses what does nothing until the next one runs.)
            self.publish();
        }
        engine
    }

    /// Keeps the scenes on program and preview when they changed (the config lock held).
    fn keep_buses_held(&self) {
        let (doc, kept) = {
            let inner = lock(&self.inner);
            if inner.engine.is_none() {
                return;
            }
            let b = &inner.buses;
            let program = b.program.clone().or_else(|| inner.doc.program.clone());
            let preview = b.preview.clone().or_else(|| inner.doc.preview.clone());
            let v = &inner.vbuses;
            let kv = &inner.doc.vertical;
            let vprogram = v.program.clone().or_else(|| kv.program.clone());
            let vpreview = v.preview.clone().or_else(|| kv.preview.clone());
            if program == inner.doc.program
                && preview == inner.doc.preview
                && vprogram == kv.program
                && vpreview == kv.preview
            {
                return;
            }
            let mut doc = inner.doc.clone();
            doc.program = program;
            doc.preview = preview;
            doc.vertical.program = vprogram;
            doc.vertical.preview = vpreview;
            (doc, inner.kept.clone())
        };
        // Another file there (a settings restore just wrote it): never over it.
        if std::fs::read(self.root.join(SETTINGS_FILE)).ok() != kept {
            return;
        }
        match self.save(&doc) {
            Ok(()) => lock(&self.inner).doc = doc,
            Err(e) => tracing::warn!("Transept: keeping the buses: {}", e.message),
        }
    }

    /// Sends one move to a camera's input and records what happened: the camera then, and
    /// the number of the recall it was (0: not a recall).
    fn send(&self, id: &str, mv: ptz::Move) -> Result<(TranseptCameraEntry, u64), ApiError> {
        let (engine, input, name) = {
            let inner = lock(&self.inner);
            let c = find(&inner.doc, id)?;
            let Some(engine) = inner.engine.clone() else {
                return Err(off());
            };
            if c.control == CameraControl::None {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{} has no control set: it isn't moved from here", c.name),
                ));
            }
            if let Some(e) = inner.live.get(id).and_then(|l| l.setup_error.clone()) {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{} can't be moved: {e}", c.name),
                ));
            }
            let input = lock(&engine.inputs).get(id).copied();
            let Some(input) = input else {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{} isn't set up in the engine", c.name),
                ));
            };
            (engine, input, c.name.clone())
        };
        let sent_at = Instant::now();
        let r = engine.sw.ptz(input, mv);
        let (recall_no, entry) = self.record_move(id, &engine, input, &r, mv, sent_at);
        drop(engine);
        self.publish();
        match r {
            Ok(()) => entry.map(|e| (e, recall_no)),
            Err(e) => Err(ApiError::new(
                ErrorCode::Unavailable,
                format!("{name} can't be reached: {e}"),
            )),
        }
    }

    /// Records what a move sent to `engine`'s `input` did, only while the camera is still the
    /// one moved: there, on the same engine (`Arc::ptr_eq`) and input. An edit, removal or
    /// restart since the move makes its result stale: dropped. The recall's number (0: not a
    /// recall, or dropped; numbers are never reused, so a re-attach can't make an old timer's
    /// match) and the camera as it is now.
    fn record_move(
        &self,
        id: &str,
        engine: &Arc<Engine>,
        input: u32,
        r: &Result<(), String>,
        mv: ptz::Move,
        sent_at: Instant,
    ) -> (u64, Result<TranseptCameraEntry, ApiError>) {
        let mut inner = lock(&self.inner);
        let current = find(&inner.doc, id).is_ok()
            && inner
                .engine
                .as_ref()
                .is_some_and(|e| Arc::ptr_eq(e, engine))
            && lock(&engine.inputs).get(id) == Some(&input);
        let mut recall_no = 0;
        if let Some(l) = inner.live.get_mut(id).filter(|_| current) {
            if r.is_ok() && matches!(mv, ptz::Move::Recall { .. }) {
                recall_no = self.recalls.fetch_add(1, Ordering::Relaxed) + 1;
            }
            record(l, r, mv, recall_no, sent_at);
        }
        let entry = find(&inner.doc, id).map(|c| entry_of(&inner, c));
        (recall_no, entry)
    }

    /// Starts the engine with every kept camera and its watcher; a failure is the status's
    /// problem (called with the config lock held: `c`). Nothing once the server stopped.
    fn start_engine(self: &Arc<Self>, c: &Config, discovery: &Discovery) {
        if c.stopped {
            return;
        }
        let _ = self.weak.set(Arc::downgrade(self));
        let gpu = discovery.gpu.clone();
        let format = {
            let mut inner = lock(&self.inner);
            inner.gpu = gpu.is_some();
            format_of(&inner)
        };
        let (w, h) = format.resolution.size();
        // Read before the engine runs: a hold let go meanwhile is looked at once it does.
        let multiview_on = *lock(&self.media.multiview) > 0;
        let cfg = SwitcherConfig {
            name: PROGRAM_NAME.into(),
            width: w,
            height: h,
            fps: format.fps.fraction(),
            // The preview bus as an IDN source (`HOST (Transept Preview)`) for the app's
            // IDN media ([`media`]); the multiview only while an app holds it.
            preview_output: true,
            multiview_output: multiview_on,
            mdns: Some(discovery.mdns),
            discovery_server: discovery.server.clone(),
            gpu: gpu.is_some(),
            gpu_device: gpu,
            node: discovery.node.clone(),
            secure: secure_of(
                discovery.node.as_ref(),
                discovery.node_awaited,
                SecureConfig::refusing,
            ),
            // Announced once there is a scene to put on it (`publish_program_now`).
            publish_program: false,
            ..Default::default()
        };
        match Switcher::start(cfg) {
            Ok(sw) => {
                let limiter = lock(&self.inner).doc.stream_mix.output_limiter;
                if let Err(e) = sound::limit_outputs(&sw, &limiter) {
                    tracing::warn!("Transept: the output limiter couldn't be set: {e}");
                }
                let waits = sw.waits_for_node();
                if waits {
                    tracing::warn!(
                        "Transept: this machine's IDN Node isn't there yet: the switcher's outputs take no receiver until it is"
                    );
                }
                let engine = Arc::new(Engine {
                    sw,
                    waits_for_node: AtomicBool::new(waits),
                    generation: self.generations.fetch_add(1, Ordering::Relaxed) + 1,
                    format,
                    inputs: Mutex::new(HashMap::new()),
                    scenes: Mutex::new(HashMap::new()),
                    extra: Mutex::new(HashMap::new()),
                    feeds: Mutex::new(HashMap::new()),
                    mix: Mutex::new(None),
                    mix_follows: AtomicBool::new(false),
                    vscenes: Mutex::new(HashMap::new()),
                    publish_asked: AtomicBool::new(false),
                    tbar_done: AtomicBool::new(false),
                    watch_stop: AtomicBool::new(false),
                    seen: Mutex::new(Instant::now()),
                    watcher: Mutex::new(None),
                });
                let doc = {
                    let mut inner = lock(&self.inner);
                    inner.problem = None;
                    inner.live.clear();
                    inner.program_published = false;
                    inner.buses = Buses::default();
                    inner.vbuses = Buses::default();
                    inner.tally = protocol::TranseptTally::default();
                    inner.compositor = None;
                    inner.multiview = Vec::new();
                    captions::engine_started(&mut inner);
                    inner.starting = true;
                    inner.engine = Some(engine.clone());
                    inner.doc.clone()
                };
                if multiview_on {
                    self.multiview_check(&engine);
                }
                let cameras = &doc.cameras;
                for c in cameras {
                    self.attach(&engine, c);
                }
                // Captions (their layer before the scenes' layers are sent), then the
                // library's inputs, the scenes, the global layers and the transition.
                self.attach_captions(&engine);
                self.attach_library(&engine, &doc);
                // The scenes last on the buses back on them, and the transition.
                let scenes = lock(&engine.scenes).clone();
                if let Some(&p) = doc.program.as_ref().and_then(|id| scenes.get(id))
                    && let Err(e) = engine.sw.program(p)
                {
                    tracing::warn!("Transept: the last program back on: {e}");
                }
                if let Some(&p) = doc.preview.as_ref().and_then(|id| scenes.get(id))
                    && let Err(e) = engine.sw.preview(p)
                {
                    tracing::warn!("Transept: the last preview back on: {e}");
                }
                // The buses as they now are (the video's preview follows them from here on).
                self.take_state(&Arc::downgrade(&engine), &engine.sw.state(), Instant::now());
                lock(&self.inner).starting = false;
                publish_program(&engine, !scenes.is_empty());
                // The vertical version, when it is on.
                self.start_vertical(&engine, &doc);
                let (me, weak) = (Arc::downgrade(self), Arc::downgrade(&engine));
                match std::thread::Builder::new()
                    .name("transept-watch".into())
                    .spawn(move || watch(&me, &weak))
                {
                    Ok(h) => *lock(&engine.watcher) = Some(h),
                    Err(e) => tracing::warn!("Transept: no watcher for the cameras' replies: {e}"),
                }
                self.refresh_multiview();
                tracing::info!(
                    cameras = cameras.len(),
                    inputs = doc.inputs.len(),
                    scenes = doc.scenes.len(),
                    width = w,
                    height = h,
                    gpu = lock(&self.inner).gpu,
                    "Transept: the switcher engine runs"
                );
            }
            Err(e) => {
                tracing::warn!("Transept: the switcher engine didn't start: {e}");
                let mut inner = lock(&self.inner);
                inner.engine = None;
                inner.problem = Some(format!("the switcher engine didn't start: {e}"));
            }
        }
    }

    /// Sets a camera up in the running engine, if there is one.
    fn attach_now(&self, c: &TranseptCamera) {
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.attach(&engine, c);
        }
    }

    /// Has the running engine keep `c`'s picture connected or not, as it says; `false`: there is
    /// no engine or it doesn't have the camera.
    fn keep_now(&self, c: &TranseptCamera) -> bool {
        let Some(engine) = lock(&self.inner).engine.clone() else {
            return false;
        };
        let input = lock(&engine.inputs).get(&c.id).copied();
        input.is_some_and(|n| {
            let on = c.keep_connected && c.source.is_some();
            let done = engine.sw.keep_active(n, on);
            if let Err(e) = &done {
                tracing::warn!(camera = %c.name, "Transept: keeping it connected ({on}): {e}");
            }
            done.is_ok()
        })
    }

    /// Takes a camera out of the running engine, if there is one.
    fn detach_now(&self, id: &str) {
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            let input = lock(&engine.inputs).remove(id);
            if let Some(input) = input
                && let Err(e) = engine.sw.remove_input(input)
            {
                tracing::warn!("Transept: removing input {input}: {e}");
            }
        }
        lock(&self.inner).live.remove(id);
    }

    /// Adds a scene to the running engine, if there is one.
    fn attach_scene_now(&self, s: &TranseptScene) {
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            let known = lock(&engine.scenes).get(&s.id).copied();
            match known {
                // Kept (on air too): its name and layers set again.
                Some(input) => {
                    if let Err(e) = engine.sw.rename_input(input, &s.name) {
                        tracing::warn!(scene = %s.name, "Transept: renaming the scene: {e}");
                    }
                    if let Err(e) = engine.sw.scene_items(input, self.items_for(&engine, s)) {
                        tracing::warn!(scene = %s.name, "Transept: the scene's layers: {e}");
                    }
                }
                None => self.attach_scene(&engine, s),
            }
            self.sync_vertical(&engine);
        }
    }

    /// Turns scenes black in the running engine (before an input they show goes).
    fn blank_scenes_now(&self, scenes: &[&TranseptScene]) {
        let engine = lock(&self.inner).engine.clone();
        let Some(engine) = engine else { return };
        for s in scenes {
            let input = lock(&engine.scenes).get(&s.id).copied();
            if let Some(input) = input {
                let black = s
                    .layers
                    .iter()
                    .map(|_| full_frame(ItemSource::Colour(Ycc::BLACK)))
                    .collect();
                if let Err(e) = engine.sw.scene_items(input, black) {
                    tracing::warn!(scene = %s.name, "Transept: the scene's layers: {e}");
                }
            }
        }
        vertical::blank(&engine, scenes);
    }

    /// Takes a scene out of the running engine, if there is one.
    fn detach_scene_now(&self, id: &str) {
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            let input = lock(&engine.scenes).remove(id);
            if let Some(input) = input
                && let Err(e) = engine.sw.remove_input(input)
            {
                tracing::warn!("Transept: removing scene input {input}: {e}");
            }
            self.sync_vertical(&engine);
        }
    }

    /// Announces the running engine's program while it has a scene, and takes it out of the
    /// source lists while it has none.
    fn publish_program_now(&self) {
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            let any = !lock(&engine.scenes).is_empty();
            publish_program(&engine, any);
        }
    }

    /// Adds a scene to the engine (an empty scene input, then its layers); what went wrong
    /// is logged (the scene then isn't on the engine: putting it on a bus says so).
    fn attach_scene(&self, engine: &Engine, s: &TranseptScene) {
        match engine.sw.add_input(&s.name, Source::Scene) {
            Ok(input) => {
                lock(&engine.scenes).insert(s.id.clone(), input);
                if let Err(e) = engine.sw.scene_items(input, self.items_for(engine, s)) {
                    tracing::warn!(scene = %s.name, "Transept: the scene's layers: {e}");
                }
            }
            Err(e) => {
                tracing::warn!(scene = %s.name, "Transept: the engine didn't take the scene: {e}")
            }
        }
    }

    /// Adds a camera's input to the engine and sets its control; what went wrong is the
    /// camera's setup error.
    fn attach(&self, engine: &Engine, c: &TranseptCamera) {
        let source = match &c.source {
            Some(s) => Source::Network(s.clone()),
            None => Source::Colour(Ycc::BLACK),
        };
        let mut setup_error = None;
        match engine.sw.add_input(&c.name, source) {
            Ok(input) => {
                lock(&engine.inputs).insert(c.id.clone(), input);
                if c.keep_connected
                    && c.source.is_some()
                    && let Err(e) = engine.sw.keep_active(input, true)
                {
                    tracing::warn!(camera = %c.name, "Transept: keeping it connected: {e}");
                }
                let control = match &c.control {
                    CameraControl::None => None,
                    CameraControl::Network if c.source.is_none() => {
                        setup_error =
                            Some("network control needs the camera's network source".to_string());
                        None
                    }
                    CameraControl::Network => Some(ptz::Control::Network),
                    CameraControl::Visca {
                        transport,
                        address,
                        port,
                        reply_timeout_ms,
                    } => Some(ptz::Control::Visca {
                        how: match transport {
                            ViscaTransport::Ip => ptz::Visca::Ip,
                            ViscaTransport::Tcp => ptz::Visca::Tcp,
                            ViscaTransport::Udp => ptz::Visca::Udp,
                        },
                        address: host_port(address, port.unwrap_or(transport.default_port())),
                        reply_timeout_ms: reply_timeout_ms.unwrap_or(TRANSEPT_REPLY_TIMEOUT_MS),
                    }),
                };
                if let Some(control) = control
                    && let Err(e) = engine.sw.set_camera(input, Some(control))
                {
                    setup_error = Some(e);
                }
            }
            Err(e) => setup_error = Some(format!("the engine didn't take it: {e}")),
        }
        if let Some(e) = &setup_error {
            tracing::warn!(camera = %c.name, "Transept: {e}");
        }
        lock(&self.inner).live.insert(
            c.id.clone(),
            Live {
                setup_error,
                ..Live::default()
            },
        );
    }

    /// Saves a change of `doc` (the library's view, [`documents`]): the scenes made here and
    /// the titles it changed written into the collection first (`503` and nothing kept when
    /// the Codex can't take them), then the settings file.
    fn save(&self, doc: &Doc) -> Result<(), ApiError> {
        let (old, known) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.known.clone())
        };
        if let Some(mut known) = known {
            let changes = documents::changes(&old, doc, &known);
            if !changes.is_empty() {
                let host = self.host.get().ok_or_else(|| {
                    ApiError::new(ErrorCode::Unavailable, "the server isn't started yet")
                })?;
                host.write_documents(changes.clone())?;
                documents::apply(&mut known, &changes);
                lock(&self.inner).known = Some(known.clone());
            }
            return self.write_file(&documents::machine_part(doc, &known));
        }
        self.write_file(doc)
    }

    /// Saves the box's show-time state (a layer shown or hidden, a title's live text): the
    /// settings file only, never a Codex write.
    fn save_live(&self, doc: &Doc) -> Result<(), ApiError> {
        self.save_file(doc)
    }

    /// Writes the settings file: the box's part of `doc` ([`documents::machine_part`]), or
    /// all of it while the library works from the file alone.
    fn save_file(&self, doc: &Doc) -> Result<(), ApiError> {
        let known = lock(&self.inner).known.clone();
        match known {
            Some(k) => self.write_file(&documents::machine_part(doc, &k)),
            None => self.write_file(doc),
        }
    }

    fn write_file(&self, doc: &Doc) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(doc)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        vesper_core::fs::write_atomic(&self.root.join(SETTINGS_FILE), &bytes).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("saving the Transept settings: {e}"),
            )
        })?;
        lock(&self.inner).kept = Some(bytes);
        Ok(())
    }

    /// Takes what the engine's state says of the cameras' replies (`inputs[].camera`'s
    /// `reply` and `answering`), whether its program is announced (`published`), the buses
    /// (`program`, `preview`: scene inputs), the transition (`transition.running`,
    /// `position`), fade to black (`ftb.on`, `level`) and the `compositor`; `true` when the
    /// status changed. `read_at`: when the state was read (a reply's `ms` is its
    /// age then). Nothing is taken from an engine no longer the running one.
    fn take_state(&self, engine: &Weak<Engine>, state: &Value, read_at: Instant) -> bool {
        let cameras: HashMap<u64, &Value> = state["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| Some((i["id"].as_u64()?, &i["camera"])))
            .collect();
        let mut inner = lock(&self.inner);
        let Some(running) = inner.engine.clone() else {
            return false;
        };
        if !std::ptr::eq(Arc::as_ptr(&running), engine.as_ptr()) {
            return false;
        }
        let before = status_of(&inner);
        inner.program_published = state["published"].as_bool().unwrap_or(false);
        let scenes = lock(&running.scenes).clone();
        let scene_of = |v: &Value| {
            let n = v.as_u64()?;
            scenes
                .iter()
                .find(|(_, i)| u64::from(**i) == n)
                .map(|(id, _)| id.clone())
        };
        let t = &state["transition"];
        let unit = |v: &Value| v.as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        let program_before = inner.buses.program.clone();
        inner.buses = Buses {
            program: scene_of(&state["program"]),
            preview: scene_of(&state["preview"]),
            running: t["running"].as_bool().unwrap_or(false),
            position: unit(&t["position"]),
            ftb: state["ftb"]["on"].as_bool().unwrap_or(false),
            ftb_level: unit(&state["ftb"]["level"]),
        };
        if inner.buses.program != program_before {
            rundowns::program_changed(&mut inner);
        }
        inner.vbuses = vertical::buses_of(&running, state);
        let (cams, extra) = (lock(&running.inputs).clone(), lock(&running.extra).clone());
        inner.tally = tally_of(state, [&cams, &extra, &scenes]);
        inner.compositor = state["compositor"].as_str().map(str::to_string);
        let inputs = lock(&running.inputs).clone();
        for (id, input) in inputs {
            let (Some(cam), Some(l)) = (cameras.get(&u64::from(input)), inner.live.get_mut(&id))
            else {
                continue;
            };
            l.answering = cam["answering"].as_bool();
            let reply = &cam["reply"];
            let state = match reply["state"].as_str() {
                Some("ack") => Some(CameraReplyState::Ack),
                Some("done") => Some(CameraReplyState::Done),
                Some("error") => Some(CameraReplyState::Error),
                _ => None,
            };
            let code = match &reply["error"] {
                Value::Number(n) => n.as_u64().and_then(|n| u8::try_from(n).ok()),
                Value::String(s) => u8::from_str_radix(s.trim_start_matches("0x"), 16).ok(),
                _ => None,
            };
            l.reply = state.map(|s| (s, code.filter(|_| s == CameraReplyState::Error)));
            // A recalled preset reached: a `done` that came after the recall went out.
            if state == Some(CameraReplyState::Done)
                && l.moving_to.is_some()
                && let Some(at) = l.recall_at
                && let Some(age) = reply["ms"].as_u64()
                && read_at
                    .checked_sub(Duration::from_millis(age))
                    .is_some_and(|came| came >= at)
            {
                l.moving_to = None;
                l.recall_at = None;
            }
        }
        status_of(&inner) != before
    }

    /// Sends `transeptChanged` when the status differs from the last one sent.
    fn publish(&self) {
        let now = {
            let mut inner = lock(&self.inner);
            let now = status_of(&inner);
            if inner.sent.as_ref() == Some(&now) {
                return;
            }
            inner.sent = Some(now.clone());
            now
        };
        let _ = self
            .events
            .send(Arc::new(ServerMessage::TranseptChanged { transept: now }));
    }
}

/// What a move did to what Vesper saw of its camera.
fn record(l: &mut Live, r: &Result<(), String>, mv: ptz::Move, recall_no: u64, sent_at: Instant) {
    match r {
        Ok(()) => {
            l.sent = Some(true);
            l.last_error = None;
        }
        Err(e) => {
            l.sent = Some(false);
            l.last_error = Some(e.clone());
            return;
        }
    }
    match mv {
        ptz::Move::Recall { preset, .. } => {
            l.moving_to = Some(preset);
            l.recall_no = recall_no;
            l.recall_at = Some(sent_at);
            l.last_preset = Some(preset);
        }
        ptz::Move::Store { preset } => {
            l.moving_to = None;
            l.last_preset = Some(preset);
        }
        ptz::Move::AutoFocus | ptz::Move::Focus(_) => {}
        ptz::Move::Stop => l.moving_to = None,
        _ => {
            l.moving_to = None;
            l.last_preset = None;
        }
    }
}

/// The watcher of an engine (a thread of its own, ended by [`shut`]): it waits for the
/// engine's state to change (at most [`WATCH_EVERY`]), reads it (at most every
/// [`READ_GAP`]), takes it and keeps the buses.
fn watch(me: &Weak<Transept>, engine: &Weak<Engine>) {
    let mut after = 0;
    loop {
        let Some(e) = engine.upgrade() else { return };
        if e.watch_stop.load(Ordering::Relaxed) {
            return;
        }
        *lock(&e.seen) = Instant::now();
        after = e.sw.wait_change(after, WATCH_EVERY);
        if e.watch_stop.load(Ordering::Relaxed) {
            return;
        }
        let read_at = Instant::now();
        let state = e.sw.state();
        drop(e);
        let Some(me) = me.upgrade() else { return };
        if me.take_state(engine, &state, read_at) {
            me.publish();
        }
        me.keep_buses();
        drop(me);
        std::thread::sleep(READ_GAP);
    }
}

/// Reads [`SETTINGS_FILE`] (`path`): the document (off, no cameras, when missing or
/// unreadable), the bytes read, and whether scenes were made for cameras without them (to be
/// kept, so their IDs stay).
fn read_doc(path: &Path) -> (Doc, Option<Vec<u8>>, bool) {
    let bytes = std::fs::read(path).ok();
    let mut doc = match &bytes {
        Some(b) => serde_json::from_slice::<Doc>(b).unwrap_or_else(|e| {
            tracing::warn!("{} is not readable, ignored: {e}", path.display());
            Doc::default()
        }),
        None => Doc::default(),
    };
    for c in &mut doc.cameras {
        c.presets = full_presets(&c.presets);
    }
    let numbered = library::number_layers(&mut doc);
    let synced = sync_scenes(&mut doc) || numbered;
    (doc, bytes, synced)
}

fn status_of(inner: &Inner) -> TranseptStatus {
    // (One that starts can't be operated yet: a scene that isn't on it goes on no bus.)
    let ready = inner.engine.is_some() && !inner.starting;
    TranseptStatus {
        enabled: inner.doc.enabled,
        running: ready,
        problem: inner.problem.clone(),
        waiting_for_node: inner
            .engine
            .as_ref()
            .is_some_and(|e| e.waits_for_node.load(Ordering::Relaxed)),
        program_name: inner.engine.as_ref().map(|_| PROGRAM_NAME.to_string()),
        program_published: inner.engine.is_some() && inner.program_published,
        cameras: inner
            .doc
            .cameras
            .iter()
            .map(|c| entry_of(inner, c))
            .collect(),
        scenes: inner
            .doc
            .scenes
            .iter()
            .map(|s| TranseptScene {
                problem: library::scene_problem(
                    &inner.doc,
                    s,
                    inner
                        .known
                        .as_ref()
                        .and_then(|k| k.scenes.iter().find(|d| d.id == s.id))
                        .map(|d| &d.names),
                ),
                ..s.clone()
            })
            .collect(),
        inputs: inner
            .doc
            .inputs
            .iter()
            .map(|i| library::input_entry(inner, i))
            .collect(),
        global_layers: inner.doc.global_layers.clone(),
        multiview: if inner.engine.is_some() {
            inner.multiview.clone()
        } else {
            Vec::new()
        },
        multiview_layout: inner.doc.multiview_layout,
        switcher: ready.then(|| {
            let b = &inner.buses;
            SwitcherStatus {
                program: b.program.clone(),
                preview: b.preview.clone(),
                transition: inner.doc.transition.clone(),
                in_transition: b.running || (b.position > 0.001 && b.position < 0.999),
                position: b.position,
                ftb: b.ftb,
                ftb_level: b.ftb_level,
                tally: inner.tally.clone(),
            }
        }),
        rundowns: inner.doc.rundowns.clone(),
        rundown: rundowns::state_of(inner),
        captions: captions::status_of_captions(inner),
        format: format_of(inner),
        running_format: inner.engine.as_ref().map(|e| e.format),
        compositor: inner.engine.as_ref().and(inner.compositor.clone()),
        vertical: vertical::status_of(inner),
        stream_mix: sound::mix_status(inner),
    }
}

/// Tally from the engine's state (`inputs[]`'s `program` and `preview`: shown there, itself
/// or in a scene): the Vesper IDs of the cameras, inputs and scenes (`maps`: Vesper ID → engine
/// input), each list sorted so an unchanged tally compares equal.
fn tally_of(state: &Value, maps: [&HashMap<String, u32>; 3]) -> protocol::TranseptTally {
    let flags: HashMap<u64, (bool, bool)> = state["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some((
                i["id"].as_u64()?,
                (
                    i["program"].as_bool().unwrap_or(false),
                    i["preview"].as_bool().unwrap_or(false),
                ),
            ))
        })
        .collect();
    let mut t = protocol::TranseptTally::default();
    for (id, input) in maps.into_iter().flatten() {
        let Some(&(program, preview)) = flags.get(&u64::from(*input)) else {
            continue;
        };
        if program {
            t.program.push(id.clone());
        }
        if preview {
            t.preview.push(id.clone());
        }
    }
    t.program.sort();
    t.preview.sort();
    t
}

/// The default program format: [`GPU_FORMAT`] with a GPU device, else [`CPU_FORMAT`].
fn default_format(gpu: bool) -> TranseptFormat {
    if gpu { GPU_FORMAT } else { CPU_FORMAT }
}

/// The program format set (the default for the last engine's GPU when none is).
fn format_of(inner: &Inner) -> TranseptFormat {
    inner.doc.format.unwrap_or(default_format(inner.gpu))
}

/// Checks a transition from a request (`400` with the field): its length, a wipe's soft edge,
/// a luma wipe's pattern (an input of `doc`); a pattern and `invert` dropped from the others.
fn checked_transition(doc: &Doc, t: &mut TranseptTransition) -> Result<(), ApiError> {
    let (lo, hi) = TRANSEPT_TRANSITION_RANGE_MS;
    if !(lo..=hi).contains(&t.duration_ms) {
        return Err(ApiError::invalid(
            "durationMs",
            format!("a transition takes {lo}–{hi} ms"),
        ));
    }
    let luma = t.kind == TransitionKind::Luma;
    let soft_max = if luma { 1.0 } else { TRANSEPT_WIPE_SOFT_MAX };
    if let Some(soft) = t.soft
        && !(soft.is_finite() && (0.0..=soft_max).contains(&soft))
    {
        return Err(ApiError::invalid(
            "soft",
            if luma {
                "a luma wipe's soft edge is 0–1".to_string()
            } else {
                format!("a wipe's soft edge is 0–{TRANSEPT_WIPE_SOFT_MAX} of the frame")
            },
        ));
    }
    if luma {
        let ok = t
            .pattern
            .as_deref()
            .is_some_and(|p| library::find_input(doc, p).is_ok());
        if !ok {
            return Err(ApiError::invalid(
                "pattern",
                "a luma wipe needs its pattern: an input's ID (a greyscale still)",
            ));
        }
    } else {
        t.pattern = None;
        t.invert = false;
    }
    Ok(())
}

/// The engine's transition for ours: its kind and seconds (a luma wipe with `pattern`, its
/// pattern's input; without one, a mix).
fn engine_transition(t: &TranseptTransition, pattern: Option<u32>) -> (Kind, f32) {
    let soft = t.soft.unwrap_or(0.0);
    let kind = match t.kind {
        TransitionKind::Cut => Kind::Cut,
        TransitionKind::Mix => Kind::Mix,
        TransitionKind::Fade => Kind::Fade,
        TransitionKind::WipeLeft => Kind::Wipe(Direction::Left, soft),
        TransitionKind::WipeRight => Kind::Wipe(Direction::Right, soft),
        TransitionKind::WipeUp => Kind::Wipe(Direction::Up, soft),
        TransitionKind::WipeDown => Kind::Wipe(Direction::Down, soft),
        TransitionKind::WipeCircle => Kind::Wipe(Direction::Circle, soft),
        TransitionKind::Luma => match pattern {
            Some(pattern) => Kind::Luma {
                pattern,
                soft,
                invert: t.invert,
            },
            None => Kind::Mix,
        },
    };
    (kind, t.duration_ms as f32 / 1000.0)
}

/// Announces `engine`'s program or takes it out of the source lists, when that changes.
fn publish_program(engine: &Engine, on: bool) {
    if engine.publish_asked.swap(on, Ordering::Relaxed) != on
        && let Err(e) = engine.sw.publish_program(on)
    {
        tracing::warn!("Transept: announcing the program ({on}): {e}");
    }
}

/// Gives every camera its scene (named as the camera) and drops the scenes of cameras gone
/// (and the buses kept for them); `true` when anything changed.
fn sync_scenes(doc: &mut Doc) -> bool {
    let before = (doc.scenes.clone(), doc.program.clone(), doc.preview.clone());
    let cameras: Vec<(String, String)> = doc
        .cameras
        .iter()
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect();
    doc.scenes.retain(|s| {
        s.camera
            .as_ref()
            .is_none_or(|c| cameras.iter().any(|(id, _)| id == c))
    });
    for (id, name) in &cameras {
        match doc
            .scenes
            .iter_mut()
            .find(|s| s.camera.as_deref() == Some(id))
        {
            Some(s) => s.name = name.clone(),
            None => doc.scenes.push(TranseptScene {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                camera: Some(id.clone()),
                layers: vec![SceneLayer::full(
                    1,
                    LayerSource::Camera { camera: id.clone() },
                )],
                vertical: None,
                problem: None,
            }),
        }
    }
    let scenes = &doc.scenes;
    // (A settings file lists the collection's scenes in `scene_order` only: those are kept on
    // the buses until the documents are taken, [`documents`].)
    let order = &doc.scene_order;
    for bus in [&mut doc.program, &mut doc.preview] {
        if bus
            .as_ref()
            .is_some_and(|b| !scenes.iter().any(|s| &s.id == b) && !order.contains(b))
        {
            *bus = None;
        }
    }
    before != (doc.scenes.clone(), doc.program.clone(), doc.preview.clone())
}

/// A scene has a layer of camera `id`.
fn shows_camera(s: &TranseptScene, id: &str) -> bool {
    s.layers
        .iter()
        .any(|l| matches!(&l.source, LayerSource::Camera { camera } if camera == id))
}

/// A layer filling the frame, its source whole.
fn full_frame(source: ItemSource) -> scene::Item {
    scene::Item {
        source,
        rect: (0.0, 0.0, 1.0, 1.0),
        crop: (0.0, 0.0, 1.0, 1.0),
        rotation: 0.0,
        opacity: 1.0,
        visible: true,
        ..scene::Item::default()
    }
}

fn find_scene<'a>(doc: &'a Doc, id: &str) -> Result<&'a TranseptScene, ApiError> {
    doc.scenes
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no scene {id}")))
}

fn not_on_engine(what: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        format!("the {what} isn't set up in the switcher engine"),
    )
}

fn refused(e: String) -> ApiError {
    ApiError::new(ErrorCode::Conflict, format!("the switcher refused: {e}"))
}

fn entry_of(inner: &Inner, c: &TranseptCamera) -> TranseptCameraEntry {
    let live = inner.live.get(&c.id).cloned().unwrap_or_default();
    let state = if inner.engine.is_none() {
        CameraState::Off
    } else if c.control == CameraControl::None {
        CameraState::NoControl
    } else if live.setup_error.is_some() {
        CameraState::Error
    } else {
        match (live.sent, live.answering) {
            (None, _) => CameraState::Idle,
            (Some(false), _) | (Some(true), Some(false)) => CameraState::Unreachable,
            (Some(true), _) => CameraState::Online,
        }
    };
    let silent = (live.sent == Some(true) && live.answering == Some(false)).then(|| {
        let ms = match &c.control {
            CameraControl::Visca {
                reply_timeout_ms, ..
            } => reply_timeout_ms.unwrap_or(TRANSEPT_REPLY_TIMEOUT_MS),
            _ => TRANSEPT_REPLY_TIMEOUT_MS,
        };
        format!("the camera didn't answer within {ms} ms")
    });
    let refused = match live.reply {
        Some((CameraReplyState::Error, code)) => Some(match code {
            Some(code) => format!("the camera refused the command (VISCA error {code:02X})"),
            None => "the camera refused the command".to_string(),
        }),
        _ => None,
    };
    TranseptCameraEntry {
        camera: c.clone(),
        status: CameraStatus {
            state,
            last_error: live.setup_error.or(live.last_error).or(silent).or(refused),
            reply: live.reply.map(|(s, _)| s),
            reply_error: live.reply.and_then(|(_, code)| code),
            moving_to: live.moving_to,
            last_preset: live.last_preset,
        },
    }
}

fn off() -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        "Transept is off on this server: turn it on first",
    )
}

fn find<'a>(doc: &'a Doc, id: &str) -> Result<&'a TranseptCamera, ApiError> {
    doc.cameras
        .iter()
        .find(|c| c.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no camera {id}")))
}

fn index(doc: &Doc, id: &str) -> Result<usize, ApiError> {
    doc.cameras
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no camera {id}")))
}

fn check_preset(number: u8) -> Result<(), ApiError> {
    if (1..=TRANSEPT_PRESETS).contains(&number) {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "preset",
            format!("presets are numbered 1–{TRANSEPT_PRESETS}"),
        ))
    }
}

/// Whether the engine's state shows a transition under way: running, or the T-bar part way.
fn under_way(state: &Value) -> bool {
    let t = &state["transition"];
    let position = t["position"].as_f64().unwrap_or(0.0);
    t["running"].as_bool().unwrap_or(false) || (position > 0.0 && position < 1.0)
}

fn finite(v: f32, field: &str) -> Result<f32, ApiError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(ApiError::invalid(
            field,
            format!("{field} must be a number"),
        ))
    }
}

/// A preset's name, trimmed: at most 32 characters, without control characters (`400` with
/// `field`).
fn preset_name(name: &str, field: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.chars().count() > 32 || name.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            field,
            "a preset's name is at most 32 characters, without control characters",
        ));
    }
    Ok(name.to_string())
}

/// Presets 1–16 in order, with the names of `given` (later entries win).
fn full_presets(given: &[CameraPreset]) -> Vec<CameraPreset> {
    let mut out: Vec<CameraPreset> = (1..=TRANSEPT_PRESETS)
        .map(|number| CameraPreset {
            number,
            name: String::new(),
        })
        .collect();
    for p in given {
        if (1..=TRANSEPT_PRESETS).contains(&p.number) {
            out[usize::from(p.number - 1)].name = p.name.clone();
        }
    }
    out
}

/// `host:port`, an IPv6 address in brackets.
fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// A camera from a request, checked (`400` with the field, `409` a name taken); `before`:
/// the camera it replaces (its preset names are kept unless given).
fn checked(
    doc: &Doc,
    id: &str,
    put: PutTranseptCamera,
    before: Option<&TranseptCamera>,
) -> Result<TranseptCamera, ApiError> {
    let name = put.name.trim().to_string();
    let len = name.chars().count();
    if len == 0 || len > 64 {
        return Err(ApiError::invalid(
            "name",
            "a camera's name is 1–64 characters",
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "name",
            "a camera's name has no control characters",
        ));
    }
    if doc
        .cameras
        .iter()
        .any(|c| c.id != id && c.name.to_lowercase() == name.to_lowercase())
    {
        return Err(ApiError {
            field: Some("name".into()),
            ..ApiError::new(
                ErrorCode::Conflict,
                format!("there is a camera named {name:?} already"),
            )
        });
    }
    let source = put
        .source
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(s) = &source
        && (s.chars().count() > 256 || s.chars().any(char::is_control))
    {
        return Err(ApiError::invalid(
            "source",
            "a source name is at most 256 characters, without control characters",
        ));
    }
    let model = put.model;
    let control = match put.control {
        CameraControl::Network if source.is_none() => {
            return Err(ApiError::invalid(
                "control",
                "network control moves the camera over its own network source: set the source",
            ));
        }
        CameraControl::Visca {
            transport,
            address,
            port,
            reply_timeout_ms,
        } => {
            let address = address.trim().to_string();
            check_address(&address)?;
            if port == Some(0) {
                return Err(ApiError::invalid("control.port", "a port is 1–65535"));
            }
            let (lo, hi) = TRANSEPT_REPLY_TIMEOUT_RANGE_MS;
            if reply_timeout_ms.is_some_and(|ms| !(lo..=hi).contains(&ms)) {
                return Err(ApiError::invalid(
                    "control.replyTimeoutMs",
                    format!("a camera's reply timeout is {lo}–{hi} ms"),
                ));
            }
            if !model.transports().contains(&transport) {
                return Err(ApiError::invalid(
                    "control.transport",
                    "PTZOptics cameras take plain VISCA over TCP (port 5678) or UDP (port 1259), \
                     not Sony's VISCA over IP",
                ));
            }
            // A PTZOptics camera's port is written in, so it shows (and can be changed).
            let port = match model {
                CameraModel::PtzOptics => Some(port.unwrap_or(transport.default_port())),
                CameraModel::Generic => port,
            };
            CameraControl::Visca {
                transport,
                address,
                port,
                reply_timeout_ms,
            }
        }
        other => other,
    };
    let mut presets = before.map_or_else(|| full_presets(&[]), |b| full_presets(&b.presets));
    if let Some(given) = put.presets {
        for p in &given {
            check_preset(p.number).map_err(|e| ApiError {
                field: Some("presets".into()),
                ..e
            })?;
            presets[usize::from(p.number - 1)].name = preset_name(&p.name, "presets")?;
        }
    }
    Ok(TranseptCamera {
        id: id.to_string(),
        name,
        model,
        source,
        keep_connected: put.keep_connected,
        control,
        presets,
    })
}

/// A VISCA camera's address: an IP address or a host name, without a port or a scheme.
fn check_address(a: &str) -> Result<(), ApiError> {
    let bad = |m: &str| Err(ApiError::invalid("control.address", m));
    if a.is_empty() {
        return bad("a VISCA camera needs its address");
    }
    if a.parse::<std::net::IpAddr>().is_ok() {
        return Ok(());
    }
    if a.len() > 253 {
        return bad("a host name is at most 253 characters");
    }
    let host_name = a.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    if host_name {
        Ok(())
    } else {
        bad("give an IP address or a host name, without a port (the port is its own field)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(name: &str, control: CameraControl) -> PutTranseptCamera {
        PutTranseptCamera {
            name: name.into(),
            model: CameraModel::Generic,
            source: None,
            keep_connected: false,
            control,
            presets: None,
        }
    }

    #[test]
    fn tally_names_cameras_inputs_and_scenes_by_vesper_id() {
        let state = serde_json::json!({"inputs": [
            {"id": 1, "program": true, "preview": false},
            {"id": 2, "program": false, "preview": true},
            {"id": 3, "program": true, "preview": true},
            {"id": 4},
            {"id": 9, "program": true, "preview": true},
        ]});
        let map = |pairs: &[(&str, u32)]| -> HashMap<String, u32> {
            pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
        };
        let cams = map(&[("cam-b", 1), ("cam-a", 2)]);
        let inputs = map(&[("title", 3), ("still", 4)]);
        let scenes = map(&[("scene", 5)]);
        let t = tally_of(&state, [&cams, &inputs, &scenes]);
        assert_eq!(t.program, ["cam-b", "title"]);
        assert_eq!(t.preview, ["cam-a", "title"]);
        // No inputs in the state (an engine just started): nothing tallied.
        let t = tally_of(&serde_json::json!({}), [&cams, &inputs, &scenes]);
        assert_eq!(t, protocol::TranseptTally::default());
    }

    #[test]
    fn addresses_and_names_are_checked() {
        let doc = Doc::default();
        let visca = |a: &str| CameraControl::Visca {
            transport: ViscaTransport::Udp,
            address: a.into(),
            port: None,
            reply_timeout_ms: None,
        };
        for good in ["10.0.0.20", "::1", "cam-1.local", "ptz2"] {
            assert!(
                checked(&doc, "a", put("Cam", visca(good)), None).is_ok(),
                "{good}"
            );
        }
        for bad in ["", "10.0.0.20:52381", "http://cam", "cam 1", "-cam"] {
            let e = checked(&doc, "a", put("Cam", visca(bad)), None).unwrap_err();
            assert_eq!(e.field.as_deref(), Some("control.address"), "{bad}");
        }
        let e = checked(&doc, "a", put(" ", CameraControl::None), None).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("name"));
        let e = checked(&doc, "a", put("Cam", CameraControl::Network), None).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("control"));
        let timeout = |ms| CameraControl::Visca {
            transport: ViscaTransport::Udp,
            address: "10.0.0.20".into(),
            port: None,
            reply_timeout_ms: Some(ms),
        };
        for good in [50, 1000, 60_000] {
            assert!(
                checked(&doc, "a", put("Cam", timeout(good)), None).is_ok(),
                "{good}"
            );
        }
        for bad in [0, 49, 60_001] {
            let e = checked(&doc, "a", put("Cam", timeout(bad)), None).unwrap_err();
            assert_eq!(e.field.as_deref(), Some("control.replyTimeoutMs"), "{bad}");
        }
    }

    #[test]
    fn presets_are_always_sixteen_and_names_are_kept() {
        let doc = Doc::default();
        let mut p = put("Cam", CameraControl::None);
        p.presets = Some(vec![CameraPreset {
            number: 3,
            name: " Pulpit ".into(),
        }]);
        let c = checked(&doc, "a", p, None).unwrap();
        assert_eq!(c.presets.len(), 16);
        assert_eq!(c.presets[2].name, "Pulpit");
        // Changed without presets: the names stay.
        let c2 = checked(&doc, "a", put("Cam 2", CameraControl::None), Some(&c)).unwrap();
        assert_eq!(c2.presets[2].name, "Pulpit");
        let mut bad = put("Cam", CameraControl::None);
        bad.presets = Some(vec![CameraPreset {
            number: 17,
            name: "x".into(),
        }]);
        assert!(checked(&doc, "a", bad, None).is_err());
        // Preset names are one line.
        let mut bad = put("Cam", CameraControl::None);
        bad.presets = Some(vec![CameraPreset {
            number: 2,
            name: "Pulpit\nWide".into(),
        }]);
        let e = checked(&doc, "a", bad, None).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("presets"));
    }

    #[test]
    fn ptzoptics_takes_plain_visca_with_its_ports_written_in() {
        let doc = Doc::default();
        let visca = |transport, port| CameraControl::Visca {
            transport,
            address: "10.0.0.30".into(),
            port,
            reply_timeout_ms: None,
        };
        let mut p = put("PTZ", visca(ViscaTransport::Tcp, None));
        p.model = CameraModel::PtzOptics;
        let c = checked(&doc, "a", p.clone(), None).unwrap();
        assert_eq!(c.control, visca(ViscaTransport::Tcp, Some(5678)));
        p.control = visca(ViscaTransport::Udp, None);
        let c = checked(&doc, "a", p.clone(), None).unwrap();
        assert_eq!(c.control, visca(ViscaTransport::Udp, Some(1259)));
        p.control = visca(ViscaTransport::Tcp, Some(6000));
        let c = checked(&doc, "a", p.clone(), None).unwrap();
        assert_eq!(c.control, visca(ViscaTransport::Tcp, Some(6000)), "edited");
        p.control = visca(ViscaTransport::Ip, None);
        let e = checked(&doc, "a", p, None).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("control.transport"));
        assert_eq!(
            CameraModel::PtzOptics.default_transport(),
            ViscaTransport::Tcp
        );
    }

    /// A Transept kept in a fresh folder, its file holding `doc`.
    fn kept(name: &str, doc: &str) -> (Arc<Transept>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("transept-{name}-{}", uuid::Uuid::new_v4()));
        let file = dir.join(SETTINGS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, doc).unwrap();
        let (tx, _) = broadcast::channel(64);
        (Arc::new(Transept::load(&dir, tx)), dir)
    }

    #[test]
    fn no_engine_starts_once_the_server_stopped() {
        let (t, dir) = kept("stopped", r#"{"enabled": true}"#);
        // The server stopped before its start got to Transept.
        t.stop();
        t.start_saved(&Discovery::default());
        assert!(!t.status().running, "started after the stop");
        assert!(lock(&t.inner).engine.is_none());
        // Nor by a request still on its way.
        t.set_enabled(true, &Discovery::default()).unwrap();
        assert!(!t.status().running, "started after the stop");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stale_move_result_is_dropped() {
        let (t, dir) = kept("stale", r#"{"enabled": true}"#);
        t.start_saved(&Discovery::default());
        let st = t.status();
        assert!(st.running, "{st:?}");
        let visca = |port| CameraControl::Visca {
            transport: ViscaTransport::Udp,
            address: "127.0.0.1".into(),
            port: Some(port),
            reply_timeout_ms: None,
        };
        let id = uuid::Uuid::new_v4().to_string();
        t.add(&id, put("Cam", visca(9))).unwrap();
        // A move's engine and input, as `send` took them; the camera is edited meanwhile.
        let moved = || {
            let engine = lock(&t.inner).engine.clone().unwrap();
            let input = *lock(&engine.inputs).get(&id).unwrap();
            (engine, input)
        };
        let (engine, input) = moved();
        t.update(&id, put("Cam", visca(10))).unwrap();
        let failed = Err("the old address".to_string());
        let _ = t.record_move(
            &id,
            &engine,
            input,
            &failed,
            ptz::Move::Home,
            Instant::now(),
        );
        let c = t.camera(&id).unwrap();
        assert_eq!(c.status.state, CameraState::Idle, "{c:?}");
        assert_eq!(c.status.last_error, None);
        // A current one is recorded.
        let (engine, input) = moved();
        let _ = t.record_move(
            &id,
            &engine,
            input,
            &failed,
            ptz::Move::Home,
            Instant::now(),
        );
        assert_eq!(
            t.camera(&id).unwrap().status.state,
            CameraState::Unreachable
        );
        // Restarted meanwhile: another engine.
        let (engine, input) = moved();
        t.restart(&Discovery::default()).unwrap();
        let _ = t.record_move(
            &id,
            &engine,
            input,
            &failed,
            ptz::Move::Home,
            Instant::now(),
        );
        assert_eq!(t.camera(&id).unwrap().status.state, CameraState::Idle);
        drop(engine);
        // Removed meanwhile: it doesn't come back.
        let (engine, input) = moved();
        t.remove(&id).unwrap();
        let _ = t.record_move(
            &id,
            &engine,
            input,
            &Ok(()),
            ptz::Move::Home,
            Instant::now(),
        );
        assert!(!lock(&t.inner).live.contains_key(&id));
        drop(engine);
        t.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Bug run 11, finding 4: a recall's number comes back from the move itself, and numbers
    /// are never reused, also after the camera is set up again (an old timer can't clear a
    /// newer recall's `movingTo`).
    #[test]
    fn recall_numbers_survive_a_re_attach() {
        let (t, dir) = kept("recalls", r#"{"enabled": true}"#);
        t.start_saved(&Discovery::default());
        let visca = |port| CameraControl::Visca {
            transport: ViscaTransport::Udp,
            address: "127.0.0.1".into(),
            port: Some(port),
            reply_timeout_ms: None,
        };
        let id = uuid::Uuid::new_v4().to_string();
        t.add(&id, put("Cam", visca(9))).unwrap();
        let moved = || {
            let engine = lock(&t.inner).engine.clone().unwrap();
            let input = *lock(&engine.inputs).get(&id).unwrap();
            (engine, input)
        };
        let recall = |n| ptz::Move::Recall {
            preset: n,
            speed: 1.0,
        };
        let (engine, input) = moved();
        let (first, c) = t.record_move(&id, &engine, input, &Ok(()), recall(1), Instant::now());
        assert!(first > 0);
        assert_eq!(c.unwrap().status.moving_to, Some(1));
        drop(engine);
        t.update(&id, put("Cam", visca(10))).unwrap();
        let (engine, input) = moved();
        let (second, _) = t.record_move(&id, &engine, input, &Ok(()), recall(2), Instant::now());
        assert!(second > first, "{second} after {first}");
        assert_eq!(lock(&t.inner).live[&id].recall_no, second);
        // Not a recall: no number.
        let (none, _) = t.record_move(
            &id,
            &engine,
            input,
            &Ok(()),
            ptz::Move::Focus(0.5),
            Instant::now(),
        );
        assert_eq!(none, 0);
        assert_eq!(
            t.camera(&id).unwrap().status.moving_to,
            Some(2),
            "focus keeps movingTo"
        );
        drop(engine);
        t.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_camera_has_a_scene_whose_id_stays() {
        let mut doc = Doc::default();
        let cam = |id: &str, name: &str| {
            checked(&Doc::default(), id, put(name, CameraControl::None), None).unwrap()
        };
        doc.cameras = vec![cam("a", "Wide"), cam("b", "Close")];
        assert!(sync_scenes(&mut doc));
        assert_eq!(doc.scenes.len(), 2);
        assert_eq!(doc.scenes[0].name, "Wide");
        assert_eq!(doc.scenes[0].camera.as_deref(), Some("a"));
        assert!(shows_camera(&doc.scenes[1], "b"));
        let ids: Vec<String> = doc.scenes.iter().map(|s| s.id.clone()).collect();
        assert!(!sync_scenes(&mut doc), "nothing to do");
        // Renamed: the same scene, renamed.
        doc.cameras[1].name = "Pulpit".into();
        assert!(sync_scenes(&mut doc));
        assert_eq!(doc.scenes[1].id, ids[1]);
        assert_eq!(doc.scenes[1].name, "Pulpit");
        // Removed: its scene goes, and the buses kept for it.
        doc.program = Some(ids[0].clone());
        doc.preview = Some(ids[1].clone());
        doc.cameras.remove(0);
        assert!(sync_scenes(&mut doc));
        assert_eq!(doc.scenes.len(), 1);
        assert_eq!(doc.scenes[0].id, ids[1]);
        assert_eq!(doc.program, None);
        assert_eq!(doc.preview.as_deref(), Some(ids[1].as_str()));
    }

    #[test]
    fn transitions_map_to_the_engines() {
        let t = |kind, soft| TranseptTransition {
            kind,
            duration_ms: 1500,
            soft,
            ..TranseptTransition::default()
        };
        assert_eq!(
            engine_transition(&t(TransitionKind::Mix, None), None),
            (Kind::Mix, 1.5)
        );
        assert_eq!(
            engine_transition(&t(TransitionKind::WipeUp, Some(0.1)), None).0,
            Kind::Wipe(Direction::Up, 0.1)
        );
        assert_eq!(
            engine_transition(&t(TransitionKind::WipeCircle, None), None).0,
            Kind::Wipe(Direction::Circle, 0.0)
        );
        assert_eq!(
            engine_transition(&t(TransitionKind::Fade, None), None).0,
            Kind::Fade
        );
        // A luma wipe with its pattern's input; without one, a mix.
        let luma = TranseptTransition {
            invert: true,
            ..t(TransitionKind::Luma, Some(0.3))
        };
        assert_eq!(
            engine_transition(&luma, Some(7)).0,
            Kind::Luma {
                pattern: 7,
                soft: 0.3,
                invert: true
            }
        );
        assert_eq!(engine_transition(&luma, None).0, Kind::Mix);
        assert_eq!(default_format(true), GPU_FORMAT);
        assert_eq!(default_format(false).resolution.size(), (1280, 720));
    }

    /// The program, a scene and a camera tapped in this process: their pictures come.
    #[test]
    fn program_scene_and_camera_frames_are_tapped_in_process() {
        let (t, dir) = kept("tap", r#"{"enabled": true}"#);
        assert!(matches!(t.tap(Feed::Program, |_| {}), Err(e) if e.code == ErrorCode::Conflict));
        t.start_saved(&Discovery::default());
        let id = uuid::Uuid::new_v4().to_string();
        t.add(&id, put("Cam", CameraControl::None)).unwrap();
        let scene = t.status().scenes[0].id.clone();
        let generation = t.generation();
        assert!(generation > 0);
        let got = |feed: Feed| {
            let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, usize)>(4);
            let tap = t
                .tap(feed.clone(), move |f| {
                    if f.width > 0 {
                        let _ = tx.try_send((f.width, f.height));
                    }
                })
                .unwrap_or_else(|e| panic!("{feed:?}: {e:?}"));
            assert_eq!(tap.generation, generation);
            let size = rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("{feed:?}: no picture"));
            drop(tap);
            size
        };
        assert_eq!(got(Feed::Program), (1280, 720), "the CPU's default format");
        let (w, h) = got(Feed::Scene(scene));
        assert!(w > 0 && h > 0);
        let (w, h) = got(Feed::Camera(id));
        assert!(w > 0 && h > 0);
        assert!(matches!(
            t.tap(Feed::Scene("nope".into()), |_| {}),
            Err(e) if e.code == ErrorCode::NotFound
        ));
        t.restart(&Discovery::default()).unwrap();
        assert!(
            t.generation() > generation,
            "a new engine, a new generation"
        );
        t.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ipv6_addresses_get_brackets() {
        assert_eq!(host_port("::1", 1259), "[::1]:1259");
        assert_eq!(host_port("10.0.0.2", 52381), "10.0.0.2:52381");
    }
}

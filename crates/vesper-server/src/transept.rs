//! Vesper Transept, the livestream switcher, inside the server: IDN's `idn-switcher` engine
//! (the `idn_switcher` library), owned here while the Transept setting is on. This first part
//! covers **PTZ cameras** only (`docs/TRANSEPT-PLAN.md` lists what comes next).
//!
//! - **Kept** in `machine/transept.json` (machine-local, written atomically): the setting
//!   (`enabled`) and the cameras: name, the network source of their picture (an IDN or
//!   NDI®-compatible source name, or none), their control (network, or VISCA over IP / TCP /
//!   UDP at an address and port) and the names of presets 1–16.
//! - **The engine** starts when the setting is turned on (and at the server's start while it is
//!   on), stops when it is turned off or the server stops (dropping the `Switcher` stops its
//!   threads and withdraws its source), and restarts on request. A failed start is the
//!   status's `problem`, never a panic. Each camera is an input of the engine (its network
//!   source, or a black colour when it has none) with its control set
//!   (`Switcher::set_camera`); a camera that can't be set up (network control without a
//!   source, a control the engine refuses) has state `error` and its reason.
//! - **Headless:** the engine composites a program but doesn't announce it on the network
//!   (`SwitcherConfig::publish_program = false`: nothing is put on program yet, so no black
//!   `HOST (Transept)` source; the switcher-core lane publishes it). It runs here at
//!   1280 × 720, 30 fps, on the CPU (`gpu: false`: the
//!   renderer owns the process's one wgpu device; a later lane hands the engine that device
//!   through `SwitcherConfig::gpu_device`), with no preview or multiview output, announced on
//!   mDNS as the server is and browsing the site's discovery server while this box is in
//!   another server's site.
//! - **Moves** (`Switcher::ptz`) run off the status lock, so a camera slow to answer never
//!   holds up the others. A camera's status is what Vesper saw and what the engine reads of a
//!   VISCA camera's replies (its state's `inputs[].camera`: `reply` and `answering`, read by a
//!   watcher thread every [`WATCH_EVERY`]): `online` after a command went out and while the
//!   camera answers, `unreachable` with the error when one couldn't be sent or a VISCA camera
//!   left one unanswered for its reply timeout (over UDP too). A recalled preset's `movingTo`
//!   clears when the camera's reply says `done`, at the next move, or after
//!   [`protocol::TRANSEPT_MOVING_SECONDS`] (a backstop: a network camera doesn't say).
//! - **Events:** `transeptChanged` with the whole [`TranseptStatus`] whenever it differs from
//!   the last one sent.
//!
//! The REST routes are in `api/transept.rs`.

use crate::lock;
use idn_switcher::{Source, Switcher, SwitcherConfig, Ycc, ptz};
use protocol::{
    ApiError, CameraControl, CameraFocus, CameraModel, CameraMove, CameraPreset, CameraReplyState,
    CameraState, CameraStatus, ErrorCode, PutTranseptCamera, ServerMessage, TRANSEPT_MAX_CAMERAS,
    TRANSEPT_MOVING_SECONDS, TRANSEPT_PRESETS, TRANSEPT_REPLY_TIMEOUT_MS,
    TRANSEPT_REPLY_TIMEOUT_RANGE_MS, TranseptCamera, TranseptCameraEntry, TranseptStatus,
    ViscaTransport,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// Where the setting and the cameras are kept, under the data folder (machine-local).
pub const SETTINGS_FILE: &str = "machine/transept.json";

/// The engine's program name: on the network as `HOST (Transept)`.
pub const PROGRAM_NAME: &str = "Transept";

/// The program format the engine runs at in this cameras-only stage.
const FORMAT: (usize, usize, (u32, u32)) = (1280, 720, (30, 1));

/// How often the engine's state is read for the cameras' replies.
pub const WATCH_EVERY: Duration = Duration::from_millis(250);

/// What is kept in [`SETTINGS_FILE`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    cameras: Vec<TranseptCamera>,
}

/// Where the engine finds and announces sources (from the server, at each start).
#[derive(Clone, Debug, Default)]
pub struct Discovery {
    /// Announce and browse on mDNS.
    pub mdns: bool,
    /// The site's discovery server while this box is in another server's site.
    pub server: Option<String>,
}

/// The running engine and the input each camera is.
struct Engine {
    sw: Switcher,
    inputs: Mutex<HashMap<String, u32>>,
    /// Ends the watcher (see [`shut`]).
    watch_stop: AtomicBool,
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

#[derive(Default)]
struct Inner {
    doc: Doc,
    engine: Option<Arc<Engine>>,
    problem: Option<String>,
    live: HashMap<String, Live>,
    /// The engine announces its program (its state's `published`).
    program_published: bool,
    sent: Option<TranseptStatus>,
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
}

impl Transept {
    /// Reads the kept setting and cameras (none, off, when the file is missing or unreadable).
    /// The engine isn't started here: see [`Transept::start_saved`].
    pub fn load(root: &Path, events: broadcast::Sender<Arc<ServerMessage>>) -> Self {
        let path = root.join(SETTINGS_FILE);
        let doc = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Doc>(&bytes).unwrap_or_else(|e| {
                tracing::warn!("{} is not readable, ignored: {e}", path.display());
                Doc::default()
            }),
            Err(_) => Doc::default(),
        };
        let mut doc = doc;
        for c in &mut doc.cameras {
            c.presets = full_presets(&c.presets);
        }
        Transept {
            root: root.to_path_buf(),
            events,
            config: Mutex::new(Config::default()),
            inner: Mutex::new(Inner {
                doc,
                ..Inner::default()
            }),
            recalls: AtomicU64::new(0),
        }
    }

    /// Starts the engine if the setting is on (the server's start; blocking).
    pub fn start_saved(self: &Arc<Self>, discovery: &Discovery) {
        let c = lock(&self.config);
        if lock(&self.inner).doc.enabled {
            self.start_engine(&c, discovery);
        }
        self.publish();
    }

    /// Stops the engine for good, keeping the setting (the server's shutdown; blocking): no
    /// start after this one runs it again.
    pub fn stop(&self) {
        let mut c = lock(&self.config);
        c.stopped = true;
        let engine = lock(&self.inner).engine.take();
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
            let engine = {
                let mut inner = lock(&self.inner);
                inner.problem = None;
                inner.engine.take()
            };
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
        let engine = lock(&self.inner).engine.take();
        shut(engine);
        self.start_engine(&c, discovery);
        self.publish();
        Ok(self.status())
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
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.attach_now(&camera);
        self.publish();
        self.camera(id)
    }

    /// Changes a camera, whole (blocking): its engine input is set up again.
    pub fn update(
        &self,
        id: &str,
        put: PutTranseptCamera,
    ) -> Result<TranseptCameraEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = index(&doc, id)?;
        let camera = checked(&doc, id, put, Some(&doc.cameras[i]))?;
        doc.cameras[i] = camera.clone();
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.detach_now(id);
        self.attach_now(&camera);
        self.publish();
        self.camera(id)
    }

    /// Removes a camera (blocking).
    pub fn remove(&self, id: &str) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = index(&doc, id)?;
        doc.cameras.remove(i);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.detach_now(id);
        lock(&self.inner).live.remove(id);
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
        let (w, h, fps) = FORMAT;
        let cfg = SwitcherConfig {
            name: PROGRAM_NAME.into(),
            width: w,
            height: h,
            fps,
            preview_output: false,
            multiview_output: false,
            mdns: Some(discovery.mdns),
            discovery_server: discovery.server.clone(),
            gpu: false,
            // Not announced until program and preview come (the switcher-core lane).
            publish_program: false,
            ..Default::default()
        };
        match Switcher::start(cfg) {
            Ok(sw) => {
                let engine = Arc::new(Engine {
                    sw,
                    inputs: Mutex::new(HashMap::new()),
                    watch_stop: AtomicBool::new(false),
                    watcher: Mutex::new(None),
                });
                let cameras = {
                    let mut inner = lock(&self.inner);
                    inner.problem = None;
                    inner.live.clear();
                    inner.program_published = false;
                    inner.engine = Some(engine.clone());
                    inner.doc.cameras.clone()
                };
                for c in &cameras {
                    self.attach(&engine, c);
                }
                let (me, weak) = (Arc::downgrade(self), Arc::downgrade(&engine));
                match std::thread::Builder::new()
                    .name("transept-watch".into())
                    .spawn(move || watch(&me, &weak))
                {
                    Ok(h) => *lock(&engine.watcher) = Some(h),
                    Err(e) => tracing::warn!("Transept: no watcher for the cameras' replies: {e}"),
                }
                tracing::info!(
                    cameras = cameras.len(),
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

    fn save(&self, doc: &Doc) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(doc)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        crate::store::write_atomic(&self.root.join(SETTINGS_FILE), &bytes).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("saving the Transept settings: {e}"),
            )
        })
    }

    /// Takes what the engine's state says of the cameras' replies (`inputs[].camera`'s
    /// `reply` and `answering`) and whether its program is announced (`published`); `true`
    /// when the status changed. `read_at`: when the state was read (a reply's `ms` is its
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

/// The watcher of an engine (a thread of its own, ended by [`shut`]): every
/// [`WATCH_EVERY`], the engine's state read for the cameras' replies.
fn watch(me: &Weak<Transept>, engine: &Weak<Engine>) {
    loop {
        std::thread::sleep(WATCH_EVERY);
        let Some(e) = engine.upgrade() else { return };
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
    }
}

fn status_of(inner: &Inner) -> TranseptStatus {
    TranseptStatus {
        enabled: inner.doc.enabled,
        running: inner.engine.is_some(),
        problem: inner.problem.clone(),
        program_name: inner.engine.as_ref().map(|_| PROGRAM_NAME.to_string()),
        program_published: inner.engine.is_some() && inner.program_published,
        cameras: inner
            .doc
            .cameras
            .iter()
            .map(|c| entry_of(inner, c))
            .collect(),
    }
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
            control,
            presets: None,
        }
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
    fn ipv6_addresses_get_brackets() {
        assert_eq!(host_port("::1", 1259), "[::1]:1259");
        assert_eq!(host_port("10.0.0.2", 52381), "10.0.0.2:52381");
    }
}

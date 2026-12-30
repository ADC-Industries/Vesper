//! The show actor: the single owner of the show state.
//!
//! Commands arrive over a channel from every WebSocket and REST request and are applied one at
//! a time, in arrival order. After each change the actor
//! 1. sends the state to the display ([`crate::display_link`]), which numbers it,
//! 2. once the display says that state is on ([`Event::Done`]), or after [`TELL`], bumps the
//!    revision and publishes the full [`protocol::ShowState`] on a `watch` channel (every
//!    WebSocket forwards the newest value; a slow client skips revisions, never sees stale
//!    ones),
//! 3. answers the command with that revision when its state is on.
//!
//! It never waits for the display: while a video opens, or a screen is set up, the next
//! commands are applied. What plays is the display's; the actor hears of it
//! ([`Event::Plays`]) and does what follows from it: end behaviours, the audio playlist's next
//! item.
//!
//! Screen / output / diagnostics status lives in the same `ShowState`: the actor rebuilds it
//! when the display tells a change (and once a second) and broadcasts a new revision
//! when something an operator would notice changed (a render time, an output's health, an fps
//! change of more than 1, a new diagnostic). Frame counters alone trigger a broadcast at most
//! every 10 s, so an idle server with running outputs sends one small state per 10 s.

use crate::config::{ConfigError, ConfigOp, ConfigResult};
use crate::data::ShowData;
use crate::display_link::{self, Event};
use crate::show::{HeldSlide, LiveSlide, ShowError, ShowState, TimerOp};
use crate::timers::Clock;
use crate::wire::{Ask, PlayNow, TransportOp};
use crate::{Shared, lock};
use model::{DocumentKind, Layer, LookId, MediaKind};
use protocol::{
    ApiError, Command, DocumentChange, ErrorCode, MediaLayerState, MediaPlayback, NoticeLevel,
    OutputStatus, PlaybackState, ScreenState, ServerMessage, SlidePosition, StateSnapshot,
    TimerRunState, VolumeTarget,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch};

/// A change of this box's active collection, already planned and written by the Codex writer
/// ([`crate::codex::writer`]): the actor swaps the new content in and lets the show follow.
pub use crate::codex::CollectionUpdate;

enum Request {
    Command {
        command: Command,
        reply: oneshot::Sender<Result<u64, ApiError>>,
    },
    Config {
        op: ConfigOp,
        reply: oneshot::Sender<Result<ConfigResult, ConfigError>>,
    },
    Collection {
        update: Box<CollectionUpdate>,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
    Inputs {
        op: crate::inputs::InputOp,
        reply: oneshot::Sender<Result<crate::inputs::InputResult, ConfigError>>,
    },
    AudioInputs {
        op: crate::audio_inputs::AudioInputOp,
        reply: oneshot::Sender<Result<crate::audio_inputs::AudioInputResult, ConfigError>>,
    },
    Settings {
        settings: Box<model::ShowSettings>,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
    AudioDevice {
        device: Box<model::AudioDeviceConfig>,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
    Settled {
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
}

/// Longest stage message, characters.
pub const MAX_STAGE_MESSAGE: usize = 500;

/// How long `identifyScreens` stays on.
pub const IDENTIFY_FOR: Duration = Duration::from_secs(60);

/// Handle to the show actor (cheap to clone).
#[derive(Clone)]
pub struct ShowHandle {
    tx: mpsc::Sender<Request>,
    state: watch::Receiver<Arc<StateSnapshot>>,
}

/// A handle to the show actor that doesn't keep it running ([`ShowHandle::downgrade`]): for
/// what the server's shared state holds, which the actor itself holds.
#[derive(Clone)]
pub struct WeakShowHandle {
    tx: mpsc::WeakSender<Request>,
    state: watch::Receiver<Arc<StateSnapshot>>,
}

impl WeakShowHandle {
    /// The handle, while the actor still runs.
    pub fn upgrade(&self) -> Option<ShowHandle> {
        Some(ShowHandle {
            tx: self.tx.upgrade()?,
            state: self.state.clone(),
        })
    }
}

impl ShowHandle {
    /// A handle that doesn't keep the actor running.
    pub fn downgrade(&self) -> WeakShowHandle {
        WeakShowHandle {
            tx: self.tx.downgrade(),
            state: self.state.clone(),
        }
    }

    /// Applies a show command; returns the revision of the state that includes its effect.
    pub async fn apply(&self, command: Command) -> Result<u64, ApiError> {
        self.submit(command).await?.result().await
    }

    /// Hands a command over: it is applied after those handed over before it. Its result comes
    /// later ([`Submitted::result`]), when its effect is on the screens.
    pub async fn submit(&self, command: Command) -> Result<Submitted, ApiError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Command { command, reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        Ok(Submitted(rx))
    }

    /// Waits until everything asked so far is on the screens.
    pub async fn settled(&self) -> Result<(), ApiError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Settled { reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Saves and applies the audio device's settings. Runs in order with the show commands.
    pub async fn audio_device(&self, device: model::AudioDeviceConfig) -> Result<(), ApiError> {
        let (reply, rx) = oneshot::channel();
        let device = Box::new(device);
        self.tx
            .send(Request::AudioDevice { device, reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Applies a configuration change (validate, persist, reconfigure live; see
    /// [`crate::config`]). Runs in order with the show commands.
    pub async fn configure(&self, op: ConfigOp) -> Result<ConfigResult, ConfigError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Config { op, reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Applies a change of the logical video inputs or their bindings (see
    /// [`crate::inputs`]). Runs in order with the show commands.
    pub async fn inputs(
        &self,
        op: crate::inputs::InputOp,
    ) -> Result<crate::inputs::InputResult, ConfigError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Inputs { op, reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Applies a change of the audio inputs or their bindings (see [`crate::audio_inputs`]).
    /// Runs in order with the show commands.
    pub async fn audio_inputs(
        &self,
        op: crate::audio_inputs::AudioInputOp,
    ) -> Result<crate::audio_inputs::AudioInputResult, ConfigError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::AudioInputs { op, reply })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Saves new show settings and swaps them in (every screen re-renders: the CCLI line).
    /// Runs in order with the show commands.
    pub async fn settings(&self, settings: model::ShowSettings) -> Result<(), ApiError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Settings {
                settings: Box::new(settings),
                reply,
            })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// Swaps in a change of the active collection that the Codex writer has written (see
    /// [`CollectionUpdate`]). Runs in order with the show commands.
    pub async fn collection(&self, update: CollectionUpdate) -> Result<(), ApiError> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Request::Collection {
                update: Box::new(update),
                reply,
            })
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is shutting down"))?;
        rx.await
            .map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }

    /// The newest state.
    pub fn snapshot(&self) -> Arc<StateSnapshot> {
        self.state.borrow().clone()
    }

    /// A receiver of every new state.
    pub fn subscribe(&self) -> watch::Receiver<Arc<StateSnapshot>> {
        self.state.clone()
    }
}

/// A command handed over ([`ShowHandle::submit`]).
pub struct Submitted(oneshot::Receiver<Result<u64, ApiError>>);

impl Submitted {
    /// The revision of the state that includes its effect.
    pub async fn result(self) -> Result<u64, ApiError> {
        (self.0.await).map_err(|_| ApiError::new(ErrorCode::Internal, "the show actor stopped"))?
    }
}

/// Starts the actor.
///
/// `goes_on`: `initial` is what the display has on already, as this control was started again.
pub fn spawn(shared: Arc<Shared>, mut initial: ShowState, goes_on: bool) -> ShowHandle {
    let (tx, rx) = mpsc::channel(256);
    // (A state from before a restart has the levels as the operator left them.)
    let device = &shared.data().audio_device;
    (initial.playout.levels).get_or_insert_with(|| crate::playout::Levels::of(device));
    let mut actor = Actor {
        status: StatusKey::default(),
        shared,
        revision: 1,
        state_tx: None,
        counters: Vec::new(),
        last_broadcast: Instant::now(),
        identify_until: None,
        seq: 0,
        brought: BTreeMap::new(),
        plays: Vec::new(),
        waiting: Vec::new(),
        untold: None,
        skipped: 0,
        looked: Instant::now(),
        last_position: None,
        timer_key: Vec::new(),
        last_tick: Instant::now(),
        saved_look: initial.look,
        state: initial,
        captions_key: Default::default(),
        inputs_mode_on: Default::default(),
        goes_on,
    };
    let first = Arc::new(StateSnapshot {
        revision: actor.revision,
        state: actor.build(),
    });
    actor.status = StatusKey::of(&first.state);
    let (state_tx, state_rx) = watch::channel(first);
    actor.state_tx = Some(state_tx);
    tokio::spawn(actor.run(rx));
    ShowHandle {
        tx,
        state: state_rx,
    }
}

/// (status, detail, has errors) of one output.
type OutputKey = (OutputStatus, Option<String>, u64);
/// (last render ms × 10, rounded fps, outputs) of one screen.
type ScreenKey = (i64, i64, Vec<OutputKey>);

/// The parts of the status an operator would notice (frame counters excluded).
#[derive(Default, PartialEq)]
struct StatusKey {
    screens: Vec<ScreenKey>,
    diagnostics: protocol::DiagnosticsSummary,
    displays: Vec<protocol::DisplayInfo>,
    /// The sound card's state and why (lost, back again: the status bar shows it, H05-1).
    audio: (protocol::AudioOutputState, Option<String>),
    /// The audio inputs' devices and why (missing, back again: Oriel shows it).
    inputs: Vec<(protocol::AudioInputDeviceState, Option<String>)>,
}

impl StatusKey {
    fn of(s: &protocol::ShowState) -> StatusKey {
        StatusKey {
            screens: s
                .screens
                .iter()
                .map(|sc| {
                    (
                        sc.last_render_ms.map(|m| (m * 10.0) as i64).unwrap_or(-1),
                        sc.measured_fps.round() as i64,
                        sc.outputs
                            .iter()
                            .map(|o| (o.status, o.detail.clone(), o.errors.min(1)))
                            .collect(),
                    )
                })
                .collect(),
            diagnostics: s.diagnostics.clone(),
            displays: s.displays.clone(),
            audio: (s.audio.output_state, s.audio.detail.clone()),
            inputs: s
                .audio
                .inputs
                .iter()
                .map(|i| (i.device, i.detail.clone()))
                .collect(),
        }
    }

    /// Changed enough to broadcast: anything but small fps jitter.
    fn differs(&self, new: &StatusKey) -> bool {
        if self.diagnostics != new.diagnostics
            || self.displays != new.displays
            || self.audio != new.audio
            || self.inputs != new.inputs
            || self.screens.len() != new.screens.len()
        {
            return true;
        }
        self.screens
            .iter()
            .zip(&new.screens)
            .any(|(a, b)| a.0 != b.0 || a.2 != b.2 || (a.1 - b.1).abs() > 1)
    }
}

struct Actor {
    shared: Arc<Shared>,
    state: ShowState,
    revision: u64,
    state_tx: Option<watch::Sender<Arc<StateSnapshot>>>,
    status: StatusKey,
    /// Frame counters of the last broadcast, and when it happened.
    counters: Vec<u64>,
    last_broadcast: Instant,
    /// When `identify` turns itself off.
    identify_until: Option<Instant>,
    /// The state last sent to the display.
    seq: u64,
    /// The state each play came with first.
    brought: BTreeMap<u64, u64>,
    /// What plays, as the display last said.
    plays: Vec<PlayNow>,
    /// Requests whose effect isn't on yet.
    waiting: Vec<Waiting>,
    /// The state changed and the clients don't know yet: since when.
    untold: Option<Instant>,
    /// Items of the audio playlist skipped in a row because they can't be opened.
    skipped: usize,
    /// When the shown media's files were last looked at.
    looked: Instant,
    /// The transport target's (state, position) in the last broadcast.
    last_position: Option<(u64, PlaybackState, i64)>,
    /// Each timer's run state in the last broadcast (a change broadcasts at once).
    timer_key: Vec<TimerRunState>,
    /// When timer values were last sent (state or `timerTick`).
    last_tick: Instant,
    /// The live look as last saved for the next start (see [`crate::show::LIVE_LOOK_FILE`]).
    saved_look: Option<LookId>,
    /// The captions state in the last broadcast.
    captions_key: protocol::CaptionsState,
    /// The audio inputs whose mode was On at the last [`Actor::turn_on_inputs`]: an input
    /// that is On now and was not (the server started, its document was loaded or changed to
    /// On) is turned on.
    inputs_mode_on: std::collections::HashSet<model::AudioInputId>,
    /// This control was started again and goes on with what the display has on.
    goes_on: bool,
}

/// A delayed action overdue by this much when control is back isn't run any more.
const TOO_LATE: Duration = Duration::from_secs(5);

/// How often timer states are checked (a timer expiring is broadcast within this).
const TIMER_CHECK: Duration = Duration::from_millis(200);

/// Timer values are sent at most this often while timers run.
const TIMER_TICK: Duration = Duration::from_secs(1);

/// How often positions of playing videos are refreshed (at most 4 broadcasts a second).
const POSITION_REFRESH: Duration = Duration::from_millis(250);

/// The clients are told of a change after this at the latest, though a video of it still opens.
const TELL: Duration = Duration::from_millis(400);

/// A request is answered after this at the latest.
const ANSWER: Duration = Duration::from_secs(30);

/// How often the files of the shown media are looked at while all are there (while one is
/// missing: every [`POSITION_REFRESH`]).
const FILES: Duration = Duration::from_secs(1);

/// What a request waits for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    /// This state to be on ([`Event::Done`]).
    Show(u64),
    /// This answer ([`Event::Answer`]).
    Answer(u64),
}

/// A document that changed.
type Changed = (DocumentKind, uuid::Uuid, DocumentChange);

/// What came of a change of documents: when it is on, what changed, what the API says of it.
type Applied<T> = (Option<On>, Vec<Changed>, T);

type Then = Box<dyn FnOnce(&mut Actor, Result<(), ApiError>) + Send>;

/// A request whose effect isn't on yet; then the clients are told, and it is answered.
struct Waiting {
    on: On,
    since: Instant,
    then: Then,
}

/// The answer to a request that gets `r` once its effect is on.
fn answer<T: Send + 'static, E: From<ApiError> + Send + 'static>(
    reply: oneshot::Sender<Result<T, E>>,
    r: T,
) -> Then {
    Box::new(move |_, done| {
        let _ = reply.send(done.map(|()| r).map_err(E::from));
    })
}

/// Frame counters and measured fps change every frame: they are refreshed with every
/// broadcast, and on their own at most this often (only while they change).
const COUNTER_REFRESH: Duration = Duration::from_secs(10);

/// Sleeps until `at` (never returns without one).
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

fn counters(s: &protocol::ShowState) -> Vec<u64> {
    s.screens
        .iter()
        .flat_map(|sc| sc.outputs.iter().map(|o| o.frames_sent + o.frames_dropped))
        .collect()
}

/// Where this server's startup-macros setting is kept, under the data folder (machine-local).
pub const STARTUP_MACROS_FILE: &str = "machine/startup-macros.json";

/// This server's startup-macros setting ([`protocol::StartupMacros`]; off when none was saved
/// or it can't be read).
pub fn load_startup_macros(root: &std::path::Path) -> protocol::StartupMacros {
    let path = root.join(STARTUP_MACROS_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return Default::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        tracing::warn!("{} is not readable, ignored: {e}", path.display());
        Default::default()
    })
}

/// Saves this server's startup-macros setting (atomically); used at the next start.
pub fn save_startup_macros(
    root: &std::path::Path,
    s: protocol::StartupMacros,
) -> anyhow::Result<()> {
    let bytes = serde_json::to_vec_pretty(&s)?;
    crate::store::write_atomic(&root.join(STARTUP_MACROS_FILE), &bytes)
}

impl Actor {
    async fn run(mut self, mut rx: mpsc::Receiver<Request>) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut media_tick = tokio::time::interval(POSITION_REFRESH);
        media_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut timer_tick = tokio::time::interval(TIMER_CHECK);
        timer_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut events = self.shared.display.events();
        if self.goes_on {
            self.go_on();
        }
        // The inputs whose mode is On start; everything goes to the display.
        self.turn_on_inputs();
        self.publish();
        // Macros that run when the server starts, in their list order (as `GET /macros`): only
        // on a server whose own setting says so (macros are the site's, on every server of it).
        let run_here = load_startup_macros(&self.shared.data().root).run_here;
        let startup: Vec<model::MacroId> = {
            let data = self.shared.data();
            let mut on: Vec<&model::Macro> = data
                .content
                .macros
                .iter()
                .filter(|m| run_here && m.run_on_startup && !self.goes_on)
                .collect();
            crate::showdocs::macro_order(&mut on);
            on.into_iter().map(|m| m.id).collect()
        };
        for macro_id in startup {
            if let Err(e) = self.apply(Command::TriggerMacro { macro_id }).await {
                tracing::warn!("startup macro {} not run: {e}", macro_id.0);
            }
            self.save_look().await;
        }
        loop {
            let late = self.next_late();
            tokio::select! {
                req = rx.recv() => {
                    match req {
                        None => break,
                        Some(r) => self.request(r).await,
                    }
                }
                Some(e) = events.recv() => self.heard(e),
                _ = self.shared.status_changed.notified() => self.refresh_status(),
                _ = tick.tick() => {
                    self.expire_identify();
                    self.refresh_status();
                    let server = crate::display_link::discovery_server(&self.shared);
                    self.shared.display.set_discovery(server);
                }
                _ = media_tick.tick() => self.media_tick(),
                _ = timer_tick.tick() => self.timer_tick(),
                _ = sleep_until(self.state.next_due()), if !self.state.pending.is_empty() => {
                    self.run_due().await;
                }
                _ = sleep_until(late), if late.is_some() => self.late(),
            }
        }
        tracing::debug!("show actor stopped");
    }

    /// What was on goes on: no input is turned on anew, and delayed actions whose time went by
    /// while nobody was here run only if that is not long ago.
    fn go_on(&mut self) {
        self.inputs_mode_on = crate::audio_inputs::mode_on(&self.shared.data());
        let now = Instant::now();
        let before = self.state.pending.len();
        (self.state.pending).retain(|p| now.saturating_duration_since(p.due) < TOO_LATE);
        let late = before - self.state.pending.len();
        if late > 0 {
            let actions = match late {
                1 => "A delayed action was".to_owned(),
                n => format!("{n} delayed actions were"),
            };
            self.shared.notice(
                NoticeLevel::Warning,
                format!(
                    "{actions} left out: the time for it passed while the server's control was \
                     starting again."
                ),
            );
        }
    }

    async fn request(&mut self, r: Request) {
        match r {
            Request::Command { command, reply } => {
                let name = command.name();
                self.shared.cues.note(&command);
                let res = self.apply(command).await;
                self.save_look().await;
                match res {
                    Ok(on) => self.after(
                        on,
                        Box::new(move |me, done| {
                            let _ = reply.send(done.map(|()| me.revision));
                        }),
                    ),
                    Err(e) => {
                        tracing::debug!(command = %name, "refused: {e}");
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Request::Collection { update, reply } => match self.collection(*update) {
                Ok(on) => self.after(on, answer(reply, ())),
                Err(e) => {
                    tracing::warn!("collection change not applied: {e}");
                    let _ = reply.send(Err(e));
                }
            },
            Request::Config { op, reply } => match self.configure(op).await {
                Ok((on, changes, r)) => self.changed(on, changes, answer(reply, r)),
                Err(e) => {
                    tracing::info!("configuration change refused: {}", e.error);
                    let _ = reply.send(Err(e));
                }
            },
            Request::Inputs { op, reply } => match self.change_inputs(op).await {
                Ok((on, changes, r)) => self.changed(on, changes, answer(reply, r)),
                Err(e) => {
                    tracing::info!("video input change refused: {}", e.error);
                    let _ = reply.send(Err(e));
                }
            },
            Request::AudioInputs { op, reply } => match self.change_audio_inputs(op).await {
                Ok((on, changes, r)) => self.changed(on, changes, answer(reply, r)),
                Err(e) => {
                    tracing::info!("audio input change refused: {}", e.error);
                    let _ = reply.send(Err(e));
                }
            },
            Request::Settings { settings, reply } => match self.change_settings(*settings).await {
                Ok(on) => {
                    let nil = uuid::Uuid::nil();
                    let change = (DocumentKind::ShowSettings, nil, DocumentChange::Changed);
                    self.changed(Some(on), vec![change], answer(reply, ()));
                }
                Err(e) => {
                    let _ = reply.send(Err(e));
                }
            },
            Request::AudioDevice { device, reply } => {
                match self.change_audio_device(*device).await {
                    Ok(on) => self.after(Some(on), answer(reply, ())),
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Request::Settled { reply } => {
                self.after(Some(On::Show(self.seq)), answer(reply, ()));
            }
        }
    }

    /// Does `then` once `on` has come (`None`: at once), after telling the clients.
    fn after(&mut self, on: Option<On>, then: Then) {
        match on {
            None => then(self, Ok(())),
            Some(on) => self.waiting.push(Waiting {
                on,
                since: Instant::now(),
                then,
            }),
        }
    }

    /// As [`Actor::after`]; the clients hear of the documents that changed too.
    fn changed(&mut self, on: Option<On>, changes: Vec<Changed>, then: Then) {
        self.after(
            on,
            Box::new(move |me, done| {
                for (kind, id, change) in changes {
                    me.document_changed(kind, id, change, None);
                }
                then(me, done);
            }),
        );
    }

    fn document_changed(
        &self,
        kind: DocumentKind,
        id: uuid::Uuid,
        change: DocumentChange,
        collection: Option<model::CollectionId>,
    ) {
        let _ = (self.shared.events).send(Arc::new(ServerMessage::DocumentChanged {
            kind,
            id: id.to_string(),
            change,
            revision: None,
            client_id: None,
            ops: None,
            collection,
        }));
    }

    /// What the display says.
    fn heard(&mut self, e: Event) {
        match e {
            Event::Done(seq) => self.came(On::Show(seq), Ok(())),
            Event::Answer(id, r) => self.came(On::Answer(id), r.map(|_| ())),
            Event::Again { from, to } => {
                self.seq = self.seq.max(to);
                for w in &mut self.waiting {
                    if matches!(w.on, On::Show(s) if s >= from) {
                        w.on = On::Show(to);
                    }
                }
            }
            Event::Opened {
                play,
                layer,
                change,
                at,
            } => {
                self.state.continues.remove(&play);
                // The layer's transition started when its video could show frames, not when the
                // trigger arrived. A continued play is no change of the layer.
                if let Some(c) = self.state.changes.get_mut(&layer)
                    && Some(c.seq) == change
                    && layer != Layer::Audio
                {
                    c.at = at;
                }
                if layer == Layer::Audio {
                    self.skipped = 0;
                }
                self.shared.keep_state(&self.state);
            }
            Event::Failed(play) => self.failed(play),
            Event::Plays(p) => {
                self.plays = p;
                self.state.playout.transports =
                    self.plays.iter().map(|p| (p.play, p.line)).collect();
                self.follow_plays();
                self.shared.keep_state(&self.state);
            }
            Event::Status => self.refresh_status(),
            Event::Gone => {
                // The state goes to it when it is back; what else was asked is lost.
                for w in std::mem::take(&mut self.waiting) {
                    let r = match w.on {
                        On::Show(_) => Ok(()),
                        On::Answer(_) => Err(display_link::away()),
                    };
                    (w.then)(self, r);
                }
                if self.untold.is_some() {
                    self.broadcast();
                }
            }
        }
    }

    /// Whoever waits for `on` is answered, after the clients were told.
    fn came(&mut self, on: On, r: Result<(), ApiError>) {
        let (now, rest) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|w| w.on == on);
        self.waiting = rest;
        let newest = on == On::Show(self.seq);
        if (r.is_ok() && !now.is_empty()) || (newest && self.untold.is_some()) {
            self.broadcast();
        }
        for w in now {
            (w.then)(self, r.clone());
        }
    }

    /// When something is overdue.
    fn next_late(&self) -> Option<Instant> {
        let told = self.untold.map(|t| t + TELL);
        told.into_iter()
            .chain(self.waiting.first().map(|w| w.since + ANSWER))
            .min()
    }

    /// Something is overdue: the clients are told of what is asked for so far; whoever waits
    /// for the display too long is answered.
    fn late(&mut self) {
        let now = Instant::now();
        if self.untold.is_some_and(|t| now >= t + TELL) {
            self.broadcast();
        }
        while self
            .waiting
            .first()
            .is_some_and(|w| now >= w.since + ANSWER)
        {
            let w = self.waiting.remove(0);
            tracing::warn!("the display took too long for {:?}", w.on);
            (w.then)(self, Ok(()));
        }
    }

    /// Applies a command; its effect is on when what is returned has come.
    async fn apply(&mut self, command: Command) -> Result<Option<On>, ApiError> {
        let data = self.shared.data();
        let before = self.state.clone();
        // What was asked of the display besides the state.
        let mut asked: Option<On> = None;
        let d: &ShowData = &data;
        let r: Result<(), ShowError> = match command.clone() {
            Command::TriggerSlide {
                presentation,
                slide,
                index,
                playlist_item,
                step,
                transition,
            } => self.state.trigger(
                d,
                presentation,
                slide,
                index.map(|i| i as usize),
                playlist_item,
                step.map(|k| k as usize),
                transition.as_ref(),
            ),
            Command::Next => self.state.step(d, 1).map(|_| ()),
            Command::Prev => self.state.step(d, -1).map(|_| ()),
            Command::TriggerPlaylistItem { playlist, item } => {
                self.state.trigger_playlist_item(d, playlist, item)
            }
            Command::ClearLayer { layer } => {
                if layer == Layer::Captions {
                    asked = self.ask(Ask::ClearCaptions);
                }
                self.state.clear_layer(d, layer)
            }
            Command::RestoreLayer { layer } => self.state.restore_layer(d, layer),
            Command::ClearAll => {
                self.state.clear_all(d);
                // Every delayed action, a macro's too (see `crate::show`'s module docs).
                self.state.pending.clear();
                Ok(())
            }
            Command::ClearGroup { id } => self.state.clear_group(d, id),
            Command::SetLook { look } => self.state.set_look(d, look),
            Command::SetClockFormat {
                use_24_hour,
                seconds,
            } => {
                let mut f = self.state.clock;
                f.use_24_hour = use_24_hour.unwrap_or(f.use_24_hour);
                f.seconds = seconds.unwrap_or(f.seconds);
                if f != self.state.clock {
                    self.state.clock = f;
                    let root = d.root.clone();
                    let saved = tokio::task::spawn_blocking(move || {
                        crate::show::save_clock_format(&root, f)
                    })
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|r| r);
                    if let Err(e) = saved {
                        tracing::warn!("the clock format is not saved for the next start: {e:#}");
                    }
                }
                Ok(())
            }
            Command::TriggerMedia {
                asset,
                layer,
                transition,
            } => self
                .state
                .trigger_media(d, asset, layer, transition.as_ref()),
            Command::TriggerLiveSource { source, transition } => {
                self.state
                    .trigger_live_source(d, &source, transition.as_ref())
            }
            Command::SetScreensEnabled { role, enabled } => {
                self.state.screens_enabled.set(role, enabled);
                Ok(())
            }
            Command::SetStageLayout { screen, layout } => {
                let Some(sc) = d.screens.iter().find(|s| s.id == screen) else {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("screen {} not found", screen.0),
                    ));
                };
                if !matches!(sc.kind, model::ScreenKind::Stage) {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        format!("screen {:?} is not a stage screen", sc.name),
                    ));
                }
                if let Some(l) = layout
                    && !d.content.stage_layouts.iter().any(|x| x.id == l)
                {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("stage layout {} not found", l.0),
                    ));
                }
                // A temporary switch, until the next look change (not stored).
                self.state.stage_layouts.retain(|(s, _)| *s != Some(screen));
                if let Some(l) = layout {
                    self.state.stage_layouts.push((Some(screen), l));
                }
                Ok(())
            }
            Command::StageMessage { text, flash } => {
                if text.trim().is_empty() {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        "the stage message is empty",
                    ));
                }
                if text.chars().count() > MAX_STAGE_MESSAGE {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        format!("the stage message is longer than {MAX_STAGE_MESSAGE} characters"),
                    ));
                }
                self.state.stage_message = Some(crate::stage::StageMessage {
                    text,
                    flash,
                    shown_at: Instant::now(),
                });
                Ok(())
            }
            Command::StageMessageClear => {
                self.state.stage_message = None;
                Ok(())
            }
            Command::IdentifyScreens { enabled } => {
                self.state.identify = enabled;
                self.identify_until = enabled.then(|| Instant::now() + IDENTIFY_FOR);
                Ok(())
            }
            Command::SetTestPattern { screen, pattern } => {
                if !d.screens.iter().any(|s| s.id == screen) {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("screen {} not found", screen.0),
                    ));
                }
                match pattern {
                    Some(p) => {
                        self.state.test_patterns.insert(screen, p);
                    }
                    None => {
                        self.state.test_patterns.remove(&screen);
                    }
                }
                Ok(())
            }
            Command::SetOption {
                continuous_playlist,
            } => {
                if let Some(c) = continuous_playlist {
                    self.state.options.continuous_playlist = c;
                }
                Ok(())
            }
            Command::ReloadData => return self.reload().await,
            Command::TimerStart { timer } => {
                self.state.timer(d, timer, TimerOp::Start, Clock::now())
            }
            Command::TimerStop { timer } => self.state.timer(d, timer, TimerOp::Stop, Clock::now()),
            Command::TimerReset { timer } => {
                self.state.timer(d, timer, TimerOp::Reset, Clock::now())
            }
            Command::TimerSet {
                timer,
                seconds,
                time_of_day,
            } => match (seconds, time_of_day) {
                (Some(s), None) => self.state.timer(d, timer, TimerOp::Set(s), Clock::now()),
                (None, Some(t)) => self
                    .state
                    .timer(d, timer, TimerOp::TimeOfDay(t), Clock::now()),
                _ => Err(ShowError::BadRequest(
                    "give exactly one of `seconds` and `timeOfDay`".into(),
                )),
            },
            Command::TimerAdjust {
                timer,
                delta_seconds,
            } => self
                .state
                .timer(d, timer, TimerOp::Adjust(delta_seconds), Clock::now()),
            Command::PropShow { prop } => self.state.show_prop(d, prop),
            Command::PropHide { prop } => {
                if !d.content.props.iter().any(|p| p.id == prop) {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("prop {} not found", prop.0),
                    ));
                }
                self.state.hide_prop(d, prop);
                Ok(())
            }
            Command::PropToggle { prop } => self.state.toggle_prop(d, prop),
            Command::TriggerMacro { macro_id } => {
                self.state.trigger_macro(d, macro_id, Clock::now())
            }
            Command::MessageShow { message, tokens } => self.state.show_message(d, message, tokens),
            Command::MessageHide { message } => {
                if let Some(id) = message
                    && !d.content.messages.iter().any(|m| m.id == id)
                {
                    return Err(ApiError::new(
                        ErrorCode::NotFound,
                        format!("message {} not found", id.0),
                    ));
                }
                self.state.hide_message(d, message);
                Ok(())
            }
            Command::MediaPlay { layer }
            | Command::MediaPause { layer }
            | Command::MediaToggle { layer }
            | Command::MediaSeek { layer, .. }
            | Command::MediaSkip { layer, .. }
            | Command::MediaRestart { layer }
            | Command::MediaStop { layer } => {
                self.transport(d, &command, layer).map(|on| asked = on)
            }
            Command::MediaSetLoop { looping, layer } => self.set_loop(layer, looping),
            Command::AudioNext => self.state.audio_step(d, 1).map(|_| ()),
            Command::AudioPrev => {
                let now = Instant::now();
                let restart = (self.state.audio.as_ref())
                    .and_then(|m| self.play_now(m.play?))
                    .filter(|a| a.position_at(now) > 3.0);
                match restart {
                    Some(a) => {
                        asked = self.tell_play(a.play, TransportOp::Restart);
                        Ok(())
                    }
                    None => self.state.audio_step(d, -1).map(|_| ()),
                }
            }
            Command::SetAudioOptions { shuffle, repeat } => {
                self.state.set_audio_options(shuffle, repeat);
                Ok(())
            }
            Command::SetVolume {
                target,
                layer,
                output,
                db,
            } => {
                if !db.is_finite() {
                    return Err(ApiError::new(ErrorCode::BadRequest, "db must be a number"));
                }
                self.set_level(target, layer, output, Some(db), None)
            }
            Command::SetMute {
                target,
                layer,
                output,
                muted,
            } => self.set_level(target, layer, output, None, Some(muted)),
            Command::AudioInput {
                input,
                on,
                level_db,
            } => self.state.audio_input(d, input, on, level_db),
            Command::PlayTestTone { frequency, seconds } => {
                let f = frequency.unwrap_or(1000.0);
                let secs = seconds.unwrap_or(2.0);
                if !f.is_finite() || !(20.0..=20_000.0).contains(&f) {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        "frequency must be 20 – 20000 Hz",
                    ));
                }
                if !secs.is_finite() || !(0.0..=30.0).contains(&secs) {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        "seconds must be 0 – 30",
                    ));
                }
                asked = self.ask(Ask::Tone(f, secs));
                Ok(())
            }
            Command::TriggerVideoInput { input } => {
                self.state.trigger_video_input(d, input, None, None, None)
            }
            Command::SetTransitionOverride { layer, transition } => {
                if !layer.is_visual() {
                    return Err(ApiError::new(
                        ErrorCode::BadRequest,
                        format!("{layer:?} has no transitions"),
                    ));
                }
                match transition {
                    Some(t) => {
                        self.state.transition_overrides.insert(layer, t);
                    }
                    None => {
                        self.state.transition_overrides.remove(&layer);
                    }
                }
                Ok(())
            }
            Command::SubscribePreview { .. } | Command::UnsubscribePreview { .. } => {
                return Err(ApiError::new(
                    ErrorCode::WsOnly,
                    "preview subscriptions need the WebSocket",
                ));
            }
            Command::PrefetchThumbnails { .. } => {
                return Err(ApiError::new(
                    ErrorCode::Internal,
                    "prefetchThumbnails is handled by the API layer",
                ));
            }
        };
        // A command that cleared a slide layer cancels that slide's delayed actions.
        for (layer, was, now) in [
            (Layer::Slide, before.slide, self.state.slide),
            (
                Layer::Announcements,
                before.announcements,
                self.state.announcements,
            ),
        ] {
            if was.is_some() && now.is_none() {
                let origin = crate::show::ActionOrigin::Slide(layer);
                self.state.cancel_pending(|o| o == origin);
            }
        }
        // Capture and communication actions the command ran (also when it failed half way).
        let effects = std::mem::take(&mut self.state.effects);
        self.perform(effects);
        r?;
        // (The show state remembers a slide's and a track's playlist, not a video's.)
        if let Command::TriggerPlaylistItem { playlist, .. } = &command {
            self.shared
                .playlist_use
                .used(&[playlist.0], chrono::Local::now().date_naive());
        }
        Ok(self.settle(&before).or(asked))
    }

    fn ask(&self, ask: Ask) -> Option<On> {
        self.shared.display.ask_for_actor(ask).map(On::Answer)
    }

    fn tell_play(&self, play: u64, op: TransportOp) -> Option<On> {
        self.shared.display.transport(play, op).map(On::Answer)
    }

    /// Runs the delayed actions that are due (see [`crate::show`]'s module docs), as a command
    /// would.
    async fn run_due(&mut self) {
        let data = self.shared.data();
        let before = self.state.clone();
        self.state.run_due(&data, Instant::now());
        drop(data);
        let effects = std::mem::take(&mut self.state.effects);
        self.perform(effects);
        self.settle(&before);
        self.save_look().await;
    }

    /// After a change of the state from `before`: the display gets it. `None`: nothing changed
    /// that isn't on already.
    fn settle(&mut self, before: &ShowState) -> Option<On> {
        self.want_media(before);
        self.turn_on_inputs();
        let on = if self.state != *before {
            self.publish()
        } else if self.untold.is_some() {
            On::Show(self.seq)
        } else {
            if self.position_key(Instant::now()) != self.last_position {
                // A command answers with a fresh transport position.
                self.broadcast();
            }
            return None;
        };
        // A presentation that just became the navigation position: tell the operator about
        // its missing media (once per presentation; file checks off the actor).
        if let Some(id) = self.state.position.map(|p| p.presentation)
            && Some(id) != before.position.map(|p| p.presentation)
        {
            let sh = self.shared.clone();
            tokio::task::spawn_blocking(move || sh.announce_presentation_media(id));
        }
        // Cantor Live: another presentation (or playlist item) on the screens may give the
        // desk's recording an automatic marker ([`crate::cantor::markers`]).
        let shown = |s: &ShowState| {
            s.slide
                .as_ref()
                .map(|l| (l.presentation, l.playlist.as_ref().map(|p| p.item)))
        };
        if let Some(now) = self.state.slide.as_ref()
            && shown(&self.state) != shown(before)
            && self.shared.cantor.auto_markers_wanted()
        {
            let at = Instant::now();
            let cue =
                crate::desk::cue_of(&self.shared.data(), now.presentation, now.playlist.as_ref());
            if let Some(cue) = cue {
                let sh = self.shared.clone();
                tokio::task::spawn_blocking(move || sh.cantor.show_cue(&cue, at));
            }
        }
        Some(on)
    }

    /// Performs a command's capture and communication actions (see [`crate::show`]'s module
    /// docs) one after the other, in list order, on a blocking thread of their own; a failure
    /// is announced to the operator and the next one runs all the same.
    fn perform(&self, effects: Vec<model::ActionKind>) {
        if effects.is_empty() {
            return;
        }
        let sh = self.shared.clone();
        tokio::task::spawn_blocking(move || {
            for e in effects {
                let failed = match &e {
                    model::ActionKind::Communication {
                        protocol,
                        address,
                        message,
                        method,
                    } => crate::communication::send(*protocol, address, message, *method)
                        .err()
                        .map(|why| {
                            // Never the whole address: it may hold a device's secrets.
                            let to = crate::communication::shown(*protocol, address);
                            format!("Sending to {to} failed: {why}")
                        }),
                    model::ActionKind::Capture { operation } => {
                        (sh.switcher.capture(operation).err())
                            .map(|e| format!("The capture action failed: {}", e.message))
                    }
                    _ => None,
                };
                if let Some(msg) = failed {
                    tracing::info!("{msg}");
                    sh.notice(NoticeLevel::Warning, msg);
                }
            }
        });
    }

    /// Media just triggered that isn't on this box yet (a show box's, or one a restore brings
    /// back) is copied now (before the scheduled media still missing); until it is here the cue behaves like missing media,
    /// and the operator is told it is still copying.
    fn want_media(&self, before: &ShowState) {
        let new = |now: &Option<crate::show::LiveMedia>, was: &Option<crate::show::LiveMedia>| {
            now.as_ref()
                .filter(|m| was.as_ref().map(|w| (w.asset, w.play)) != Some((m.asset, m.play)))
                .map(|m| m.asset)
        };
        let assets: Vec<model::MediaAssetId> = [
            new(&self.state.media, &before.media),
            new(&self.state.slide_media, &before.slide_media),
            new(&self.state.audio, &before.audio),
        ]
        .into_iter()
        .flatten()
        .collect();
        if assets.is_empty() {
            return;
        }
        let here = self.shared.codex_is_host();
        for name in crate::codex::mirror::want(&*self.shared, &assets) {
            let (from, to) = if here && self.shared.library.cloud.active() {
                ("coming from the cloud", "")
            } else {
                ("still copying", " to this box")
            };
            self.shared.notice_keyed(
                NoticeLevel::Warning,
                format!("“{name}” is {from}{to}: it plays once it is here (trigger it again then)"),
                Some(format!("copying:{name}")),
            );
        }
    }

    /// A play can't be opened: its layer is treated as missing media; an audio playlist goes on
    /// with its next item (at most one round of it).
    fn failed(&mut self, play: u64) {
        self.state.continues.remove(&play);
        let slots = [
            &mut self.state.media,
            &mut self.state.slide_media,
            &mut self.state.audio,
        ];
        let Some(m) = (slots.into_iter().flatten()).find(|m| m.play == Some(play)) else {
            return;
        };
        m.play = None;
        if self.state.audio.as_ref().is_some_and(|m| m.play.is_none())
            && self.state.audio_playlist.is_some()
        {
            let data = self.shared.data();
            if self.skipped < self.state.audio_items(&data).len()
                && matches!(self.state.audio_step(&data, 1), Ok(true))
            {
                self.skipped += 1;
            }
        }
        // Whoever waits for this play waits for what took its place.
        let with = self.brought.get(&play).copied();
        let on = self.publish();
        for w in &mut self.waiting {
            if with.is_some_and(|s| w.on == On::Show(s)) {
                w.on = on;
            }
        }
    }

    /// Turns on the audio inputs whose mode became On (Off, and the Auto modes, not supported
    /// yet, do nothing).
    fn turn_on_inputs(&mut self) {
        let mode_on = crate::audio_inputs::mode_on(&self.shared.data());
        for id in mode_on.difference(&self.inputs_mode_on) {
            self.state.audio_inputs.entry(*id).or_default().on = true;
        }
        self.inputs_mode_on = mode_on;
    }

    /// Validates, persists and applies a change of the audio inputs (see
    /// [`crate::audio_inputs`]): the documents are written atomically, swapped in, and the
    /// devices follow.
    async fn change_audio_inputs(
        &mut self,
        op: crate::audio_inputs::AudioInputOp,
    ) -> Result<Applied<crate::audio_inputs::AudioInputResult>, ConfigError> {
        let data = self.shared.data();
        let plan = crate::audio_inputs::plan(&data, op)?;
        if plan.writes.is_empty() {
            return Ok((None, Vec::new(), plan.result));
        }
        let root = data.root.clone();
        let writes = plan.writes.clone();
        tokio::task::spawn_blocking(move || crate::store::apply(&root, &writes))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| match e {
                crate::store::StoreError::TooNew(m) => ApiError::new(ErrorCode::Conflict, m),
                crate::store::StoreError::Io(e) => ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the audio input failed: {e:#}"),
                ),
            })?;
        let new = Arc::new(data.with_audio_inputs(plan.audio_inputs, plan.bindings));
        self.state.follow_inputs(&new);
        self.shared.set_data(new);
        self.turn_on_inputs();
        let on = self.publish();
        Ok((Some(on), plan.changes, plan.result))
    }

    /// `setVolume` / `setMute`.
    fn set_level(
        &mut self,
        target: VolumeTarget,
        layer: Option<Layer>,
        output: Option<model::OutputId>,
        db: Option<f64>,
        muted: Option<bool>,
    ) -> Result<(), ShowError> {
        let levels = self.state.playout.levels.get_or_insert_default();
        match target {
            VolumeTarget::Master => levels.set_master(db, muted),
            VolumeTarget::Layer => {
                let l = layer.ok_or_else(|| ShowError::BadRequest("give `layer`".into()))?;
                if !levels.set_layer(l, db, muted) {
                    return Err(ShowError::BadRequest(format!(
                        "the {l:?} layer has no sound (audio, media, slide or videoInput)"
                    )));
                }
            }
            VolumeTarget::Output => {
                let id = output.ok_or_else(|| ShowError::BadRequest("give `output`".into()))?;
                if !self.shared.data().outputs.iter().any(|b| b.id == id) {
                    return Err(ShowError::NotFound(format!("output {} not found", id.0)));
                }
                levels.set_output(id, db, muted);
            }
            VolumeTarget::AudioInputs => levels.set_inputs(db, muted),
        }
        Ok(())
    }

    /// Play `id` as the display last said (`None`: it isn't open); one that goes on for
    /// another and isn't open yet is still that one.
    fn play_now(&self, id: u64) -> Option<PlayNow> {
        let of = |id| self.plays.iter().find(|p| p.play == id).copied();
        of(id).or_else(|| of(self.state.continues.get(&id)?.from))
    }

    /// The layer a transport command acts on and its play: the given layer, else the transport
    /// target.
    fn transport_target(&self, layer: Option<Layer>) -> Option<(Layer, u64)> {
        let layers = match layer {
            Some(l) => vec![l],
            None => vec![Layer::Slide, Layer::Media, Layer::Audio],
        };
        layers.into_iter().find_map(|l| {
            let m = match l {
                Layer::Audio => self.state.audio.as_ref(),
                l => self.state.layer_media(l),
            };
            Some((l, m?.play?))
        })
    }

    /// [`Actor::transport_target`], or why there is none.
    fn target(&self, layer: Option<Layer>) -> Result<(Layer, u64), ShowError> {
        if let Some(l) = layer
            && !matches!(l, Layer::Media | Layer::Slide | Layer::Audio)
        {
            return Err(ShowError::BadRequest(format!(
                "no transport on the {l:?} layer (media, slide or audio)"
            )));
        }
        self.transport_target(layer).ok_or_else(|| {
            ShowError::Conflict(match layer {
                None | Some(Layer::Audio) => "nothing is playing".into(),
                _ => "no video is live".into(),
            })
        })
    }

    /// Applies a transport command (`mediaPlay`, `mediaSeek`, ...).
    fn transport(
        &mut self,
        data: &ShowData,
        command: &Command,
        layer: Option<Layer>,
    ) -> Result<Option<On>, ShowError> {
        let (layer, play) = self.target(layer)?;
        let op = match command {
            Command::MediaPlay { .. } => TransportOp::Play,
            Command::MediaPause { .. } => TransportOp::Pause,
            Command::MediaToggle { .. } => TransportOp::Toggle,
            Command::MediaRestart { .. } => TransportOp::Restart,
            Command::MediaSeek { seconds, .. } | Command::MediaSkip { seconds, .. }
                if !seconds.is_finite() =>
            {
                return Err(ShowError::BadRequest("seconds must be a number".into()));
            }
            Command::MediaSeek { seconds, .. } => TransportOp::Seek(*seconds),
            Command::MediaSkip { seconds, .. } => TransportOp::Skip(*seconds),
            _ => return self.state.clear_layer(data, layer).map(|()| None),
        };
        Ok(self.tell_play(play, op))
    }

    /// `mediaSetLoop`: the play continues under a new play ID with the new repeat; until that
    /// one is open, the old one plays on (see [`crate::follow`]).
    fn set_loop(&mut self, layer: Option<Layer>, looping: bool) -> Result<(), ShowError> {
        let (layer, play) = self.target(layer)?;
        let now = Instant::now();
        let p = self.play_now(play);
        let (at, paused) = p.map_or((0.0, false), |p| {
            (p.position_at(now), p.state == PlaybackState::Paused)
        });
        if let Some((_, new)) = self.state.set_loop(layer, looping, at, paused)?
            && let Some(p) = p
            && let Some(c) = self.state.continues.get_mut(&new)
        {
            // (Not one that isn't open yet itself.)
            c.from = p.play;
        }
        Ok(())
    }

    /// What follows from what plays: end behaviours (clear the layer, mark ended), the audio
    /// playlist's next item.
    fn follow_plays(&mut self) {
        let before = self.state.clone();
        let of = |play: Option<u64>| self.plays.iter().find(|p| Some(p.play) == play).copied();
        // The audio layer: at the end, the next playlist item (or the layer clears).
        if let Some(a) = of(self.state.audio.as_ref().and_then(|m| m.play))
            && a.state == PlaybackState::Stopped
        {
            let data = self.shared.data();
            let advanced = self.state.audio_playlist.is_some()
                && matches!(self.state.audio_step(&data, 1), Ok(true));
            if !advanced {
                self.state.audio = None;
                self.state.audio_playlist = None;
                self.state
                    .record_change(Layer::Audio, model::Transition::CUT);
            }
        }
        for layer in [Layer::Media, Layer::Slide] {
            let Some(m) = self.state.layer_media(layer).cloned() else {
                continue;
            };
            let Some(v) = of(m.play) else { continue };
            let ended = v.state == PlaybackState::Stopped;
            if ended && !m.ended {
                match m.playback.end_behavior {
                    model::EndBehavior::Clear | model::EndBehavior::FadeToClear => {
                        // The screens already show nothing there: no transition.
                        match layer {
                            Layer::Media => self.state.media = None,
                            _ => self.state.slide_media = None,
                        }
                        self.state.record_change(layer, model::Transition::CUT);
                    }
                    _ => {
                        if let Some(s) = self.state.layer_media_mut(layer) {
                            s.ended = true;
                        }
                    }
                }
            } else if !ended
                && m.ended
                && let Some(s) = self.state.layer_media_mut(layer)
            {
                s.ended = false;
            }
        }
        if self.state != before {
            self.publish();
        }
    }

    /// While something plays its position is broadcast, at most every [`POSITION_REFRESH`]; the
    /// files of the shown media are looked at.
    fn media_tick(&mut self) {
        let display = &self.shared.display;
        if self.looked.elapsed() >= FILES || display.files_missing() {
            self.looked = Instant::now();
            display.look_at_files();
        }
        if self.plays.is_empty() {
            if self.last_position.take().is_some() {
                self.broadcast();
            }
            return;
        }
        // Only while it moves (or its state changed).
        if self.position_key(Instant::now()) != self.last_position {
            self.broadcast();
        }
    }

    /// (play, state, position in tenths) of the transport target and the audio layer.
    fn position_key(&self, now: Instant) -> Option<(u64, PlaybackState, i64)> {
        let key = |p: PlayNow| {
            let position = (p.position_at(now) * 10.0).round() as i64;
            (p.play, p.state, position)
        };
        let of = |m: Option<&crate::show::LiveMedia>| self.play_now(m?.play?).map(key);
        let v = of(self.state.slide_media.as_ref()).or(of(self.state.media.as_ref()));
        let a = of(self.state.audio.as_ref());
        match (v, a) {
            (Some(v), Some(a)) => Some((
                v.0 ^ a.0.rotate_left(32),
                if v.1 == PlaybackState::Playing {
                    v.1
                } else {
                    a.1
                },
                v.2 * 100_000 + a.2,
            )),
            (v, a) => v.or(a),
        }
    }

    /// Turns `identify` off once its time is up.
    fn expire_identify(&mut self) {
        if let Some(t) = self.identify_until
            && Instant::now() >= t
        {
            self.identify_until = None;
            if self.state.identify {
                self.state.identify = false;
                self.publish();
            }
        }
    }

    /// Saves the live look for the next start when a command changed it (`setLook`, a slide's
    /// look action). A failed save is logged (once per change); the look stays live.
    async fn save_look(&mut self) {
        let look = self.state.look;
        if look == self.saved_look {
            return;
        }
        self.saved_look = look;
        let root = self.shared.data().root.clone();
        let saved = tokio::task::spawn_blocking(move || crate::show::save_live_look(&root, look))
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
        if let Err(e) = saved {
            tracing::warn!("the live look is not saved for the next start: {e:#}");
        }
    }

    /// Validates, persists and applies a configuration change (see [`crate::config`]).
    async fn configure(&mut self, op: ConfigOp) -> Result<Applied<ConfigResult>, ConfigError> {
        let data = self.shared.data();
        if let ConfigOp::DeleteLook { id, .. } = &op
            && self.state.look == Some(*id)
        {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "this look is live; make another look live first",
            )
            .into());
        }
        let plan = crate::config::plan(&data, &self.shared.display.status().displays, op)?;
        if plan.writes.is_empty() {
            return Ok((None, Vec::new(), plan.result));
        }
        let root = data.root.clone();
        let writes = plan.writes.clone();
        tokio::task::spawn_blocking(move || crate::store::apply(&root, &writes))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| match e {
                crate::store::StoreError::TooNew(m) => ApiError::new(ErrorCode::Conflict, m),
                crate::store::StoreError::Io(e) => ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the configuration failed: {e:#}"),
                ),
            })?;
        let mut new = data.with_config(plan.screens, plan.looks, plan.masks, plan.outputs);
        let audio_inputs = plan.audio_inputs.is_some();
        if let Some((inputs, bindings)) = plan.audio_inputs {
            new = new.with_audio_inputs(inputs, bindings);
        }
        let new = Arc::new(new);
        // Only the configuration changed: a held copy of a deleted live slide stays on screen.
        self.state.revalidate_config(&new);
        if audio_inputs {
            self.state.follow_inputs(&new);
        }
        // A saved edit of the live look plays the look's transition, like making it live. The
        // state carrying it goes out with the new data, so the render that shows the edit plays
        // it.
        if let Some(live) = self.state.look
            && plan
                .changes
                .iter()
                .any(|(k, id, _)| *k == DocumentKind::Look && *id == live.0)
        {
            let t = new
                .looks
                .iter()
                .find(|l| l.id == live)
                .and_then(|l| l.transition.clone())
                .unwrap_or(model::Transition::CUT);
            self.state.record_look_change(t);
        }
        self.shared.set_data(new);
        if audio_inputs {
            self.turn_on_inputs();
        }
        let on = self.publish();
        Ok((Some(on), plan.changes, plan.result))
    }

    /// Validates, persists and applies a change of the video inputs (see [`crate::inputs`]):
    /// a live input follows its new binding at once.
    async fn change_inputs(
        &mut self,
        op: crate::inputs::InputOp,
    ) -> Result<Applied<crate::inputs::InputResult>, ConfigError> {
        let data = self.shared.data();
        let plan = crate::inputs::plan(&data, op)?;
        if plan.writes.is_empty() {
            return Ok((None, Vec::new(), plan.result));
        }
        let root = data.root.clone();
        let writes = plan.writes.clone();
        tokio::task::spawn_blocking(move || crate::store::apply(&root, &writes))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| match e {
                crate::store::StoreError::TooNew(m) => ApiError::new(ErrorCode::Conflict, m),
                crate::store::StoreError::Io(e) => ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the video input failed: {e:#}"),
                ),
            })?;
        let new = Arc::new(data.with_inputs(plan.video_inputs, plan.input_bindings));
        self.state.follow_inputs(&new);
        self.shared.set_data(new);
        let on = self.publish();
        Ok((Some(on), plan.changes, plan.result))
    }

    /// Saves the show settings (this box's document) and swaps them in.
    async fn change_settings(&mut self, mut settings: model::ShowSettings) -> Result<On, ApiError> {
        let data = self.shared.data();
        settings.schema_version = model::SCHEMA_VERSION;
        let write = crate::store::DocWrite::put(&settings)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        let root = data.root.clone();
        tokio::task::spawn_blocking(move || crate::store::apply(&root, &[write]))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| match e {
                crate::store::StoreError::TooNew(m) => ApiError::new(ErrorCode::Conflict, m),
                crate::store::StoreError::Io(e) => ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the settings failed: {e:#}"),
                ),
            })?;
        self.shared.set_data(Arc::new(data.with_settings(settings)));
        Ok(self.publish())
    }

    /// Saves the audio device's settings; the device is reopened when it changed, a new master
    /// gain is set.
    async fn change_audio_device(
        &mut self,
        device: model::AudioDeviceConfig,
    ) -> Result<On, ApiError> {
        let data = self.shared.data();
        let write = crate::store::DocWrite::put(&device)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        let root = data.root.clone();
        tokio::task::spawn_blocking(move || crate::store::apply(&root, &[write]))
            .await
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("saving failed: {e}")))?;
        self.follow_device(&data.audio_device, &device);
        (self.shared).set_data(Arc::new(data.with_audio_device(device)));
        Ok(self.publish())
    }

    /// A new master gain in the audio device's settings is the master's level.
    fn follow_device(&mut self, old: &model::AudioDeviceConfig, new: &model::AudioDeviceConfig) {
        if old.master_gain_db != new.master_gain_db {
            let levels = self.state.playout.levels.get_or_insert_default();
            levels.set_master(Some(new.master_gain_db), None);
        }
    }

    /// Swaps in a change of the active collection (see [`CollectionUpdate`]); the Codex
    /// writer has written it and sends the events.
    fn collection(&mut self, update: CollectionUpdate) -> Result<Option<On>, ApiError> {
        let data = self.shared.data();
        match update {
            CollectionUpdate::Content(change)
                if change.media_only()
                    && !crate::show::uses_assets(&self.state, &data, &change.asset_ids()) =>
            {
                // Media nothing live uses (an upload, a probe, a relink): the documents are
                // swapped in without a new content generation, so no screen re-renders (frame
                // pacing during a show) and the state, unchanged, isn't sent again.
                return Ok(self.swap(data.with_media(&change)));
            }
            CollectionUpdate::Content(change) => {
                let new = Arc::new(data.with_content(&change));
                self.shared.set_data(new.clone());
                let before = self.state.clone();
                self.state.revalidate_edit(&data, &new);
                if self.state != before {
                    tracing::debug!("show state followed a content edit");
                }
            }
            CollectionUpdate::ShowDocs {
                timers,
                props,
                messages,
                stage_layouts,
            } => {
                let new = Arc::new(data.with_show_docs(timers, props, messages, stage_layouts));
                self.shared.set_data(new.clone());
                self.state.revalidate_show_docs(&new);
            }
            CollectionUpdate::Actions {
                macros,
                clear_groups,
            } => {
                // Nothing on screen depends on them: the state stays as it is.
                return Ok(self.swap(data.with_actions(macros, clear_groups)));
            }
            CollectionUpdate::Transept { scenes, titles } => {
                // Transept takes them (`Shared::set_data`); nothing Vesper draws uses them.
                return Ok(self.swap(data.with_transept(scenes, titles)));
            }
            CollectionUpdate::Mirror(content) => {
                let new = Arc::new(data.with_collection(content));
                self.shared.set_data(new.clone());
                self.state.revalidate_edit(&data, &new);
            }
            CollectionUpdate::Switch(to) => {
                let codex = self.shared.codex();
                let (codex, content) =
                    codex.switched(to, data.content.clone()).ok_or_else(|| {
                        ApiError::new(
                            ErrorCode::NotFound,
                            format!("collection {to} is not in the Codex"),
                        )
                    })?;
                let new = Arc::new(data.with_collection(content));
                self.shared.set_both(new.clone(), Arc::new(codex));
                self.shared.reset_announced();
                self.state.revalidate(&new);
            }
        }
        // Re-render: the live slide's content may have changed (its fingerprint includes the
        // content generation, which every change but the media-only one above renews). Media
        // that left the show stops playing.
        Ok(Some(self.publish()))
    }

    /// New documents for a state that stays as it is.
    fn swap(&self, data: ShowData) -> Option<On> {
        let data = Arc::new(data);
        self.shared.set_data(data.clone());
        self.shared.display.set_data(data);
        None
    }

    /// Timers: a change of any timer's run state (one expired) broadcasts the state at once;
    /// while timers run, their values go out as `timerTick` at most once a second.
    fn timer_tick(&mut self) {
        let data = self.shared.data();
        if data.content.timers.is_empty() {
            return;
        }
        let states = self.state.timers.states(&data.content.timers, Clock::now());
        let key: Vec<TimerRunState> = states.iter().map(|t| t.state).collect();
        if key != self.timer_key {
            self.broadcast();
            return;
        }
        // Counting, or a stopped countdown-to-time timer (it shows the time left from now).
        let moving: Vec<bool> = data
            .content
            .timers
            .iter()
            .zip(&states)
            .map(|(t, s)| {
                matches!(s.state, TimerRunState::Running | TimerRunState::Overrun)
                    || (s.state == TimerRunState::Stopped && self.state.timers.moves(t))
            })
            .collect();
        if !moving.iter().any(|m| *m) || self.last_tick.elapsed() < TIMER_TICK {
            return;
        }
        self.last_tick = Instant::now();
        let ticks = states
            .into_iter()
            .zip(moving)
            .filter_map(|(t, m)| m.then_some(t))
            .map(|t| protocol::TimerTick {
                id: t.id,
                state: t.state,
                current_seconds: t.current_seconds,
                display: t.display,
            })
            .collect();
        let _ = self
            .shared
            .events
            .send(Arc::new(ServerMessage::TimerTick { timers: ticks }));
    }

    /// Sends the state to the display; the clients are told when it is on.
    fn publish(&mut self) -> On {
        self.state.prune_continues();
        self.seq = self.shared.publish(self.state.clone());
        let plays: Vec<u64> = [
            &self.state.media,
            &self.state.slide_media,
            &self.state.audio,
        ]
        .into_iter()
        .filter_map(|m| m.as_ref()?.play)
        .collect();
        self.brought.retain(|p, _| plays.contains(p));
        for p in plays {
            self.brought.entry(p).or_insert(self.seq);
        }
        self.untold.get_or_insert_with(Instant::now);
        On::Show(self.seq)
    }

    /// Builds and sends a new revision of the full state.
    fn broadcast(&mut self) {
        self.untold = None;
        self.note_song_use();
        self.note_last_used();
        self.revision += 1;
        let state = self.build();
        self.captions_key = state.captions.clone();
        self.timer_key = state.timers.iter().map(|t| t.state).collect();
        self.last_position = self.position_key(Instant::now());
        self.status = StatusKey::of(&state);
        self.counters = counters(&state);
        self.last_broadcast = Instant::now();
        if let Some(tx) = &self.state_tx {
            tx.send_replace(Arc::new(StateSnapshot {
                revision: self.revision,
                state,
            }));
        }
    }

    /// Logs a song on the slide layer as used (one use per service: [`crate::ccli`]).
    fn note_song_use(&self) {
        let Some(s) = &self.state.slide else { return };
        let data = self.shared.data();
        let Some(p) = data.content.presentation(s.presentation) else {
            return;
        };
        let service = s
            .playlist
            .as_ref()
            .and_then(|c| data.content.playlists.get(&c.playlist))
            .map(|n| n.name.clone());
        let screens = self.shared.switcher.screens();
        self.shared.ccli.observe(
            Some(crate::ccli::Live {
                presentation: p,
                service,
                projected: self.state.screens_enabled.audience,
                streamed: screens.streaming,
                recorded: screens.recording,
            }),
            chrono::Local::now(),
        );
    }

    /// Notes the presentations and playlists live now for the lists' "Last used" (see
    /// [`crate::last_used`]): the slide and announcements layers' presentations and the
    /// playlists they were triggered from, the audio layer's playlist, and the media,
    /// slide-media and audio layers' assets.
    fn note_last_used(&self) {
        let s = &self.state;
        let mut live: Vec<uuid::Uuid> = Vec::with_capacity(5);
        for l in [&s.slide, &s.announcements].into_iter().flatten() {
            live.push(l.presentation.0);
            if let Some(c) = &l.playlist {
                live.push(c.playlist.0);
            }
        }
        if let Some(c) = &s.audio_playlist {
            live.push(c.playlist.0);
        }
        // The media, slide-media and audio layers' assets (the media lists' "Last used").
        for m in [&s.media, &s.slide_media, &s.audio].into_iter().flatten() {
            live.push(m.asset.0);
        }
        let at = crate::auth::rfc3339(std::time::SystemTime::now(), true);
        self.shared.last_used.observe(&live, &at);
    }

    fn refresh_status(&mut self) {
        let state = self.build();
        let key = StatusKey::of(&state);
        // Output errors become notices once per new error text.
        for (old, new) in self.status.screens.iter().zip(&key.screens) {
            for ((_, od, _), (ns, nd, _)) in old.2.iter().zip(&new.2) {
                if *ns == OutputStatus::Error && nd != od {
                    self.shared.notice(
                        NoticeLevel::Error,
                        format!("output error: {}", nd.as_deref().unwrap_or("?")),
                    );
                }
            }
        }
        let stale =
            self.last_broadcast.elapsed() >= COUNTER_REFRESH && counters(&state) != self.counters;
        if self.status.differs(&key) || state.captions != self.captions_key || stale {
            self.broadcast();
        }
    }

    async fn reload(&mut self) -> Result<Option<On>, ApiError> {
        let old = self.shared.data();
        let root = old.root.clone();
        let name = self.shared.auth.identity().name;
        // Through the Codex: old-layout documents written into the data folder since (an
        // import) move into the active collection first.
        let lib = self.shared.library.clone();
        let (new, codex) =
            tokio::task::spawn_blocking(move || crate::codex::load(&root, &name, &lib))
                .await
                .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
                .map_err(|e| ApiError::new(ErrorCode::Internal, format!("reload failed: {e:#}")))?;
        let active = codex.active;
        let codex = Arc::new(codex);
        let mut changes = Vec::new();
        let (old_hashes, new_hashes) = (old.doc_hashes(), new.doc_hashes());
        for (key, h) in &new_hashes {
            match old_hashes.get(key) {
                None => changes.push((key.0, key.1, DocumentChange::Added)),
                Some(o) if o != h => changes.push((key.0, key.1, DocumentChange::Changed)),
                _ => {}
            }
        }
        for key in old_hashes.keys() {
            if !new_hashes.contains_key(key) {
                changes.push((key.0, key.1, DocumentChange::Removed));
            }
        }
        let new = Arc::new(new);
        self.shared.set_both(new.clone(), codex);
        self.shared.reset_announced();
        self.follow_device(&old.audio_device, &new.audio_device);
        self.state.revalidate(&new);
        self.turn_on_inputs();
        // Always re-render: documents behind the live slide may have changed.
        let on = self.publish();
        self.after(
            Some(on),
            Box::new(move |me, _| me.reloaded(changes, active)),
        );
        Ok(Some(on))
    }

    /// Tells what a reload changed.
    fn reloaded(&self, changes: Vec<Changed>, active: model::CollectionId) {
        for (kind, id, change) in &changes {
            let here = crate::data::COLLECTION_KINDS.contains(kind);
            self.document_changed(*kind, *id, *change, here.then_some(active));
        }
        let _ = self
            .shared
            .events
            .send(Arc::new(ServerMessage::CodexChanged {
                parts: vec![
                    protocol::CodexPart::Status,
                    protocol::CodexPart::Collections,
                ],
                collection: None,
            }));
        self.shared.notice(
            NoticeLevel::Info,
            format!("data reloaded: {} documents changed", changes.len()),
        );
        if changes
            .iter()
            .any(|c| c.0 == DocumentKind::FontSubstitutionTable)
        {
            self.shared.notice(
                NoticeLevel::Warning,
                "font substitutions changed: restart the server to apply them",
            );
        }
    }

    /// The protocol view of the current state.
    fn build(&self) -> protocol::ShowState {
        let data = self.shared.data();
        let d: &ShowData = &data;
        let position = |l: &LiveSlide, held: Option<&Arc<HeldSlide>>| -> Option<SlidePosition> {
            if l.detached {
                let h = held?;
                return Some(SlidePosition {
                    presentation: l.presentation,
                    presentation_name: h.presentation_name.clone(),
                    slide: h.slide.id,
                    slide_index: l.index as u32,
                    section: h.section,
                    section_name: h.section_name.clone(),
                    playlist: l.playlist,
                    step: None,
                });
            }
            let p = d.content.presentation(l.presentation)?;
            let (section, slide) = p
                .sections
                .iter()
                .flat_map(|sec| sec.slides.iter().map(move |s| (sec, s)))
                .nth(l.index)?;
            Some(SlidePosition {
                presentation: p.id,
                presentation_name: p.name.clone(),
                slide: slide.id,
                slide_index: l.index as u32,
                section: section.id,
                section_name: section.name.clone(),
                playlist: l.playlist,
                step: crate::show::step_in(&crate::show::play_order(d, p, l.playlist), l)
                    .map(|k| k as u32),
            })
        };
        let now = Instant::now();
        let layer_state = |m: &crate::show::LiveMedia| {
            let video = m.play.and_then(|p| self.play_now(p));
            MediaLayerState {
                asset: m.asset,
                name: d.content.asset_name(m.asset),
                kind: d
                    .content
                    .assets
                    .get(&m.asset)
                    .map(|a| a.kind)
                    .unwrap_or(MediaKind::Image),
                online: d.content.asset_path(m.asset).is_ok()
                    && (m.kind != MediaKind::Video || m.play.is_some()),
                playback: match &video {
                    Some(v) => MediaPlayback {
                        state: v.state,
                        position: round_ms(v.position_at(now)),
                        duration: v.line.length.map(round_ms),
                        // The layer's setting (a play being continued still loops the old way).
                        looping: crate::show::loops(&m.playback),
                        rate: v.line.rate,
                        hw: v.hw,
                    },
                    None => MediaPlayback {
                        state: PlaybackState::Playing,
                        position: 0.0,
                        duration: None,
                        // (Being opened.)
                        looping: m.play.is_some() && crate::show::loops(&m.playback),
                        rate: 1.0,
                        hw: false,
                    },
                },
            }
        };
        let media = self.state.media.as_ref().map(layer_state);
        let foreground = self.state.slide_media.as_ref().map(layer_state);
        let audio_layer = self.state.audio.as_ref().map(|m| {
            let a = m.play.and_then(|p| self.play_now(p));
            MediaLayerState {
                asset: m.asset,
                name: d.content.asset_name(m.asset),
                kind: MediaKind::Audio,
                online: m.play.is_some(),
                playback: match &a {
                    Some(a) => MediaPlayback {
                        state: a.state,
                        position: round_ms(a.position_at(now)),
                        duration: a.line.length.map(round_ms),
                        looping: crate::show::loops(&m.playback),
                        rate: a.line.rate,
                        hw: false,
                    },
                    None => MediaPlayback {
                        state: match m.play {
                            // Being opened.
                            Some(_) => PlaybackState::Playing,
                            None => PlaybackState::Stopped,
                        },
                        position: 0.0,
                        duration: None,
                        looping: m.play.is_some() && crate::show::loops(&m.playback),
                        rate: 1.0,
                        hw: false,
                    },
                },
            }
        });
        let transport = [
            (Layer::Slide, foreground.as_ref()),
            (Layer::Media, media.as_ref()),
            (Layer::Audio, audio_layer.as_ref()),
        ]
        .into_iter()
        .find_map(|(layer, m)| {
            let m = m?;
            (matches!(m.kind, MediaKind::Video | MediaKind::Audio) && m.online).then(|| {
                protocol::MediaTransport {
                    layer,
                    asset: m.asset,
                    name: m.name.clone(),
                    state: m.playback.state,
                    position: m.playback.position,
                    duration: m.playback.duration,
                    looping: m.playback.looping,
                    rate: m.playback.rate,
                    hw: m.playback.hw,
                }
            })
        });
        let transitions = self
            .state
            .changes
            .iter()
            .filter_map(|(layer, c)| {
                let t = c.transition.renderable();
                if t.kind == model::TransitionKind::Cut || t.duration <= 0.0 {
                    return None;
                }
                let p = now.saturating_duration_since(c.at).as_secs_f64() / t.duration;
                (p < 1.0).then(|| protocol::TransitionState {
                    layer: *layer,
                    kind: t.kind.clone(),
                    progress: (p * 100.0).round() / 100.0,
                    duration: t.duration,
                })
            })
            .collect();
        let clock = Clock::now();
        let timers = self.state.timers.states(&d.content.timers, clock);
        // Message text with timer / clock tokens as of now.
        let tctx = render::live::DataContext {
            timers: self.state.timers.values(&d.content.timers, clock),
            last_started: self.state.timers.last_started,
            wall: Some(crate::timers::wall_time()),
            ..Default::default()
        };
        let props = self
            .state
            .props
            .iter()
            .filter_map(|id| d.content.props.iter().find(|p| p.id == *id))
            .map(|p| protocol::PropLayerState {
                prop: p.id,
                name: p.name.clone(),
            })
            .collect();
        let n = self.state.messages.len();
        let messages = self
            .state
            .messages
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let doc = d.content.messages.iter().find(|x| x.id == m.message)?;
                Some(protocol::MessageLayerState {
                    message: m.message,
                    name: doc.name.clone(),
                    text: crate::live::message_text(doc, &m.tokens, &tctx),
                    tokens: m.tokens.clone(),
                    visible: i + 1 == n,
                })
            })
            .collect();
        let stage_layouts = self
            .state
            .stage_layouts
            .iter()
            .map(|(screen, layout)| protocol::StageLayoutState {
                screen: *screen,
                layout: *layout,
            })
            .collect();
        let stage_screens = d
            .screens
            .iter()
            .filter(|s| matches!(s.kind, model::ScreenKind::Stage))
            .map(|s| {
                let layout = crate::stage::layout_id_for(d, &self.state, s);
                protocol::StageScreenState {
                    screen: s.id,
                    name: s.name.clone(),
                    layout,
                    layout_name: layout
                        .and_then(|id| d.content.stage_layouts.iter().find(|l| l.id == id))
                        .map(|l| l.name.clone())
                        .unwrap_or_else(|| crate::stage::Template::CurrentNext.name().into()),
                }
            })
            .collect();
        let stage_message =
            self.state
                .stage_message
                .as_ref()
                .map(|m| protocol::StageMessageState {
                    text: m.text.clone(),
                    flash: m.flash,
                });
        let display = self.shared.display.status();
        let screens = (display.screens.iter())
            .map(|s| ScreenState {
                enabled: self.state.screens_enabled.get(s.role),
                test_pattern: self.state.test_patterns.get(&s.id).cloned(),
                ..s.clone()
            })
            .collect();
        let levels = self.state.playout.levels.clone().unwrap_or_default();
        let mut diagnostics = lock(&self.shared.diagnostics).summary(d.report.issues.len());
        diagnostics.skipped_actions = self.state.skipped_actions.min(u32::MAX as u64) as u32;
        protocol::ShowState {
            restorable_layers: self.state.restorable(),
            clock_format: self.state.clock,
            displays: crate::displays::infos(&display, &d.outputs),
            layers: protocol::LayerStates {
                video_input: self.state.video_input.as_ref().map(|v| {
                    protocol::VideoInputLayerState {
                        input: v.input,
                        name: v.name.clone(),
                        source: v.source.clone(),
                    }
                }),
                media,
                foreground,
                slide: self
                    .state
                    .slide
                    .as_ref()
                    .and_then(|l| position(l, self.state.held_slide.as_ref())),
                announcements: self
                    .state
                    .announcements
                    .as_ref()
                    .and_then(|l| position(l, self.state.held_announcement.as_ref())),
                props,
                messages,
                audio: audio_layer,
            },
            active_look: self.state.look,
            slide_destination: self.state.slide_destination,
            transitions,
            transport,
            timers,
            stage_layouts,
            stage_screens,
            stage_message,
            screens,
            screens_enabled: self.state.screens_enabled,
            identify: self.state.identify,
            options: self.state.options,
            cursor: self
                .state
                .cursor(d)
                .as_ref()
                .and_then(|l| position(l, None)),
            diagnostics,
            build: self
                .state
                .build_progress(d)
                .map(|(b, steps)| protocol::BuildProgress {
                    layer: b.layer,
                    presentation: b.presentation,
                    slide: b.slide,
                    step: b.step as u32,
                    steps: steps as u32,
                }),
            audio: protocol::AudioState {
                device: display.sound.device.clone(),
                output_state: display.sound.state,
                detail: display.sound.detail.clone(),
                master_db: (levels.master.db * 10.0).round() / 10.0,
                muted: levels.master.muted,
                levels: display.sound.levels.clone(),
                xruns: display.sound.xruns,
                layers: levels.layers,
                shuffle: self.state.audio_shuffle,
                repeat: self.state.audio_repeat,
                playlist: self.state.audio_playlist,
                inputs: crate::audio_inputs::states(d, &self.state.audio_inputs, &display.inputs),
            },
            captions: display.captions.clone(),
        }
    }
}

/// Seconds rounded to milliseconds (keeps the JSON short).
fn round_ms(s: f64) -> f64 {
    (s * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// H05-1: a sound card lost or back again changes the status, so the per-second refresh
    /// broadcasts it at once.
    #[test]
    fn the_sound_card_state_is_part_of_the_status() {
        let mut s = protocol::ShowState::default();
        s.audio.output_state = protocol::AudioOutputState::Ok;
        let ok = StatusKey::of(&s);
        assert!(!ok.differs(&StatusKey::of(&s)));
        s.audio.output_state = protocol::AudioOutputState::Error;
        s.audio.detail = Some("output lost".into());
        let lost = StatusKey::of(&s);
        assert!(ok.differs(&lost));
        s.audio.detail = Some("reconnecting".into());
        assert!(lost.differs(&StatusKey::of(&s)), "a new reason shows too");
    }
}

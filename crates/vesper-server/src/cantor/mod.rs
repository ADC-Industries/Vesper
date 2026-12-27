//! Vesper Cantor, the mixing desk, inside the server: IDN's mixing engine (the `idn_mixer`
//! library's `Console`), owned here while the Cantor setting is on. `docs/CANTOR-PLAN.md`
//! has the plan; the REST routes are in `api/cantor.rs`.
//!
//! - **Kept** in `machine/cantor.json` ([`SETTINGS_FILE`], machine-local, written
//!   atomically): the setting (`enabled`), each snapshot's recall fade (the engine takes a
//!   fade per recall but keeps none per snapshot) and whether Vesper's pair was put on a new
//!   desk; and Config's: the wedges, the custom fader layers, the block size the desk starts
//!   with, and what a recall takes (and its fade) when it names nothing. **The desk itself** (its settings, snapshots, presets) is the engine's, in its
//!   folder `machine/cantor/` ([`DESK_DIR`], the engine's `state_dir`). Both are in the box's
//!   settings backups as one item (kind `cantor`, the desk's files bundled under `desk`); a
//!   restore has the server take it at once ([`Cantor::reload_restored`]: the desk stopped,
//!   the bundled files put in its folder, the desk started again).
//! - **The engine** starts when the setting is turned on (and at the server's start while it
//!   is on) and stops when it is turned off or the server stops (dropping the `Console`
//!   stops its threads, withdraws its output, finishes a recording and saves the desk and
//!   the plugins' states). **Saving:** the engine keeps its own files as the desk changes,
//!   and dropping the `Console` saves the desk, so a change made just before a stop or
//!   turning it off is kept. Vesper never runs IDN's process-wide shutdown hooks for it
//!   (they send every output's stop notices). A failed start is the status's `problem`,
//!   never a panic. Its shape is Vesper's: [`protocol::CANTOR_CHANNELS`] channels, [`protocol::CANTOR_INPUTS`] inputs, [`protocol::CANTOR_SAMPLE_RATE`],
//!   blocks of [`protocol::CANTOR_BLOCK`] samples (or the block Config's Engine chose: a new
//!   one restarts the desk, [`Cantor::set_enabled`]). With the machine's IDN Node its inputs
//!   come from the site's routing matrix and its buses go out as `HOST (Cantor)`.
//! - **Vesper's sound** (the program audio bus, as the room hears it) is fed into the desk in
//!   process (`Console::feed`) on desk inputs [`protocol::CANTOR_VESPER_INPUT`] and the next;
//!   a new desk plays them on the stereo pair "Vesper", channels
//!   [`protocol::CANTOR_VESPER_CHANNEL`] and the next (any channel may take them later).
//! - **Commands** are the engine's own (merge patches), through the allow-list in
//!   [`commands`]; a snapshot recall without a fade takes the one kept for it.
//! - **Events:** a watcher thread waits on the engine's changes (`Console::wait_change`) and
//!   sends `cantorChanged` with Vesper's [`CantorStatus`] (the desk's version in it), at most
//!   [`protocol::CANTOR_EVENTS_PER_SECOND`] a second.
//! - **Meters** ([`Cantor::meters_frame`]): the engine's meters, read through its typed view
//!   ([`meters`]), and a channel's spectrum on request, as a binary frame
//!   ([`protocol::cantor::encode_meters`]) for the meters socket.
//! - **Transept** takes the desk's stream bus for the stream while the desk runs, and its
//!   stream mix strip moves that bus ([`stream`]).
//! - **The engineer's PC** ([`monitor`]): the headphone bus (PFL, or AFL with the desk's
//!   `solo_afl`) to the headphones socket ([`Cantor::headphones`]); the talkback microphone
//!   from the talkback socket into desk input [`CANTOR_TALKBACK_INPUT`]
//!   ([`Cantor::talk_chunk`], one PC at a time), played on the engine's talkback channel.
//!   Talk goes to the wedges (the aux buses kept as `wedges`), the in-ears (the IEM flow) and
//!   the room (main, with the PA dimmed) by Vesper's `talk` command, which the talking PC
//!   sends on its talkback socket ([`Cantor::talk`]: in order with the microphone, so a quick
//!   tap's on and off never pass each other); the socket gone, talk is turned off.
//! - **A new desk** gets, once: the stereo pair "Vesper"; a channel "Talkback" (the PC's
//!   microphone, [`CANTOR_TALKBACK_CHANNEL`] or the nearest free one below) as the engine's
//!   talkback channel; the phones' meters at [`CANTOR_IEM_METER_HZ`]; and the headphone bus
//!   in the output patch when it isn't there. (The phones talk through IDN Voice: a talkback
//!   channel routed onto a desk input, given a channel on Routing ▸ Inputs.) The IEM flow for phones runs with
//!   the engine's defaults (UDP 29224, multicast on, 32 phones). Its FX buses as Vesper
//!   Cantor's plan has them ([`NEW_DESK_FX`]): the engine makes FX 1–3 a reverb, a delay and
//!   a chorus; Vesper names FX 1 "Vocal reverb" and makes FX 4 a short "Room reverb" (FX 5–8
//!   stay off). A bus already renamed or given another effect is left as it is.

pub mod commands;
pub mod meters;
pub mod monitor;
pub mod routing;
pub mod stream;

use crate::lock;
use idn_mixer::{Console, ConsoleConfig};
use monitor::Phones;
use protocol::{
    ApiError, CANTOR_BLOCK, CANTOR_CHANNELS, CANTOR_DEFAULT_FADE_S, CANTOR_EVENTS_PER_SECOND,
    CANTOR_IEM_METER_HZ, CANTOR_INPUTS, CANTOR_SAMPLE_RATE, CANTOR_TALKBACK_CHANNEL,
    CANTOR_TALKBACK_INPUT, CANTOR_VESPER_CHANNEL, CANTOR_VESPER_INPUT, CantorCommand, CantorLayer,
    CantorRecallScope, CantorState, CantorStatus, ErrorCode, ServerMessage,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub use vesper_codex::backups::vesper::{CANTOR_BUNDLE, CANTOR_DESK_DIR as DESK_DIR};

/// Where the setting and the snapshots' fades are kept, under the data folder.
pub const SETTINGS_FILE: &str = vesper_codex::backups::vesper::CANTOR_KEY;

/// The desk's name: its receiver and output on the network are `HOST (Cantor)`.
pub const PROGRAM_NAME: &str = "Cantor";

/// The name of Vesper's in-process feed into the desk.
pub const VESPER_FEED: &str = "Vesper";

/// The name of the PC talkback microphone's in-process feed.
pub const TALKBACK_FEED: &str = "Talkback";

/// The longest the watcher waits for a change before looking again.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// How long a stop waits for the threads to let go of the desk before dropping it anyway.
const LET_GO: Duration = Duration::from_secs(3);

/// What is kept in [`SETTINGS_FILE`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    #[serde(default)]
    enabled: bool,
    /// Each snapshot's recall fade, seconds.
    #[serde(default)]
    snapshot_fades: BTreeMap<String, f32>,
    /// Vesper's pair was put on the desk (once, on a new desk).
    #[serde(default)]
    vesper_placed: bool,
    /// The aux buses (from 1) that are wedges.
    #[serde(default)]
    wedges: Vec<u16>,
    /// The talkback channel, the phones' meters and the headphone bus's patch were set up
    /// (once, on a new desk).
    #[serde(default)]
    talk_placed: bool,
    /// The FX buses were named and set ([`NEW_DESK_FX`], once, on a new desk).
    #[serde(default)]
    fx_placed: bool,
    /// Config's custom fader layers.
    #[serde(default)]
    layers: Vec<CantorLayer>,
    /// Samples a block the desk starts with (`None`: [`CANTOR_BLOCK`]).
    #[serde(default)]
    block: Option<u16>,
    /// What a recall takes when it names nothing.
    #[serde(default)]
    recall_scope: CantorRecallScope,
    /// A recall's fade when none is kept for the snapshot (`None`:
    /// [`CANTOR_DEFAULT_FADE_S`]).
    #[serde(default)]
    default_fade_s: Option<f32>,
}

impl Doc {
    /// The block the desk starts with.
    fn block(&self) -> u16 {
        self.block.unwrap_or(CANTOR_BLOCK as u16)
    }
}

/// A new desk's FX buses (from 1): its name, the names the engine gives it that Vesper's
/// replaces (empty, its own), and whether it is given [`room_reverb`] while it has no
/// effect (else the engine's own stands). FX 5–8 stay off.
pub const NEW_DESK_FX: [(usize, &str, &[&str], bool); 4] = [
    (1, "Vocal reverb", &["", "Reverb", "FX 1"], false),
    (2, "Delay", &["", "FX 2"], false),
    (3, "Chorus", &["", "FX 3"], false),
    (4, "Room reverb", &["", "FX 4"], true),
];

/// The effect a new desk's FX 4 gets ("Room reverb"): a short, small room.
fn room_reverb() -> Value {
    json!({"kind": "reverb", "size": 0.3, "damping": 0.6, "predelay": 5.0, "width": 0.8})
}

/// What the engine is handed at a start.
#[derive(Clone, Default)]
pub struct Discovery {
    /// Announce on mDNS.
    pub mdns: bool,
    /// The site's discovery server while this box is in another server's site.
    pub server: Option<String>,
    /// This machine's IDN Node, when the server has one.
    pub node: Option<Arc<idn_open_protocol::node::Node>>,
}

/// Makes a tap of Vesper's program audio bus (`None`: the server is gone).
pub type TapSource = Arc<dyn Fn() -> Option<audio::TapReceiver> + Send + Sync>;

/// A running desk.
struct Desk {
    /// The tap of its output for the headphones (dropped before the console).
    phones_tap: Mutex<Option<idn_open_protocol::api::Tap>>,
    console: Console,
    /// Its threads stop.
    stop: AtomicBool,
}

#[derive(Default)]
struct Inner {
    doc: Doc,
    desk: Option<Arc<Desk>>,
    problem: Option<String>,
    /// The status last sent as `cantorChanged`.
    sent: Option<CantorStatus>,
    /// A PC's talkback microphone is connected.
    talker: bool,
    /// Vesper's own settings' version ([`CantorStatus::config_version`]): grows with every
    /// change of [`Doc`]. Not kept: it starts at the server's start time in milliseconds, so it
    /// never goes back across a restart.
    config: u64,
}

/// Starts and stops take turns here; `stopped` once the server stops. Lock order: `turn`,
/// then `saving`, then `inner`.
#[derive(Default)]
struct Turn {
    stopped: bool,
}

/// Vesper Cantor on this server.
pub struct Cantor {
    root: PathBuf,
    events: broadcast::Sender<Arc<ServerMessage>>,
    turn: Mutex<Turn>,
    /// Held while [`Doc`] is read, changed and written back ([`Cantor::update_doc`]), so two
    /// changes at once never lose one another.
    saving: Mutex<()>,
    inner: Mutex<Inner>,
    tap: OnceLock<TapSource>,
    phones: Arc<Phones>,
}

/// The one PC talking ([`Cantor::claim_talker`]): let go when dropped, which turns talk
/// off (the PC gone mid-talk never leaves the PA dimmed and the stage hearing nothing).
pub struct Talker {
    cantor: Weak<Cantor>,
}

impl Drop for Talker {
    fn drop(&mut self) {
        if let Some(c) = self.cantor.upgrade() {
            let desk = {
                let mut inner = lock(&c.inner);
                inner.talker = false;
                inner.desk.clone()
            };
            if let Some(d) = desk {
                d.console.feed_stop(TALKBACK_FEED);
                if let Err(e) = d.console.talkback(&json!({"on": false})) {
                    tracing::warn!("Cantor: talk couldn't be turned off as the talker went: {e}");
                }
            }
            c.publish();
        }
    }
}

impl Cantor {
    /// Reads the kept setting (off when the file is missing or unreadable). The desk isn't
    /// started here: see [`Cantor::start_saved`].
    pub fn load(root: &Path, events: broadcast::Sender<Arc<ServerMessage>>) -> Self {
        let doc = read_doc(&root.join(SETTINGS_FILE)).0;
        Cantor {
            root: root.to_path_buf(),
            events,
            turn: Mutex::new(Turn::default()),
            saving: Mutex::new(()),
            inner: Mutex::new(Inner {
                doc,
                config: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64),
                ..Inner::default()
            }),
            tap: OnceLock::new(),
            phones: Arc::new(Phones::default()),
        }
    }

    /// Lends the desk Vesper's program sound (the server's start; once).
    pub fn set_tap(&self, tap: TapSource) {
        let _ = self.tap.set(tap);
    }

    /// Starts the desk if the setting is on (the server's start; blocking).
    pub fn start_saved(self: &Arc<Self>, discovery: &Discovery) {
        let turn = lock(&self.turn);
        if lock(&self.inner).doc.enabled {
            self.start_desk(&turn, discovery);
        }
        self.publish();
    }

    /// Stops the desk for good, keeping the setting (the server's shutdown; blocking): the
    /// `Console` dropped, which saves the desk.
    pub fn stop(&self) {
        let mut turn = lock(&self.turn);
        turn.stopped = true;
        let desk = lock(&self.inner).desk.take();
        shut(desk);
    }

    /// The headphones' chunks from now on (the desk's headphone bus; nothing while it doesn't
    /// run or while its output patch carries the bus nowhere).
    pub fn headphones(&self) -> tokio::sync::broadcast::Receiver<Arc<Vec<u8>>> {
        self.phones.subscribe()
    }

    /// Makes this PC the one talking: `409` while another one is, or while Cantor is off.
    pub fn claim_talker(self: &Arc<Self>) -> Result<Talker, ApiError> {
        {
            let mut inner = lock(&self.inner);
            if !inner.doc.enabled {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "Cantor is off on this server: turn it on first",
                ));
            }
            if inner.talker {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "another computer's talkback microphone is connected",
                ));
            }
            inner.talker = true;
        }
        self.publish();
        Ok(Talker {
            cantor: Arc::downgrade(self),
        })
    }

    /// Vesper's `talk` command from the talking PC's socket (`body` as the command's): run at
    /// once, in the socket's order. `409` while Cantor is off, `503` while its desk doesn't run.
    pub fn talk(&self, _talker: &Talker, body: &Value) -> Result<(), ApiError> {
        let t = commands::talk(body)?;
        let desk = self.desk()?;
        let r = self.apply_talk(&desk, &t);
        drop(desk);
        self.publish();
        r
    }

    fn apply_talk(&self, desk: &Desk, t: &commands::Talk) -> Result<(), ApiError> {
        let wedges = lock(&self.inner).doc.wedges.clone();
        desk.console
            .talkback(&t.engine_patch(&wedges))
            .map_err(refused)
    }

    /// One chunk from the talkback socket into the desk (dropped while the desk doesn't run).
    pub fn talk_chunk(&self, _talker: &Talker, message: &[u8]) -> Result<(), String> {
        let samples = monitor::talk_samples(message)?;
        let Some(desk) = lock(&self.inner).desk.clone() else {
            return Ok(());
        };
        if samples.is_empty() {
            return Ok(());
        }
        desk.console.feed(
            TALKBACK_FEED,
            CANTOR_TALKBACK_INPUT,
            CANTOR_SAMPLE_RATE,
            &[samples],
        )
    }

    /// Vesper's status.
    pub fn status(&self) -> CantorStatus {
        let inner = lock(&self.inner);
        status_of(&inner)
    }

    /// The status and the desk's state.
    pub fn state(&self) -> CantorState {
        let (status, desk) = {
            let inner = lock(&self.inner);
            (status_of(&inner), inner.desk.clone())
        };
        CantorState {
            status,
            desk: desk.map(|d| d.console.state()).unwrap_or(Value::Null),
            bus_sources: routing::bus_sources(),
        }
    }

    /// The desk runs.
    pub fn running(&self) -> bool {
        lock(&self.inner).desk.is_some()
    }

    /// Turns the setting on or off and sets the block size the desk starts with (`block`;
    /// `None`: unchanged; the caller checked it is one of [`protocol::CANTOR_BLOCKS`]): saved,
    /// the desk started or stopped. A running desk given another block is stopped and started
    /// again with it ("Apply & restart audio"). Blocking.
    pub fn set_enabled(
        self: &Arc<Self>,
        enabled: bool,
        block: Option<u16>,
        discovery: &Discovery,
    ) -> Result<CantorState, ApiError> {
        let turn = lock(&self.turn);
        let before = lock(&self.inner).doc.block();
        self.update_doc(|d| {
            d.enabled = enabled;
            if let Some(b) = block {
                d.block = Some(b);
            }
            true
        })?;
        let new_block = lock(&self.inner).doc.block() != before;
        if enabled {
            if new_block && self.running() {
                let desk = lock(&self.inner).desk.take();
                shut(desk);
                tracing::info!(
                    block = block.unwrap_or_default(),
                    "Cantor: the desk restarts with another block size"
                );
            }
            if !self.running() {
                self.start_desk(&turn, discovery);
            }
        } else {
            let desk = {
                let mut inner = lock(&self.inner);
                inner.problem = None;
                inner.desk.take()
            };
            shut(desk);
        }
        drop(turn);
        self.publish();
        Ok(self.state())
    }

    /// Takes [`SETTINGS_FILE`] as a settings restore wrote it (blocking): the desk stopped,
    /// the desk's files bundled in it ([`CANTOR_BUNDLE`]) put in its folder in place of its
    /// own, the file written back without them, and the desk started again when the restored
    /// setting is on. A file without a bundle leaves the desk's folder as it is; a missing
    /// file turns Cantor off. Nothing once the server stopped.
    pub fn reload_restored(self: &Arc<Self>, discovery: &Discovery) {
        let turn = lock(&self.turn);
        if turn.stopped {
            return;
        }
        let path = self.root.join(SETTINGS_FILE);
        let (doc, bundle) = read_doc(&path);
        let desk = {
            let mut inner = lock(&self.inner);
            inner.problem = None;
            inner.desk.take()
        };
        shut(desk);
        if let Some(files) = bundle
            && let Err(e) = self.unbundle(&files)
        {
            tracing::warn!("Cantor: the restored desk couldn't be put in place: {e:#}");
            lock(&self.inner).problem = Some(format!("restoring the desk failed: {e:#}"));
        }
        {
            let _saving = lock(&self.saving);
            if path.exists()
                && let Err(e) = self.write_file(&doc)
            {
                tracing::warn!("Cantor: {}", e.message);
            }
            let mut inner = lock(&self.inner);
            inner.doc = doc.clone();
            inner.config += 1;
        }
        if doc.enabled {
            self.start_desk(&turn, discovery);
        }
        drop(turn);
        tracing::info!(enabled = doc.enabled, "Cantor: settings restored");
        self.publish();
    }

    /// Runs desk commands in order (blocking; the caller checked each with
    /// [`commands::needed`] and the caller's role): a refused one is skipped and the rest
    /// still run (a batch holds unrelated controls' changes); any refusal is the answer, each
    /// one said (`command N (cmd): why`, joined by `; `), with the first one's code. `409`
    /// while Cantor is off, `503` while its desk doesn't run.
    pub fn run(&self, cmds: &[CantorCommand]) -> Result<CantorState, ApiError> {
        let desk = self.desk()?;
        let mut refusals: Vec<ApiError> = Vec::new();
        for (i, c) in cmds.iter().enumerate() {
            if let Err(mut e) = self.run_one(&desk, c) {
                e.message = format!("command {} ({}): {}", i + 1, c.cmd, e.message);
                refusals.push(e);
            }
        }
        drop(desk);
        self.publish();
        let mut it = refusals.into_iter();
        match it.next() {
            None => Ok(self.state()),
            Some(mut first) => {
                for e in it {
                    first.message = format!("{}; {}", first.message, e.message);
                }
                Err(first)
            }
        }
    }

    /// The plugins on this machine (`rescan`: looked for again).
    pub fn plugins(&self, rescan: bool) -> Result<Value, ApiError> {
        self.desk()?.console.plugin_list(rescan).map_err(refused)
    }

    /// A plugin's parameters (`{"channel": N}` or `{"bus": …}`, `index`).
    pub fn plugin_params(&self, which: &Value) -> Result<Value, ApiError> {
        self.desk()?.console.plugin_params(which).map_err(refused)
    }

    /// One meters frame: the engine's meters (its typed view, [`meters::frame_sections`]), and
    /// channel `rta`'s spectrum when asked (`None`: the desk doesn't run).
    pub fn meters_frame(&self, sequence: u64, rta: Option<u16>) -> Option<Vec<u8>> {
        let desk = lock(&self.inner).desk.clone()?;
        let view = desk.console.meters_view();
        let spectrum = rta.and_then(|n| desk.console.spectrum(usize::from(n)).ok());
        drop(desk);
        let mut sections = meters::frame_sections(&view);
        if let Some(s) = spectrum {
            // The spectrum's bands: an array, or the first array in an object.
            let bands = match &s {
                Value::Object(m) => m.values().find(|v| v.is_array()).cloned(),
                other => Some(other.clone()),
            };
            if let Some(sec) = bands.and_then(|b| protocol::cantor::meter_section("rta", &b)) {
                sections.push(sec);
            }
        }
        Some(protocol::cantor::encode_meters(sequence, &sections))
    }

    fn run_one(&self, desk: &Desk, c: &CantorCommand) -> Result<(), ApiError> {
        match c.cmd.as_str() {
            commands::SNAPSHOT_FADE => {
                let (name, fade) = commands::snapshot_fade(&c.body)?;
                // Only a snapshot the desk keeps has a fade (forgetting a kept fade of one
                // gone is allowed).
                let known = commands::kept_names(&desk.console.state(), "snapshots")
                    .contains(&name)
                    || (fade.is_none() && lock(&self.inner).doc.snapshot_fades.contains_key(&name));
                if !known {
                    return Err(ApiError::invalid(
                        "name",
                        format!("the desk keeps no snapshot named \"{name}\""),
                    ));
                }
                return self.keep_fade(&name, fade, false);
            }
            commands::TALK => {
                let t = commands::talk(&c.body)?;
                return self.apply_talk(desk, &t);
            }
            commands::WEDGES => {
                let w = commands::wedges(&c.body)?;
                self.update_doc(|d| {
                    let changed = d.wedges != w;
                    d.wedges = w;
                    changed
                })?;
                return Ok(());
            }
            commands::TALKBACK_CHANNEL => {
                let n = commands::talkback_channel(&c.body)?;
                return move_talkback(&desk.console, n);
            }
            commands::LAYERS => {
                let l = commands::layers(&c.body)?;
                self.update_doc(|d| {
                    let changed = d.layers != l;
                    d.layers = l;
                    changed
                })?;
                return Ok(());
            }
            commands::RECALL_DEFAULTS => {
                let (scope, fade) = commands::recall_defaults(&c.body)?;
                self.update_doc(|d| {
                    let before = (d.recall_scope.clone(), d.default_fade_s);
                    if let Some(s) = scope {
                        d.recall_scope = s;
                    }
                    if let Some(f) = fade {
                        d.default_fade_s = f;
                    }
                    (d.recall_scope.clone(), d.default_fade_s) != before
                })?;
                return Ok(());
            }
            _ => {}
        }
        let mut body = commands::engine_body(&c.cmd, &c.body);
        match c.cmd.as_str() {
            "snapshot_recall" => {
                let doc = lock(&self.inner).doc.clone();
                if body.get("fade_s").is_none_or(Value::is_null) {
                    let name = commands::snapshot_name(&body)?;
                    let fade = doc
                        .snapshot_fades
                        .get(&name)
                        .copied()
                        .or(doc.default_fade_s)
                        .unwrap_or(CANTOR_DEFAULT_FADE_S);
                    body["fade_s"] = json!(fade);
                }
                // Config's recall scope when the recall names none.
                if body.get("scope").is_none_or(Value::is_null) && !doc.recall_scope.is_all() {
                    body["scope"] = commands::scope_body(&doc.recall_scope);
                }
            }
            "snapshot_save" => {
                let name = commands::snapshot_name(&body)?;
                let fade = commands::fade_of(&c.body)?;
                let kept = commands::kept_names(&desk.console.state(), "snapshots");
                commands::check_new_name("snapshot", &name, &kept)?;
                desk.console.command(&c.cmd, &body).map_err(refused)?;
                if fade.is_some() {
                    self.keep_fade(&name, fade, false)?;
                }
                return Ok(());
            }
            "preset_save" => {
                if let Some(name) = body.get("name").and_then(Value::as_str) {
                    let kept = commands::kept_names(&desk.console.state(), "presets");
                    commands::check_new_name("preset", name.trim(), &kept)?;
                }
            }
            "snapshot_delete" => {
                let name = commands::snapshot_name(&body)?;
                desk.console.command(&c.cmd, &body).map_err(refused)?;
                return self.keep_fade(&name, None, true);
            }
            _ => {}
        }
        desk.console.command(&c.cmd, &body).map_err(refused)
    }

    /// Keeps snapshot `name`'s fade (`None`: the default again; `gone`: the snapshot was
    /// deleted).
    fn keep_fade(&self, name: &str, fade: Option<f32>, gone: bool) -> Result<(), ApiError> {
        self.update_doc(|d| {
            let before = d.snapshot_fades.clone();
            match fade {
                Some(f) if !gone => {
                    d.snapshot_fades.insert(name.to_string(), f);
                }
                _ => {
                    d.snapshot_fades.remove(name);
                }
            }
            d.snapshot_fades != before
        })?;
        Ok(())
    }

    /// Changes the kept [`Doc`] by `f` (which says whether it changed anything) and writes it
    /// back, all under `saving`: changes at once take turns, none lost. Unchanged: nothing
    /// written (`Ok(false)`); a failed write changes nothing.
    fn update_doc(&self, f: impl FnOnce(&mut Doc) -> bool) -> Result<bool, ApiError> {
        let _saving = lock(&self.saving);
        let mut doc = lock(&self.inner).doc.clone();
        if !f(&mut doc) {
            return Ok(false);
        }
        self.write_file(&doc)?;
        let mut inner = lock(&self.inner);
        inner.doc = doc;
        inner.config += 1;
        Ok(true)
    }

    fn desk(&self) -> Result<Arc<Desk>, ApiError> {
        let inner = lock(&self.inner);
        if !inner.doc.enabled {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "Cantor is off on this server: turn it on first",
            ));
        }
        inner.desk.clone().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                match &inner.problem {
                    Some(p) => format!("Cantor's desk doesn't run: {p}"),
                    None => "Cantor's desk doesn't run".to_string(),
                },
            )
        })
    }

    fn start_desk(self: &Arc<Self>, turn: &Turn, discovery: &Discovery) {
        if turn.stopped {
            return;
        }
        let dir = self.root.join(DESK_DIR);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            lock(&self.inner).problem = Some(format!("its folder can't be made: {e}"));
            return;
        }
        let cfg = ConsoleConfig {
            name: PROGRAM_NAME.into(),
            channels: CANTOR_CHANNELS,
            inputs: CANTOR_INPUTS,
            block: Some(usize::from(lock(&self.inner).doc.block())),
            rate: Some(CANTOR_SAMPLE_RATE),
            state_dir: Some(dir),
            mdns: Some(discovery.mdns),
            discovery_server: discovery.server.clone(),
            node: discovery.node.clone(),
            secure: discovery.node.as_ref().map(|n| n.secure_config()),
            // The IEM flow for the musicians' phones, as the engine sets it up: UDP 29224
            // (another free one when taken), multicast too, up to 32 phones.
            iem: idn_mixer::iem::IemConfig::default(),
            ..Default::default()
        };
        let started = Instant::now();
        let console = match Console::start(cfg) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("Cantor: the desk didn't start: {e}");
                lock(&self.inner).problem = Some(format!("the desk didn't start: {e}"));
                return;
            }
        };
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            "Cantor: the desk runs"
        );
        let desk = Arc::new(Desk {
            phones_tap: Mutex::new(None),
            console,
            stop: AtomicBool::new(false),
        });
        self.place_vesper(&desk.console);
        self.place_talk(&desk.console);
        self.place_fx(&desk.console);
        // Talk never comes back with a desk: one saved talking (a stop while a PC talked) would
        // keep the PA dimmed and the talkback channel open with no one talking.
        if !lock(&self.inner).talker {
            talk_off(&desk.console);
        }
        self.phones.follow(&desk.console.settings());
        let phones = self.phones.clone();
        *lock(&desk.phones_tap) = Some(desk.console.output().tap(move |f| phones.frame(f)));
        {
            let mut inner = lock(&self.inner);
            inner.desk = Some(desk.clone());
            inner.problem = None;
        }
        let (me, weak, phones) = (
            Arc::downgrade(self),
            Arc::downgrade(&desk),
            self.phones.clone(),
        );
        if let Err(e) = std::thread::Builder::new()
            .name("cantor-watch".into())
            .spawn(move || watch(&me, &weak, &phones))
        {
            tracing::warn!("Cantor: no watcher: {e}");
        }
        match self.tap.get().and_then(|t| t()) {
            Some(tap) => {
                let weak = Arc::downgrade(&desk);
                if let Err(e) = std::thread::Builder::new()
                    .name("cantor-vesper-feed".into())
                    .spawn(move || feed_vesper(&weak, &tap))
                {
                    tracing::warn!("Cantor: Vesper's sound can't be fed: {e}");
                }
            }
            None => tracing::info!("Cantor: no Vesper sound to feed (no audio bus lent)"),
        }
    }

    /// Puts the stereo pair "Vesper" on a new desk (once): channels
    /// [`CANTOR_VESPER_CHANNEL`] and the next take Vesper's feed, linked.
    fn place_vesper(&self, console: &Console) {
        if lock(&self.inner).doc.vesper_placed {
            return;
        }
        let (ch, input) = (CANTOR_VESPER_CHANNEL, CANTOR_VESPER_INPUT);
        let r = console
            .channel(ch + 1, &json!({"name": "Vesper", "source": input + 1}))
            .and_then(|()| {
                console.channel(
                    ch,
                    &json!({"name": "Vesper", "source": input, "link": true, "shown": true}),
                )
            });
        if let Err(e) = r {
            tracing::warn!("Cantor: Vesper's pair couldn't be put on the desk: {e}");
            return;
        }
        if let Err(e) = self.update_doc(|d| {
            d.vesper_placed = true;
            true
        }) {
            tracing::warn!("Cantor: {}", e.message);
        }
    }

    /// Sets a new desk up for the engineer's PC and the phones (once): the talkback channel,
    /// the phones' meters and the headphone bus in the output patch. A step the engine
    /// refuses is logged and left.
    fn place_talk(&self, console: &Console) {
        if lock(&self.inner).doc.talk_placed {
            return;
        }
        let s = console.settings();
        let talk = free_channel(&s, CANTOR_TALKBACK_CHANNEL, &[]);
        let steps: [(&str, Result<(), String>); 3] = [
            ("the talkback channel", talkback_on(console, talk)),
            (
                "the phones' meters",
                console.command("desk", &json!({"iem_meter_hz": CANTOR_IEM_METER_HZ})),
            ),
            ("the headphone bus's outputs", patch_headphones(console, &s)),
        ];
        for (what, r) in steps {
            if let Err(e) = r {
                tracing::warn!("Cantor: {what} couldn't be set up on the desk: {e}");
            }
        }
        if let Err(e) = self.update_doc(|d| {
            d.talk_placed = true;
            true
        }) {
            tracing::warn!("Cantor: {}", e.message);
        }
    }

    /// Names and sets a new desk's FX buses (once, [`NEW_DESK_FX`]). A bus renamed already
    /// keeps its name; one with an effect keeps it. A step the engine refuses is logged and
    /// left.
    fn place_fx(&self, console: &Console) {
        if lock(&self.inner).doc.fx_placed {
            return;
        }
        let s = console.settings();
        for (k, name, engine_names, room) in NEW_DESK_FX {
            let Some(bus) = s.fx.get(k - 1) else { continue };
            let mut patch = serde_json::Map::new();
            if engine_names.contains(&bus.name.as_str()) && bus.name != name {
                patch.insert("name".into(), json!(name));
            }
            if room && bus.effect.kind == idn_mixer::fx::EffectKind::None {
                patch.insert("effect".into(), room_reverb());
            }
            if patch.is_empty() {
                continue;
            }
            patch.insert("fx".into(), json!(k));
            if let Err(e) = console.command("fx", &Value::Object(patch)) {
                tracing::warn!("Cantor: FX {k} couldn't be set up on the desk: {e}");
            }
        }
        if let Err(e) = self.update_doc(|d| {
            d.fx_placed = true;
            true
        }) {
            tracing::warn!("Cantor: {}", e.message);
        }
    }

    /// Puts the restored desk's files in its folder in place of the ones there (the desk
    /// stopped).
    fn unbundle(&self, files: &serde_json::Map<String, Value>) -> anyhow::Result<()> {
        let dir = self.root.join(DESK_DIR);
        std::fs::create_dir_all(&dir)?;
        for e in std::fs::read_dir(&dir)?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if vesper_codex::backups::vesper::cantor_desk_file(&name) && e.path().is_file() {
                std::fs::remove_file(e.path())?;
            }
        }
        for (name, v) in files {
            if !vesper_codex::backups::vesper::cantor_desk_file(name) {
                tracing::warn!(file = %name, "Cantor: a restored desk file with an odd name, left out");
                continue;
            }
            crate::store::write_atomic(&dir.join(name), &serde_json::to_vec_pretty(v)?)?;
        }
        Ok(())
    }

    fn write_file(&self, doc: &Doc) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(doc)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        crate::store::write_atomic(&self.root.join(SETTINGS_FILE), &bytes).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("saving the Cantor settings: {e}"),
            )
        })
    }

    /// Sends `cantorChanged` when the status differs from the last one sent.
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
            .send(Arc::new(ServerMessage::CantorChanged { cantor: now }));
    }
}

fn status_of(inner: &Inner) -> CantorStatus {
    CantorStatus {
        enabled: inner.doc.enabled,
        running: inner.desk.is_some(),
        problem: inner.problem.clone(),
        version: inner.desk.as_ref().map_or(0, |d| d.console.version()),
        snapshot_fades: inner.doc.snapshot_fades.clone(),
        vesper_input: CANTOR_VESPER_INPUT as u16,
        wedges: inner.doc.wedges.clone(),
        talkback_input: CANTOR_TALKBACK_INPUT as u16,
        talker: inner.talker,
        layers: inner.doc.layers.clone(),
        block: inner.doc.block(),
        recall_scope: inner.doc.recall_scope.clone(),
        default_fade_s: inner.doc.default_fade_s.unwrap_or(CANTOR_DEFAULT_FADE_S),
        config_version: inner.config,
    }
}

/// [`commands::TALKBACK_CHANNEL`]: channel `n` (0: none) becomes the talkback microphone's
/// (refused for the second channel of a linked pair: it plays its first's settings); the one
/// before, if another, is put back: its name and input cleared (its own input again), muted.
fn move_talkback(console: &Console, n: usize) -> Result<(), ApiError> {
    let s = console.settings();
    if n >= 2 && s.channels.get(n - 2).is_some_and(|c| c.link) {
        return Err(ApiError::invalid(
            "n",
            format!(
                "channel {n} is the second of a linked pair: unlink it first, or choose another channel"
            ),
        ));
    }
    let old = console.state()["settings"]["talkback"]["channel"]
        .as_u64()
        .unwrap_or(0) as usize;
    talkback_on(console, n).map_err(refused)?;
    if old > 0 && old != n {
        console
            .channel(old, &json!({"name": null, "source": null, "mute": true}))
            .map_err(refused)?;
    }
    Ok(())
}

/// Makes channel `n` (from 1; 0: none) the talkback microphone's: the engine's talkback
/// channel, playing the PC's microphone (desk input [`CANTOR_TALKBACK_INPUT`]), named
/// "Talkback" and muted (heard only through talkback, which takes it before its mute).
fn talkback_on(console: &Console, n: usize) -> Result<(), String> {
    if n > 0 {
        console.channel(
            n,
            &json!({"name": "Talkback", "source": CANTOR_TALKBACK_INPUT, "shown": true, "mute": true}),
        )?;
    }
    console.talkback(&json!({"channel": n}))
}

/// The channel (from 1) nearest `want` at or below it that is free on desk `s` (not on the
/// desk, taking its own input, not linked) and not in `taken`; `want` itself when none is.
fn free_channel(s: &idn_mixer::Settings, want: usize, taken: &[usize]) -> usize {
    (1..=want.min(s.channels.len()))
        .rev()
        .find(|&n| {
            let c = &s.channels[n - 1];
            !taken.contains(&n)
                && c.shown != Some(true)
                && c.source.is_none_or(|i| i == n)
                && !c.link
                && !(n > 1 && s.channels[n - 2].link)
        })
        .unwrap_or(want)
}

/// Patches the headphone bus onto the last two free desk outputs when the patch carries it
/// nowhere.
fn patch_headphones(console: &Console, s: &idn_mixer::Settings) -> Result<(), String> {
    if monitor::monitor_pair(&s.outputs).is_some() {
        return Ok(());
    }
    let (l, r) = monitor::free_output_pair(&s.outputs).ok_or("no two free desk outputs for it")?;
    let (sl, sr) = monitor::monitor_sources();
    console.command("output", &json!({"out": l + 1, "source": sl}))?;
    console.command("output", &json!({"out": r + 1, "source": sr}))
}

/// Turns talk off on a desk, the PA's dim with it (a refusal is logged).
fn talk_off(console: &Console) {
    if let Err(e) = console.talkback(&json!({"on": false, "dim_main": 0.0})) {
        tracing::warn!("Cantor: talk couldn't be turned off: {e}");
    }
}

/// Stops a desk (talk turned off first, so it isn't saved talking): its threads told, waited
/// for to let go of it (at most [`LET_GO`]), then dropped here (the engine saves the desk on drop), so its files are saved before another
/// desk starts on them.
fn shut(desk: Option<Arc<Desk>>) {
    let Some(desk) = desk else { return };
    // Not saved talking: the talker's socket may outlive this desk (a stop, Cantor off).
    talk_off(&desk.console);
    desk.stop.store(true, Ordering::SeqCst);
    drop(lock(&desk.phones_tap).take());
    let deadline = Instant::now() + LET_GO;
    while Arc::strong_count(&desk) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if Arc::strong_count(&desk) > 1 {
        // The engine stops and saves when the last holder lets go, maybe after another desk
        // started on the same folder.
        tracing::warn!(
            "Cantor: the desk is still in use after {LET_GO:?}; it stops when that ends"
        );
    }
    drop(desk);
}

/// The watcher (a thread per desk): waits for the desk's changes and publishes the status,
/// at most [`CANTOR_EVENTS_PER_SECOND`] a second.
fn watch(me: &Weak<Cantor>, desk: &Weak<Desk>, phones: &Phones) {
    let gap = Duration::from_millis(1000 / u64::from(CANTOR_EVENTS_PER_SECOND.max(1)));
    let mut after = 0;
    loop {
        let Some(d) = desk.upgrade() else { return };
        if d.stop.load(Ordering::Relaxed) {
            return;
        }
        let v = d.console.wait_change(after, WATCH_EVERY);
        if v == after {
            continue;
        }
        phones.follow(&d.console.settings());
        drop(d);
        after = v;
        let Some(me) = me.upgrade() else { return };
        me.publish();
        drop(me);
        std::thread::sleep(gap);
    }
}

/// Feeds Vesper's program sound into the desk (a thread per desk), left and right on
/// [`CANTOR_VESPER_INPUT`] and the next.
fn feed_vesper(desk: &Weak<Desk>, tap: &audio::TapReceiver) {
    let mut warned = false;
    let (mut l, mut r) = (Vec::new(), Vec::new());
    loop {
        match desk.upgrade() {
            Some(d) if !d.stop.load(Ordering::Relaxed) => {}
            _ => return,
        }
        let Some(b) = tap.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        if b.channels > 0 {
            l.clear();
            r.clear();
            for frame in b.data.chunks_exact(b.channels) {
                l.push(frame[0]);
                r.push(if b.channels > 1 { frame[1] } else { frame[0] });
            }
            let Some(d) = desk.upgrade() else { return };
            if let Err(e) = d.console.feed(
                VESPER_FEED,
                CANTOR_VESPER_INPUT,
                media::AUDIO_RATE,
                &[std::mem::take(&mut l), std::mem::take(&mut r)],
            ) && !warned
            {
                warned = true;
                tracing::warn!("Cantor: Vesper's sound isn't taken by the desk: {e}");
            }
        }
        tap.recycle(b);
    }
}

/// Reads [`SETTINGS_FILE`]: the document (off when missing or unreadable) and the desk's
/// files a restore bundled in it, if any.
fn read_doc(path: &Path) -> (Doc, Option<serde_json::Map<String, Value>>) {
    let Ok(bytes) = std::fs::read(path) else {
        return (Doc::default(), None);
    };
    let mut v: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("{} is not readable, ignored: {e}", path.display());
            return (Doc::default(), None);
        }
    };
    let bundle = match v.as_object_mut().and_then(|m| m.remove(CANTOR_BUNDLE)) {
        Some(Value::Object(files)) => Some(files),
        _ => None,
    };
    let doc = serde_json::from_value(v).unwrap_or_else(|e| {
        tracing::warn!("{} is not readable, ignored: {e}", path.display());
        Doc::default()
    });
    (doc, bundle)
}

/// The engine's refusal of a command (a value out of range, a name it doesn't know, …).
fn refused(e: String) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, e)
}

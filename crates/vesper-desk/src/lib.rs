//! # `vesper-desk` — Vesper Cantor's sound desk
//!
//! IDN's mixing engine (the `idn_mixer` library's `Console`), owned here while the Cantor
//! setting is on. `docs/CANTOR-PLAN.md` has the plan. The desk runs in the server's process
//! today and is made to run in one of its own (`docs/PROGRAMS-PLAN.md`):
//!
//! - **What it needs of the server** is behind one trait, [`Host`]: the site, Vesper's sound,
//!   the media library, telling people. It knows none of the server's types.
//! - **What it offers** are its routes and sockets ([`api`]), which trust whoever calls them:
//!   the server checks who asks and what they may do ([`access`] says what each request
//!   needs), then passes the request on with who asks ([`api::Caller`]).
//! - **As a program**: [`serve`] offers those routes, and what the server calls itself, on a
//!   listener it is given; [`client::Client`] is the server's side of that.
//!
//! The desk itself:
//!
//! - **Kept** in `machine/cantor.json` ([`SETTINGS_FILE`], machine-local, written
//!   atomically): the setting (`enabled`), each snapshot's recall fade (the engine takes a
//!   fade per recall but keeps none per snapshot) and whether Vesper's pair was put on a new
//!   desk; and Config's: the wedges, the custom fader layers, the block size the desk starts
//!   with, the output limiter, and what a recall takes (and its fade) when it names nothing. **The desk itself** (its settings, snapshots, presets) is the engine's, in its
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
//!   [`commands`]; a snapshot recall without a fade takes the one kept for it. Cantor Live's
//!   auto-mix, starters (the desk kept as a snapshot first; offered on a new desk: the status's
//!   `offerStarters`) and feedback (the status's `feedback`): [`live`]. Cantor Live 3: markers
//!   in recordings, by hand and by themselves as the show runs ([`markers`]); the control
//!   surfaces, Mackie Control and OSC ([`surfaces`]).
//! - **Events:** a watcher thread waits on the engine's changes (`Console::wait_change`) and
//!   sends `cantorChanged` with Vesper's [`CantorStatus`] (the desk's version in it), at most
//!   [`protocol::CANTOR_EVENTS_PER_SECOND`] a second.
//! - **Meters** ([`Cantor::meters_frame`]): the engine's meters, read through its typed view
//!   ([`meters`]), and a channel's spectrum on request, as a binary frame
//!   ([`protocol::cantor::encode_meters`]) for the meters socket.
//! - **The desk's clock** ([`CantorState::desk_frames`], with every state answered): the
//!   samples its clock has run since it started (IDN's `samples_run`, read with the state).
//!   Under load the desk runs its blocks late and falls behind the wall clock; its recordings
//!   and the soundcheck go by this clock.
//! - **Falling behind** ([`behind`]): IDN's `behind` events (the desk's typed events,
//!   `Console::failure_events`) become the status's `behind`, so `cantorChanged` goes once
//!   when the desk starts being behind and once when it is on time again, never per block.
//! - **Warnings** ([`alerts`]): a recording that stopped by itself or didn't start (the
//!   status's `recordingStopped`, until a person puts it aside or a recording runs again), and
//!   what is wrong on the desk now (`problems`: its files not saved, a failed plugin).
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
//! - **The musicians' in-ear receivers** ([`iem_port`]): while Cantor is on, the desk is a
//!   member of this server's own site, named "Cantor" ([`MEMBER_DIR`]; joined through the
//!   Site Manager this server runs, as the Codex is), and that membership checks the site's
//!   tokens for the desk (`ConsoleConfig::token_check`: the in-ear flow's UDP side and the
//!   phones' port alike) and gives the phones' port its certificate. Without the Site Manager
//!   here, the machine's IDN Node's membership stands in.

pub mod access;
pub mod again;
pub mod alerts;
pub mod api;
pub mod behind;
pub mod client;
pub mod commands;
pub mod host;
pub mod iem_port;
pub mod live;
pub mod markers;
pub mod meters;
pub mod monitor;
pub mod packs;
pub mod recordings;
pub mod routing;
pub mod serve;
pub mod stream;
pub mod surfaces;
pub mod voice;

use idn_common::code::{Code, Refusal, code_of};
use idn_mixer::{Console, ConsoleConfig};
use monitor::Phones;
use protocol::{
    ApiError, CANTOR_BLOCK, CANTOR_CHANNELS, CANTOR_DEFAULT_FADE_S, CANTOR_EVENTS_PER_SECOND,
    CANTOR_IEM_METER_HZ, CANTOR_INPUTS, CANTOR_SAMPLE_RATE, CANTOR_TALKBACK_CHANNEL,
    CANTOR_TALKBACK_INPUT, CANTOR_VESPER_CHANNEL, CANTOR_VESPER_INPUT, CantorCommand, CantorLayer,
    CantorRecallScope, CantorState, CantorStatus, ErrorCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

pub use host::{
    Alone, Discovery, Host, LibraryItem, ProgramSound, SitePhone, SiteToken, SoundBlock, VoiceAdmin,
};
pub use vesper_core::cantor::{CANTOR_BUNDLE, CANTOR_DESK_DIR as DESK_DIR};
use vesper_core::cantor::{CANTOR_KEY, cantor_desk_file};
use vesper_core::lock;

/// Where the setting and the snapshots' fades are kept, under the data folder.
pub const SETTINGS_FILE: &str = CANTOR_KEY;

/// The desk's name: its receiver and output on the network are `HOST (Cantor)`.
pub const PROGRAM_NAME: &str = "Cantor";

/// The name of Vesper's in-process feed into the desk.
pub const VESPER_FEED: &str = "Vesper";

/// The name of the PC talkback microphone's in-process feed.
pub const TALKBACK_FEED: &str = "Talkback";

/// `<data>/machine/<MEMBER_DIR>`: the desk's own identity in this server's site (a device
/// identity: never in a settings backup).
pub const MEMBER_DIR: &str = "cantor-member";

/// The desk's device name in the site.
pub const MEMBER_NAME: &str = "Cantor";

/// `<data>/machine/<PHONES_DIR>`: the phones' port's own certificate (used only while Cantor
/// isn't a member of a site).
pub const PHONES_DIR: &str = "cantor-phones";

/// The longest the watcher waits for a change before looking again.
const WATCH_EVERY: Duration = Duration::from_millis(500);

/// How long a stop waits for the threads to let go of the desk before dropping it anyway.
const LET_GO: Duration = Duration::from_secs(3);

/// How long after a desk couldn't take all of the machine's IDN Node it is given it again
/// ([`Cantor::look_again`]).
const NODE_AGAIN: Duration = Duration::from_secs(60);

/// The status's problem while the desk before still holds the folder.
const STILL_HELD: &str =
    "the desk before it is still ending; this one starts by itself in a few seconds";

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
    /// The aux buses (from 1) that feed in-ear packs ([`packs`]).
    #[serde(default)]
    packs: Vec<u16>,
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
    /// The musicians' phones and the talkback channel ([`voice`]).
    #[serde(default)]
    voice: voice::VoiceDoc,
    /// A new desk's starters are offered (set at a new desk's first start; cleared when one is
    /// applied or the offer is put aside).
    #[serde(default)]
    offer_starters: bool,
    /// Vesper's automatic markers are off (they are on by default).
    #[serde(default)]
    auto_markers_off: bool,
    /// The limiter on the desk's outputs: off until a person turns it on, whatever the desk's
    /// own files say ([`live::keep_ours`]).
    #[serde(default)]
    output_limiter: protocol::OutputLimiter,
    /// The control surfaces (Mackie Control, OSC); off by default ([`surfaces`]).
    #[serde(default)]
    surfaces: surfaces::SurfacesDoc,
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

/// A running desk.
struct Desk {
    /// The tap of its output for the headphones (dropped before the console).
    phones_tap: Mutex<Option<idn_open_protocol::api::Tap>>,
    /// Shared with the phones' push channels ([`iem_port`]), which let go within about a
    /// second of [`Desk::stop`].
    console: Arc<Console>,
    /// Its threads stop.
    stop: AtomicBool,
    /// Its control surfaces ([`surfaces`]; they hold the console: dropped before it).
    surfaces: Mutex<surfaces::Running>,
    /// It falling behind real time, as its `behind` events said ([`behind`]).
    behind: Mutex<Option<protocol::CantorBehind>>,
    /// The machine's IDN Node came after the desk's start, and the desk couldn't take all of
    /// it: when it was last tried ([`Cantor::look_again`]).
    node_failed: Mutex<Option<Instant>>,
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
    /// The desk is to be started again shortly: its folder is still held by the one before.
    again: Again,
    /// The recording that stopped by itself or didn't start ([`alerts`]).
    stopped: Option<protocol::CantorRecordingStopped>,
    /// What became of what ran when the desk before ended by itself ([`again`]).
    restarted: Option<protocol::CantorRestarted>,
    /// What is wrong on the running desk now, as last looked at ([`Cantor::look_at_problems`]).
    problems: Vec<protocol::CantorProblem>,
    /// Vesper's own settings' version ([`CantorStatus::config_version`]): grows with every
    /// change of [`Doc`], and of `stopped` and `problems` (so an older read never brings a
    /// warning back). Not kept: it starts at the server's start time in milliseconds, so it
    /// never goes back across a restart.
    config: u64,
}

/// What the next look does about a desk whose folder the one before still held
/// ([`Cantor::look_again`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Again {
    #[default]
    No,
    /// Starts it.
    Start,
    /// Takes the restored settings ([`Cantor::reload_restored`]), which start it.
    Restore,
}

/// Starts and stops take turns here; `stopped` once the server stops. Lock order: `turn`,
/// then `saving`, then `inner`; a desk's `surfaces` before `inner` too
/// (`Cantor::apply_surfaces`).
#[derive(Default)]
struct Turn {
    stopped: bool,
}

/// Vesper Cantor on this server.
pub struct Cantor {
    root: PathBuf,
    /// The server it belongs to ([`Cantor::set_host`]).
    host: OnceLock<Arc<dyn Host>>,
    turn: Mutex<Turn>,
    /// Held while [`Doc`] is read, changed and written back ([`Cantor::update_doc`]), so two
    /// changes at once never lose one another.
    saving: Mutex<()>,
    inner: Mutex<Inner>,
    phones: Arc<Phones>,
    /// Held while the phones' allow list is read and pushed to IDN Voice, so two pushes never
    /// cross ([`Cantor::voice_sync`]).
    voice_sync: Mutex<()>,
    /// The phones' allow list as IDN Voice has it. Taken after `voice_sync`.
    voice_pushed: Mutex<voice::Pushed>,
    /// The site's phones as last followed ([`Cantor::voice_follow`]).
    voice_known: Mutex<Option<Vec<SitePhone>>>,
    /// The devices that have the mix page open, and how many times ([`packs`]).
    mix_pages: Mutex<BTreeMap<String, usize>>,
    /// Which in-ear mixes Talk reaches ([`Cantor::talk_reach`]).
    talk_to: Mutex<voice::TalkTo>,
    /// The machine's IDN Node the desk last started with (its membership when Cantor has
    /// none of its own).
    node: Mutex<Option<Arc<idn_open_protocol::node::Node>>>,
    /// The desk last started: while something holds it, so is its folder.
    last: Mutex<Weak<Console>>,
    /// The phones' port asked for (0: any free one), and the port while it serves.
    phone_port: u16,
    phones_port: Mutex<Option<iem_port::PhonePort>>,
    /// The server stopped: no port opened any more.
    stopped: AtomicBool,
    /// The media library's root the desk records into ([`Cantor::follow_library`]; `None`: the
    /// desk's own folder).
    library: Mutex<Option<PathBuf>>,
    /// When the library last looked at its folder again for a finished recording it hadn't
    /// listed yet ([`Cantor::recordings`]).
    library_rescan: Mutex<Option<Instant>>,
    /// What the automatic markers last marked ([`Cantor::show_cue`]).
    last_cue: Mutex<markers::LastCue>,
    /// Held while a recording is started, stopped, or closed after it stopped by itself, so
    /// closing one never ends the next ([`alerts`]). Taken before `inner`.
    recording: Mutex<()>,
    /// The mark of what runs on the desk ([`again::RUNNING_FILE`]). Taken before `inner`.
    running: Mutex<again::Kept>,
    /// The file of `Inner::stopped` as it stands ([`alerts::STOPPED_FILE`]).
    stopped_file: Mutex<alerts::StoppedFile>,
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
    pub fn load(root: &Path, phone_port: u16) -> Self {
        let doc = read_doc(&root.join(SETTINGS_FILE)).0;
        Cantor {
            root: root.to_path_buf(),
            host: OnceLock::new(),
            turn: Mutex::new(Turn::default()),
            saving: Mutex::new(()),
            inner: Mutex::new(Inner {
                doc,
                config: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64),
                stopped: alerts::read_stopped(root),
                ..Inner::default()
            }),
            phones: Arc::new(Phones::default()),
            voice_sync: Mutex::new(()),
            voice_pushed: Mutex::default(),
            voice_known: Mutex::default(),
            mix_pages: Mutex::default(),
            talk_to: Mutex::new(voice::TalkTo::default()),
            node: Mutex::new(None),
            last: Mutex::new(Weak::new()),
            phone_port,
            phones_port: Mutex::new(None),
            stopped: AtomicBool::new(false),
            library: Mutex::new(None),
            library_rescan: Mutex::new(None),
            last_cue: Mutex::new(markers::LastCue::default()),
            recording: Mutex::new(()),
            running: Mutex::new(again::Kept::default()),
            stopped_file: Mutex::new(alerts::StoppedFile::default()),
        }
    }

    /// Gives the desk its server (once, before anything else is asked of it).
    pub fn set_host(&self, host: Arc<dyn Host>) {
        let _ = self.host.set(host);
    }

    fn host(&self) -> &dyn Host {
        self.host.get().map_or(&Alone, |h| &**h)
    }

    /// The membership the desk checks site tokens with and the phones' port is certified by:
    /// its own in this server's site, else the machine's IDN Node's.
    pub fn membership(&self) -> Option<Arc<idn_open_protocol::trust::Enrollment>> {
        self.host().membership().or_else(|| {
            lock(&self.node)
                .as_ref()
                .map(|n| n.enrollment().clone())
                .filter(|e| e.creds().is_some())
        })
    }

    /// Follows the site (the server's start and every site tick; blocking, up to 15 s while
    /// joining): the desk a member of this server's own site while Cantor is on, and the
    /// phones' port up once the desk runs.
    pub fn follow_site(self: &Arc<Self>) {
        let on = lock(&self.inner).doc.enabled;
        self.host().follow_membership(on);
        if on && lock(&self.inner).desk.is_some() {
            self.open_phones_port();
        }
    }

    /// The phones' port's number while it serves.
    pub fn phones_port(&self) -> Option<u16> {
        lock(&self.phones_port).as_ref().map(|p| p.port)
    }

    /// Opens the phones' port, once (kept until the server stops; it answers `503` while the
    /// desk doesn't run). A port that can't be had is logged and tried again at the next
    /// site tick.
    fn open_phones_port(self: &Arc<Self>) {
        let mut port = lock(&self.phones_port);
        if port.is_some() || self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let me = Arc::downgrade(self);
        let membership: idn_open_protocol::access::Membership =
            Arc::new(move || me.upgrade()?.membership());
        match iem_port::start(
            Arc::downgrade(self),
            &self.root.join("machine").join(PHONES_DIR),
            self.phone_port,
            membership,
        ) {
            Ok(p) => *port = Some(p),
            Err(e) => {
                tracing::warn!(
                    port = self.phone_port,
                    "Cantor: the in-ear phones' port can't be opened (tried again shortly): {e}"
                )
            }
        }
    }

    /// Starts the desk if the setting is on (the server's start; blocking).
    pub fn start_saved(self: &Arc<Self>) {
        // A restore put its settings there while the desk wasn't running to take them.
        if read_doc(&self.root.join(SETTINGS_FILE)).1.is_some() {
            return self.reload_restored();
        }
        let discovery = self.host().discovery();
        let turn = lock(&self.turn);
        // (Somebody may have turned it on since the program answers.)
        if lock(&self.inner).doc.enabled && !self.running() {
            self.start_desk(&turn, &discovery);
        }
        self.publish();
    }

    /// Stops the desk for good, keeping the setting (the server's shutdown; blocking): the
    /// `Console` dropped, which saves the desk.
    pub fn stop(&self) {
        let mut turn = lock(&self.turn);
        turn.stopped = true;
        self.stopped.store(true, Ordering::SeqCst);
        let desk = lock(&self.inner).desk.take();
        self.shut(desk);
        drop(lock(&self.phones_port).take());
        self.host().leave_membership();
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
        let mut patch = t.engine_patch(&wedges);
        // The in-ears: the desk's talkback into every mix, or the phones' mixes.
        let silent = self.talk_reach(desk, t, &mut patch);
        desk.console.talkback(&patch).map_err(refused)?;
        if t.on == Some(true) && !silent.is_empty() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("not listening to an in-ear mix now: {}", silent.join(", ")),
            ));
        }
        Ok(())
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
        status_of(&lock(&self.inner))
    }

    /// The status and the desk's state.
    pub fn state(&self) -> CantorState {
        let (status, desk) = {
            let inner = lock(&self.inner);
            (status_of(&inner), inner.desk.clone())
        };
        // The clock is the state's own (`samples_run`), so the soundcheck's place and the desk's
        // time agree.
        let desk = desk.map_or(Value::Null, |d| d.console.state());
        let desk_frames = desk["samples_run"].as_u64().unwrap_or(0);
        CantorState {
            status,
            desk,
            bus_sources: routing::bus_sources(),
            desk_frames,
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
    ) -> Result<CantorState, ApiError> {
        let discovery = self.host().discovery();
        let turn = lock(&self.turn);
        if lock(&self.inner).again == Again::Restore {
            // (Saved now, the setting would replace the restored file, not taken yet.)
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "a restored desk is being put in place: try again in a moment",
            ));
        }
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
                self.shut(desk);
                tracing::info!(
                    block = block.unwrap_or_default(),
                    "Cantor: the desk restarts with another block size"
                );
            }
            if !self.running() {
                self.start_desk(&turn, &discovery);
            }
        } else {
            let desk = {
                let mut inner = lock(&self.inner);
                inner.problem = None;
                inner.again = Again::No;
                inner.desk.take()
            };
            self.shut(desk);
        }
        drop(turn);
        self.publish();
        Ok(self.state())
    }

    /// A look is wanted ([`Cantor::look_again`]): the desk started before the machine's IDN
    /// Node and hasn't taken all of it, or waits for the desk before it to let go of its
    /// folder.
    pub fn looks_again(&self) -> bool {
        let inner = lock(&self.inner);
        inner.again != Again::No
            || inner
                .desk
                .as_ref()
                .is_some_and(|d| d.console.waits_for_node())
    }

    /// Looks again at a desk that couldn't start as it should (blocking; every few seconds
    /// while [`Cantor::looks_again`]). One whose folder the desk before still held is started.
    /// One that started before the machine's IDN Node was there sends nothing on the network
    /// (never unencrypted instead; the status's `waitingForNode`) until the Node is there: then
    /// it takes the Node as it runs, nothing interrupted: its encryption, the inputs from the
    /// routing matrix, the switchers' outputs, the site's clock. What it couldn't take is
    /// tried again every [`NODE_AGAIN`]. (Only the network interface of the in-ear flow's
    /// multicast copy is the Node's from the desk's next start.)
    pub fn look_again(self: &Arc<Self>) {
        let discovery = self.host().discovery();
        let turn = lock(&self.turn);
        let (again, desk, enabled) = {
            let inner = lock(&self.inner);
            (inner.again, inner.desk.clone(), inner.doc.enabled)
        };
        match again {
            Again::Restore => {
                drop((desk, turn));
                return self.reload_restored();
            }
            Again::Start if enabled && desk.is_none() => {
                self.start_desk(&turn, &discovery);
                drop(turn);
                return self.publish();
            }
            _ => lock(&self.inner).again = Again::No,
        }
        let Some(desk) = desk.filter(|d| d.console.waits_for_node()) else {
            return;
        };
        let Some(node) = discovery.node else {
            *lock(&desk.node_failed) = None;
            return;
        };
        if lock(&desk.node_failed).is_some_and(|t| t.elapsed() < NODE_AGAIN) {
            return;
        }
        *lock(&self.node) = Some(node.clone());
        let taken = desk.console.take_node(node);
        let mut failed = lock(&desk.node_failed);
        match taken {
            Ok(()) => {
                *failed = None;
                tracing::info!(
                    "Cantor: this machine's IDN Node is there: the desk has it, its network outputs are open"
                );
            }
            // (Said once.)
            Err(e) => {
                if failed.replace(Instant::now()).is_none() {
                    tracing::warn!(
                        "Cantor: the desk couldn't take all of the IDN Node yet (tried again every minute): {e}"
                    );
                }
            }
        }
        drop(failed);
        // (Said at once, not at the watcher's next look.)
        self.problems_now(&desk);
        drop((desk, turn));
        self.publish();
    }

    /// Takes [`SETTINGS_FILE`] as a settings restore wrote it (blocking): the desk stopped,
    /// the desk's files bundled in it ([`CANTOR_BUNDLE`]) put in its folder in place of its
    /// own, the file written back without them, and the desk started again when the restored
    /// setting is on. A file without a bundle leaves the desk's folder as it is; a missing
    /// file turns Cantor off. Nothing once the server stopped.
    pub fn reload_restored(self: &Arc<Self>) {
        let discovery = self.host().discovery();
        let turn = lock(&self.turn);
        if turn.stopped {
            return;
        }
        let path = self.root.join(SETTINGS_FILE);
        let (doc, bundle) = read_doc(&path);
        let desk = {
            let mut inner = lock(&self.inner);
            inner.problem = None;
            inner.again = Again::No;
            inner.desk.take()
        };
        let gone = self.shut(desk);
        if bundle.is_some() && !(gone && lock(&self.last).strong_count() == 0) {
            // The old desk saves itself as it ends: the restored files come after that, from
            // the settings file as the restore wrote it.
            let mut inner = lock(&self.inner);
            inner.again = Again::Restore;
            inner.problem = Some(STILL_HELD.into());
            drop((inner, turn));
            return self.publish();
        }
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
            self.start_desk(&turn, &discovery);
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
        // A warning is put aside whether the desk runs or not.
        if let [c] = cmds
            && c.cmd == commands::RECORDING_STOPPED_DISMISS
        {
            self.dismiss(commands::stopped_id(&c.body)?);
            return Ok(self.state());
        }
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
            commands::STARTERS_DISMISS => {
                self.update_doc(|d| std::mem::replace(&mut d.offer_starters, false))?;
                return Ok(());
            }
            commands::RECORDING_STOPPED_DISMISS => {
                self.dismiss(commands::stopped_id(&c.body)?);
                return Ok(());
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
            commands::PACKS => {
                let p = commands::packs(&c.body)?;
                self.update_doc(|d| {
                    let changed = d.packs != p;
                    // (One marked again later is given anew: nobody has it unasked.)
                    for g in d.voice.phones.values_mut() {
                        g.packs.retain(|b| p.contains(b));
                    }
                    d.packs = p;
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
            commands::AUTO_MARKERS => {
                let on = commands::auto_markers(&c.body)?;
                self.update_doc(|d| std::mem::replace(&mut d.auto_markers_off, !on) == on)?;
                return Ok(());
            }
            commands::OUTPUT_LIMITER => {
                // Kept first: the watcher sets the desk by what is kept.
                self.update_doc_by(|d| {
                    let to = commands::output_limiter(&c.body, d.output_limiter)?;
                    Ok(std::mem::replace(&mut d.output_limiter, to) != to)
                })?;
                let limiter = lock(&self.inner).doc.output_limiter;
                return live::limit_outputs(&desk.console, &limiter).map_err(refused);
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
        self.voice_guard(desk, &c.cmd, &c.body)?;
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
            // Cantor Live: the room hears a recording, not the stage; never while recording.
            "soundcheck" if body.get("name").is_some_and(|n| !n.is_null()) => {
                let state = desk.console.state();
                if recordings::is_recording(&state) {
                    return Err(ApiError::new(
                        ErrorCode::Conflict,
                        "a recording is being made: stop the recording before the soundcheck",
                    ));
                }
                if let Some(name) = body["name"].as_str() {
                    self.needs_sound(name)?;
                }
            }
            // Nor a recording during a soundcheck (it would take the recording played back).
            "record_start" => {
                if !desk.console.state()["soundcheck"].is_null() {
                    return Err(ApiError::new(
                        ErrorCode::Conflict,
                        "a soundcheck plays a recording: end the soundcheck before recording",
                    ));
                }
                return self.record_start(desk, &body);
            }
            "record_stop" => {
                let _recording = lock(&self.recording);
                desk.console.command(&c.cmd, &body).map_err(refused)?;
                return Ok(());
            }
            // The desk as a recording started, as a new snapshot (never over one kept: the
            // operator recalls it after a confirm).
            "snapshot_from_recording" => {
                let name = commands::snapshot_name(&body)?;
                let kept = commands::kept_names(&desk.console.state(), "snapshots");
                if kept.contains(&name) {
                    return Err(ApiError::invalid(
                        "name",
                        format!(
                            "the desk keeps a snapshot named \"{name}\" already: choose another name"
                        ),
                    ));
                }
                commands::check_new_name("snapshot", &name, &kept)?;
                body["name"] = json!(name);
            }
            "snapshot_delete" => {
                let name = commands::snapshot_name(&body)?;
                desk.console.command(&c.cmd, &body).map_err(refused)?;
                return self.keep_fade(&name, None, true);
            }
            // A starter replaces the desk's layout: the desk as it was is kept as a snapshot
            // first (IDN's starter keeps none), and the new desk's offer is over.
            "starter" => {
                let starter = body
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let kept = commands::kept_names(&desk.console.state(), "snapshots");
                let before = live::before_starter_name(starter, &kept);
                commands::check_new_name("snapshot", &before, &kept).map_err(|_| {
                    ApiError::new(
                        ErrorCode::Conflict,
                        format!(
                            "the desk keeps {} snapshots already: delete one, so the desk as it is now can be kept before the starter",
                            protocol::CANTOR_MAX_SNAPSHOTS
                        ),
                    )
                })?;
                // Refused before anything is saved when the engine doesn't know it.
                let known = desk.console.state()["starters"]
                    .as_array()
                    .is_none_or(|a| a.iter().any(|s| starter_name(s) == starter));
                if !known {
                    return Err(ApiError::invalid(
                        "name",
                        format!("the desk has no starter named \"{starter}\""),
                    ));
                }
                desk.console
                    .command("snapshot_save", &json!({"name": before}))
                    .map_err(refused)?;
                desk.console.command(&c.cmd, &body).map_err(refused)?;
                // The starter may have changed the phones' channel (its pairs, say).
                self.voice_protect(&desk.console);
                self.update_doc(|d| std::mem::replace(&mut d.offer_starters, false))?;
                return Ok(());
            }
            _ => {}
        }
        desk.console.command(&c.cmd, &body).map_err(refused)?;
        // The phones' channel is recall-safe; set as kept again in case it was made unsafe.
        if c.cmd == "snapshot_recall" {
            self.voice_protect(&desk.console);
        }
        Ok(())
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
        self.update_doc_by(|d| Ok(f(d)))
    }

    /// [`Cantor::update_doc`] by an `f` that may refuse: nothing changed then.
    fn update_doc_by(
        &self,
        f: impl FnOnce(&mut Doc) -> Result<bool, ApiError>,
    ) -> Result<bool, ApiError> {
        let _saving = lock(&self.saving);
        let mut doc = lock(&self.inner).doc.clone();
        if !f(&mut doc)? {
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
        *lock(&self.node) = discovery.node.clone();
        // The site's tokens (the phones' `iem:<mix>`) checked with Cantor's membership: its
        // own in this server's site, else the Node's; read at each check, so a membership
        // joined after the desk started counts at once.
        let me = Arc::downgrade(self);
        let token_check = idn_web::TokenCheck::builder("desk")
            .membership(move || me.upgrade()?.membership())
            .build();
        let cfg = ConsoleConfig {
            name: PROGRAM_NAME.into(),
            channels: CANTOR_CHANNELS,
            inputs: CANTOR_INPUTS,
            block: Some(usize::from(lock(&self.inner).doc.block())),
            rate: Some(CANTOR_SAMPLE_RATE),
            state_dir: Some(dir),
            // Recordings into the Codex's media library while this box hosts it (else the
            // desk's own folder); followed later with `use_library` ([`Cantor::follow_library`]).
            library: self.library_root(),
            mdns: Some(discovery.mdns),
            discovery_server: discovery.server.clone(),
            node: discovery.node.clone(),
            // The Node's encryption; while the Node is awaited every receiver is refused.
            secure: match &discovery.node {
                Some(n) => Some(n.secure_config()),
                None => discovery
                    .node_awaited
                    .then(idn_mixer::engine::waiting_config),
            },
            // The IEM flow for the musicians' phones, as the engine sets it up: UDP 29224
            // (another free one when taken), multicast too, up to 32 phones; a phone's token
            // asked for even from this machine (nothing here listens without one).
            iem: idn_mixer::iem::IemConfig {
                trust_loopback: false,
                ..Default::default()
            },
            token_check: Some(token_check),
            ..Default::default()
        };
        if discovery.node.is_none() && discovery.node_awaited {
            tracing::warn!(
                "Cantor: this machine's IDN Node isn't there yet: the desk's network outputs take no receiver until it is"
            );
        }
        let started = Instant::now();
        let console = match Console::start(cfg) {
            Ok(c) => c,
            // The desk before is still ending: started once it has.
            Err(e) if code_of(&e) == Code::InUse => {
                tracing::warn!("Cantor: the desk didn't start yet: {e}");
                let mut inner = lock(&self.inner);
                inner.problem = Some(STILL_HELD.into());
                inner.again = Again::Start;
                return;
            }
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
            console: Arc::new(console),
            stop: AtomicBool::new(false),
            surfaces: Mutex::new(surfaces::Running::default()),
            behind: Mutex::new(None),
            node_failed: Mutex::new(None),
        });
        *lock(&self.last) = Arc::downgrade(&desk.console);
        // A new desk (its first start): the starters are offered.
        if !lock(&self.inner).doc.fx_placed
            && let Err(e) = self.update_doc(|d| {
                d.offer_starters = true;
                true
            })
        {
            tracing::warn!("Cantor: {}", e.message);
        }
        self.place_vesper(&desk.console);
        self.place_talk(&desk.console);
        self.place_fx(&desk.console);
        plugins_go_on(&desk.console);
        self.voice_protect(&desk.console);
        let limiter = lock(&self.inner).doc.output_limiter;
        let settings = desk.console.settings();
        live::keep_unoffered_off(&desk.console, &settings);
        // (Before a recording cut off goes on: it takes the buffer at its start.)
        live::keep_ours(&desk.console, &settings, &limiter);
        // Talk and solo never come back with a desk: one saved talking (it ended while a PC
        // talked) would keep the PA dimmed and the talkback channel open with no one talking.
        let talker = lock(&self.inner).talker;
        again::talk_and_solo_off(&desk.console, talker);
        self.take_up_again(&desk);
        self.phones.follow(&desk.console.settings());
        let phones = self.phones.clone();
        *lock(&desk.phones_tap) = Some(desk.console.output().tap(move |f| phones.frame(f)));
        {
            let mut inner = lock(&self.inner);
            inner.desk = Some(desk.clone());
            inner.problem = None;
            inner.again = Again::No;
            inner.problems.clear();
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
        let (me, weak) = (Arc::downgrade(self), Arc::downgrade(&desk));
        let events = desk.console.failure_events().clone();
        if let Err(e) = std::thread::Builder::new()
            .name("cantor-behind".into())
            .spawn(move || behind::watch(&me, &weak, &events))
        {
            tracing::warn!("Cantor: falling behind isn't followed: {e}");
        }
        match self.host().program_sound() {
            Some(sound) => {
                let weak = Arc::downgrade(&desk);
                if let Err(e) = std::thread::Builder::new()
                    .name("cantor-vesper-feed".into())
                    .spawn(move || feed_vesper(&weak, sound))
                {
                    tracing::warn!("Cantor: Vesper's sound can't be fed: {e}");
                }
            }
            None => tracing::info!("Cantor: no Vesper sound to feed (the server has none to give)"),
        }
        self.open_phones_port();
        self.start_surfaces(&desk);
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
            if cantor_desk_file(&name) && e.path().is_file() {
                std::fs::remove_file(e.path())?;
            }
        }
        for (name, v) in files {
            if !cantor_desk_file(name) {
                tracing::warn!(file = %name, "Cantor: a restored desk file with an odd name, left out");
                continue;
            }
            vesper_core::fs::write_atomic(&dir.join(name), &serde_json::to_vec_pretty(v)?)?;
        }
        Ok(())
    }

    fn write_file(&self, doc: &Doc) -> Result<(), ApiError> {
        let bytes = serde_json::to_vec_pretty(doc)
            .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
        vesper_core::fs::write_atomic(&self.root.join(SETTINGS_FILE), &bytes).map_err(|e| {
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
        self.host().status_changed(now);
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
        packs: inner.doc.packs.clone(),
        talkback_input: CANTOR_TALKBACK_INPUT as u16,
        talker: inner.talker,
        layers: inner.doc.layers.clone(),
        block: inner.doc.block(),
        recall_scope: inner.doc.recall_scope.clone(),
        default_fade_s: inner.doc.default_fade_s.unwrap_or(CANTOR_DEFAULT_FADE_S),
        output_limiter: inner.doc.output_limiter,
        config_version: inner.config,
        offer_starters: inner.doc.offer_starters,
        auto_markers: !inner.doc.auto_markers_off,
        feedback: inner
            .desk
            .as_ref()
            .map(|d| live::feedback_of(&d.console))
            .unwrap_or_default(),
        osc: inner
            .desk
            .as_ref()
            .and_then(|d| surfaces::osc_count(&d.console)),
        behind: inner.desk.as_ref().and_then(|d| lock(&d.behind).clone()),
        recording_stopped: inner.stopped.clone(),
        restarted: inner.restarted.clone(),
        problems: match inner.desk {
            Some(_) => inner.problems.clone(),
            None => Vec::new(),
        },
    }
}

/// A starter's name in the state's `starters` (an object with `name`, or a name).
fn starter_name(v: &Value) -> &str {
    v.get("name")
        .and_then(Value::as_str)
        .or(v.as_str())
        .unwrap_or("")
        .trim()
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

impl Cantor {
    /// [`shut`]; nothing of what ran on the desk is to go on by itself.
    fn shut(&self, desk: Option<Arc<Desk>>) -> bool {
        let gone = shut(desk);
        self.nothing_running();
        gone
    }

    /// Puts the warning, or the word about a restart, numbered `id` aside.
    fn dismiss(&self, id: i64) {
        self.dismiss_stopped(id);
        self.dismiss_restarted(id);
    }
}

/// Turns talk off on a desk, the PA's dim with it (a refusal is logged).
fn talk_off(console: &Console) {
    if let Err(e) = console.talkback(&json!({"on": false, "dim_main": 0.0})) {
        tracing::warn!("Cantor: talk couldn't be turned off: {e}");
    }
}

/// Stops a desk (talk turned off first, so it isn't saved talking): its threads told, waited
/// for to let go of it (at most [`LET_GO`]), then dropped here (the engine saves the desk on
/// drop), so its files are saved before another desk starts on them. `false`: something still
/// holds it, and it ends with that (another desk is refused its folder until then: [`Again`]).
fn shut(desk: Option<Arc<Desk>>) -> bool {
    let Some(desk) = desk else { return true };
    // Not saved talking: the talker's socket may outlive this desk (a stop, Cantor off).
    talk_off(&desk.console);
    if recordings::is_recording(&desk.console.state())
        && let Err(e) = desk.console.record_stop()
    {
        tracing::warn!("Cantor: the recording couldn't be ended with the desk: {e}");
    }
    desk.stop.store(true, Ordering::SeqCst);
    surfaces::stop_surfaces(&desk);
    drop(lock(&desk.phones_tap).take());
    let deadline = Instant::now() + LET_GO;
    // The phones' push channels hold the console itself (they end within about a second).
    let held = |d: &Arc<Desk>| Arc::strong_count(d) > 1 || Arc::strong_count(&d.console) > 1;
    while held(&desk) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let gone = !held(&desk);
    if !gone {
        tracing::warn!(
            "Cantor: the desk is still in use after {LET_GO:?}; it stops when that ends"
        );
    }
    drop(desk);
    gone
}

/// The watcher (a thread per desk): waits for the desk's changes and publishes the status,
/// at most [`CANTOR_EVENTS_PER_SECOND`] a second.
fn watch(me: &Weak<Cantor>, desk: &Weak<Desk>, phones: &Phones) {
    let gap = Duration::from_millis(1000 / u64::from(CANTOR_EVENTS_PER_SECOND.max(1)));
    let mut after = 0;
    let mut looked = alerts::Looked::default();
    loop {
        let Some(d) = desk.upgrade() else { return };
        if d.stop.load(Ordering::Relaxed) {
            return;
        }
        let v = d.console.wait_change(after, WATCH_EVERY);
        if v == after {
            // Nothing changed on the desk: what the status shows beside it (the feedback) may
            // have.
            let Some(me) = me.upgrade() else { return };
            me.look_at_problems(&d, &mut looked);
            me.keep_running(&d);
            drop(d);
            me.publish();
            continue;
        }
        let settings = d.console.settings();
        phones.follow(&settings);
        // A recall or a control surface may have brought it back.
        live::keep_unoffered_off(&d.console, &settings);
        after = v;
        let Some(me) = me.upgrade() else { return };
        // (Read after the desk's settings: a person's change is kept before the desk has it.)
        let limiter = lock(&me.inner).doc.output_limiter;
        live::keep_ours(&d.console, &settings, &limiter);
        me.look_at_problems(&d, &mut looked);
        me.keep_running(&d);
        drop(d);
        me.publish();
        drop(me);
        std::thread::sleep(gap);
    }
}

/// Feeds Vesper's program sound into the desk (a thread per desk), left and right on
/// [`CANTOR_VESPER_INPUT`] and the next.
fn feed_vesper(desk: &Weak<Desk>, mut sound: Box<dyn ProgramSound>) {
    // (The desk plays a block that comes later than they usually do only in part.)
    let given = idn_common::rt::sound_thread(idn_common::rt::Ask::MayWait);
    tracing::info!("Vesper's sound to the desk: ahead of other work: {given}");
    let mut warned = false;
    let mut b = SoundBlock::default();
    loop {
        match desk.upgrade() {
            Some(d) if !d.stop.load(Ordering::Relaxed) => {}
            _ => return,
        }
        if !sound.next(Duration::from_millis(100), &mut b) {
            continue;
        }
        let Some(d) = desk.upgrade() else { return };
        let pair = [std::mem::take(&mut b.left), std::mem::take(&mut b.right)];
        if let Err(e) = d
            .console
            .feed(VESPER_FEED, CANTOR_VESPER_INPUT, b.rate, &pair)
            && !warned
        {
            warned = true;
            tracing::warn!("Cantor: Vesper's sound isn't taken by the desk: {e}");
        }
        [b.left, b.right] = pair;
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

/// The engine's refusal of a command (a value out of range, a name it doesn't know, a disk
/// away, …), by the code its text carries.
fn refused(e: String) -> ApiError {
    vesper_core::idn::from_idn(Refusal::from(e))
}

/// A strip goes on with its other plugins while one of them can't be loaded (IDN's default is
/// the whole strip without its plugins).
fn plugins_go_on(console: &Console) {
    if console.settings().plugins_run_without_failed {
        return;
    }
    if let Err(e) = console.command("desk", &json!({"plugins_run_without_failed": true})) {
        tracing::warn!("Cantor: a strip's other plugins may not go on without a failed one: {e}");
    }
}

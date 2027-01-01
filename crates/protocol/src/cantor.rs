//! Vesper Cantor, the mixing desk (`/api/v1/cantor…`): IDN's mixing engine running inside
//! the Vesper server while the Cantor setting is on. See the README, "Cantor", and
//! `docs/CANTOR-PLAN.md`.
//!
//! - `GET /cantor` answers [`CantorState`]: Vesper's [`CantorStatus`] and the desk's own
//!   state as the engine reports it (`desk`: channels, buses, DCAs, mute groups, snapshots,
//!   endpoints, clock, listeners, …; its shapes are the engine's, see the README).
//! - `PATCH /cantor` takes [`PatchCantor`]: a list of the engine's own commands, each
//!   `{cmd, body}` with `body` a JSON merge patch (`{"cmd": "channel", "body": {"n": 3,
//!   "fader": -6}}`), checked against an allow-list and the caller's role.
//! - `cantorChanged` events carry the [`CantorStatus`] (its `version` grows with every change
//!   of the desk; at most [`CANTOR_EVENTS_PER_SECOND`] a second).
//! - The meters socket (`/api/v1/cantor/meters`) sends binary frames ([`encode_meters`],
//!   [`decode_meters`]) about [`CANTOR_METERS_PER_SECOND`] times a second; the client may send
//!   a [`CantorMetersRequest`] to add a channel's spectrum (RTA).
//! - The headphones socket (`/api/v1/cantor/headphones`) sends the desk's headphone
//!   (monitor) bus to the engineer's PC: binary chunks, each a
//!   [`crate::TranseptMonitorHeader`] (flag [`crate::TRANSEPT_MONITOR_SOLO`] while something is
//!   soloed) and 16-bit little-endian stereo PCM, as Transept's monitor socket.
//!   Opened with `?format=idn` it sends no sound: a [`CantorHeadphonesMessage`] names the
//!   desk's IDN source and the two channels carrying the bus, for a PC with an IDN Node.
//! - The talkback socket (`/api/v1/cantor/talkback`) takes the engineer's microphone up from the
//!   PC: binary chunks the same shape (a header with `channels` 1 or 2, `rate`, then 16-bit
//!   PCM), played on desk input [`CANTOR_TALKBACK_INPUT`]; one talker at a time. Its text
//!   messages are Vesper's `talk` command's body (talk on or off and where it goes), run in
//!   order with the microphone and each answered with a [`CantorTalkReply`]; the socket gone,
//!   talk is turned off.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// The desk's input channels.
pub const CANTOR_CHANNELS: usize = 32;

/// The desk's inputs (the routable receiver's channels and in-process feeds).
pub const CANTOR_INPUTS: usize = 64;

/// The desk's sample rate.
pub const CANTOR_SAMPLE_RATE: u32 = 48_000;

/// Samples a block (1.33 ms at 48 kHz).
pub const CANTOR_BLOCK: usize = 64;

/// The first of the two desk inputs Vesper's own program sound is fed on (left, then right).
pub const CANTOR_VESPER_INPUT: usize = 63;

/// The first channel of the stereo pair "Vesper" a new desk plays Vesper's sound on (31–32;
/// any channel may take those inputs later).
pub const CANTOR_VESPER_CHANNEL: usize = 31;

/// The desk input the engineer's talkback microphone (from the PC, `/cantor/talkback`) is
/// fed on.
pub const CANTOR_TALKBACK_INPUT: usize = 62;

/// The channel a new desk names "Talkback" and gives the talkback microphone (when it is free;
/// else the nearest free one below it). The admin may pick another (`talkback_channel`).
pub const CANTOR_TALKBACK_CHANNEL: usize = 30;

/// The phones' meter messages a second (the desk's `iem_meter_hz`, set on a new desk).
pub const CANTOR_IEM_METER_HZ: u32 = 10;

/// Aux buses on the desk (the engine's count): `wedges` names some of them.
pub const CANTOR_AUX_BUSES: usize = 16;

/// The length of one headphones or talkback chunk, ms (480 frames at 48 kHz): small, so a
/// chunk is one message and a queue of them is counted in time.
pub const CANTOR_AUDIO_CHUNK_MS: u32 = 10;

/// The largest talkback chunk the server takes, bytes (header included): 100 ms of 96 kHz
/// stereo.
pub const CANTOR_TALKBACK_MAX_CHUNK: usize = 16 + 96_000 / 10 * 2 * 2;

/// A snapshot recall's fade when none is kept for it, seconds.
pub const CANTOR_DEFAULT_FADE_S: f32 = 0.2;

/// The longest snapshot recall fade, seconds.
pub const CANTOR_MAX_FADE_S: f32 = 10.0;

/// The most snapshots a desk keeps, and as many channel presets (IDN's mixer, §M.4): a new
/// name past it is refused; saving over one kept is always allowed.
pub const CANTOR_MAX_SNAPSHOTS: usize = 256;

/// The longest new snapshot or preset name, characters (IDN's mixer, §M.4).
pub const CANTOR_MAX_SNAPSHOT_NAME: usize = 64;

/// The most `cantorChanged` events a second.
pub const CANTOR_EVENTS_PER_SECOND: u32 = 10;

/// Meter frames a second on the meters socket.
pub const CANTOR_METERS_PER_SECOND: u32 = 20;

/// The most commands in one `PATCH /cantor`.
pub const CANTOR_MAX_COMMANDS: usize = 64;

/// The block sizes the desk may run (samples; IDN's `desk::BLOCKS`). Config's Engine picks
/// one (`PUT /cantor` with `block`), taken at the desk's restart.
pub const CANTOR_BLOCKS: [u16; 4] = [32, 64, 128, 256];

/// The longest delay of a desk output, ms (the engine's `output {out, delay}`).
pub const CANTOR_MAX_OUTPUT_DELAY_MS: f32 = 500.0;

/// The most custom fader layers Config keeps.
pub const CANTOR_MAX_LAYERS: usize = 16;

/// The most strips on one custom layer.
pub const CANTOR_MAX_LAYER_STRIPS: usize = 64;

/// The longest custom layer name, characters.
pub const CANTOR_MAX_LAYER_NAME: usize = 32;

/// A strip on a custom fader layer: a channel (from 1) or a DCA (`"dca:N"`, from 1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum CantorLayerStrip {
    /// An input channel, from 1.
    Channel(u16),
    /// `"dca:N"`: DCA N, from 1.
    Dca(String),
}

/// A custom fader layer (Config ▸ Desk; the Console shows it beside Inputs 1–16, 17–32 and the
/// DCAs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorLayer {
    /// Its name (1 to [`CANTOR_MAX_LAYER_NAME`] characters).
    pub name: String,
    /// Its strips in order (1 to [`CANTOR_MAX_LAYER_STRIPS`]).
    pub strips: Vec<CantorLayerStrip>,
}

/// The lowest ceiling of an [`OutputLimiter`], dBFS (the highest is 0).
pub const OUTPUT_LIMITER_MIN_DB: f32 = -24.0;

/// An output limiter's ceiling unless a person set another, dBFS.
pub const OUTPUT_LIMITER_DEFAULT_DB: f32 = -1.0;

/// The output limiter: no output it covers leaves above the ceiling (so none clips), and each
/// is 1 ms later. Off until a person turns it on, on the sound desk
/// ([`CantorStatus::output_limiter`]) and on Transept
/// ([`crate::TranseptStreamMix::output_limiter`]) each for itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputLimiter {
    /// On.
    pub on: bool,
    /// The highest level that leaves, dBFS ([`OUTPUT_LIMITER_MIN_DB`] to 0).
    pub ceiling_db: f32,
}

impl Default for OutputLimiter {
    fn default() -> Self {
        OutputLimiter {
            on: false,
            ceiling_db: OUTPUT_LIMITER_DEFAULT_DB,
        }
    }
}

impl OutputLimiter {
    /// With its ceiling to a tenth of a dB; `None`: a ceiling out of range.
    pub fn checked(self) -> Option<Self> {
        (OUTPUT_LIMITER_MIN_DB..=0.0)
            .contains(&self.ceiling_db)
            .then(|| OutputLimiter {
                ceiling_db: (self.ceiling_db * 10.0).round() / 10.0,
                ..self
            })
    }
}

/// What a snapshot's recall takes when the recall names nothing (Config ▸ Snapshots): the
/// channels, the buses (with DCAs, mute groups, talkback) and the output patch with its
/// delays. All three by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecallScope {
    /// The channels (names, gains, EQ, sends…).
    pub channels: bool,
    /// The buses, with DCAs, mute groups and talkback.
    pub buses: bool,
    /// The output patch with its delays.
    pub outputs: bool,
}

impl Default for CantorRecallScope {
    fn default() -> Self {
        CantorRecallScope {
            channels: true,
            buses: true,
            outputs: true,
        }
    }
}

impl CantorRecallScope {
    /// Takes everything (a recall needs no `scope`).
    pub fn is_all(&self) -> bool {
        self.channels && self.buses && self.outputs
    }
}

/// An IDN audio source the desk can take (`GET /cantor/sources`): Config's "Sources found on
/// IDN", routed onto free desk inputs with the engine's `route` command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorSource {
    /// Its full name (`HOST (name)`): the `tx` of a route.
    pub name: String,
    /// Its channels (0: not known).
    pub channels: u16,
    /// The machine sending it.
    pub machine: String,
    /// Where its sound starts, as the sending program said: the device (a sound card's, a
    /// network device's, a desk's name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub device: Option<String>,
    /// What kind of thing that is (`sound_card`, `network_device`, `desk`, `program`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<String>,
    /// Each of its channels' names there, in order (`Mic 5`, `Main L`); empty: not said.
    #[serde(default)]
    pub channel_names: Vec<String>,
}

/// A route onto the desk's own receiver: what feeds one desk input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRoute {
    /// The desk input, from 1 (the route's `ch` + 1).
    pub input: u16,
    /// The source's full name (`HOST (name)`, the route's `tx`).
    pub source: String,
    /// The source's channel, from 0 (the route's `tx_ch`).
    pub source_channel: u16,
}

/// `GET /api/v1/cantor/sources`: the audio sources the desk can take and its own receiver, read
/// from the engine's routing data (`Console::routing()`): the network's sources and this
/// machine's transmitters (the desk's own outputs left out). Empty, with `problem` saying why,
/// while the desk doesn't run or without an IDN Node on this machine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorSources {
    /// The server's IDN Node is in a site.
    pub site: bool,
    /// The sources, by machine and name; the desk's own outputs left out.
    pub sources: Vec<CantorSource>,
    /// The desk's own receiver (the `receiver` of a `route`; "" while unknown).
    #[serde(default)]
    pub receiver: String,
    /// Its channels: the desk inputs a route can feed (0 while unknown).
    #[serde(default)]
    pub inputs: u16,
    /// The routes onto it now, by desk input. A desk input below `inputs` with none is free.
    #[serde(default)]
    pub routes: Vec<CantorRoute>,
    /// Why there is nothing to list (no IDN Node on this machine, the desk doesn't run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// Vesper's side of the desk: the setting, the engine, the snapshots' fades.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorStatus {
    /// The Cantor setting: the desk runs on this server.
    pub enabled: bool,
    /// The desk's engine runs.
    pub running: bool,
    /// Why the engine doesn't run although the setting is on (a failed start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The desk's state version: it grows with every change (0 while it doesn't run).
    pub version: u64,
    /// Each snapshot's recall fade in seconds, kept by Vesper (absent: `default_fade_s`).
    pub snapshot_fades: BTreeMap<String, f32>,
    /// The first of the desk inputs Vesper's program sound is fed on (left; right is the next).
    pub vesper_input: u16,
    /// The aux buses (from 1) that are the stage's wedges: Talk ▸ Wedges talks into these
    /// (admins set them, `wedges`).
    #[serde(default)]
    pub wedges: Vec<u16>,
    /// The aux buses (from 1) that feed in-ear packs: a device of the site may be given one to
    /// set (operators mark them, `packs`).
    #[serde(default)]
    pub packs: Vec<u16>,
    /// The desk input the PC's talkback microphone is fed on ([`CANTOR_TALKBACK_INPUT`]).
    #[serde(default)]
    pub talkback_input: u16,
    /// A PC's talkback microphone is connected (`/cantor/talkback`).
    #[serde(default)]
    pub talker: bool,
    /// Config's custom fader layers (admins set them, `layers`).
    #[serde(default)]
    pub layers: Vec<CantorLayer>,
    /// Samples a block the desk is set to run (one of [`CANTOR_BLOCKS`]; `PUT /cantor` with
    /// `block`); the desk's state's `block` is what it runs now.
    #[serde(default)]
    pub block: u16,
    /// What a recall takes when it names nothing (admins set it, `recall_defaults`).
    #[serde(default)]
    pub recall_scope: CantorRecallScope,
    /// A snapshot's recall fade when none is kept for it, seconds (admins set it,
    /// `recall_defaults`; [`CANTOR_DEFAULT_FADE_S`] on a new server).
    #[serde(default)]
    pub default_fade_s: f32,
    /// The desk's output limiter (admins set it, `output_limiter`): off until a person turns
    /// it on.
    #[serde(default)]
    pub output_limiter: OutputLimiter,
    /// Vesper's own settings' version (wedges, layers, recall defaults, snapshot fades, output
    /// limiter): it grows with every change of them, which leaves `version` (the desk's) as it is.
    /// A read is newer than another by (`version`, `config_version`).
    #[serde(default)]
    pub config_version: u64,
    /// A new desk: the starters are offered ("Spoken service", "Worship band") until one is
    /// applied or the offer is put aside (`starter_offer` with `{off: true}`).
    #[serde(default)]
    pub offer_starters: bool,
    /// Vesper drops markers in the recording by itself as the show runs (a new song or
    /// presentation on the screens, a playlist section such as "Sermon"); admins turn it off
    /// with `auto_markers {on: false}`.
    #[serde(default)]
    pub auto_markers: bool,
    /// The buses ringing now or holding feedback notches (the desk's feedback detection).
    #[serde(default)]
    pub feedback: Vec<CantorFeedback>,
    /// Who is on the desk's OSC port, counted (absent while OSC doesn't listen): Config ▸
    /// Control surfaces reads the list (`GET /cantor/surfaces`) again when these change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub osc: Option<CantorOscCount>,
    /// The desk falling behind real time (absent until it first did since it started): it
    /// changes once when the desk starts being behind and once when it is on time again, so
    /// `cantorChanged` comes once per time behind, never per block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub behind: Option<CantorBehind>,
    /// The last recording that stopped by itself, or didn't start (absent: none, a person put
    /// the warning aside, or a recording runs again). Kept across a restart of the server. A
    /// stop a person asked for is never here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recording_stopped: Option<CantorRecordingStopped>,
    /// What is wrong on the desk now that a person should know of, as long as it lasts.
    #[serde(default)]
    pub problems: Vec<CantorProblem>,
    /// The desk ended by itself while it recorded or played something, and was started again
    /// (until a person puts it aside).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub restarted: Option<CantorRestarted>,
}

/// What a start of the desk after it ended by itself (a crash, a power cut) did about what ran.
/// Its settings are as they were; talk and every solo are off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRestarted {
    /// Which one this is (`recording_stopped_dismiss {id}` puts it aside).
    pub id: i64,
    /// When it ran again (ms since 1970, Vesper's clock).
    pub at_ms: i64,
    /// The recording that was being made: it goes on as a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recording: Option<CantorRecordingAgain>,
    /// What else ran and is stopped: nothing of it is started again by itself.
    #[serde(default)]
    pub stopped: Vec<CantorStoppedPart>,
}

/// A recording cut off by the desk's end, and the one started in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecordingAgain {
    /// The recording cut off: it keeps all but about its last two seconds.
    pub before: String,
    /// The one that goes on (absent: it couldn't be started; `recordingStopped` says why).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub now: Option<String>,
}

/// Something of the desk's that stops with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CantorStoppedPart {
    /// A soundcheck: the live inputs are back.
    Soundcheck,
    /// The track player.
    Player,
    /// An export of a recording.
    Export,
}

/// A recording that stopped by itself (the disk full or gone, a write error), or one that a
/// person asked for and the desk couldn't start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecordingStopped {
    /// Which warning this is (`recording_stopped_dismiss {id}` puts it aside).
    pub id: i64,
    /// The recording's name (its folder); empty: one that didn't start and had no name.
    pub recording: String,
    /// It had started (false: it didn't start).
    pub started: bool,
    /// When Vesper heard of it (ms since 1970, Vesper's clock; the desk tells within about a
    /// second).
    pub at_ms: i64,
    /// Why, in the desk's words.
    pub why: String,
    /// Free space then where recordings go, bytes (absent: that folder can't be reached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub free_bytes: Option<u64>,
    /// How much of it can be played, seconds, as the desk lists it once its files are finished
    /// (absent: not known, or not yet); it may be about 2 seconds short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kept_seconds: Option<f64>,
}

/// Something wrong on the desk now (IDN's desk state's `problems`), said until it is over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CantorProblem {
    /// A file of the desk's own (its settings, snapshots, presets) couldn't be saved.
    NotSaved {
        /// The file.
        file: String,
        /// Why, in the desk's words.
        error: String,
    },
    /// A plugin doesn't work, or the plugins of a strip or of the whole desk don't. When one
    /// can't be loaded its strip plays without any of its plugins (the desk tries again by
    /// itself, ever more seldom); one that crashed while playing is bypassed alone. The desk
    /// doesn't tell the two apart.
    PluginFailed {
        /// The strip as the desk names it (`channel 3`, `aux 2`, `group 1`, `fx 4`,
        /// `matrix 1`, `main`, …); empty: the desk didn't name one.
        strip: String,
        /// The plugin's name (absent: not one plugin, or not known).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        plugin: Option<String>,
        /// Why, in the desk's words.
        error: String,
    },
    /// The recording being made goes on, but part of it may not be on the disk.
    RecordingTrouble {
        /// The recording's name (its folder).
        recording: String,
        /// Why, in the desk's words.
        error: String,
    },
    /// The disk of the recording being made is getting full (the desk's `disk_low`: under 5 GB
    /// or a twentieth free; it tells this only while it records).
    DiskLow {
        /// The recording's name (its folder).
        recording: String,
        /// Free space there now, bytes, rounded down (to 100 MB; under 1 GB to 10 MB), so that
        /// it doesn't change all the time (absent: not known).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        free_bytes: Option<u64>,
    },
    /// The recording being made can't be written as fast as it comes (the desk's
    /// `recorder_late`): told before any of it is lost. How far behind it is and what was lost
    /// is in the desk state's `record` (`lag_s`, `dropped_blocks`).
    RecordingLate {
        /// The recording's name (its folder).
        recording: String,
    },
    /// Something is wrong with the desk's sound, in the desk's words.
    Sound {
        /// The desk's name for it: `sound_missing`, `source_clock_wrong`, `clock_here_wrong`,
        /// `clock_restarted`, `realtime_refused` or `plugins_late`.
        problem: String,
        /// What it is.
        error: String,
    },
    /// The desk started before this machine's IDN Node was there: its outputs on the network
    /// take no receiver (they would be unencrypted). The sound cards work. Once the Node is
    /// there the desk opens them by itself within seconds, nothing interrupted.
    WaitingForNode {
        /// The Node is there, but the desk couldn't take all of it yet (it tries again every
        /// minute; turning Cantor off and on does it too).
        node_here: bool,
    },
}

/// The desk falling behind real time (IDN's desk clock, §M.39), as its `behind` events said
/// it: a block is behind when its processing starts more than `threshold_ms` after it was due;
/// one time behind ends once the desk has stayed on time for a second. The figures are those
/// at the last event (they don't move during a time behind).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorBehind {
    /// Behind now: a time behind started and hasn't ended.
    pub now: bool,
    /// Times the desk fell behind since it started.
    pub count: u64,
    /// The latest a block started in the newest time behind, ms (at its start while `now`).
    pub last_ms: f64,
    /// The latest any block started since the desk started, ms.
    pub worst_ms: f64,
    /// The desk's time spent behind since it started, ms.
    pub total_ms: f64,
    /// How late a block may start before it counts (the desk's `behind_ms`), ms.
    pub threshold_ms: f64,
    /// When the newest time behind started (ms since 1970, Vesper's clock).
    pub since_ms: i64,
    /// The last time behind that ended (absent before the first ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<CantorBehindEpisode>,
}

/// One time behind of the desk, ended.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorBehindEpisode {
    /// The runs of late blocks in it.
    pub times: u64,
    /// How long it lasted, ms.
    pub lasted_ms: f64,
    /// The latest a block started in it, ms.
    pub worst_ms: f64,
    /// When it ended (ms since 1970, Vesper's clock).
    pub ended_ms: i64,
}

/// The senders on the desk's OSC port, counted (IDN's state `osc` and its refused senders).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorOscCount {
    /// Senders the desk listens to now.
    pub clients: u16,
    /// Those of them subscribed to the desk's changes.
    pub subscribers: u16,
    /// Senders heard whose messages were not taken (the newest 16 are kept).
    pub refused: u16,
    /// A key of the refused senders' addresses (0: none): it changes when a new address is
    /// refused, also once `refused` stays at 16, and not when one already there sends again.
    pub refused_key: u32,
}

/// One bus's feedback: the rings heard now and the notches placed (IDN's `feedback` state).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorFeedback {
    /// The bus as the desk calls it: `main`, `aux 2`, `group 1`, `matrix 3`, `fx 1`,
    /// `stream`, `headphones`.
    pub bus: String,
    /// Its name.
    pub name: String,
    /// `off`, `detect` or `notch`.
    pub mode: String,
    /// The rings heard now, Hz (to 10 Hz), the loudest first.
    pub rings: Vec<f32>,
    /// The notches placed (up to six).
    pub notches: Vec<CantorNotch>,
}

/// A feedback notch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorNotch {
    /// Its frequency, Hz (to 10 Hz).
    pub hz: f32,
    /// How deep it cuts, dB (whole dB).
    pub depth_db: f32,
}

/// `GET /api/v1/cantor`: Vesper's status and the desk's state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorState {
    /// Vesper's side.
    pub status: CantorStatus,
    /// The desk's state as the engine reports it (null while it doesn't run).
    #[ts(type = "unknown")]
    pub desk: serde_json::Value,
    /// Each desk bus's sources in the engine's output patch (`bus:J`, left then right), by
    /// bus: `main`, `aux:N`, `group:N`, `matrix:N`, `fx:N`, `stream`, `headphones`. Routing
    /// reads which buses an endpoint's outputs carry from it, and patches a bus with it.
    #[serde(default)]
    pub bus_sources: BTreeMap<String, Vec<String>>,
    /// The desk's own clock: the samples (a channel's, at [`CANTOR_SAMPLE_RATE`]) it has run
    /// since it started (IDN's `samples_run`), read with `desk` (0 while it doesn't run). A desk short of time runs
    /// its blocks late and falls behind the wall clock; a recording's length and the
    /// soundcheck's `position` go by this clock, not the wall's.
    #[serde(default)]
    pub desk_frames: u64,
}

/// `PUT /api/v1/cantor` (admins): the setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutCantor {
    /// On: the desk starts (and at every server start); off: it stops (its state kept).
    pub enabled: bool,
    /// Samples a block from the desk's next start (one of [`CANTOR_BLOCKS`]; absent:
    /// unchanged). A running desk is restarted to take a new one (a moment of silence).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub block: Option<u16>,
    /// Turn it off although it is in use (else `409 liveShow`, as
    /// [`crate::SetService::confirm`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub confirm: bool,
}

/// One desk command: the engine's command name and its body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorCommand {
    /// The command (`channel`, `bus`, `snapshot_recall`, …; see the README for the list and
    /// who may send each).
    pub cmd: String,
    /// Its body: a JSON merge patch for settings, the engine's fields otherwise.
    #[serde(default)]
    #[ts(type = "unknown")]
    pub body: serde_json::Value,
}

/// `PATCH /api/v1/cantor`: commands run in order; a refused one is skipped and the rest still
/// run. Any refusal is the answer (`400`): each said as `command N (cmd): why`, joined by `; `.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PatchCantor {
    /// The commands (1 to [`CANTOR_MAX_COMMANDS`]).
    pub commands: Vec<CantorCommand>,
}

/// A text message the client sends on the meters socket.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorMetersRequest {
    /// The channel (from 1) whose spectrum (RTA) comes with the meters as section `rta`;
    /// null or absent: none.
    #[serde(default)]
    #[ts(optional)]
    pub rta: Option<u16>,
}

/// The server's answer on the talkback socket to each `talk` text message: `error` when it was
/// refused (absent: done).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorTalkReply {
    /// Why the talk command was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// The longest title a recording is given (characters).
pub const CANTOR_MAX_RECORDING_TITLE: usize = 120;

/// The most points a recording's waveform is asked in (`GET /cantor/peaks?points=`).
pub const CANTOR_MAX_PEAK_POINTS: u32 = 4096;

/// Where a recording is kept: the media library's `Recordings/` (one library item of kind
/// `recording`) or the desk's own recordings folder (a server without the media library).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CantorRecordingPlace {
    /// The media library's `Recordings/`.
    Library,
    /// The desk's own recordings folder.
    Folder,
}

/// One track of a recording: the desk channel it was recorded for (its number in the peaks'
/// `track`) and its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecordingTrack {
    /// The desk channel (from 1).
    pub channel: u16,
    /// The channel's name when it was recorded.
    pub name: String,
}

/// One multitrack recording of the desk (`GET /cantor/recordings`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecording {
    /// Its folder's name: what the desk's commands name it by (`soundcheck {name}`, …).
    pub name: String,
    /// What it is called: the library item's title (a rename), else its name.
    pub title: String,
    /// Where it is kept.
    pub place: CantorRecordingPlace,
    /// When it started, the desk's local time as it writes it ("2026-12-16 09.30"; null: not
    /// known).
    #[serde(default)]
    pub started: Option<String>,
    /// Its length, seconds.
    pub seconds: f64,
    /// Its size on disk, bytes (null: not known).
    #[serde(default)]
    pub bytes: Option<u64>,
    /// Its tracks, by desk channel.
    pub tracks: Vec<CantorRecordingTrack>,
    /// Still being recorded.
    #[serde(default)]
    pub growing: bool,
    /// Every track has its waveform data.
    #[serde(default)]
    pub peaks: bool,
    /// Its id in the media library (in the library only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub library_id: Option<String>,
    /// Its sound is only in the cloud: a soundcheck with it brings it back first.
    #[serde(default)]
    pub in_cloud: bool,
    /// The languages it has a transcript in, of the whole or of a track (`/transcripts`).
    #[serde(default)]
    pub transcripts: Vec<String>,
    /// Its markers, in order of their place.
    #[serde(default)]
    pub markers: Vec<CantorMarker>,
}

/// The longest name a marker is given (characters).
pub const CANTOR_MAX_MARKER_NAME: usize = 120;

/// A marker in a recording (IDN's desk keeps them: `markers.json` beside the recording, and the
/// WAVs' cue chunks, which other audio editors show).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorMarker {
    /// Its id in the recording: never changes, never used again.
    pub id: u32,
    /// Its place from the recording's start, seconds.
    pub at: f64,
    /// Its name ("Marker N" when none was given).
    pub name: String,
    /// Its colour (`#rrggbb`; null: the default).
    #[serde(default)]
    pub color: Option<String>,
    /// What it marks: `song`, `scripture`, `presentation`, `section` (dropped by Vesper as the
    /// show runs), null for a marker placed by hand.
    #[serde(default)]
    pub kind: Option<String>,
    /// Who placed it (the PC's or user's name; "Vesper" for the automatic ones).
    #[serde(default)]
    pub by: Option<String>,
}

/// `POST /cantor/markers`: a marker in the recording being made, now (less `agoMs`, the
/// press's delay).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PostCantorMarker {
    /// Its name (absent or empty: "Marker N").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its colour (`#rrggbb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
    /// How long ago the press was, ms (at most 10 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ago_ms: Option<u32>,
}

/// `POST /cantor/recordings/{name}/markers` (a new marker at `at`) and `PATCH
/// /cantor/recordings/{name}/markers/{id}` (what is given changes; an empty name gives back
/// "Marker N", an empty colour clears it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorMarkerChange {
    /// Its place, seconds from the recording's start (required for a new one; not past the
    /// end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub at: Option<f64>,
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its colour (`#rrggbb`; empty: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub color: Option<String>,
}

/// The OSC port Config offers first (the admin may choose another from 1024).
pub const CANTOR_OSC_PORT: u16 = 9000;

/// The most addresses an OSC allow list holds.
pub const CANTOR_MAX_OSC_ALLOW: usize = 32;

/// `GET /cantor/surfaces` (admins): the desk's control surfaces, Mackie Control over MIDI and
/// OSC over UDP, as set and as running. Both are full control of the desk on the local network
/// (IDN's desk: no sign-in; OSC listens only to the allow list's senders when it has one).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorSurfaces {
    /// The setting's revision: changes with every change of it. Give it back as
    /// `PutCantorSurfaces.rev` so a change made on an older read is refused (`409`).
    pub rev: u32,
    /// The Mackie Control surface.
    pub mackie: CantorMackie,
    /// OSC control.
    pub osc: CantorOsc,
    /// This machine's MIDI inputs and outputs by name (empty when none or unreadable).
    pub midi_inputs: Vec<String>,
    /// See `midi_inputs`.
    pub midi_outputs: Vec<String>,
    /// Why the MIDI ports couldn't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub midi_problem: Option<String>,
    /// The desk runs (the surfaces run only with it).
    pub running: bool,
}

/// The Mackie Control surface: set and running.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorMackie {
    /// The MIDI port's name (or part of it) the desk connects to; absent: off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub port: Option<String>,
    /// The desk reaches the surface now.
    pub connected: bool,
    /// Why it doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// OSC control: set and running.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorOsc {
    /// On.
    pub on: bool,
    /// The UDP port set.
    pub port: u16,
    /// The senders listened to (IP addresses; at least one while OSC is on).
    pub allow: Vec<String>,
    /// The UDP port it listens on now (absent: not listening).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub listening: Option<u16>,
    /// Why it doesn't listen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The senders the desk listens to now, the one heard last first (IDN keeps one from its
    /// first message until the desk's `osc_client_keep_s` after its last, 300 s by default, or
    /// while it subscribes; 64 at most). Empty while not listening.
    #[serde(default)]
    pub clients: Vec<CantorOscClient>,
    /// Senders heard whose messages were not taken (not on the allow list), the one heard last
    /// first (IDN keeps the newest 16).
    #[serde(default)]
    pub refused: Vec<CantorOscRefused>,
}

/// One sender on the desk's OSC port (IDN's `osc_clients`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorOscClient {
    /// Its IP address.
    pub address: String,
    /// The UDP port it sends from.
    pub port: u16,
    /// When its first message came (Unix ms).
    pub first_heard: u64,
    /// When its last message came (Unix ms).
    pub last_heard: u64,
    /// Seconds since its last message, when read (the server's clock: count on from the read).
    pub ago_s: f64,
    /// Messages taken from it.
    pub messages: u64,
    /// Its last message's OSC address (`/ch/3/fader`; never its values).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<String>,
    /// It subscribes to the desk's changes (`/subscribe`).
    pub subscriber: bool,
    /// Its subscription takes the meters too (`/subscribe "meters"`).
    pub meters: bool,
    /// Seconds left of its subscription unless renewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub subscribed_for_s: Option<f64>,
    /// What the desk sends it is held back now: answers and changes to one address are held to
    /// a budget a second (IDN's `ANSWER_BYTES_PER_S`).
    pub held: bool,
}

/// A sender on the desk's OSC port whose messages were not taken.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorOscRefused {
    /// Its IP address.
    pub address: String,
    /// When its last message came (Unix ms).
    pub last_heard: u64,
    /// Seconds since its last message, when read.
    pub ago_s: f64,
    /// Messages refused.
    pub messages: u64,
}

/// `PUT /cantor/surfaces` (admins): the control surfaces as wanted, both given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutCantorSurfaces {
    /// The `rev` of the read this change was made on: `409` when the setting changed since
    /// (another admin's change); absent: no check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rev: Option<u32>,
    /// The Mackie Control surface's MIDI port name (or part of it); absent or empty: off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mackie: Option<String>,
    /// OSC; absent: off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub osc: Option<PutCantorOsc>,
}

/// OSC as wanted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutCantorOsc {
    /// The UDP port, 1024–65535.
    pub port: u16,
    /// The only senders listened to (IP addresses, 1 to `CANTOR_MAX_OSC_ALLOW`: OSC has no
    /// password, so an empty list is refused).
    #[serde(default)]
    pub allow: Vec<String>,
}

/// `GET /cantor/recordings`: the desk's recordings, newest first (the one being made among
/// them, `growing`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorRecordings {
    /// The recordings.
    pub recordings: Vec<CantorRecording>,
    /// New recordings go into the media library (else the desk's own folder).
    #[serde(default)]
    pub library: bool,
    /// Why there is nothing to list (the desk doesn't run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// `GET /cantor/peaks?recording=NAME[&track=N][&points=P]`: a recording's waveform, a min and
/// max pair (−127 to 127 of full scale) every `level` samples; one track, or every track
/// together (`track` absent: the loudest of them at each point).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorPeaks {
    /// Sample rate, Hz.
    pub rate: u32,
    /// Samples a pair.
    pub level: u32,
    /// Samples in the recording (of the longest track).
    pub frames: u64,
    /// Still being recorded (the waveform grows).
    pub growing: bool,
    /// Each pair's lowest sample.
    pub min: Vec<i8>,
    /// Each pair's highest sample.
    pub max: Vec<i8>,
}

/// `PATCH /cantor/recordings/{name}`: its title (empty: its name again).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PatchCantorRecording {
    /// The new title.
    pub title: String,
}

/// What the headphones socket opened as IDN media (`/api/v1/cantor/headphones?format=idn`,
/// capability `cantorIdnHeadphones`) sends: text only, no sound. The desk's headphone bus is
/// on the desk's own IDN source (`HOST (Cantor)`, the output patch's two outputs that carry
/// it); the PC receives those two channels through its IDN Node and plays them. Sent at once
/// and again whenever it changes (the patch moved the bus, a solo came or went, the desk
/// restarted). The socket open is the PC listening: closed, nothing is held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CantorHeadphonesMessage {
    /// Where the headphone bus is on the network.
    IdnSource {
        /// The desk's IDN source, `HOST (Cantor)`.
        source: String,
        /// Its port on the server's machine (for a client that reaches the server directly:
        /// `<server address>:<port>`); absent when not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        port: Option<u16>,
        /// The source's channels (from 0) carrying the bus's left and right: receive only
        /// these (IDN's `channels/1`: the source sends no others).
        channels: Vec<u16>,
        /// A channel is soloed (the bus plays the solo, else the main mix).
        solo: bool,
    },
    /// No headphone bus on the network now, and why (the desk isn't running, the patch
    /// carries the bus nowhere, the server has no IDN output for it): the client plays the
    /// headphones over the socket instead (without `format`).
    Unavailable {
        /// Why, for people.
        message: String,
    },
}

/// The first bytes of a meters frame.
pub const CANTOR_METERS_MAGIC: [u8; 4] = *b"CMTR";

/// The meters frame version this server writes.
pub const CANTOR_METERS_VERSION: u8 = 1;

/// Size of a meters frame's header.
pub const CANTOR_METERS_HEADER_LEN: usize = 16;

/// A level that is off (−∞) in a meters frame, tenths of a dB.
pub const CANTOR_METERS_OFF: i16 = -1440;

/// One section of a meters frame: rows of values in dB.
#[derive(Clone, Debug, PartialEq)]
pub struct CantorMeterSection {
    /// Its name: the engine's meters key (`ch`: per channel `[in peak, in RMS, out peak,
    /// out RMS, gate GR, comp GR, limiter GR, de-esser GR]`; `auto`, `late`, `out`,
    /// `bus_late`, `bus_gr`, `bus_lufs`: see the README), or `rta` (the requested channel's
    /// spectrum, one row).
    pub name: String,
    /// Values per row.
    pub cols: u8,
    /// `rows × cols` values, tenths of a dB ([`CANTOR_METERS_OFF`]: off, or no value).
    pub values: Vec<i16>,
}

/// Encodes a meters frame:
///
/// ```text
/// offset  size  field
///      0     4  "CMTR"
///      4     1  version (1)
///      5     1  sections
///      6     2  reserved (0)
///      8     8  sequence, u64 LE (grows by 1 a frame; a jump: frames were skipped)
///     16     …  sections, each: name length u8, name (UTF-8), rows u16 LE, cols u8,
///               then rows × cols values, i16 LE, tenths of a dB
/// ```
pub fn encode_meters(sequence: u64, sections: &[CantorMeterSection]) -> Vec<u8> {
    let mut b = Vec::with_capacity(CANTOR_METERS_HEADER_LEN + 1024);
    b.extend_from_slice(&CANTOR_METERS_MAGIC);
    b.push(CANTOR_METERS_VERSION);
    let n = sections.len().min(u8::MAX as usize);
    b.push(n as u8);
    b.extend_from_slice(&[0, 0]);
    b.extend_from_slice(&sequence.to_le_bytes());
    for s in &sections[..n] {
        let name = &s.name.as_bytes()[..s.name.len().min(u8::MAX as usize)];
        b.push(name.len() as u8);
        b.extend_from_slice(name);
        let cols = usize::from(s.cols.max(1));
        let rows = (s.values.len() / cols).min(u16::MAX as usize);
        b.extend_from_slice(&(rows as u16).to_le_bytes());
        b.push(cols as u8);
        for v in &s.values[..rows * cols] {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    b
}

/// Decodes a meters frame: its sequence and sections (`None`: not one, or cut short).
pub fn decode_meters(b: &[u8]) -> Option<(u64, Vec<CantorMeterSection>)> {
    if b.len() < CANTOR_METERS_HEADER_LEN
        || b[..4] != CANTOR_METERS_MAGIC
        || b[4] != CANTOR_METERS_VERSION
    {
        return None;
    }
    let count = usize::from(b[5]);
    let sequence = u64::from_le_bytes(b[8..16].try_into().ok()?);
    let mut at = CANTOR_METERS_HEADER_LEN;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let len = usize::from(*b.get(at)?);
        at += 1;
        let name = std::str::from_utf8(b.get(at..at + len)?).ok()?.to_string();
        at += len;
        let rows = usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
        let cols = *b.get(at + 2)?;
        at += 3;
        let n = rows * usize::from(cols);
        let raw = b.get(at..at + n * 2)?;
        at += n * 2;
        let values = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| i16::from_le_bytes(*c))
            .collect();
        out.push(CantorMeterSection { name, cols, values });
    }
    Some((sequence, out))
}

/// A section from one of the engine's meters values: rows of numbers (`[[…], […]]`), one
/// row (`[…]`) or one number; `None` for anything else (an object, text). A missing or null
/// value is [`CANTOR_METERS_OFF`]; rows shorter than the longest are filled with it.
pub fn meter_section(name: &str, v: &serde_json::Value) -> Option<CantorMeterSection> {
    section_of(name, v, &|x: &serde_json::Value| level_tenths(x.as_f64()))
}

/// The engine's late counts (`late`, `bus_late`) are running counts since the desk started; a
/// meters frame carries each as `count % CANTOR_METERS_COUNT_WRAP` (in tenths like every value),
/// so a client sees a count grow (change) however long the desk runs.
pub const CANTOR_METERS_COUNT_WRAP: u64 = 3000;

/// A level (dB) in tenths as a frame carries it: clamped to [`CANTOR_METERS_OFF`]…100 dB;
/// `None` or not finite: [`CANTOR_METERS_OFF`].
fn level_tenths(v: Option<f64>) -> i16 {
    v.filter(|f| f.is_finite())
        .map(|f| {
            (f * 10.0)
                .round()
                .clamp(f64::from(CANTOR_METERS_OFF), 1000.0) as i16
        })
        .unwrap_or(CANTOR_METERS_OFF)
}

/// A section of levels from rows of `cols` values each (dB; `None`: off, or no value, as a
/// bus whose loudness isn't metered). `None` when there is nothing (`cols` 0, no values).
pub fn level_rows(name: &str, cols: usize, values: &[Option<f64>]) -> Option<CantorMeterSection> {
    let cols = cols.min(u8::MAX as usize);
    if cols == 0 || values.len() < cols {
        return None;
    }
    let rows = values.len() / cols;
    Some(CantorMeterSection {
        name: name.to_string(),
        cols: cols as u8,
        values: values[..rows * cols]
            .iter()
            .map(|v| level_tenths(*v))
            .collect(),
    })
}

/// A section of running counts, one row ([`CANTOR_METERS_COUNT_WRAP`]): `late` per channel,
/// `bus_late` per bus place. `None` for no counts.
pub fn count_row(name: &str, counts: &[u64]) -> Option<CantorMeterSection> {
    let cols = counts.len().min(u8::MAX as usize);
    if cols == 0 {
        return None;
    }
    Some(CantorMeterSection {
        name: name.to_string(),
        cols: cols as u8,
        values: counts[..cols]
            .iter()
            .map(|n| ((n % CANTOR_METERS_COUNT_WRAP) * 10) as i16)
            .collect(),
    })
}

fn section_of(
    name: &str,
    v: &serde_json::Value,
    tenths: &dyn Fn(&serde_json::Value) -> i16,
) -> Option<CantorMeterSection> {
    use serde_json::Value;
    let rows: Vec<Vec<i16>> = match v {
        Value::Number(_) => vec![vec![tenths(v)]],
        Value::Array(a) if a.iter().all(|x| x.is_array()) && !a.is_empty() => a
            .iter()
            .map(|r| {
                r.as_array()
                    .map(|r| r.iter().map(tenths).collect())
                    .unwrap_or_default()
            })
            .collect(),
        Value::Array(a) if a.iter().all(|x| x.is_number() || x.is_null()) => {
            vec![a.iter().map(tenths).collect()]
        }
        _ => return None,
    };
    let cols = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .min(u8::MAX as usize);
    if cols == 0 {
        return None;
    }
    let mut values = Vec::with_capacity(rows.len() * cols);
    for r in rows {
        let mut r = r;
        r.resize(cols, CANTOR_METERS_OFF);
        values.extend_from_slice(&r[..cols]);
    }
    Some(CantorMeterSection {
        name: name.to_string(),
        cols: cols as u8,
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_output_limiter_is_off_until_set_and_its_ceiling_is_checked() {
        let off = CantorStatus::default().output_limiter;
        assert_eq!(
            serde_json::to_value(off).unwrap(),
            json!({"on": false, "ceilingDb": -1.0})
        );
        let at = |ceiling_db| {
            let l = OutputLimiter {
                on: true,
                ceiling_db,
            };
            l.checked().map(|l| l.ceiling_db)
        };
        assert_eq!(at(-3.04), Some(-3.0));
        assert_eq!((at(-24.0), at(0.0)), (Some(-24.0), Some(0.0)));
        for bad in [-24.5, 0.5, f32::NAN, f32::NEG_INFINITY] {
            assert_eq!(at(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_headphones_idn_messages_read_as_the_app_takes_them() {
        let m = CantorHeadphonesMessage::IdnSource {
            source: "BOX (Cantor)".into(),
            port: Some(5961),
            channels: vec![50, 51],
            solo: true,
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"type": "idnSource", "source": "BOX (Cantor)", "port": 5961,
                "channels": [50, 51], "solo": true})
        );
        let m = CantorHeadphonesMessage::Unavailable {
            message: "Cantor is off".into(),
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"type": "unavailable", "message": "Cantor is off"})
        );
        let back: CantorHeadphonesMessage = serde_json::from_value(
            json!({"type": "idnSource", "source": "BOX (Cantor)", "channels": [0, 1], "solo": false}),
        )
        .unwrap();
        assert!(matches!(
            back,
            CantorHeadphonesMessage::IdnSource { port: None, .. }
        ));
    }

    #[test]
    fn layers_and_the_recall_scope_read_as_the_app_sends_them() {
        let l: CantorLayer =
            serde_json::from_value(json!({"name": "Band", "strips": [3, "dca:2"]})).unwrap();
        assert_eq!(
            l.strips,
            vec![
                CantorLayerStrip::Channel(3),
                CantorLayerStrip::Dca("dca:2".into())
            ]
        );
        assert_eq!(
            serde_json::to_value(&l).unwrap(),
            json!({"name": "Band", "strips": [3, "dca:2"]})
        );
        // A status from before these fields: every recall takes everything.
        let st: CantorStatus = serde_json::from_value(json!({
            "enabled": true, "running": false, "version": 0, "snapshotFades": {}, "vesperInput": 63
        }))
        .unwrap();
        assert!(st.recall_scope.is_all());
        assert!(st.layers.is_empty());
        let put: PutCantor = serde_json::from_value(json!({"enabled": true})).unwrap();
        assert_eq!(put.block, None);
        assert_eq!(
            serde_json::to_value(PutCantor {
                enabled: true,
                block: Some(128),
                confirm: false,
            })
            .unwrap(),
            json!({"enabled": true, "block": 128})
        );
    }

    #[test]
    fn meters_round_trip() {
        let ch = meter_section("ch", &json!([[-3.04, -12.0, null], [-144.0, 0.5]])).unwrap();
        assert_eq!(ch.cols, 3);
        assert_eq!(ch.values, vec![-30, -120, -1440, -1440, 5, -1440]);
        let lufs = meter_section("lufs", &json!([-23.0, -22.5, null])).unwrap();
        let one = meter_section("x", &json!(-6.0)).unwrap();
        assert!(meter_section("obj", &json!({"a": 1})).is_none());
        assert!(meter_section("empty", &json!([])).is_none());
        let frame = encode_meters(7, &[ch.clone(), lufs.clone(), one.clone()]);
        let (seq, back) = decode_meters(&frame).unwrap();
        assert_eq!(seq, 7);
        assert_eq!(back, vec![ch, lufs, one]);
        assert!(
            decode_meters(&frame[..frame.len() - 1]).is_none(),
            "cut short"
        );
        assert!(decode_meters(b"nope").is_none());
    }

    #[test]
    fn late_counts_wrap_and_are_never_clamped() {
        // Running counts past the dB clamp (100.0) still change from frame to frame.
        let late = count_row("late", &[0, 7, 250, 3001, 2999, 6000]).unwrap();
        assert_eq!(late.cols, 6);
        assert_eq!(late.values, vec![0, 70, 2500, 10, 29990, 0]);
        assert!(count_row("late", &[]).is_none());
    }

    #[test]
    fn level_rows_keep_their_places_with_nothing_as_off() {
        // `bus_lufs`: [M, S, I] per bus place, none where a bus isn't metered.
        let lufs = level_rows(
            "bus_lufs",
            3,
            &[
                Some(-23.04),
                Some(-22.5),
                Some(f64::NEG_INFINITY),
                None,
                None,
                None,
            ],
        )
        .unwrap();
        assert_eq!(lufs.cols, 3);
        assert_eq!(lufs.values, vec![-230, -225, -1440, -1440, -1440, -1440]);
        let (_, back) = decode_meters(&encode_meters(1, std::slice::from_ref(&lufs))).unwrap();
        assert_eq!(back, vec![lufs]);
        assert!(level_rows("x", 0, &[Some(1.0)]).is_none());
        assert!(level_rows("x", 3, &[Some(1.0)]).is_none());
        // A trailing part row is left out.
        assert_eq!(
            level_rows("x", 2, &[Some(1.0), Some(2.0), Some(3.0)])
                .unwrap()
                .values,
            vec![10, 20]
        );
    }
}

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
    /// Vesper's own settings' version (wedges, layers, recall defaults, snapshot fades): it
    /// grows with every change of them, which leaves `version` (the desk's) as it is. A read
    /// is newer than another by (`version`, `config_version`).
    #[serde(default)]
    pub config_version: u64,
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
                block: Some(128)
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

//! Vesper Transept's **stream mix** (`/api/v1/transept/sound…`): the sound that goes out
//! with the stream and the program's recordings — a list of sources (Vesper's own show
//! sound, a camera's or an input's embedded sound, a sound card input of the box), each with
//! a level, mute and solo, and a master. Live meters come as `transeptSoundLevels` events.
//! The room's mix (Vesper's sound card) isn't affected. A full mixer (EQ, dynamics) comes
//! later with Vesper Cantor. See the README, "Transept" ▸ "Stream mix".

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// At most this many sources in the stream mix.
pub const TRANSEPT_MAX_SOUND_SOURCES: usize = 8;

/// The lowest fader level (dB): at or under it, the source is silent.
pub const TRANSEPT_SOUND_MIN_DB: f64 = -60.0;

/// The highest fader level (dB).
pub const TRANSEPT_SOUND_MAX_DB: f64 = 12.0;

/// The most `transeptSoundLevels` events a second.
pub const TRANSEPT_SOUND_LEVELS_PER_SECOND: u32 = 10;

/// What a stream mix source is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TranseptSoundKind {
    /// Vesper's own show sound: the program audio bus (videos, audio cues, audio inputs) as
    /// the room hears it, before the room's sound card. Usually what a church streams.
    #[default]
    Vesper,
    /// A camera's embedded sound (`target`: the camera's ID).
    Camera,
    /// An input's embedded sound (`target`: the input's ID; network inputs carry sound).
    Input,
    /// A sound card input of the box (`device`, `firstChannel`); at most one in the mix.
    Card,
}

/// A source of the stream mix, as kept in `machine/transept.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptSoundSource {
    /// Its ID in the mix (`vesper`, `card`, `camera:<id>`, `input:<id>`): stable while it is
    /// in the mix.
    pub id: String,
    /// What it is.
    pub kind: TranseptSoundKind,
    /// The camera's or input's ID (`camera`, `input`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<String>,
    /// The capture device (`card`): a name from `GET /api/v1/audio-input-devices`; absent:
    /// the default capture device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub device: Option<String>,
    /// The card's first channel (`card`, from 0): it and the next are left and right (a mono
    /// card's one on both).
    #[serde(default)]
    pub first_channel: u16,
    /// Fader level, dB ([`TRANSEPT_SOUND_MIN_DB`] … [`TRANSEPT_SOUND_MAX_DB`]).
    #[serde(default)]
    pub level_db: f64,
    /// Muted: not in the stream (its meter still moves).
    #[serde(default)]
    pub muted: bool,
    /// Soloed for monitoring: the monitor hears only the soloed sources; the stream is never
    /// changed by a solo.
    #[serde(default)]
    pub solo: bool,
    /// Why it carries no sound now (status only: never kept): the camera or input is gone,
    /// Transept isn't running, the engine refused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// The stream mix: its sources and the master.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptStreamMix {
    /// The sources, in the strip's order.
    #[serde(default)]
    pub sources: Vec<TranseptSoundSource>,
    /// Master level, dB.
    #[serde(default)]
    pub master_db: f64,
    /// Master muted: the stream is silent.
    #[serde(default)]
    pub master_muted: bool,
    /// The desk bus (Vesper Cantor's) the vertical version's sound comes from while Cantor
    /// mixes the stream and the vertical version is switched on its own (`separate`): `main`,
    /// `aux:N`, `group:N` or `matrix:N`; absent: [`TRANSEPT_CANTOR_VERTICAL_BUS`]. Kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cantor_vertical_bus: Option<String>,
    /// The limiter on the sound of the switcher's own network outputs (the program's IDN source;
    /// `PUT /transept/sound/output-limiter`, admins): off until a person turns it on. The
    /// stream mix, which streams and recordings carry, isn't limited by it. Kept.
    #[serde(default)]
    pub output_limiter: crate::OutputLimiter,
    /// While Vesper Cantor runs on this server the stream is **mixed in Cantor**: its sound
    /// is the desk's stream bus, and the strip shows and moves that bus (status only: never
    /// kept). Absent: Transept's own mix ([`TranseptStreamMix::sources`], the master).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cantor: Option<TranseptCantorMix>,
}

/// The desk bus the vertical version's sound comes from while Cantor mixes the stream and
/// the vertical version is switched on its own, unless an admin chose another.
pub const TRANSEPT_CANTOR_VERTICAL_BUS: &str = "matrix:1";

/// The stream mix while Vesper Cantor mixes it: the desk's stream bus. Its sources are the
/// desk channels on the desk (a stereo pair once, by its first channel), each with its send
/// into the stream bus; the master is the stream bus's own fader. Moved through
/// `PATCH /transept/sound/sources/desk:N` and `…/master` as Transept's own mix is (operators);
/// solos are the desk's. Meters come as `transeptSoundLevels` with IDs `desk:N` and `master`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCantorMix {
    /// The desk channels, in the desk's order.
    pub channels: Vec<TranseptCantorChannel>,
    /// The stream bus's fader, dB (at or under [`TRANSEPT_SOUND_MIN_DB`]: off).
    pub master_db: f64,
    /// The stream bus is muted.
    pub master_muted: bool,
    /// The desk bus the vertical version's sound comes from now: `stream` while it follows
    /// program (or isn't made), else the chosen bus.
    pub vertical_bus: String,
}

/// One desk channel in [`TranseptCantorMix`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptCantorChannel {
    /// Its ID in the strip: `desk:N`.
    pub id: String,
    /// The desk channel, from 1.
    pub n: u16,
    /// Its name on the desk (`Ch N` when it has none).
    pub name: String,
    /// Its send into the stream bus, dB (at or under [`TRANSEPT_SOUND_MIN_DB`]: off).
    pub level_db: f64,
    /// Its send into the stream bus is off.
    pub muted: bool,
}

/// `PUT /transept/sound/cantor-vertical-bus` (admins): the desk bus the vertical version's
/// sound comes from while Cantor mixes the stream and the vertical version is switched on its
/// own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptCantorVerticalBus {
    /// `main`, `aux:N` (1–16), `group:N` (1–8) or `matrix:N` (1–8); null: the default
    /// ([`TRANSEPT_CANTOR_VERTICAL_BUS`]).
    pub bus: Option<String>,
}

/// Whether `bus` names a desk bus the vertical version may take: `main`, `aux:1`–`aux:16`,
/// `group:1`–`group:8` or `matrix:1`–`matrix:8`.
pub fn transept_cantor_bus_ok(bus: &str) -> bool {
    if bus == "main" {
        return true;
    }
    let Some((family, n)) = bus.split_once(':') else {
        return false;
    };
    let Ok(n) = n.parse::<u16>() else {
        return false;
    };
    let most = match family {
        "aux" => 16,
        "group" | "matrix" => 8,
        _ => return false,
    };
    (1..=most).contains(&n) && !bus.contains('+')
}

impl Default for TranseptStreamMix {
    /// Vesper's show sound at 0 dB.
    fn default() -> Self {
        TranseptStreamMix {
            sources: vec![TranseptSoundSource {
                id: "vesper".into(),
                kind: TranseptSoundKind::Vesper,
                target: None,
                device: None,
                first_channel: 0,
                level_db: 0.0,
                muted: false,
                solo: false,
                problem: None,
            }],
            master_db: 0.0,
            master_muted: false,
            cantor_vertical_bus: None,
            output_limiter: crate::OutputLimiter::default(),
            cantor: None,
        }
    }
}

/// A source to have in the mix (`PUT /transept/sound/sources`, admins).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptSoundSource {
    /// What it is.
    pub kind: TranseptSoundKind,
    /// The camera's or input's ID (`camera`, `input`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub target: Option<String>,
    /// The capture device (`card`; absent: the default one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub device: Option<String>,
    /// The card's first channel (`card`).
    #[serde(default)]
    pub first_channel: u16,
}

/// `PUT /transept/sound/sources` (admins): which sources are in the mix, in order. A source
/// already in the mix keeps its level, mute and solo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptSoundSources {
    /// The sources (at most [`TRANSEPT_MAX_SOUND_SOURCES`], each once).
    pub sources: Vec<PutTranseptSoundSource>,
}

/// `PATCH /transept/sound/sources/{id}` and `PATCH /transept/sound/master` (operators):
/// what is given changes. `solo` isn't taken for the master.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PatchTranseptSoundLevel {
    /// Fader level, dB (clamped to [`TRANSEPT_SOUND_MIN_DB`] … [`TRANSEPT_SOUND_MAX_DB`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level_db: Option<f64>,
    /// Muted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
    /// Soloed for monitoring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub solo: Option<bool>,
}

/// One meter: dBFS rounded to whole dB, over the last 100 ms (`-60`: silence or below).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TranseptSoundLevel {
    /// The source's ID (`master`, `monitor` for those).
    pub id: String,
    /// Peak, dBFS (the louder side).
    pub peak: f64,
    /// RMS, dBFS (the louder side).
    pub rms: f64,
}

/// Size of the header in front of each chunk on the monitor socket
/// (`/api/v1/transept/sound/monitor`).
pub const TRANSEPT_MONITOR_HEADER_LEN: usize = 16;

/// The monitor header version this server writes.
pub const TRANSEPT_MONITOR_HEADER_VERSION: u8 = 1;

/// Monitor header flag: the chunk is the soloed sources (else the stream mix).
pub const TRANSEPT_MONITOR_SOLO: u8 = 1;

/// The header of a binary message on the monitor socket: then 16-bit little-endian PCM,
/// `channels` interleaved, at `rate`.
///
/// ```text
/// offset  size  field
///      0     1  header version (1)
///      1     1  flags: bit 0 soloed sources (else the stream mix)
///      2     1  channels (2)
///      3     1  reserved (0)
///      4     4  sample rate, u32 (48000)
///      8     8  sequence: the chunk's first frame, counted from the mix's start, u64 (a jump
///               means chunks were dropped for this client)
///     16     …  samples, i16 LE, interleaved
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranseptMonitorHeader {
    /// [`TRANSEPT_MONITOR_SOLO`].
    pub flags: u8,
    /// Channels interleaved.
    pub channels: u8,
    /// Frames a second.
    pub rate: u32,
    /// The chunk's first frame.
    pub sequence: u64,
}

impl TranseptMonitorHeader {
    /// The header bytes.
    pub fn to_bytes(&self) -> [u8; TRANSEPT_MONITOR_HEADER_LEN] {
        let mut b = [0u8; TRANSEPT_MONITOR_HEADER_LEN];
        b[0] = TRANSEPT_MONITOR_HEADER_VERSION;
        b[1] = self.flags;
        b[2] = self.channels;
        b[4..8].copy_from_slice(&self.rate.to_le_bytes());
        b[8..16].copy_from_slice(&self.sequence.to_le_bytes());
        b
    }

    /// Splits a binary message into its header and samples (`None`: too short or another
    /// header version).
    pub fn decode(message: &[u8]) -> Option<(TranseptMonitorHeader, &[u8])> {
        if message.len() < TRANSEPT_MONITOR_HEADER_LEN
            || message[0] != TRANSEPT_MONITOR_HEADER_VERSION
        {
            return None;
        }
        let h = TranseptMonitorHeader {
            flags: message[1],
            channels: message[2],
            rate: u32::from_le_bytes(message[4..8].try_into().ok()?),
            sequence: u64::from_le_bytes(message[8..16].try_into().ok()?),
        };
        Some((h, &message[TRANSEPT_MONITOR_HEADER_LEN..]))
    }
}

#[cfg(test)]
mod monitor_tests {
    use super::*;

    #[test]
    fn cantor_buses() {
        for ok in ["main", "aux:1", "aux:16", "group:8", "matrix:1", "matrix:8"] {
            assert!(transept_cantor_bus_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "stream",
            "aux:0",
            "aux:17",
            "group:9",
            "matrix:",
            "matrix:x",
            "fx:1",
            "matrix:+1",
            "main:1",
        ] {
            assert!(!transept_cantor_bus_ok(bad), "{bad}");
        }
        assert!(transept_cantor_bus_ok(TRANSEPT_CANTOR_VERTICAL_BUS));
    }

    #[test]
    fn monitor_header_round_trips() {
        let h = TranseptMonitorHeader {
            flags: TRANSEPT_MONITOR_SOLO,
            channels: 2,
            rate: 48_000,
            sequence: 0x0102_0304_0506_0708,
        };
        let mut m = h.to_bytes().to_vec();
        m.extend_from_slice(&[1, 0, 2, 0]);
        let (back, pcm) = TranseptMonitorHeader::decode(&m).unwrap();
        assert_eq!(back, h);
        assert_eq!(pcm, &[1, 0, 2, 0]);
        assert_eq!(m[0], 1);
        assert_eq!(&m[4..8], &48_000u32.to_le_bytes());
        assert!(TranseptMonitorHeader::decode(&m[..15]).is_none());
    }
}

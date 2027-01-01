//! What the sound desk gives the site's phones (`/api/v1/cantor/voice…`): talkback from the
//! phones through IDN Voice into one desk source, the operator's Talk into a phone's in-ear
//! mix, and which in-ear mixes each phone may use. See the README, "Cantor ▸ Phones".
//!
//! - **The phones are the site's** ([`crate::phones`]): it pairs, names, archives and removes
//!   them. The desk hears of them and keeps, per phone, its mixes, the in-ear packs it may set
//!   ([`crate::packs`]) and whether its talk is off;
//!   a phone the site removed is forgotten here too.
//! - **Muting one phone** is its own entry in the talkback channel's allow list (`{"user":
//!   "phone:<id>", "talk": false}`). What the desk gives a phone reaches it in its session's
//!   `desk` ([`crate::PhoneDesk`]).
//! - Talk to a phone is the `talk` command's `devices` (the talkback socket): the desk's
//!   talkback to the mixes those phones play.

use crate::{PhoneKind, PhoneState};
use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

/// The talkback channel's name in IDN Voice on a new setup.
pub const CANTOR_VOICE_DEFAULT_CHANNEL: &str = "Talkback";

/// The name of the desk channel that plays the phones' talkback.
pub const CANTOR_VOICE_DESK_CHANNEL_NAME: &str = "Phone talkback";

/// How the talkback channel's sound travels (IDN Voice's latency modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CantorVoiceLatency {
    /// 20 ms frames, a 200 ms jitter buffer to start: the safest over Wi-Fi.
    #[default]
    Standard,
    /// 10 ms frames and a small jitter buffer.
    Low,
    /// As `low`, the sound as QUIC datagrams on IDN's link (lost packets aren't sent again).
    Datagram,
}

impl CantorVoiceLatency {
    /// IDN Voice's word for it.
    pub fn as_str(self) -> &'static str {
        match self {
            CantorVoiceLatency::Standard => "standard",
            CantorVoiceLatency::Low => "low",
            CantorVoiceLatency::Datagram => "datagram",
        }
    }
}

/// One of the site's phones as the desk has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceDevice {
    /// Its id in the site ([`crate::Phone::id`]).
    pub id: String,
    /// Its name (the site's).
    pub name: String,
    /// Its own name in the site (`phone:<id>`): who it is in IDN Voice and on the in-ear mixes.
    pub user: String,
    /// A phone with the app, or a browser (the site's).
    #[serde(default)]
    pub kind: PhoneKind,
    /// Waiting for its code, paired or archived (the site's).
    pub state: PhoneState,
    /// Its talk is off (its allow entry in the talkback channel says `talk: false`).
    #[serde(default)]
    pub muted: bool,
    /// The in-ear mixes (their ids) it may use (one token for them all).
    #[serde(default)]
    pub mixes: Vec<String>,
    /// The in-ear packs (aux buses, from 1) it may set.
    #[serde(default)]
    pub packs: Vec<u16>,
    /// It has the mix page open now.
    #[serde(default)]
    pub mixing: bool,
    /// The mix it listens to now (the desk's `iem.mixes[].who`), when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub listening: Option<String>,
    /// It talks now (the desk's talkback input's `talkers_ids` name it).
    #[serde(default)]
    pub talking: bool,
}

/// Where the phones' talkback goes on the desk, besides the operator's headphones.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceSends {
    /// The aux buses (from 1) it is sent to.
    #[serde(default)]
    pub aux: Vec<u16>,
    /// It goes to the main mix (the PA).
    #[serde(default)]
    pub main: bool,
    /// It goes to the stream bus.
    #[serde(default)]
    pub stream: bool,
}

/// `GET /api/v1/cantor/voice`: the phones and the talkback channel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoice {
    /// IDN Voice runs on this server (its Site Manager hosts it) and can be set up.
    pub available: bool,
    /// Why not, or what is wrong now, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The talkback channel's name in IDN Voice.
    pub channel: String,
    /// Its latency mode.
    pub latency: CantorVoiceLatency,
    /// The talkback channel was made in IDN Voice (admins: `PUT /cantor/voice/setup`).
    pub set_up: bool,
    /// The channel's IDN source (`HOST (Voice NAME)`) as the desk sees it, once it is on the
    /// network.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
    /// The desk channel (from 1) that plays it ([`CANTOR_VOICE_DESK_CHANNEL_NAME`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub desk_channel: Option<u16>,
    /// The desk input (from 1) it comes in on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub desk_input: Option<u16>,
    /// Where it goes besides the headphones.
    #[serde(default)]
    pub sends: CantorVoiceSends,
    /// The site's phones, archived ones too.
    #[serde(default)]
    pub devices: Vec<CantorVoiceDevice>,
}

fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `PATCH /api/v1/cantor/voice/devices/{id}` (operators): what the desk gives the phone; what
/// is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchCantorVoiceDevice {
    /// Its talk off (`true`) or on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
    /// The in-ear mixes (ids) it may use, the whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mixes: Option<Vec<String>>,
    /// The in-ear packs (aux buses marked with `packs`) it may set, the whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub packs: Option<Vec<u16>>,
}

/// `PUT /api/v1/cantor/voice/setup` (admins): the talkback channel in IDN Voice, made or
/// changed; the desk channel that plays it once its source is on the network.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PutCantorVoiceSetup {
    /// The channel's name (absent: as it is, [`CANTOR_VOICE_DEFAULT_CHANNEL`] at first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub channel: Option<String>,
    /// Its latency mode (absent: as it is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub latency: Option<CantorVoiceLatency>,
    /// The desk channel (from 1) that plays the channel's source once it is routed (`null`:
    /// none; absent: as it is).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional, type = "number | null")]
    pub desk_channel: Option<Option<u16>>,
}

/// `PUT /api/v1/cantor/voice/sends` (operators): where the phones' talkback goes. Turning on
/// `main` or `stream` needs `confirm` (the room or the stream would hear the musicians):
/// `409` without it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
// No `deny_unknown_fields`: serde doesn't take it with `flatten`.
#[serde(rename_all = "camelCase")]
pub struct PutCantorVoiceSends {
    #[serde(flatten)]
    /// The aux buses, the main mix and the stream.
    pub sends: CantorVoiceSends,
    /// The operator confirmed sending it to the main mix or the stream.
    #[serde(default)]
    pub confirm: bool,
}

/// The phones' HTTPS port (IDN's desk network port): the desk's in-ear side for an
/// `iem:<mix>` token alone.
pub const CANTOR_PHONE_PORT: u16 = 29215;

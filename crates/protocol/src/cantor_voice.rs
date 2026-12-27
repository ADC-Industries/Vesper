//! Vesper Cantor's musicians' phones (`/api/v1/cantor/voice…`): talkback from the phones
//! through IDN Voice into one desk source, the operator's Talk into a phone's in-ear mix, and
//! which in-ear mixes each phone may use. See the README, "Cantor ▸ Phones".
//!
//! - **Each paired phone is its own site name** (`phone:<id>`, never a site user): Vesper
//!   issues its tokens (an `app:voice` token for the talkback channel, and one desk token
//!   `iem:<mix>,<mix>,…` for every mix it may use, so the musician switches between them
//!   without reconnecting), so muting one phone is its own entry in the talkback channel's
//!   allow list (`{"user": "phone:<id>", "talk": false}`). Vesper makes the pairing code and
//!   the QR code itself; the phone enrols with the code (`POST /cantor/voice/enrol`, no key)
//!   and gets a credential it shows to `POST /cantor/voice/session` for its tokens.
//! - **Archived** is off: its credential is refused and its tokens withdrawn; reactivating it
//!   (`…/reactivate`) turns the same credential on again (no new enrolment). A new pairing
//!   code (`…/code`) replaces the credential.
//! - Talk to a phone is the `talk` command's `devices` (the talkback socket): the desk's
//!   talkback to the mixes those phones play.

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

/// The most phones a server pairs (archived ones counted).
pub const CANTOR_VOICE_MAX_DEVICES: usize = 64;

/// A phone's name, at most this many characters.
pub const CANTOR_VOICE_MAX_NAME: usize = 64;

/// A pairing code's characters (IDN Voice's alphabet: no 0, 1, I, O).
pub const CANTOR_VOICE_CODE_ALPHABET: &str = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// A pairing code's length.
pub const CANTOR_VOICE_CODE_LEN: usize = 10;

/// A pairing code is good this long, seconds (24 hours).
pub const CANTOR_VOICE_CODE_SECONDS: u64 = 24 * 3600;

/// Wrong pairing codes taken a minute from one address before the rest are refused (`429`).
pub const CANTOR_VOICE_ENROL_PER_MINUTE: u32 = 5;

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

/// Where a phone is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CantorVoiceDeviceState {
    /// Added: its pairing code waits to be used.
    #[default]
    Pending,
    /// Paired.
    Active,
    /// Deactivated and kept in the archive: its credential is refused until it is
    /// reactivated (the same credential, no new enrolment).
    Archived,
}

/// What happens to a phone when its expiry date passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CantorVoiceExpiry {
    /// Archived (deactivated, kept, can be reactivated).
    #[default]
    Archive,
    /// Deleted.
    Delete,
}

/// One phone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceDevice {
    /// Its id.
    pub id: String,
    /// Its name, as the operator named it.
    pub name: String,
    /// Its own site name (`phone:<id>`): who it is in IDN Voice and on the in-ear mixes.
    pub user: String,
    /// Pending (its code not entered yet), active or archived.
    pub state: CantorVoiceDeviceState,
    /// When it was added, ms since 1970.
    pub created_ms: u64,
    /// When it paired, ms since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub paired_ms: Option<u64>,
    /// Pending: when its pairing code stops working, ms since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub code_expires_ms: Option<u64>,
    /// When it expires, ms since 1970 (absent: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expires_ms: Option<u64>,
    /// What its expiry does.
    #[serde(default)]
    pub on_expiry: CantorVoiceExpiry,
    /// Its talk is off (its allow entry in the talkback channel says `talk: false`).
    #[serde(default)]
    pub muted: bool,
    /// The in-ear mixes (their ids) it may use (one token for them all).
    #[serde(default)]
    pub mixes: Vec<String>,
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
    /// The phones, archived ones too.
    #[serde(default)]
    pub devices: Vec<CantorVoiceDevice>,
}

/// `POST /api/v1/cantor/voice/devices` (and `…/{id}/code`): a pairing code for a phone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoicePairing {
    /// The phone, pending.
    pub device: CantorVoiceDevice,
    /// The code to type, `XXXXX-XXXXX` (shown once; any case, with or without the dash).
    pub code: String,
    /// What the QR code holds: `vesper-cantor://pair?server=HOST:PORT&code=CODE`.
    pub link: String,
    /// The link as a QR code (an SVG document).
    pub qr_svg: String,
    /// When the code stops working, ms since 1970.
    pub expires_ms: u64,
}

fn double<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `PATCH /api/v1/cantor/voice/devices/{id}` (operators): what is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PatchCantorVoiceDevice {
    /// Its name (1 to [`CANTOR_VOICE_MAX_NAME`] characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its talk off (`true`) or on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
    /// The in-ear mixes (ids) it may use, the whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mixes: Option<Vec<String>>,
    /// Its expiry, ms since 1970 (`null`: never).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional, type = "number | null")]
    pub expires_ms: Option<Option<u64>>,
    /// What its expiry does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on_expiry: Option<CantorVoiceExpiry>,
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

/// `POST /api/v1/cantor/voice/enrol` (the phone; no key): the pairing code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CantorVoiceEnrol {
    /// The code (any case, with or without the dash).
    pub code: String,
    /// What the phone is ("Android 14 / Pixel 8"), for the operator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub device: Option<String>,
}

/// The answer to [`CantorVoiceEnrol`]: the phone's credential (shown once: keep it in the
/// phone's protected storage).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceEnrolled {
    /// The phone's id.
    pub device_id: String,
    /// Its name (the operator's).
    pub name: String,
    /// `vcv1.<id>.<secret>`: `Authorization: Bearer` on `POST /cantor/voice/session`.
    pub credential: String,
}

/// One in-ear mix a phone may use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceMix {
    /// The mix's id.
    pub mix: String,
    /// Its name.
    pub name: String,
}

/// `POST /api/v1/cantor/voice/session` (the phone, `Authorization: Bearer <credential>`): what
/// the phone needs now. Tokens live 12 hours at most: ask again before `expires_ms`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceSession {
    /// The phone's id.
    pub device_id: String,
    /// Its name (the operator's).
    pub name: String,
    /// Its site name in IDN Voice and on the mixes.
    pub user: String,
    /// The Site Manager's `GET /api/v1/voice` answer: where IDN Voice is.
    #[ts(type = "unknown")]
    pub voice: serde_json::Value,
    /// The talkback channel's name.
    pub channel: String,
    /// A site token for IDN Voice (`app:voice`, `read`).
    pub voice_token: String,
    /// Its talk is off now (it may still sign in; its talk is refused).
    pub muted: bool,
    /// The mixes it may use, in the operator's order (the receiver plays the first until the
    /// musician picks another).
    pub mixes: Vec<CantorVoiceMix>,
    /// One site token for the desk, scope `iem:<mix>,<mix>,…` naming every one of `mixes`
    /// (idn_iem's receiver takes it and switches between them without reconnecting); `None`
    /// while it may use none.
    #[serde(default)]
    pub iem_token: Option<String>,
    /// When the tokens end, ms since 1970.
    pub expires_ms: u64,
    /// Where the in-ear mixes are served and how to trust it (`None` while the desk's phones'
    /// port isn't up: Cantor off, its desk not running, or not yet a member of this server's
    /// site; ask again).
    #[serde(default)]
    pub desk: Option<CantorVoiceDesk>,
}

/// Where a phone's in-ear receiver (IDN's `idn_iem::receiver`) reaches the desk: its address
/// with the port (`desk` in the receiver's configuration), the site CA to pin (the port
/// presents the certificate the site signed), and the desk's UDP ports for firewalls.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CantorVoiceDesk {
    /// `HOST:PORT` (the host the phone reached this server by; the phones' HTTPS port).
    pub address: String,
    /// The phones' HTTPS port ([`CANTOR_PHONE_PORT`] unless the server was told another).
    pub port: u16,
    /// The site CA certificate, PEM: what the receiver pins (`Trust::Certificate`).
    pub site_ca: String,
    /// The site CA's fingerprint (64 hex digits, as the site shows it), to compare.
    pub site_ca_fingerprint: String,
    /// The fingerprint of the desk's own certificate in the site (64 hex digits): the receiver
    /// takes this machine alone (`machine` in its configuration), not any other of the site
    /// that answers in its place.
    pub machine: String,
    /// The desk's UDP port for the in-ear audio (unicast; the receiver reads it from the
    /// desk too).
    pub udp_port: Option<u16>,
    /// The multicast copy's `GROUP:PORT`, when the desk sends one.
    pub multicast: Option<String>,
}

/// The phones' HTTPS port (IDN's desk network port): the desk's in-ear side for an
/// `iem:<mix>` token alone.
pub const CANTOR_PHONE_PORT: u16 = 29215;

//! The musicians' phones (`/api/v1/cantor/voice…`, protocol `cantor_voice`): talkback from
//! the phones through IDN Voice into one desk channel, the operator's Talk into a phone's in-ear
//! mix, and which in-ear mixes each phone may use. There is no phone app yet: IDN's own test
//! tools (idn-voice-client, `idn iem listen`) stand in for one.
//!
//! - **One site name per phone.** A phone is never an IDN Voice handset: IDN's phone side
//!   (`idn_iem::talkback`, the Android library's `IdnIemTalkback`) signs in to Voice with a
//!   site token for `app:voice` only, and the desk's `iem:` tokens are site tokens too, which
//!   IDN never issues under a handset's name (`handset:` is refused as a token's user). So
//!   Vesper pairs the phone itself: its own pairing code and QR code ([`Cantor::voice_add`]),
//!   the phone's own name `phone:<id>` ([`Device::user`]), an `app:voice` token and ONE desk
//!   token `iem:<mix>,<mix>,…` for every mix it may use, issued for that name
//!   ([`Cantor::voice_session`], through the Site Manager's host handle), and the talkback
//!   channel's allow list holding one entry per paired phone, `{"user": "phone:<id>", "talk":
//!   !muted}` ([`Cantor::voice_sync`]): a mute flips `talk`, never removes the entry (that would
//!   take the phone out of the channel). Voice's handset talk switch (`talk_off`), reinstating
//!   and expiry are a handset's, so they don't reach these phones: the allow entry is Voice's
//!   own switch for a site name, and the archive and expiry below are Vesper's.
//! - **Archived** is off: the phone's credential is refused (its hash kept), its tokens are
//!   withdrawn (`Handle::withdraw_tokens`: Voice ends its session within 5 s, the desk drops its
//!   in-ear stream) and its allow entry goes. Reactivating turns the same credential on again
//!   (as IDN reinstates a handset; the phone asks for a session and gets fresh tokens); a new
//!   pairing code ([`Cantor::voice_new_code`]) replaces the credential. An expiry date archives
//!   or deletes it, as its `on_expiry` says (looked at every second by [`start`]'s thread).
//! - **The talkback channel** is made in IDN Voice by an admin (`PUT /cantor/voice/setup`:
//!   name, latency mode), through Voice's administrators' API on this server's link port with
//!   the link's API key ([`vesper_site::Site::voice_admin`]); a full-duplex walkie channel,
//!   `talkback: true`, access `auth`. Its IDN source (`HOST (Voice NAME)`) is routed onto a desk
//!   input on Routing like any source; the admin names the desk channel that plays it. Who talks
//!   comes from that input's lasting talker ids (`input_sources[].talkers_ids`: a phone's site
//!   name), never its shown names.
//! - **Talk to a phone** (the `talk` command's `devices`, and `in_ears` for every mix): the
//!   desk's own talkback into chosen in-ear mixes (`talkback {to_iem, iem_mixes}`), the mixes
//!   those phones play now ([`Cantor::talk_reach`]). The receiver plays it over the musician's
//!   own mix at the talkback's `iem_db`, whatever they set, the rest of that mix down by
//!   `iem_dim_db`; nothing in the mixes changes.
//! - **Sends:** the phones' channel goes to the aux buses the operator picks; to the main mix or
//!   the stream only with `confirm` ([`Cantor::voice_sends`], kept as [`VoiceDoc::to_main`] and
//!   [`VoiceDoc::to_stream`]), and a plain desk command that would send it there (directly, or
//!   through a group, an FX return, a copy, reset or preset, or its linked partner) is refused
//!   ([`Cantor::voice_guard`]). The channel itself is set as kept ([`phones_patch`]: main and
//!   stream as confirmed, else off; groups and FX sends off; recall-safe) when an admin chooses
//!   it, at each desk start and after a snapshot recall or a starter ([`Cantor::voice_protect`]).
//! - **The allow list** is pushed to IDN Voice again by [`start`]'s tick when a push failed
//!   (every [`RESYNC_EVERY`]; the state's `problem` says so meanwhile).
//! - **The in-ear mixes** are served to the phones' receivers on the phones' port
//!   ([`super::iem_port`]); the session tells the phone where it is and which site CA to pin
//!   ([`CantorVoiceDesk`]).

use super::{Cantor, Desk};
use crate::lock;
use protocol::{
    ApiError, CANTOR_AUX_BUSES, CANTOR_CHANNELS, CANTOR_VOICE_CODE_ALPHABET, CANTOR_VOICE_CODE_LEN,
    CANTOR_VOICE_CODE_SECONDS, CANTOR_VOICE_DEFAULT_CHANNEL, CANTOR_VOICE_DESK_CHANNEL_NAME,
    CANTOR_VOICE_ENROL_PER_MINUTE, CANTOR_VOICE_MAX_DEVICES, CANTOR_VOICE_MAX_NAME, CantorVoice,
    CantorVoiceDesk, CantorVoiceDevice, CantorVoiceDeviceState, CantorVoiceEnrol,
    CantorVoiceEnrolled, CantorVoiceExpiry, CantorVoiceLatency, CantorVoiceMix, CantorVoicePairing,
    CantorVoiceSends, CantorVoiceSession, ErrorCode, PatchCantorVoiceDevice, PutCantorVoiceSends,
    PutCantorVoiceSetup,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A phone's credential starts with this.
pub const CREDENTIAL_PREFIX: &str = "vcv1.";

/// A phone's site name: `phone:<id>`.
pub const USER_PREFIX: &str = "phone:";

/// How long the phone's tokens live (IDN's most: 12 hours).
const TOKEN_LIFE: Duration = Duration::from_secs(12 * 3600);

/// How long a call to IDN Voice's API may take.
const VOICE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often the expiry dates are looked at.
const TICK: Duration = Duration::from_secs(1);

/// How often a failed push of the allow list to IDN Voice is tried again.
pub const RESYNC_EVERY: Duration = Duration::from_secs(5);

/// The most mixes one `iem:` token names (IDN's limit; a desk holds as many).
pub const MIXES_PER_TOKEN: usize = 64;

/// Kept in `cantor.json` (`voice`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceDoc {
    /// The talkback channel's name in IDN Voice (`None`: [`CANTOR_VOICE_DEFAULT_CHANNEL`]).
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub latency: CantorVoiceLatency,
    /// The channel was made in IDN Voice.
    #[serde(default)]
    pub set_up: bool,
    /// The desk channel (from 1) that plays the channel's source.
    #[serde(default)]
    pub desk_channel: Option<u16>,
    /// The desk channel goes to the main mix: confirmed by an operator (`PUT
    /// /cantor/voice/sends`); off until then, and again when another desk channel is chosen.
    #[serde(default)]
    pub to_main: bool,
    /// The desk channel goes to the stream, likewise.
    #[serde(default)]
    pub to_stream: bool,
    #[serde(default)]
    pub devices: Vec<Device>,
}

impl VoiceDoc {
    /// The talkback channel's name.
    pub fn channel(&self) -> String {
        self.channel
            .clone()
            .unwrap_or_else(|| CANTOR_VOICE_DEFAULT_CHANNEL.to_string())
    }

    /// The channel's allow list: one entry per paired phone, talk off while muted.
    pub fn allow(&self) -> Vec<Value> {
        self.devices
            .iter()
            .filter(|d| d.state == CantorVoiceDeviceState::Active)
            .map(|d| json!({"user": d.user(), "talk": !d.muted}))
            .collect()
    }
}

/// One phone as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub state: CantorVoiceDeviceState,
    pub created_ms: u64,
    #[serde(default)]
    pub paired_ms: Option<u64>,
    /// The pending code's SHA-256 (hex, of the code without its dash, in capitals).
    #[serde(default)]
    pub code_hash: Option<String>,
    #[serde(default)]
    pub code_expires_ms: Option<u64>,
    /// The credential's secret's SHA-256 (hex).
    #[serde(default)]
    pub secret_hash: Option<String>,
    /// What the phone said it is at enrolment.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub expires_ms: Option<u64>,
    #[serde(default)]
    pub on_expiry: CantorVoiceExpiry,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub mixes: Vec<String>,
}

impl Device {
    /// Its own site name.
    pub fn user(&self) -> String {
        format!("{USER_PREFIX}{}", self.id)
    }

    fn view(&self, listening: Option<String>, talking: bool) -> CantorVoiceDevice {
        CantorVoiceDevice {
            id: self.id.clone(),
            name: self.name.clone(),
            user: self.user(),
            state: self.state,
            created_ms: self.created_ms,
            paired_ms: self.paired_ms,
            code_expires_ms: self.code_expires_ms.filter(|_| self.code_hash.is_some()),
            expires_ms: self.expires_ms,
            on_expiry: self.on_expiry,
            muted: self.muted,
            mixes: self.mixes.clone(),
            listening,
            talking,
        }
    }
}

/// Which in-ear mixes Talk reaches, as last asked (the `talk` command is partial).
#[derive(Default)]
pub struct TalkTo {
    /// Every in-ear mix.
    pub in_ears: bool,
    /// The mixes these phones (ids) play.
    pub devices: Vec<String>,
}

/// Wrong pairing codes per address in the current minute.
#[derive(Default)]
pub struct Tries {
    by_addr: HashMap<IpAddr, (Instant, u32)>,
}

impl Tries {
    /// Whether `addr` may try now (fewer than [`CANTOR_VOICE_ENROL_PER_MINUTE`] wrong ones in
    /// its minute).
    fn allowed(&mut self, addr: IpAddr) -> bool {
        let now = Instant::now();
        self.by_addr
            .retain(|_, (t, _)| now.duration_since(*t) < Duration::from_secs(60));
        self.by_addr
            .get(&addr)
            .is_none_or(|(_, n)| *n < CANTOR_VOICE_ENROL_PER_MINUTE)
    }

    fn wrong(&mut self, addr: IpAddr) {
        let e = self.by_addr.entry(addr).or_insert((Instant::now(), 0));
        e.1 += 1;
    }
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn random_bytes() -> [u8; 32] {
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    out[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

/// A new device id: 10 lower-case letters and digits.
fn new_id() -> String {
    let b = random_bytes();
    b.iter()
        .take(10)
        .map(|x| {
            let a = b"abcdefghijkmnpqrstuvwxyz23456789";
            a[usize::from(*x) % a.len()] as char
        })
        .collect()
}

/// A new pairing code ([`CANTOR_VOICE_CODE_LEN`] characters of the alphabet, unbiased: it has
/// 32 of them).
pub fn new_code() -> String {
    let a = CANTOR_VOICE_CODE_ALPHABET.as_bytes();
    random_bytes()
        .iter()
        .take(CANTOR_VOICE_CODE_LEN)
        .map(|x| a[usize::from(*x) % a.len()] as char)
        .collect()
}

/// A code as typed, made comparable: capitals, no dashes or spaces.
pub fn normal_code(code: &str) -> String {
    code.chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A code shown to people: `XXXXX-XXXXX`.
pub fn shown_code(code: &str) -> String {
    let (a, b) = code.split_at(code.len() / 2);
    format!("{a}-{b}")
}

pub use vesper_core::qr::qr_svg;

/// A phone's name, checked and trimmed.
fn checked_name(name: &str) -> Result<String, ApiError> {
    let n = name.trim();
    let len = n.chars().count();
    if len == 0 || len > CANTOR_VOICE_MAX_NAME || n.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "name",
            format!("a phone's name is 1 to {CANTOR_VOICE_MAX_NAME} characters"),
        ));
    }
    Ok(n.to_string())
}

/// The talkback channel's name in IDN Voice, checked.
fn checked_channel(name: &str) -> Result<String, ApiError> {
    let n = name.trim();
    let len = n.chars().count();
    if len == 0 || len > 64 || n.chars().any(|c| c.is_control() || c == '(' || c == ')') {
        return Err(ApiError::invalid(
            "channel",
            "the talkback channel's name is 1 to 64 characters, without brackets",
        ));
    }
    Ok(n.to_string())
}

/// IDN Voice's administrators' API on this server (`base`, the key it takes).
pub struct VoiceApi {
    base: String,
    key: String,
    agent: ureq::Agent,
}

impl VoiceApi {
    /// The API, while this server's Site Manager runs Voice with its link's HTTP port.
    pub fn of(site: &vesper_site::Site) -> Result<VoiceApi, ApiError> {
        let (base, key) = site.voice_admin().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                "IDN Voice isn't running on this server (its Site Manager runs it: this server is a machine of another server's site, or its site isn't running)",
            )
        })?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(VOICE_TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .build()
            .into();
        Ok(VoiceApi { base, key, agent })
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ApiError> {
        let url = format!("{}{path}", self.base);
        let auth = format!("Bearer {}", self.key);
        let r = match (method, body) {
            ("GET", _) => self.agent.get(&url).header("Authorization", &auth).call(),
            ("DELETE", _) => self
                .agent
                .delete(&url)
                .header("Authorization", &auth)
                .call(),
            (_, Some(b)) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .header("X-IDN-Voice", "1")
                .header("Content-Type", "application/json")
                .send(b.to_string().as_bytes()),
            (_, None) => self
                .agent
                .post(&url)
                .header("Authorization", &auth)
                .header("X-IDN-Voice", "1")
                .send_empty(),
        };
        let mut r = r.map_err(|e| {
            ApiError::new(
                ErrorCode::Unavailable,
                format!("IDN Voice can't be reached: {e}"),
            )
        })?;
        let status = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            let why = v["error"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {status} {}", text.trim()));
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!("IDN Voice refused it: {why}"),
            ));
        }
        Ok(v)
    }

    /// Voice's channels.
    pub fn channels(&self) -> Result<Vec<Value>, ApiError> {
        let v = self.call("GET", "/api/channels", None)?;
        Ok(match v {
            Value::Array(a) => a,
            Value::Object(mut m) => match m.remove("channels") {
                Some(Value::Array(a)) => a,
                _ => Vec::new(),
            },
            _ => Vec::new(),
        })
    }

    /// The channel named `name`, if any.
    pub fn channel(&self, name: &str) -> Result<Option<Value>, ApiError> {
        Ok(self
            .channels()?
            .into_iter()
            .find(|c| c["name"].as_str() == Some(name)))
    }

    /// Makes or changes the talkback channel `name` (`old`: its name before, when renamed),
    /// with `allow` and `latency`.
    pub fn put_talkback(
        &self,
        name: &str,
        old: Option<&str>,
        latency: CantorVoiceLatency,
        allow: &[Value],
    ) -> Result<(), ApiError> {
        let mut body = json!({
            "name": name,
            "kind": "walkie",
            "half_duplex": false,
            "talkback": true,
            "access": "auth",
            "allow": allow,
            "record": false,
            "latency": latency.as_str(),
        });
        let existing = match self.channel(name)? {
            Some(c) => Some(c),
            None => match old {
                Some(o) if o != name => self.channel(o)?,
                _ => None,
            },
        };
        if let Some(id) = existing.as_ref().and_then(|c| c.get("id")).cloned() {
            body["id"] = id;
        }
        self.call("POST", "/api/channels", Some(&body)).map(|_| ())
    }
}

/// The desk channel `n`'s (from 1) input (from 1), from the desk's settings.
fn channel_input(s: &idn_mixer::Settings, n: usize) -> Option<usize> {
    let c = s.channels.get(n.checked_sub(1)?)?;
    c.source.or(Some(n))
}

/// The lasting ids of who talks on desk input `input` (from 1), from the desk's state
/// (`talkers_ids`; a talker the sender gave no id is left out: a phone always has one, its
/// site name).
fn talker_ids(state: &Value, input: usize) -> Vec<String> {
    state["input_sources"]
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|x| x["input"].as_u64() == Some(input as u64))
                .or(a.get(input.checked_sub(1)?))
        })
        .and_then(|x| x["talkers_ids"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Each in-ear mix's id and the site names on it now (`iem.mixes[].who[].user`), from the
/// desk's state.
fn mixes_who(state: &Value) -> Vec<(String, Vec<String>)> {
    let mixes = state["iem"]["mixes"]
        .as_array()
        .or_else(|| state["settings"]["iem_mixes"].as_array());
    mixes
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["id"].as_str()?.to_string();
                    let who = m["who"]
                        .as_array()
                        .map(|w| {
                            w.iter()
                                .filter_map(|x| {
                                    x["user"]
                                        .as_str()
                                        .or(x["name"].as_str())
                                        .map(str::to_string)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    Some((id, who))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The mix (id) site name `user` listens to now.
fn listening(who: &[(String, Vec<String>)], user: &str) -> Option<String> {
    who.iter()
        .find(|(_, w)| w.iter().any(|u| u == user))
        .map(|(id, _)| id.clone())
}

/// The sends of desk channel `n` (from 1) as the operator's view has them.
fn sends_of(s: &idn_mixer::Settings, n: usize) -> CantorVoiceSends {
    let Some(c) = n.checked_sub(1).and_then(|i| s.channels.get(i)) else {
        return CantorVoiceSends::default();
    };
    CantorVoiceSends {
        aux: c
            .sends
            .iter()
            .enumerate()
            .filter(|(_, x)| x.on)
            .map(|(i, _)| i as u16 + 1)
            .collect(),
        main: c.main,
        stream: c.stream.on,
    }
}

/// The patch that keeps the phones' desk channel where Vesper allows it: the main mix and the
/// stream as an operator confirmed (`main`, `stream`; else off), no group and no FX bus (both
/// feed the main mix), and recall-safe (a snapshot recall leaves it as it is). Its aux sends
/// are the operator's and stay.
pub fn phones_patch(main: bool, stream: bool) -> Value {
    use idn_mixer::desk::{FX, GROUPS};
    let groups = vec![false; GROUPS];
    let fx_sends = vec![json!({"on": false}); FX];
    json!({
        "main": main,
        "stream": {"on": stream},
        "groups": groups,
        "fx_sends": fx_sends,
        "safe": true,
    })
}

/// The other half of the linked pair desk channel `n` (from 1) is in, if it is in one (a pair
/// is an odd channel with `link` on and the next).
fn linked_partner(s: &idn_mixer::Settings, n: usize) -> Option<usize> {
    let first = if n % 2 == 1 { n } else { n.checked_sub(1)? };
    let linked = s.channels.get(first.checked_sub(1)?)?.link;
    let other = if n == first { n + 1 } else { first };
    (linked && other <= s.channels.len()).then_some(other)
}

/// Why a desk command would let the phones' talkback reach the main mix or the stream
/// (`None`: it can't). `guarded`: the phones' desk channel and, while it is half of a linked
/// pair, its partner (a patch to either side is the pair's); `pair_first`: the odd channel whose
/// `link: true` would give the phones' (even) channel its settings.
fn talkback_reach(
    cmd: &str,
    body: &Value,
    guarded: &[u64],
    pair_first: Option<u64>,
) -> Option<&'static str> {
    let names = |v: &Value, ns: &[u64]| match v {
        Value::Array(a) => a
            .iter()
            .any(|x| x.as_u64().is_some_and(|x| ns.contains(&x))),
        x => x.as_u64().is_some_and(|x| ns.contains(&x)),
    };
    let on = |v: &Value| *v == json!(true);
    const MAIN: &str =
        "send it to the main mix or the stream from Phones ▸ Talkback (it asks first)";
    match cmd {
        "channel" | "channels" => {
            if names(&body["n"], guarded) {
                if on(&body["main"]) || on(&body["stream"]["on"]) {
                    return Some(MAIN);
                }
                if body["groups"].as_array().is_some_and(|a| a.iter().any(on)) {
                    return Some("the groups feed the main mix, so it goes to none");
                }
                if body["fx_sends"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| on(&x["on"])))
                {
                    return Some("the FX returns feed the main mix, so it goes to no FX bus");
                }
            }
            if on(&body["link"]) && pair_first.is_some_and(|p| names(&body["n"], &[p])) {
                return Some(
                    "linked into a pair it would take the other channel's sends: choose another channel for the phones first",
                );
            }
            None
        }
        "send" => (names(&body["n"], guarded)
            && body["bus"] == json!("stream")
            && on(&body["on"]))
        .then_some(MAIN),
        "copy_channel" | "channel_reset" | "preset_load" => names(&body["n"], guarded).then_some(
            "copying, resetting or loading a preset onto it would change its sends: choose another channel for the phones first",
        ),
        _ => None,
    }
}

impl Cantor {
    fn voice_doc(&self) -> VoiceDoc {
        lock(&self.inner).doc.voice.clone()
    }

    /// `GET /cantor/voice`.
    pub fn voice_state(&self, site: &vesper_site::Site) -> CantorVoice {
        let doc = self.voice_doc();
        let desk = lock(&self.inner).desk.clone();
        let (state, settings) = match &desk {
            Some(d) => (d.console.state(), Some(d.console.settings())),
            None => (Value::Null, None),
        };
        drop(desk);
        let input = doc.desk_channel.and_then(|n| {
            settings
                .as_ref()
                .and_then(|s| channel_input(s, usize::from(n)))
        });
        let talking: Vec<String> = input.map(|i| talker_ids(&state, i)).unwrap_or_default();
        let who = mixes_who(&state);
        let source = input.and_then(|i| {
            state["input_sources"]
                .as_array()
                .and_then(|a| a.get(i - 1))
                .and_then(|x| x["via"].as_str().or(x["label"].as_str()))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });
        let available = site.voice_admin().is_some();
        let problem = if !available {
            Some("IDN Voice runs with this server's Site Manager: it isn't running here (this server is a machine of another server's site, or the site isn't running)".to_string())
        } else if !doc.set_up {
            Some("An admin sets the talkback channel up first.".to_string())
        } else if lock(&self.voice_resync).is_some() {
            Some("The paired phones couldn't be sent to IDN Voice: Vesper tries again every few seconds.".to_string())
        } else if doc.desk_channel.is_none() {
            Some(format!(
                "Route the channel's source (\"… (Voice {})\") to a desk input on Routing, then choose its desk channel here.",
                doc.channel()
            ))
        } else {
            None
        };
        CantorVoice {
            available,
            problem,
            channel: doc.channel(),
            latency: doc.latency,
            set_up: doc.set_up,
            source,
            desk_channel: doc.desk_channel,
            desk_input: input.map(|i| i as u16),
            sends: match (doc.desk_channel, &settings) {
                (Some(n), Some(s)) => sends_of(s, usize::from(n)),
                _ => CantorVoiceSends::default(),
            },
            devices: doc
                .devices
                .iter()
                .map(|d| {
                    let user = d.user();
                    d.view(listening(&who, &user), talking.contains(&user))
                })
                .collect(),
        }
    }

    /// Pushes the paired phones' allow list to the talkback channel (while it is set up). A
    /// failed push is tried again by [`start`]'s tick ([`Cantor::voice_retry`]).
    pub fn voice_sync(&self, site: &vesper_site::Site) -> Result<(), ApiError> {
        let _turn = lock(&self.voice_sync);
        let doc = self.voice_doc();
        // Voice takes a channel whole (an update with its `id` needs every field): the
        // channel is sent again as set up, with the allow list now.
        let r = if doc.set_up {
            VoiceApi::of(site)
                .and_then(|api| api.put_talkback(&doc.channel(), None, doc.latency, &doc.allow()))
        } else {
            Ok(())
        };
        *lock(&self.voice_resync) = r.as_ref().err().map(|_| Instant::now());
        r
    }

    /// Pushes the allow list again when a push failed at least [`RESYNC_EVERY`] ago (the tick).
    pub fn voice_retry(&self, site: &vesper_site::Site) {
        let due = lock(&self.voice_resync).is_some_and(|t| t.elapsed() >= RESYNC_EVERY);
        if !due {
            return;
        }
        match self.voice_sync(site) {
            Ok(()) => {
                tracing::info!("Cantor: the talkback channel's allow list was pushed again");
                self.publish();
            }
            Err(e) => tracing::debug!(
                "Cantor: the talkback channel's allow list still isn't updated: {}",
                e.message
            ),
        }
    }

    /// Sets the phones' desk channel as Vesper keeps it ([`phones_patch`]; nothing without
    /// one): at the desk's start and after a snapshot recall or a starter, which may have
    /// changed it.
    pub(super) fn voice_protect(&self, console: &idn_mixer::Console) {
        let doc = self.voice_doc();
        let Some(n) = doc.desk_channel else { return };
        if let Err(e) = console.channel(usize::from(n), &phones_patch(doc.to_main, doc.to_stream)) {
            tracing::warn!("Cantor: the phones' desk channel's sends couldn't be set: {e}");
        }
    }

    /// `PUT /cantor/voice/setup` (admins): the talkback channel made or changed in IDN Voice
    /// (its name, latency mode, the phones' allow list), and the desk channel that plays it.
    pub fn voice_setup(
        &self,
        site: &vesper_site::Site,
        b: &PutCantorVoiceSetup,
    ) -> Result<CantorVoice, ApiError> {
        let desk_channel = b.desk_channel;
        let new_name = b.channel.as_deref().map(checked_channel).transpose()?;
        if let Some(Some(n)) = desk_channel
            && !(1..=CANTOR_CHANNELS as u16).contains(&n)
        {
            return Err(ApiError::invalid(
                "deskChannel",
                format!("a desk channel 1 to {CANTOR_CHANNELS}"),
            ));
        }
        let api = VoiceApi::of(site)?;
        {
            let _turn = lock(&self.voice_sync);
            let doc = self.voice_doc();
            let old = doc.channel();
            let name = new_name.clone().unwrap_or_else(|| old.clone());
            let latency = b.latency.unwrap_or(doc.latency);
            api.put_talkback(&name, Some(&old), latency, &doc.allow())?;
            *lock(&self.voice_resync) = None;
            self.update_doc(|d| {
                d.voice.channel = Some(name.clone());
                d.voice.latency = latency;
                d.voice.set_up = true;
                if let Some(c) = desk_channel {
                    // Main and stream were confirmed for the channel chosen before.
                    if d.voice.desk_channel != c {
                        d.voice.to_main = false;
                        d.voice.to_stream = false;
                    }
                    d.voice.desk_channel = c;
                }
                true
            })?;
        }
        // The desk channel chosen now named for what it plays and kept off the main mix and
        // the stream unless confirmed (IDN's new desk has every channel's stream send on);
        // Cantor's lock let go first.
        let desk = lock(&self.inner).desk.clone();
        if let Some(desk) = desk
            && let Some(Some(n)) = desk_channel
        {
            let doc = self.voice_doc();
            let mut patch = phones_patch(doc.to_main, doc.to_stream);
            patch["name"] = json!(CANTOR_VOICE_DESK_CHANNEL_NAME);
            if let Err(e) = desk.console.channel(usize::from(n), &patch) {
                tracing::warn!("Cantor: the phones' desk channel couldn't be set up: {e}");
            }
        }
        self.publish();
        Ok(self.voice_state(site))
    }

    /// `POST /cantor/voice/devices` (operators): a new phone, pending, with its pairing code
    /// (`server`: the address the operator reached this server by, for the QR code).
    pub fn voice_add(&self, server: &str) -> Result<CantorVoicePairing, ApiError> {
        let id = new_id();
        let now = now_ms();
        let mut made = None;
        self.update_doc(|d| {
            if d.voice.devices.len() >= CANTOR_VOICE_MAX_DEVICES {
                return false;
            }
            let n = d.voice.devices.len() + 1;
            d.voice.devices.push(Device {
                id: id.clone(),
                name: format!("New phone {n}"),
                state: CantorVoiceDeviceState::Pending,
                created_ms: now,
                ..Device::default()
            });
            made = Some(());
            true
        })?;
        if made.is_none() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "this server pairs at most {CANTOR_VOICE_MAX_DEVICES} phones (archived ones counted): remove one first"
                ),
            ));
        }
        self.voice_code(&id, server)
    }

    /// A new pairing code for phone `id`, pending until it is used (its credential, if any,
    /// ended).
    fn voice_code(&self, id: &str, server: &str) -> Result<CantorVoicePairing, ApiError> {
        let code = new_code();
        let expires = now_ms() + CANTOR_VOICE_CODE_SECONDS * 1000;
        let hash = sha_hex(&code);
        let mut found = None;
        self.update_doc(|d| {
            let Some(dev) = d.voice.devices.iter_mut().find(|x| x.id == id) else {
                return false;
            };
            dev.state = CantorVoiceDeviceState::Pending;
            dev.code_hash = Some(hash.clone());
            dev.code_expires_ms = Some(expires);
            dev.secret_hash = None;
            dev.paired_ms = None;
            found = Some(dev.clone());
            true
        })?;
        let dev = found.ok_or_else(|| no_device(id))?;
        let link = format!("vesper-cantor://pair?server={server}&code={code}");
        self.publish();
        Ok(CantorVoicePairing {
            device: dev.view(None, false),
            code: shown_code(&code),
            qr_svg: qr_svg(&link),
            link,
            expires_ms: expires,
        })
    }

    /// `POST /cantor/voice/enrol` (the phone, no key): the code checked (a wrong one counted
    /// against `addr`), the phone paired: its credential, once.
    pub fn voice_enrol(
        &self,
        site: &vesper_site::Site,
        addr: IpAddr,
        b: &CantorVoiceEnrol,
    ) -> Result<CantorVoiceEnrolled, ApiError> {
        if !lock(&self.voice_tries).allowed(addr) {
            return Err(ApiError::new(
                ErrorCode::RateLimited,
                "too many wrong codes: wait a minute",
            ));
        }
        let code = normal_code(&b.code);
        let hash = sha_hex(&code);
        let now = now_ms();
        let secret = hex(&random_bytes());
        let secret_hash = sha_hex(&secret);
        let model = b.device.as_deref().map(|m| {
            m.chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect::<String>()
        });
        let mut paired = None;
        self.update_doc(|d| {
            let Some(dev) = d.voice.devices.iter_mut().find(|x| {
                x.state == CantorVoiceDeviceState::Pending
                    && x.code_hash.as_deref() == Some(hash.as_str())
                    && x.code_expires_ms.is_some_and(|e| e > now)
            }) else {
                return false;
            };
            dev.state = CantorVoiceDeviceState::Active;
            dev.code_hash = None;
            dev.code_expires_ms = None;
            dev.secret_hash = Some(secret_hash.clone());
            dev.paired_ms = Some(now);
            dev.model = model.clone();
            paired = Some(dev.clone());
            true
        })?;
        let Some(dev) = paired else {
            lock(&self.voice_tries).wrong(addr);
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "wrong or expired pairing code",
            ));
        };
        if let Err(e) = self.voice_sync(site) {
            tracing::warn!(device = %dev.id, "Cantor: the talkback channel's allow list wasn't updated (tried again shortly): {}", e.message);
        }
        self.publish();
        Ok(CantorVoiceEnrolled {
            credential: format!("{CREDENTIAL_PREFIX}{}.{secret}", dev.id),
            device_id: dev.id,
            name: dev.name,
        })
    }

    /// The paired phone a credential is (`401` otherwise).
    fn voice_device_of(&self, credential: &str) -> Result<Device, ApiError> {
        let bad = || ApiError::new(ErrorCode::Unauthorized, "not a paired phone's credential");
        let rest = credential.strip_prefix(CREDENTIAL_PREFIX).ok_or_else(bad)?;
        let (id, secret) = rest.split_once('.').ok_or_else(bad)?;
        let hash = sha_hex(secret);
        let doc = self.voice_doc();
        doc.devices
            .into_iter()
            .find(|d| {
                d.id == id
                    && d.state == CantorVoiceDeviceState::Active
                    && d.secret_hash.as_deref() == Some(hash.as_str())
            })
            .ok_or_else(bad)
    }

    /// `POST /cantor/voice/session` (the phone, its credential): its tokens for now, and where
    /// its in-ear receiver reaches the desk (`host`: the address the phone reached this server
    /// by).
    pub fn voice_session(
        &self,
        site: &vesper_site::Site,
        credential: &str,
        host: &str,
    ) -> Result<CantorVoiceSession, ApiError> {
        let dev = self.voice_device_of(credential)?;
        let doc = self.voice_doc();
        let h = site.handle().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                "this server's Site Manager isn't running",
            )
        })?;
        let voice = h.voice_info().unwrap_or(json!({"enabled": false}));
        let user = dev.user();
        let token = |engine: &str, scope: &str| -> Result<(String, u64), ApiError> {
            let aud = idn_site_manager::typed::TokenAud {
                engine: engine.into(),
                machine: None,
            };
            let v = h
                .issue_token(&user, &aud, scope, Some(TOKEN_LIFE))
                .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("no token: {e}")))?;
            let t = v["token"].as_str().unwrap_or("").to_string();
            if t.is_empty() {
                return Err(ApiError::new(ErrorCode::Internal, "no token"));
            }
            Ok((t, v["exp"].as_u64().unwrap_or(0) * 1000))
        };
        let (voice_token, exp) = token("app:voice", "read")?;
        let names: BTreeMap<String, String> = lock(&self.inner)
            .desk
            .as_ref()
            .map(|d| {
                d.console
                    .settings()
                    .iem_mixes
                    .iter()
                    .map(|m| (m.id.clone(), m.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let mixes: Vec<CantorVoiceMix> = dev
            .mixes
            .iter()
            .map(|m| CantorVoiceMix {
                mix: m.clone(),
                name: names.get(m).cloned().unwrap_or_else(|| m.clone()),
            })
            .collect();
        let mut expires = exp;
        // One token for every mix it may use (`iem:a,b,c`): the receiver switches between them
        // without reconnecting, and is refused any other.
        let iem_token = if dev.mixes.is_empty() {
            None
        } else {
            let (t, e) = token("desk", &iem_scope(&dev.mixes))?;
            expires = expires.min(e);
            Some(t)
        };
        Ok(CantorVoiceSession {
            device_id: dev.id.clone(),
            name: dev.name.clone(),
            user,
            voice,
            channel: doc.channel(),
            voice_token,
            muted: dev.muted,
            mixes,
            iem_token,
            expires_ms: expires,
            desk: self.phone_desk(&h, host),
        })
    }

    /// Where a phone's in-ear receiver reaches the desk: `None` while the phones' port isn't
    /// up, the desk doesn't run, or the desk has no site membership to check tokens with or
    /// the membership holds no site certificate for the HTTPS ports yet (until then the port
    /// shows its self-signed one, which a receiver pinning the site CA refuses).
    fn phone_desk(
        &self,
        h: &idn_site_manager::host::Handle,
        host: &str,
    ) -> Option<CantorVoiceDesk> {
        let port = self.phones_port()?;
        let member = self.membership()?;
        member.lan_cert()?;
        let desk = lock(&self.inner).desk.clone()?;
        let d = desk.console.iem_description();
        drop(desk);
        let udp_port = d["unicast"]["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok());
        let multicast = match (
            d["multicast"]["group"].as_str(),
            d["multicast"]["port"].as_u64(),
        ) {
            (Some(g), Some(p)) if !g.is_empty() => Some(format!("{g}:{p}")),
            _ => None,
        };
        let a = h.authority();
        Some(CantorVoiceDesk {
            address: format!("{}:{port}", bare_host(host)),
            port,
            site_ca: a.ca_pem(),
            site_ca_fingerprint: a.ca_fingerprint(),
            machine: member.fingerprint(),
            udp_port,
            multicast,
        })
    }

    /// `PATCH /cantor/voice/devices/{id}` (operators).
    pub fn voice_patch(
        &self,
        site: &vesper_site::Site,
        id: &str,
        p: &PatchCantorVoiceDevice,
    ) -> Result<CantorVoice, ApiError> {
        let name = p.name.as_deref().map(checked_name).transpose()?;
        let mixes = match &p.mixes {
            Some(list) => {
                let known: BTreeSet<String> = lock(&self.inner)
                    .desk
                    .as_ref()
                    .map(|d| {
                        d.console
                            .settings()
                            .iem_mixes
                            .iter()
                            .map(|m| m.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                let mut out: Vec<String> = Vec::new();
                for m in list {
                    // A token names its mixes `iem:a,b,c`: an id that would break the list.
                    if m.is_empty() || m.contains(',') || m.contains(char::is_whitespace) {
                        return Err(ApiError::invalid(
                            "mixes",
                            format!("\"{m}\" can't be named in a phone's token"),
                        ));
                    }
                    if !known.contains(m) {
                        return Err(ApiError::invalid(
                            "mixes",
                            format!("the desk has no in-ear mix \"{m}\""),
                        ));
                    }
                    if !out.contains(m) {
                        out.push(m.clone());
                    }
                }
                if out.len() > MIXES_PER_TOKEN {
                    return Err(ApiError::invalid(
                        "mixes",
                        format!("a phone may use at most {MIXES_PER_TOKEN} mixes"),
                    ));
                }
                Some(out)
            }
            None => None,
        };
        let mut found = false;
        let mut was_muted = None;
        let mut had_mixes = None;
        self.update_doc(|d| {
            let Some(dev) = d.voice.devices.iter_mut().find(|x| x.id == id) else {
                return false;
            };
            found = true;
            let before = dev.clone();
            if let Some(n) = &name {
                dev.name = n.clone();
            }
            if let Some(m) = p.muted {
                was_muted = Some(dev.muted);
                dev.muted = m;
            }
            if let Some(m) = &mixes {
                had_mixes = Some(dev.mixes.clone());
                dev.mixes = m.clone();
            }
            if let Some(e) = p.expires_ms {
                dev.expires_ms = e;
            }
            if let Some(o) = p.on_expiry {
                dev.on_expiry = o;
            }
            *dev != before
        })?;
        if !found {
            return Err(no_device(id));
        }
        // Mixes it may no longer use: its tokens end (it asks for the others again).
        if let (Some(before), Some(now)) = (&had_mixes, &mixes)
            && before.iter().any(|m| !now.contains(m))
        {
            Self::voice_withdraw(site, &format!("{USER_PREFIX}{id}"));
        }
        if was_muted.is_some_and(|w| Some(w) != p.muted) {
            self.voice_sync(site)?;
        }
        self.publish();
        Ok(self.voice_state(site))
    }

    /// Revokes phone `id`'s tokens (its sessions in Voice and on the desk end).
    fn voice_withdraw(site: &vesper_site::Site, user: &str) {
        if let Some(h) = site.handle()
            && let Err(e) = h.withdraw_tokens(user)
        {
            tracing::warn!(user, "Cantor: a phone's tokens weren't withdrawn: {e}");
        }
    }

    /// `POST /cantor/voice/devices/{id}/archive` (operators): deactivated and kept.
    pub fn voice_archive(
        &self,
        site: &vesper_site::Site,
        id: &str,
    ) -> Result<CantorVoice, ApiError> {
        self.voice_end(site, &[id.to_string()], false)?;
        Ok(self.voice_state(site))
    }

    /// `DELETE /cantor/voice/devices/{id}` (operators).
    pub fn voice_remove(
        &self,
        site: &vesper_site::Site,
        id: &str,
    ) -> Result<CantorVoice, ApiError> {
        self.voice_end(site, &[id.to_string()], true)?;
        Ok(self.voice_state(site))
    }

    /// `DELETE /cantor/voice/devices` (operators): every phone removed, archived ones too.
    pub fn voice_remove_all(&self, site: &vesper_site::Site) -> Result<CantorVoice, ApiError> {
        let ids: Vec<String> = self
            .voice_doc()
            .devices
            .iter()
            .map(|d| d.id.clone())
            .collect();
        self.voice_end(site, &ids, true)?;
        Ok(self.voice_state(site))
    }

    /// Archives (`delete` false) or deletes phones `ids`: their credentials are refused (an
    /// archived one's hash kept, for reactivating), their tokens withdrawn and their allow
    /// entries gone.
    fn voice_end(
        &self,
        site: &vesper_site::Site,
        ids: &[String],
        delete: bool,
    ) -> Result<(), ApiError> {
        let mut ended: Vec<String> = Vec::new();
        self.update_doc(|d| {
            let before = d.voice.devices.clone();
            for dev in &mut d.voice.devices {
                if ids.contains(&dev.id) {
                    ended.push(dev.user());
                    dev.state = CantorVoiceDeviceState::Archived;
                    dev.code_hash = None;
                    dev.code_expires_ms = None;
                }
            }
            if delete {
                d.voice.devices.retain(|x| !ids.contains(&x.id));
            }
            d.voice.devices != before
        })?;
        if ended.is_empty() && ids.len() == 1 {
            return Err(no_device(&ids[0]));
        }
        let r = self.voice_sync(site);
        for u in &ended {
            Self::voice_withdraw(site, u);
        }
        self.publish();
        r
    }

    /// `POST /cantor/voice/devices/{id}/reactivate` (operators): an archived phone that had
    /// paired is active again with the credential it had (no new enrolment; it asks for a
    /// session and gets fresh tokens). A passed expiry is taken off (it would archive it again
    /// at once). `409` for a phone active now or one that never paired (give it a new code).
    pub fn voice_reactivate(
        &self,
        site: &vesper_site::Site,
        id: &str,
    ) -> Result<CantorVoice, ApiError> {
        let now = now_ms();
        let mut outcome = Err(no_device(id));
        self.update_doc(|d| {
            let Some(dev) = d.voice.devices.iter_mut().find(|x| x.id == id) else {
                return false;
            };
            if dev.state != CantorVoiceDeviceState::Archived {
                outcome = Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{} isn't archived", dev.name),
                ));
                return false;
            }
            if dev.secret_hash.is_none() {
                outcome = Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{} never paired: give it a new pairing code", dev.name),
                ));
                return false;
            }
            dev.state = CantorVoiceDeviceState::Active;
            if dev.expires_ms.is_some_and(|e| e <= now) {
                dev.expires_ms = None;
            }
            outcome = Ok(());
            true
        })?;
        outcome?;
        if let Err(e) = self.voice_sync(site) {
            tracing::warn!(device = %id, "Cantor: the talkback channel's allow list wasn't updated (tried again shortly): {}", e.message);
        }
        self.publish();
        Ok(self.voice_state(site))
    }

    /// `POST /cantor/voice/devices/{id}/code` (operators): a new pairing code for a pending or
    /// archived phone; its credential, if any, ends (enrolling gives a new one). A passed
    /// expiry is taken off. `409` for a paired phone (archive it first).
    pub fn voice_new_code(&self, id: &str, server: &str) -> Result<CantorVoicePairing, ApiError> {
        let doc = self.voice_doc();
        let dev = doc
            .devices
            .iter()
            .find(|d| d.id == id)
            .ok_or_else(|| no_device(id))?;
        if dev.state == CantorVoiceDeviceState::Active {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("{} is paired: archive it first", dev.name),
            ));
        }
        if dev.expires_ms.is_some_and(|e| e <= now_ms()) {
            self.update_doc(|d| {
                if let Some(x) = d.voice.devices.iter_mut().find(|x| x.id == id) {
                    x.expires_ms = None;
                }
                true
            })?;
        }
        self.voice_code(id, server)
    }

    /// Archives or deletes the phones whose expiry passed (the tick).
    pub fn voice_expire(&self, site: &vesper_site::Site) {
        let now = now_ms();
        let doc = self.voice_doc();
        let (mut archive, mut delete) = (Vec::new(), Vec::new());
        for d in &doc.devices {
            if d.expires_ms.is_some_and(|e| e <= now) {
                match d.on_expiry {
                    CantorVoiceExpiry::Delete => delete.push(d.id.clone()),
                    CantorVoiceExpiry::Archive if d.state != CantorVoiceDeviceState::Archived => {
                        archive.push(d.id.clone())
                    }
                    CantorVoiceExpiry::Archive => {}
                }
            }
        }
        for (ids, del) in [(archive, false), (delete, true)] {
            if ids.is_empty() {
                continue;
            }
            tracing::info!(phones = ?ids, deleted = del, "Cantor: phones past their expiry");
            if let Err(e) = self.voice_end(site, &ids, del) {
                tracing::warn!("Cantor: expired phones: {}", e.message);
            }
        }
    }

    /// `PUT /cantor/voice/sends` (operators): the phones' channel to the aux buses, the main
    /// mix and the stream (`409` turning main or stream on without `confirm`).
    pub fn voice_sends(
        &self,
        site: &vesper_site::Site,
        b: &PutCantorVoiceSends,
    ) -> Result<CantorVoice, ApiError> {
        let n = self.voice_doc().desk_channel.ok_or_else(|| {
            ApiError::new(
                ErrorCode::Conflict,
                "the phones' talkback has no desk channel yet: an admin chooses it",
            )
        })?;
        let n = usize::from(n);
        let desk = self.desk()?;
        let s = desk.console.settings();
        let now = sends_of(&s, n);
        if !b.confirm && ((b.sends.main && !now.main) || (b.sends.stream && !now.stream)) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "sending the musicians' talkback to the main mix or the stream lets the room or the stream hear them: confirm first",
            ));
        }
        for a in &b.sends.aux {
            if !(1..=CANTOR_AUX_BUSES as u16).contains(a) {
                return Err(ApiError::invalid(
                    "aux",
                    format!("aux buses 1 to {CANTOR_AUX_BUSES}"),
                ));
            }
        }
        let sends: Vec<Value> = (1..=CANTOR_AUX_BUSES as u16)
            .map(|a| json!({"on": b.sends.aux.contains(&a)}))
            .collect();
        desk.console
            .channel(
                n,
                &json!({"sends": sends, "main": b.sends.main, "stream": {"on": b.sends.stream}}),
            )
            .map_err(super::refused)?;
        drop(desk);
        // Kept: put back after a recall or a starter, and at the desk's start.
        self.update_doc(|d| {
            let before = (d.voice.to_main, d.voice.to_stream);
            d.voice.to_main = b.sends.main;
            d.voice.to_stream = b.sends.stream;
            before != (d.voice.to_main, d.voice.to_stream)
        })?;
        self.publish();
        Ok(self.voice_state(site))
    }

    /// Refuses a plain desk command that would let the phones' channel reach the main mix or
    /// the stream ([`talkback_reach`]; only `PUT /cantor/voice/sends` sends it there, with its
    /// confirmation).
    pub(super) fn voice_guard(&self, desk: &Desk, cmd: &str, body: &Value) -> Result<(), ApiError> {
        if !matches!(
            cmd,
            "channel" | "channels" | "send" | "copy_channel" | "channel_reset" | "preset_load"
        ) {
            return Ok(());
        }
        let Some(n) = self.voice_doc().desk_channel else {
            return Ok(());
        };
        let n = usize::from(n);
        let mut guarded = vec![n as u64];
        if let Some(p) = linked_partner(&desk.console.settings(), n) {
            guarded.push(p as u64);
        }
        let pair_first = n.is_multiple_of(2).then(|| n as u64 - 1);
        if let Some(why) = talkback_reach(cmd, body, &guarded, pair_first) {
            return Err(ApiError::invalid(
                "commands",
                format!("{cmd}: channel {n} plays the musicians' talkback: {why}"),
            ));
        }
        Ok(())
    }

    /// Which in-ear mixes the desk's talkback reaches (the `talk` command's `in_ears` and
    /// `devices`, kept between commands), put in the engine's `talkback` patch: every mix
    /// (`in_ears`), else the mixes the phones named play now, else none (`to_iem` off).
    /// Answers the phones named that play no mix now.
    pub(super) fn talk_reach(
        &self,
        desk: &Desk,
        t: &super::commands::Talk,
        patch: &mut Value,
    ) -> Vec<String> {
        let mut to = lock(&self.talk_to);
        if let Some(i) = t.in_ears {
            to.in_ears = i;
        }
        if let Some(d) = &t.devices {
            to.devices = d.clone();
        }
        if t.on.is_none() && t.in_ears.is_none() && t.devices.is_none() {
            return Vec::new();
        }
        let who = mixes_who(&desk.console.state());
        let doc = self.voice_doc();
        let mut mixes: BTreeSet<String> = BTreeSet::new();
        let mut silent: Vec<String> = Vec::new();
        for id in &to.devices {
            match doc.devices.iter().find(|d| &d.id == id) {
                Some(dev) => match listening(&who, &dev.user()) {
                    Some(m) => {
                        mixes.insert(m);
                    }
                    None => silent.push(dev.name.clone()),
                },
                None => silent.push(id.clone()),
            }
        }
        if to.in_ears {
            patch["to_iem"] = json!(true);
            // Every mix: `"all"` (IDN's word for it, typed or not).
            patch["iem_mixes"] = json!("all");
        } else if !mixes.is_empty() {
            patch["to_iem"] = json!(true);
            patch["iem_mixes"] = json!(mixes);
        } else {
            patch["to_iem"] = json!(false);
        }
        silent
    }
}

/// `host` without its port (`192.0.2.10:5555` → `192.0.2.10`, `[2001:db8::1]:5555` →
/// `[2001:db8::1]`, a bare name or address as it is).
pub fn bare_host(host: &str) -> &str {
    if host.starts_with('[') {
        return host.find(']').map_or(host, |i| &host[..=i]);
    }
    match host.rsplit_once(':') {
        Some((a, p))
            if !a.contains(':') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            a
        }
        _ => host,
    }
}

/// The desk token's scope for `mixes` (at least one): `iem:a,b,c`.
fn iem_scope(mixes: &[String]) -> String {
    format!("iem:{}", mixes.join(","))
}

fn no_device(id: &str) -> ApiError {
    ApiError::new(ErrorCode::NotFound, format!("no phone \"{id}\""))
}

/// Looks at the phones' expiry dates every [`TICK`] while the server runs, and pushes the allow
/// list to IDN Voice again after a failed push ([`Cantor::voice_retry`]).
pub fn start(shared: &Arc<crate::Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    let weak = Arc::downgrade(shared);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                _ = stop.wait_for(|s| *s) => return,
            }
            let Some(sh) = weak.upgrade() else { return };
            let _ = tokio::task::spawn_blocking(move || {
                sh.cantor.voice_expire(&sh.site);
                sh.cantor.voice_retry(&sh.site);
            })
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_made_compared_and_shown_alike() {
        let c = new_code();
        assert_eq!(c.len(), CANTOR_VOICE_CODE_LEN);
        assert!(
            c.chars().all(|x| CANTOR_VOICE_CODE_ALPHABET.contains(x)),
            "{c}"
        );
        let shown = shown_code(&c);
        assert_eq!(shown.len(), CANTOR_VOICE_CODE_LEN + 1);
        assert_eq!(normal_code(&shown.to_lowercase()), c);
        assert_eq!(normal_code("k7mpq 2xhwd"), "K7MPQ2XHWD");
        assert_ne!(new_code(), new_code());
        let svg = qr_svg("vesper-cantor://pair?server=192.0.2.10:48080&code=ABCDE23456");
        assert!(
            svg.starts_with("<svg") && svg.contains("<path d=\"M"),
            "{svg}"
        );
    }

    #[test]
    fn the_allow_list_has_one_entry_per_paired_phone_its_talk_off_while_muted() {
        let dev = |id: &str, state, muted| Device {
            id: id.into(),
            name: id.into(),
            state,
            muted,
            ..Device::default()
        };
        let doc = VoiceDoc {
            devices: vec![
                dev("aaa", CantorVoiceDeviceState::Active, false),
                dev("bbb", CantorVoiceDeviceState::Active, true),
                dev("ccc", CantorVoiceDeviceState::Pending, false),
                dev("ddd", CantorVoiceDeviceState::Archived, false),
            ],
            ..VoiceDoc::default()
        };
        assert_eq!(
            doc.allow(),
            vec![
                json!({"user": "phone:aaa", "talk": true}),
                json!({"user": "phone:bbb", "talk": false})
            ]
        );
        assert_eq!(doc.channel(), CANTOR_VOICE_DEFAULT_CHANNEL);
    }

    #[test]
    fn talkers_and_listeners_come_from_the_desks_state() {
        let st = json!({
            "input_sources": [
                {"input": 1, "talkers": [], "talkers_ids": []},
                {"input": 2, "via": "BOX (Voice Talkback)", "talkers": ["Drums", "Drums", "Guest"],
                 "talkers_ids": ["phone:aaa", "phone:bbb", null]},
            ],
            "iem": {"mixes": [
                {"id": "drums", "who": [{"name": "phone:aaa", "user": "phone:aaa"}]},
                {"id": "keys", "who": []},
            ]},
        });
        // By their lasting ids, never their names (two phones named alike told apart).
        assert_eq!(talker_ids(&st, 2), ["phone:aaa", "phone:bbb"]);
        assert!(talker_ids(&st, 1).is_empty());
        assert!(talker_ids(&st, 0).is_empty());
        let who = mixes_who(&st);
        assert_eq!(listening(&who, "phone:aaa").as_deref(), Some("drums"));
        assert_eq!(listening(&who, "phone:bbb"), None);
        assert!(checked_name("  ").is_err());
        assert_eq!(checked_name(" Drums ").unwrap(), "Drums");
        assert!(checked_channel("Talk (band)").is_err());
    }

    #[test]
    fn one_token_names_every_mix_a_phone_may_use() {
        assert_eq!(iem_scope(&["drums".into()]), "iem:drums");
        assert_eq!(
            iem_scope(&["drums".into(), "keys".into(), "lead-vocal".into()]),
            "iem:drums,keys,lead-vocal"
        );
    }

    #[test]
    fn the_phones_host_is_the_servers_without_its_port() {
        assert_eq!(bare_host("192.0.2.10:5555"), "192.0.2.10");
        assert_eq!(bare_host("[2001:db8::1]:5555"), "[2001:db8::1]");
        assert_eq!(bare_host("[2001:db8::1]"), "[2001:db8::1]");
        assert_eq!(bare_host("2001:db8::1"), "2001:db8::1");
        assert_eq!(bare_host("stage-box.local"), "stage-box.local");
        assert_eq!(bare_host("stage-box.local:5555"), "stage-box.local");
    }

    #[test]
    fn the_phones_channel_is_kept_off_the_main_mix_and_the_stream_unless_confirmed() {
        let p = phones_patch(false, false);
        assert_eq!(p["main"], false);
        assert_eq!(p["stream"], json!({"on": false}));
        assert_eq!(p["safe"], true);
        assert_eq!(
            p["groups"].as_array().unwrap().len(),
            idn_mixer::desk::GROUPS
        );
        assert!(
            p["groups"]
                .as_array()
                .unwrap()
                .iter()
                .all(|g| *g == json!(false))
        );
        assert_eq!(p["fx_sends"].as_array().unwrap().len(), idn_mixer::desk::FX);
        assert!(
            p["fx_sends"]
                .as_array()
                .unwrap()
                .iter()
                .all(|x| *x == json!({"on": false}))
        );
        // Its aux sends are the operator's.
        assert!(p.get("sends").is_none());
        let p = phones_patch(true, true);
        assert_eq!(
            (p["main"].clone(), p["stream"]["on"].clone()),
            (json!(true), json!(true))
        );
    }

    #[test]
    fn a_linked_pairs_other_half_is_found() {
        let mut s = idn_mixer::Settings::default();
        s.channels[4].link = true;
        assert_eq!(linked_partner(&s, 5), Some(6));
        assert_eq!(linked_partner(&s, 6), Some(5));
        assert_eq!(linked_partner(&s, 7), None);
        assert_eq!(linked_partner(&s, 4), None);
        assert_eq!(linked_partner(&s, 1), None);
    }

    #[test]
    fn desk_commands_that_would_reach_the_main_mix_or_the_stream_are_refused() {
        // The phones on channel 6, linked with 5 (so 5 is guarded and the pair's first).
        let guarded = [6, 5];
        let reach = |cmd: &str, body: Value| talkback_reach(cmd, &body, &guarded, Some(5));
        // Refused.
        for (cmd, body) in [
            ("channel", json!({"n": 6, "main": true})),
            ("channels", json!({"n": [3, 6], "stream": {"on": true}})),
            ("send", json!({"n": 6, "bus": "stream", "on": true})),
            ("channel", json!({"n": 6, "groups": [null, true]})),
            (
                "channels",
                json!({"n": [6], "groups": [false, false, true]}),
            ),
            (
                "channel",
                json!({"n": 6, "fx_sends": [null, {"on": true, "level": -6}]}),
            ),
            // Its linked partner is the pair.
            ("channel", json!({"n": 5, "main": true})),
            ("channel", json!({"n": 5, "fx_sends": [{"on": true}]})),
            ("send", json!({"n": 5, "bus": "stream", "on": true})),
            // Linking 5 would give 6 channel 5's settings.
            ("channel", json!({"n": 5, "link": true})),
            ("copy_channel", json!({"from": 2, "n": 6})),
            ("copy_channel", json!({"from": 2, "n": 5})),
            ("channel_reset", json!({"n": 6})),
            ("preset_load", json!({"name": "Lead vocal", "n": 6})),
        ] {
            assert!(
                reach(cmd, body.clone()).is_some(),
                "{cmd} {body} let through"
            );
        }
        // As ever.
        for (cmd, body) in [
            (
                "channel",
                json!({"n": 6, "main": false, "stream": {"on": false}}),
            ),
            (
                "channel",
                json!({"n": 6, "fader": -6, "sends": [{"on": true}]}),
            ),
            (
                "channel",
                json!({"n": 6, "groups": [false], "fx_sends": [{"on": false}]}),
            ),
            ("channel", json!({"n": 7, "main": true, "groups": [true]})),
            ("channels", json!({"n": [3, 4], "stream": {"on": true}})),
            ("send", json!({"n": 6, "bus": 2, "on": true})),
            ("send", json!({"n": 6, "bus": "stream", "on": false})),
            ("copy_channel", json!({"from": 6, "n": 2})),
            ("channel_reset", json!({"n": 2})),
            ("preset_load", json!({"name": "Lead vocal", "n": 2})),
            ("channel", json!({"n": 3, "link": true})),
            ("snapshot_recall", json!({"name": "Sunday"})),
        ] {
            assert_eq!(reach(cmd, body.clone()), None, "{cmd} {body} refused");
        }
        // Unlinked, on an odd channel: its neighbours are anyone's.
        let alone = [5];
        assert_eq!(
            talkback_reach("channel", &json!({"n": 6, "main": true}), &alone, None),
            None
        );
        assert_eq!(
            talkback_reach("channel", &json!({"n": 5, "link": true}), &alone, None),
            None
        );
        assert!(talkback_reach("channel", &json!({"n": 5, "main": true}), &alone, None).is_some());
    }

    #[test]
    fn wrong_codes_are_counted_per_address() {
        let mut t = Tries::default();
        let a: IpAddr = "192.0.2.7".parse().unwrap();
        let b: IpAddr = "192.0.2.8".parse().unwrap();
        for _ in 0..CANTOR_VOICE_ENROL_PER_MINUTE {
            assert!(t.allowed(a));
            t.wrong(a);
        }
        assert!(!t.allowed(a));
        assert!(t.allowed(b));
    }
}

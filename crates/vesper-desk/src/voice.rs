//! What the desk gives the site's phones (`/api/v1/cantor/voice…`, protocol `cantor_voice`):
//! talkback from the phones through IDN Voice into one desk channel, the operator's Talk into a
//! phone's in-ear mix, which in-ear mixes each phone may use, and which in-ear packs a phone's
//! or tablet's browser may set ([`crate::packs`]). There is no phone app yet:
//! IDN's own test tools (idn-voice-client, `idn iem listen`) stand in for one.
//!
//! - **The phones are the site's** (protocol `phones`, `vesper-site`): it pairs them, names
//!   them, archives and removes them, whether the desk runs or not. The desk hears of them
//!   ([`Host::phones`](crate::Host::phones)) and follows each change at once
//!   ([`Cantor::voice_follow`]): a phone gone from the site is forgotten here, one archived or
//!   removed leaves the talkback channel. What the desk keeps is its own: per phone id the
//!   mixes it may use and whether its talk is off ([`Given`]).
//! - **One site name per phone.** A phone is never an IDN Voice handset: IDN's phone side
//!   (`idn_iem::talkback`, the Android library's `IdnIemTalkback`) signs in to Voice with a
//!   site token for `app:voice` only, and the desk's `iem:` tokens are site tokens too, which
//!   IDN never issues under a handset's name (`handset:` is refused as a token's user). So a
//!   phone has its own name, `phone:<id>`; the site issues it the `app:voice` token, the desk
//!   adds ONE desk token `iem:<mix>,<mix>,…` for every mix it may use
//!   ([`Cantor::voice_phone`]), and the talkback channel's allow list holds one entry per paired
//!   phone, `{"user": "phone:<id>", "talk": !muted}` ([`Cantor::voice_sync`]): a mute flips
//!   `talk`, never removes the entry (that would take the phone out of the channel). Voice's
//!   handset talk switch (`talk_off`), reinstating and expiry are a handset's, so they don't
//!   reach these phones: the allow entry is Voice's own switch for a site name.
//! - **An archived or removed phone** has no tokens any more (the site withdraws them: Voice
//!   ends its session within 5 s, the desk drops its in-ear stream), and its allow entry goes
//!   with the site's word. One brought back has its mixes and its mute as before.
//! - **The talkback channel** is made in IDN Voice by an admin (`PUT /cantor/voice/setup`:
//!   name, latency mode), through Voice's administrators' API on this server's link port with
//!   the link's API key ([`Host::voice_admin`](crate::Host::voice_admin)); a full-duplex walkie channel,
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
//! - **The allow list** is pushed to IDN Voice whenever it isn't as last pushed, once at each
//!   start of this program, and again after a push that failed ([`RESYNC_EVERY`]; the state's
//!   `problem` says so meanwhile).
//! - **The in-ear mixes** are served to the phones' receivers on the phones' port
//!   ([`super::iem_port`]); the phone's session tells it where that is ([`PhoneReceiver`]).

use super::{Cantor, Desk, SitePhone, VoiceAdmin};
use crate::lock;
use protocol::{
    ApiError, CANTOR_AUX_BUSES, CANTOR_CHANNELS, CANTOR_VOICE_DEFAULT_CHANNEL,
    CANTOR_VOICE_DESK_CHANNEL_NAME, CantorVoice, CantorVoiceDevice, CantorVoiceLatency,
    CantorVoiceSends, ErrorCode, PatchCantorVoiceDevice, PhoneDesk, PhoneKind, PhoneMix, PhonePack,
    PhoneReceiver, PhoneState, PutCantorVoiceSends, PutCantorVoiceSetup, phone_user,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the phone's tokens live (IDN's most: 12 hours).
const TOKEN_LIFE: Duration = Duration::from_secs(12 * 3600);

/// How long a call to IDN Voice's API may take.
const VOICE_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a push that failed, or something missed, is looked for.
const TICK: Duration = Duration::from_secs(1);

/// How long a phone paired just now may take to be heard of here.
const HEARS: Duration = Duration::from_secs(2);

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
    /// What the site's phones were given, by id (none: a phone given nothing).
    #[serde(default)]
    pub phones: BTreeMap<String, Given>,
}

/// What the desk gives one phone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Given {
    /// Its talk to the desk is off.
    #[serde(default)]
    pub muted: bool,
    /// The in-ear mixes (ids) it may use, in the operator's order.
    #[serde(default)]
    pub mixes: Vec<String>,
    /// The in-ear packs (aux buses, from 1, marked as such) it may set ([`crate::packs`]).
    #[serde(default)]
    pub packs: Vec<u16>,
}

impl VoiceDoc {
    /// The talkback channel's name.
    pub fn channel(&self) -> String {
        self.channel
            .clone()
            .unwrap_or_else(|| CANTOR_VOICE_DEFAULT_CHANNEL.to_string())
    }

    /// What phone `id` was given.
    pub fn given(&self, id: &str) -> Given {
        self.phones.get(id).cloned().unwrap_or_default()
    }

    /// The channel's allow list: one entry per paired phone of `phones`, talk off while muted.
    /// (A browser doesn't talk: it isn't in the channel.)
    pub fn allow(&self, phones: &[SitePhone]) -> Vec<Value> {
        phones
            .iter()
            .filter(|p| p.state == PhoneState::Active && p.kind == PhoneKind::Phone)
            .map(|p| json!({"user": phone_user(&p.id), "talk": !self.given(&p.id).muted}))
            .collect()
    }
}

/// A phone as [`Cantor::voice_phones`] tells the server of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneOnDesk {
    pub id: String,
    /// The mixes it may use.
    pub mixes: Vec<PhoneMix>,
    /// The in-ear packs it may set.
    #[serde(default)]
    pub packs: Vec<PhonePack>,
    /// It listens to one now, talks, or has the mix page open.
    pub connected: bool,
}

/// The allow list at IDN Voice.
#[derive(Default)]
pub struct Pushed {
    /// As last pushed (`None`: not yet by this program).
    allow: Option<Vec<Value>>,
    /// When a push last failed, until one goes through.
    failed: Option<Instant>,
}

/// Which in-ear mixes Talk reaches, as last asked (the `talk` command is partial).
#[derive(Default)]
pub struct TalkTo {
    /// Every in-ear mix.
    pub in_ears: bool,
    /// The mixes these phones (ids) play.
    pub devices: Vec<String>,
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
    pub fn of(admin: Option<VoiceAdmin>) -> Result<VoiceApi, ApiError> {
        let VoiceAdmin { base, key } = admin.ok_or_else(|| {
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
    pub fn voice_state(&self) -> CantorVoice {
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
        let available = self.host().voice_admin().is_some();
        let problem = if !available {
            Some("IDN Voice runs with this server's Site Manager: it isn't running here (this server is a machine of another server's site, or the site isn't running)".to_string())
        } else if !doc.set_up {
            Some("An admin sets the talkback channel up first.".to_string())
        } else if lock(&self.voice_pushed).failed.is_some() {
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
            devices: (self.host().phones().unwrap_or_default().into_iter())
                .map(|p| {
                    let user = phone_user(&p.id);
                    let Given {
                        muted,
                        mixes,
                        packs,
                    } = doc.given(&p.id);
                    CantorVoiceDevice {
                        listening: listening(&who, &user),
                        talking: talking.contains(&user),
                        mixing: self.has_mix_page(&p.id),
                        id: p.id,
                        name: p.name,
                        user,
                        kind: p.kind,
                        state: p.state,
                        muted,
                        mixes,
                        packs,
                    }
                })
                .collect(),
        }
    }

    /// The site's phones; `Err` while this program hasn't heard of them.
    fn site_phones(&self) -> Result<Vec<SitePhone>, ApiError> {
        self.host().phones().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                "the site's phones aren't known yet: try again in a moment",
            )
        })
    }

    /// Pushes the paired phones' allow list to the talkback channel, while it is set up and
    /// the list isn't as last pushed. A failed push is tried again by [`Cantor::voice_follow`].
    pub fn voice_sync(&self) -> Result<(), ApiError> {
        let _turn = lock(&self.voice_sync);
        let doc = self.voice_doc();
        if !doc.set_up {
            return Ok(());
        }
        // Voice takes a channel whole (an update with its `id` needs every field): the
        // channel is sent again as set up, with the allow list now.
        let r = self.site_phones().and_then(|phones| {
            let allow = doc.allow(&phones);
            if lock(&self.voice_pushed).allow.as_ref() != Some(&allow) {
                VoiceApi::of(self.host().voice_admin())?.put_talkback(
                    &doc.channel(),
                    None,
                    doc.latency,
                    &allow,
                )?;
            }
            Ok(allow)
        });
        let mut pushed = lock(&self.voice_pushed);
        match r {
            Ok(allow) => {
                *pushed = Pushed {
                    allow: Some(allow),
                    failed: None,
                };
                Ok(())
            }
            Err(e) => {
                pushed.failed = Some(Instant::now());
                Err(e)
            }
        }
    }

    /// Follows the site's phones (at once when they change, and each [`TICK`]): what was given
    /// to one gone from the site is forgotten, the talkback channel gets the allow list if it
    /// has another, and the apps hear of a change.
    pub fn voice_follow(&self) {
        // (Not heard of: nothing is known to be gone.)
        let Some(phones) = self.host().phones() else {
            return;
        };
        let forgot = self.update_doc(|d| {
            let before = d.voice.phones.len();
            d.voice
                .phones
                .retain(|id, _| phones.iter().any(|p| p.id == *id));
            d.voice.phones.len() != before
        });
        if let Err(e) = forgot {
            tracing::warn!(
                "Cantor: a removed phone's mixes weren't forgotten: {}",
                e.message
            );
        }
        let news = lock(&self.voice_known).replace(phones.clone()) != Some(phones);
        if news {
            // (The apps read the phones again with the settings.)
            lock(&self.inner).config += 1;
        }
        let failed = lock(&self.voice_pushed).failed;
        if failed.is_none_or(|t| t.elapsed() >= RESYNC_EVERY) {
            match self.voice_sync() {
                Ok(()) if failed.is_some() => {
                    tracing::info!("Cantor: the talkback channel's allow list was pushed again");
                }
                Ok(()) => {}
                Err(e) if failed.is_none() => tracing::warn!(
                    "Cantor: the talkback channel's allow list wasn't updated (tried again shortly): {}",
                    e.message
                ),
                Err(e) => tracing::debug!(
                    "Cantor: the talkback channel's allow list still isn't updated: {}",
                    e.message
                ),
            }
        }
        self.publish();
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
    pub fn voice_setup(&self, b: &PutCantorVoiceSetup) -> Result<CantorVoice, ApiError> {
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
        let api = VoiceApi::of(self.host().voice_admin())?;
        {
            let _turn = lock(&self.voice_sync);
            let doc = self.voice_doc();
            let old = doc.channel();
            let name = new_name.clone().unwrap_or_else(|| old.clone());
            let latency = b.latency.unwrap_or(doc.latency);
            let allow = doc.allow(&self.site_phones()?);
            api.put_talkback(&name, Some(&old), latency, &allow)?;
            *lock(&self.voice_pushed) = Pushed {
                allow: Some(allow),
                failed: None,
            };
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
        Ok(self.voice_state())
    }

    /// The name of each in-ear mix of the desk, by id (none while it doesn't run).
    fn mix_names(&self) -> BTreeMap<String, String> {
        let desk = lock(&self.inner).desk.clone();
        desk.map(|d| {
            let s = d.console.settings();
            (s.iem_mixes.iter())
                .map(|m| (m.id.clone(), m.name.clone()))
                .collect()
        })
        .unwrap_or_default()
    }

    /// Waits until this program heard that phone `id` is paired ([`HEARS`] at most). Blocking.
    pub(super) fn hears_of(&self, id: &str) {
        let since = Instant::now();
        let heard = || {
            (self.host().phones().unwrap_or_default().iter())
                .any(|p| p.id == id && p.state == PhoneState::Active)
        };
        while !heard() && since.elapsed() < HEARS {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What the desk gives phone `id` now, for its session: the talkback channel, the mixes it
    /// may use with one token for them all, and where its in-ear receiver reaches the desk
    /// (`host`: the address the phone reached this server by). Nothing while the desk doesn't
    /// run. The site vouches for the phone. Blocking.
    pub fn voice_phone(&self, id: &str, host: &str) -> Result<PhoneDesk, ApiError> {
        if !self.running() {
            return Ok(PhoneDesk::default());
        }
        // One paired just now: in the talkback channel before it hears where that is.
        self.hears_of(id);
        self.voice_follow();

        let doc = self.voice_doc();
        let given = doc.given(id);
        let names = self.mix_names();
        let mixes: Vec<PhoneMix> = (given.mixes.iter())
            .filter_map(|m| {
                let name = names.get(m)?.clone();
                Some(PhoneMix {
                    mix: m.clone(),
                    name,
                })
            })
            .collect();
        // One token for every mix it may use (`iem:a,b,c`): the receiver switches between them
        // without reconnecting, and is refused any other.
        let token = if mixes.is_empty() {
            None
        } else {
            let scope = iem_scope(&mixes);
            Some(
                self.host()
                    .issue_token(&phone_user(id), "desk", &scope, TOKEN_LIFE)?,
            )
        };
        Ok(PhoneDesk {
            running: true,
            channel: doc.set_up.then(|| doc.channel()),
            muted: given.muted,
            mixes,
            iem_expires_ms: token.as_ref().map(|t| t.expires_ms),
            iem_token: token.map(|t| t.token),
            receiver: self.phone_receiver(host),
        })
    }

    /// The phones the desk gives a mix or hears now, for the site's list (`None`: the desk
    /// doesn't run).
    pub fn voice_phones(&self) -> Option<Vec<PhoneOnDesk>> {
        let desk = lock(&self.inner).desk.clone()?;
        let phones = self.host().phones().unwrap_or_default();
        if !phones.iter().any(|p| p.state == PhoneState::Active) {
            return Some(Vec::new());
        }
        let doc = self.voice_doc();
        let state = desk.console.state();
        let settings = desk.console.settings();
        let input = (doc.desk_channel).and_then(|n| channel_input(&settings, usize::from(n)));
        drop(desk);
        let talking = input.map(|i| talker_ids(&state, i)).unwrap_or_default();
        let who = mixes_who(&state);
        let names = self.mix_names();
        let on = |p: &SitePhone| {
            let user = phone_user(&p.id);
            let mixes: Vec<PhoneMix> = (doc.given(&p.id).mixes.into_iter())
                .filter_map(|mix| {
                    let name = names.get(&mix)?.clone();
                    Some(PhoneMix { mix, name })
                })
                .collect();
            let packs = self.packs_of(&settings, &p.id);
            let connected = listening(&who, &user).is_some()
                || talking.contains(&user)
                || self.has_mix_page(&p.id);
            (connected || !mixes.is_empty() || !packs.is_empty()).then(|| PhoneOnDesk {
                id: p.id.clone(),
                mixes,
                packs,
                connected,
            })
        };
        Some(phones.iter().filter_map(on).collect())
    }

    /// Where a phone's in-ear receiver reaches the desk: `None` while the phones' port isn't
    /// up, the desk doesn't run, or the desk has no site membership to check tokens with or
    /// the membership holds no site certificate for the HTTPS ports yet (until then the port
    /// shows its self-signed one, which a receiver pinning the site CA refuses).
    fn phone_receiver(&self, host: &str) -> Option<PhoneReceiver> {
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
        Some(PhoneReceiver {
            address: format!("{}:{port}", bare_host(host)),
            port,
            machine: member.fingerprint(),
            udp_port,
            multicast,
        })
    }

    /// `PATCH /cantor/voice/devices/{id}` (operators): what phone `id` of the site is given.
    pub fn voice_patch(
        &self,
        id: &str,
        p: &PatchCantorVoiceDevice,
    ) -> Result<CantorVoice, ApiError> {
        let phones = self.site_phones()?;
        let phone = phones.iter().find(|x| x.id == id).ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("the site has no phone \"{id}\""),
            )
        })?;
        if phone.kind == PhoneKind::Browser && p.mixes.as_ref().is_some_and(|m| !m.is_empty()) {
            return Err(ApiError::invalid(
                "mixes",
                format!(
                    "{} is a browser: it plays no sound (it sets in-ear packs)",
                    phone.name
                ),
            ));
        }
        let packs = match &p.packs {
            Some(list) => {
                let marked = lock(&self.inner).doc.packs.clone();
                if let Some(b) = list.iter().find(|b| !marked.contains(b)) {
                    return Err(ApiError::invalid(
                        "packs",
                        format!("aux {b} isn't marked as an in-ear pack"),
                    ));
                }
                Some(marked.into_iter().filter(|b| list.contains(b)).collect())
            }
            None => None,
        };
        let mixes = match &p.mixes {
            Some(list) => {
                let known = self.mix_names();
                let mut out: Vec<String> = Vec::new();
                for m in list {
                    // A token names its mixes `iem:a,b,c`: an id that would break the list.
                    if m.is_empty() || m.contains(',') || m.contains(char::is_whitespace) {
                        return Err(ApiError::invalid(
                            "mixes",
                            format!("\"{m}\" can't be named in a phone's token"),
                        ));
                    }
                    if !known.contains_key(m) {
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
        let before = self.voice_doc().given(id);
        self.update_doc(|d| {
            let mut given = d.voice.given(id);
            if let Some(m) = p.muted {
                given.muted = m;
            }
            if let Some(m) = &mixes {
                given.mixes = m.clone();
            }
            if let Some(b) = &packs {
                given.packs = Vec::clone(b);
            }
            let kept = if given == Given::default() {
                d.voice.phones.remove(id)
            } else {
                d.voice.phones.insert(id.to_string(), given.clone())
            };
            kept.unwrap_or_default() != given
        })?;
        // Mixes it may no longer use: its tokens end (it asks for the others again).
        if let Some(now) = &mixes
            && before.mixes.iter().any(|m| !now.contains(m))
            && let Err(e) = self.host().withdraw_tokens(&phone_user(id))
        {
            tracing::warn!(phone = %id, "Cantor: a phone's tokens weren't withdrawn: {e}");
        }
        if p.muted.is_some_and(|m| m != before.muted) {
            self.voice_sync()?;
        }
        self.publish();
        Ok(self.voice_state())
    }

    /// `PUT /cantor/voice/sends` (operators): the phones' channel to the aux buses, the main
    /// mix and the stream (`409` turning main or stream on without `confirm`).
    pub fn voice_sends(&self, b: &PutCantorVoiceSends) -> Result<CantorVoice, ApiError> {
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
        Ok(self.voice_state())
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
        let phones = self.host().phones().unwrap_or_default();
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
        let mut mixes: BTreeSet<String> = BTreeSet::new();
        let mut silent: Vec<String> = Vec::new();
        for id in &to.devices {
            match phones.iter().find(|p| &p.id == id) {
                Some(p) => match listening(&who, &phone_user(id)) {
                    Some(m) => {
                        mixes.insert(m);
                    }
                    None => silent.push(p.name.clone()),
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
fn iem_scope(mixes: &[PhoneMix]) -> String {
    let ids: Vec<&str> = mixes.iter().map(|m| m.mix.as_str()).collect();
    format!("iem:{}", ids.join(","))
}

/// Follows the site's phones while the server runs ([`Cantor::voice_follow`]): at once when
/// `news` says they changed, and every [`TICK`].
pub fn start(
    cantor: &Arc<Cantor>,
    mut news: tokio::sync::watch::Receiver<u64>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let weak = Arc::downgrade(cantor);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                Ok(()) = news.changed() => {}
                _ = stop.wait_for(|s| *s) => return,
            }
            let Some(c) = weak.upgrade() else { return };
            let _ = tokio::task::spawn_blocking(move || c.voice_follow()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allow_list_has_one_entry_per_paired_phone_its_talk_off_while_muted() {
        let phone = |id: &str, state| SitePhone {
            id: id.into(),
            name: id.into(),
            kind: PhoneKind::Phone,
            state,
        };
        let phones = [
            phone("aaa", PhoneState::Active),
            phone("bbb", PhoneState::Active),
            phone("ccc", PhoneState::Pending),
            phone("ddd", PhoneState::Archived),
        ];
        let muted = Given {
            muted: true,
            ..Given::default()
        };
        let doc = VoiceDoc {
            phones: [("bbb".to_string(), muted.clone()), ("ddd".into(), muted)].into(),
            ..VoiceDoc::default()
        };
        assert_eq!(
            doc.allow(&phones),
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
        assert!(checked_channel("Talk (band)").is_err());
    }

    #[test]
    fn one_token_names_every_mix_a_phone_may_use() {
        let mix = |id: &str| PhoneMix {
            mix: id.into(),
            name: id.to_uppercase(),
        };
        assert_eq!(iem_scope(&[mix("drums")]), "iem:drums");
        assert_eq!(
            iem_scope(&[mix("drums"), mix("keys"), mix("lead-vocal")]),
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
}

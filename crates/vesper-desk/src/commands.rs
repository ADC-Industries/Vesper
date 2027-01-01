//! The desk commands Vesper Cantor takes (`PATCH /api/v1/cantor`): an allow-list over the
//! engine's typed commands (`idn_mixer::Command`), and the role each needs.
//!
//! - **Operators** mix: channels and buses (faders, mutes, pans, solos, processing, sends,
//!   inserts and their plugins), DCAs, mute groups, talkback, clearing solos, snapshot
//!   recalls, copying, resetting and presets of a channel, the preamps, the loudness reset,
//!   asking a device to identify itself, PFL/AFL (`desk` with `solo_afl` alone) and the
//!   musicians' IEM mixes' levels (`iem_mix`); and (Cantor Live) recording and the virtual
//!   soundcheck: `record_start` / `record_stop`, `soundcheck` (refused while recording:
//!   [`super::Cantor`]), its transport, `soundcheck_live` and `soundcheck_loop`, the desk as a
//!   recording started saved as a new snapshot (`snapshot_from_recording`, never over one the
//!   desk keeps) and a recording's waveform data made (`peaks_make`); and (Cantor Live 2) the
//!   auto-mix's switch (`desk` with `automix` alone; a channel's `automix`, `automix_weight`),
//!   a bus's feedback mode (`feedback` on a bus strip), `feedback_clear`, and a starter
//!   (`starter`: the app asks first; [`super::Cantor`] keeps the desk as it was as a snapshot before).
//! - **Admins** set up: routing (a channel's inputs and link, the output patch, routes, the
//!   receiver's latency, endpoints, switchers' outputs and feeds), the desk's settings (`desk`:
//!   the clock among them), recall safes, saving, deleting and ordering snapshots and their
//!   fades, the feedback detector's thresholds (`desk` `feedback`), a plugin rescan, the
//!   talkback microphone's channel (`talkback` with `channel`) and adding or deleting IEM mixes.
//! - **Never** through `PATCH`: the markers (their own routes, [`super::markers`]), the
//!   desk's lock, user buttons, offline desks, exports and mix moves (not in Cantor Live yet),
//!   moving recordings between
//!   places, the channel count and restart (Vesper owns the engine's shape and life), the round-trip test,
//!   the track player, audio follows video (`desk` `afv`, a channel's `follows`) and channels
//!   for the ears only (`iem_only`; [`check_offered`]), the IEM mixes (Vesper Cantor's
//!   monitoring lane) and plugin windows (the server is headless).
//!
//! Vesper's own commands: [`SNAPSHOT_FADE`] `{name, fade_s}` (admins), a snapshot's recall
//! fade kept by Vesper (`snapshot_save` takes an optional `fade_s` too); [`TALK`],
//! [`STARTERS_DISMISS`] and [`RECORDING_STOPPED_DISMISS`] (`{id}`) (operators);
//! [`AUTO_MARKERS`] (`{on}`, admins: Vesper's automatic markers in recordings);
//! [`OUTPUT_LIMITER`] (`{on, ceiling_db}`, admins: the limiter on every desk output);
//! and Config's setup (admins): [`WEDGES`], [`TALKBACK_CHANNEL`], [`LAYERS`] (the custom
//! fader layers) and [`RECALL_DEFAULTS`] (what a recall takes, and the fade, when it names
//! none).

use idn_mixer::Command;
use protocol::{
    ApiError, CANTOR_AUX_BUSES, CANTOR_CHANNELS, CANTOR_INPUTS, CANTOR_MAX_FADE_S,
    CANTOR_MAX_LAYER_NAME, CANTOR_MAX_LAYER_STRIPS, CANTOR_MAX_LAYERS, CANTOR_MAX_SNAPSHOT_NAME,
    CANTOR_MAX_SNAPSHOTS, CANTOR_VESPER_CHANNEL, CantorLayer, CantorLayerStrip, CantorRecallScope,
    OUTPUT_LIMITER_MIN_DB, OutputLimiter, SiteRole,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// Vesper's own command: a snapshot's recall fade (`{name, fade_s}`; `fade_s` null: the
/// default again).
pub const SNAPSHOT_FADE: &str = "snapshot_fade";

/// Vesper's own command: the starters offered for a new desk put aside (`{}`): the desk is set
/// up by hand.
pub const STARTERS_DISMISS: &str = "starters_dismiss";

/// Vesper's own command: the warning of a recording that stopped by itself (or didn't start)
/// put aside (`{id}`: the one read; another one since stays).
pub const RECORDING_STOPPED_DISMISS: &str = "recording_stopped_dismiss";

/// [`RECORDING_STOPPED_DISMISS`]'s body: `id`.
pub fn stopped_id(body: &Value) -> Result<i64, ApiError> {
    body.get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| ApiError::invalid("id", "id: the warning's number"))
}

/// Vesper's own command: the automatic markers on or off (`{on}`).
pub const AUTO_MARKERS: &str = "auto_markers";

/// [`AUTO_MARKERS`]'s body: `on`.
pub fn auto_markers(body: &Value) -> Result<bool, ApiError> {
    body.get("on")
        .and_then(Value::as_bool)
        .ok_or_else(|| ApiError::invalid("on", "on: true or false"))
}

/// Vesper's own command: talkback on or off and where it goes ([`Talk`]).
pub const TALK: &str = "talk";

/// Vesper's own command: the aux buses that are wedges (`{aux: [1, 3]}`).
pub const WEDGES: &str = "wedges";

/// Vesper's own command (operators): the aux buses that feed in-ear packs (`{aux: [3, 5]}`,
/// the whole list; [`crate::packs`]).
pub const PACKS: &str = "packs";

/// Vesper's own command: the talkback microphone's channel (`{n}`, 0: none).
pub const TALKBACK_CHANNEL: &str = "talkback_channel";

/// Vesper's own command: Config's custom fader layers (`{layers: [{name, strips}]}`, the whole
/// list).
pub const LAYERS: &str = "layers";

/// Vesper's own command: what a snapshot recall takes when it names nothing, and its fade when
/// none is kept for the snapshot (`{scope?: {channels, buses, outputs}, fade_s?}`; what is
/// given changes, `fade_s` null: the default again).
pub const RECALL_DEFAULTS: &str = "recall_defaults";

/// Vesper's own command: the limiter on every desk output (`{on?, ceiling_db?}`; what is given
/// changes).
pub const OUTPUT_LIMITER: &str = "output_limiter";

/// [`OUTPUT_LIMITER`]'s body on top of the limiter as it is (`now`), checked.
pub fn output_limiter(body: &Value, now: OutputLimiter) -> Result<OutputLimiter, ApiError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Patch {
        on: Option<bool>,
        ceiling_db: Option<f32>,
    }
    let p: Patch = serde_json::from_value(body.clone())
        .map_err(|e| invalid(OUTPUT_LIMITER, &e.to_string()))?;
    if p.on.is_none() && p.ceiling_db.is_none() {
        return Err(invalid(OUTPUT_LIMITER, "give on and/or ceiling_db"));
    }
    OutputLimiter {
        on: p.on.unwrap_or(now.on),
        ceiling_db: p.ceiling_db.unwrap_or(now.ceiling_db),
    }
    .checked()
    .ok_or_else(|| {
        ApiError::invalid(
            "ceiling_db",
            format!("the limiter's ceiling is {OUTPUT_LIMITER_MIN_DB} to 0 dBFS"),
        )
    })
}

/// The desk's DCAs (IDN's count).
const DCAS: u16 = 16;

/// The desk's outputs (the engine's: 1 to 64).
const DESK_OUTPUTS: usize = 64;

/// [`LAYERS`]'s body: the layers, checked (names trimmed; strips a channel from 1 to
/// [`CANTOR_CHANNELS`] or `"dca:N"` from 1 to 16, each once a layer).
pub fn layers(body: &Value) -> Result<Vec<CantorLayer>, ApiError> {
    let list = body
        .get("layers")
        .cloned()
        .ok_or_else(|| ApiError::invalid("layers", "the custom layers: a list"))?;
    let mut list: Vec<CantorLayer> =
        serde_json::from_value(list).map_err(|e| invalid(LAYERS, &e.to_string()))?;
    if list.len() > CANTOR_MAX_LAYERS {
        return Err(ApiError::invalid(
            "layers",
            format!("at most {CANTOR_MAX_LAYERS} custom layers"),
        ));
    }
    for l in &mut list {
        l.name = l.name.trim().to_string();
        let len = l.name.chars().count();
        if len == 0 || len > CANTOR_MAX_LAYER_NAME {
            return Err(ApiError::invalid(
                "layers",
                format!("a layer's name is 1 to {CANTOR_MAX_LAYER_NAME} characters"),
            ));
        }
        if l.strips.is_empty() || l.strips.len() > CANTOR_MAX_LAYER_STRIPS {
            return Err(ApiError::invalid(
                "layers",
                format!(
                    "layer \"{}\": 1 to {CANTOR_MAX_LAYER_STRIPS} strips",
                    l.name
                ),
            ));
        }
        let mut seen = Vec::with_capacity(l.strips.len());
        for st in &mut l.strips {
            let checked = match &*st {
                CantorLayerStrip::Channel(n) if (1..=CANTOR_CHANNELS as u16).contains(n) => {
                    CantorLayerStrip::Channel(*n)
                }
                CantorLayerStrip::Dca(d) => match d
                    .trim()
                    .strip_prefix("dca:")
                    .and_then(|n| n.trim().parse::<u16>().ok())
                {
                    Some(n) if (1..=DCAS).contains(&n) => CantorLayerStrip::Dca(format!("dca:{n}")),
                    _ => return Err(bad_strip(&l.name)),
                },
                _ => return Err(bad_strip(&l.name)),
            };
            *st = checked;
            if seen.contains(st) {
                return Err(ApiError::invalid(
                    "layers",
                    format!("layer \"{}\" has a strip twice", l.name),
                ));
            }
            seen.push(st.clone());
        }
    }
    Ok(list)
}

fn bad_strip(layer: &str) -> ApiError {
    ApiError::invalid(
        "layers",
        format!(
            "layer \"{layer}\": a strip is a channel 1 to {CANTOR_CHANNELS} or \"dca:N\" (1 to {DCAS})"
        ),
    )
}

/// [`RECALL_DEFAULTS`]'s body, checked: `(scope, fade)`, each `None` when not given; the fade
/// `Some(None)`: back to the default.
#[allow(clippy::type_complexity)]
pub fn recall_defaults(
    body: &Value,
) -> Result<(Option<CantorRecallScope>, Option<Option<f32>>), ApiError> {
    let m = body
        .as_object()
        .ok_or_else(|| invalid(RECALL_DEFAULTS, "an object with scope and/or fade_s"))?;
    if let Some(k) = m
        .keys()
        .find(|k| !["scope", "fade_s"].contains(&k.as_str()))
    {
        return Err(invalid(RECALL_DEFAULTS, &format!("unknown field `{k}`")));
    }
    let scope = match m.get("scope") {
        None => None,
        Some(v) => Some(
            serde_json::from_value::<CantorRecallScope>(v.clone())
                .map_err(|e| invalid(RECALL_DEFAULTS, &e.to_string()))?,
        ),
    };
    let fade = if m.contains_key("fade_s") {
        Some(fade_of(body)?)
    } else {
        None
    };
    if scope.is_none() && fade.is_none() {
        return Err(invalid(RECALL_DEFAULTS, "give scope and/or fade_s"));
    }
    Ok((scope, fade))
}

/// The engine's recall `scope` for Config's choice.
pub fn scope_body(scope: &CantorRecallScope) -> Value {
    json!({"channels": scope.channels, "buses": scope.buses, "outputs": scope.outputs})
}

/// The `desk` keys an operator may set (PFL/AFL, the auto-mix's switch).
const OPERATOR_DESK_KEYS: &[&str] = &["solo_afl", "automix"];

/// The engine's settings Vesper doesn't offer are refused: audio follows video (`desk`'s `afv`, a
/// channel's `follows`) and a channel for the ears only (`iem_only`); and those Vesper sets itself
/// ([`super::live::keep_ours`]): the outputs' `last_stage` ([`OUTPUT_LIMITER`] is its switch) and
/// `record_buffer_s`.
fn check_offered(cmd: &str, body: &Value) -> Result<(), ApiError> {
    if cmd == "desk" && body.get("last_stage").is_some() {
        return Err(invalid(
            cmd,
            &format!("`last_stage` is set with the command `{OUTPUT_LIMITER}`"),
        ));
    }
    let keys: &[&str] = match cmd {
        "desk" => &["afv", "record_buffer_s"],
        "channel" | "channels" => &["follows", "iem_only"],
        _ => return Ok(()),
    };
    match keys.iter().find(|k| body.get(**k).is_some()) {
        Some(k) => Err(invalid(
            cmd,
            &format!("`{k}` isn't offered in Cantor | Live"),
        )),
        None => Ok(()),
    }
}

/// The `talkback` keys that are setup (admins).
const ADMIN_TALKBACK_KEYS: &[&str] = &["channel"];

/// [`TALK`]'s body: what is given changes, the rest stays.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Talk {
    /// Talking.
    pub on: Option<bool>,
    /// Into the wedges (the aux buses [`WEDGES`] names; the other aux buses not).
    pub wedges: Option<bool>,
    /// Into every in-ear mix (the desk's talkback to the phones: [`super::Cantor::talk_reach`]).
    pub in_ears: Option<bool>,
    /// Into the in-ear mixes these phones (their ids) listen to now (the whole list; empty:
    /// none).
    pub devices: Option<Vec<String>>,
    /// The talk's level on the phones it reaches, dB (−40 to +10; the engine's `iem_db`):
    /// over the musician's own mix, whatever they set.
    pub iem_db: Option<f32>,
    /// The rest of a reached phone's mix turned down this much while the talk is heard, dB
    /// (−40 to 0; the engine's `iem_dim_db`).
    pub iem_dim_db: Option<f32>,
    /// Into the room (the main bus).
    pub room: Option<bool>,
    /// The PA turned down this much while talking, dB (−40 to 0; 0: not). Only while
    /// talking into the room: talk with `room` false always sets 0 (the engine keeps its
    /// dim, so the room's would else carry into a later talk to the stage alone).
    pub dim_db: Option<f32>,
}

impl Talk {
    /// The engine's `talkback` patch for this, with `wedges` the aux buses (from 1) that
    /// are wedges.
    pub fn engine_patch(&self, wedges: &[u16]) -> Value {
        let mut p = serde_json::Map::new();
        if let Some(on) = self.on {
            p.insert("on".into(), json!(on));
        }
        if let Some(w) = self.wedges {
            let aux: Vec<bool> = (1..=CANTOR_AUX_BUSES as u16)
                .map(|a| w && wedges.contains(&a))
                .collect();
            p.insert("aux".into(), json!(aux));
        }
        if let Some(room) = self.room {
            p.insert("main".into(), json!(room));
        }
        // Which in-ear mixes it reaches (`to_iem`, `iem_mixes`): [`super::Cantor::talk_reach`].
        if let Some(d) = self.iem_db {
            p.insert("iem_db".into(), json!(d));
        }
        if let Some(d) = self.iem_dim_db {
            p.insert("iem_dim_db".into(), json!(d));
        }
        let dim = match self.room {
            Some(false) => Some(0.0),
            _ => self.dim_db,
        };
        if let Some(d) = dim {
            p.insert("dim_main".into(), json!(d));
        }
        Value::Object(p)
    }
}

/// [`TALK`]'s body, checked.
pub fn talk(body: &Value) -> Result<Talk, ApiError> {
    let t: Talk = serde_json::from_value(if body.is_null() {
        json!({})
    } else {
        body.clone()
    })
    .map_err(|e| invalid(TALK, &e.to_string()))?;
    if let Some(d) = t.dim_db
        && !(d.is_finite() && (-40.0..=0.0).contains(&d))
    {
        return Err(ApiError::invalid("dim_db", "the PA dim is −40 to 0 dB"));
    }
    if let Some(d) = t.iem_db
        && !(d.is_finite() && (-40.0..=10.0).contains(&d))
    {
        return Err(ApiError::invalid(
            "iem_db",
            "the talk's level on the phones is −40 to +10 dB",
        ));
    }
    if let Some(d) = t.iem_dim_db
        && !(d.is_finite() && (-40.0..=0.0).contains(&d))
    {
        return Err(ApiError::invalid(
            "iem_dim_db",
            "the phones' mix dim is −40 to 0 dB",
        ));
    }
    if t.devices
        .as_ref()
        .is_some_and(|d| d.len() > protocol::PHONES_MAX)
    {
        return Err(ApiError::invalid(
            "devices",
            format!("at most {} phones", protocol::PHONES_MAX),
        ));
    }
    Ok(t)
}

/// [`WEDGES`]'s body: the aux buses, sorted, each once.
pub fn wedges(body: &Value) -> Result<Vec<u16>, ApiError> {
    aux_buses(body, "the wedges")
}

/// [`PACKS`]'s body: the aux buses, sorted, each once.
pub fn packs(body: &Value) -> Result<Vec<u16>, ApiError> {
    aux_buses(body, "the in-ear packs")
}

/// A body's `aux`, sorted, each once; `what` they are, for a refusal.
fn aux_buses(body: &Value, what: &str) -> Result<Vec<u16>, ApiError> {
    let bad = || ApiError::invalid("aux", format!("{what}: aux buses 1 to {CANTOR_AUX_BUSES}"));
    let list = body.get("aux").and_then(Value::as_array).ok_or_else(bad)?;
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let a = v
            .as_u64()
            .filter(|a| (1..=CANTOR_AUX_BUSES as u64).contains(a))
            .ok_or_else(bad)?;
        out.push(a as u16);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// [`TALKBACK_CHANNEL`]'s body: the channel (0: none), never one of the stereo pair "Vesper"
/// ([`CANTOR_VESPER_CHANNEL`] and the next: Vesper's program sound).
pub fn talkback_channel(body: &Value) -> Result<usize, ApiError> {
    let n = body
        .get("n")
        .and_then(Value::as_u64)
        .filter(|n| *n <= CANTOR_CHANNELS as u64)
        .map(|n| n as usize)
        .ok_or_else(|| {
            ApiError::invalid(
                "n",
                format!("the talkback channel: 1 to {CANTOR_CHANNELS}, 0 for none"),
            )
        })?;
    if n == CANTOR_VESPER_CHANNEL || n == CANTOR_VESPER_CHANNEL + 1 {
        return Err(ApiError::invalid(
            "n",
            format!(
                "channels {CANTOR_VESPER_CHANNEL} and {} play Vesper's sound: choose another channel for the talkback microphone",
                CANTOR_VESPER_CHANNEL + 1
            ),
        ));
    }
    Ok(n)
}

/// A command's lists of ids, checked before the engine sees them: at most as many as there
/// are, each once (`channels`' `n`, an endpoint's `outputs`, `snapshot_order`'s `names`,
/// `route`'s channels, the channels `record_start` records).
fn check_lists(cmd: &str, body: &Value) -> Result<(), ApiError> {
    let (key, max, what) = match cmd {
        "channels" => ("n", CANTOR_CHANNELS, "channels"),
        "record_start" => ("channels", CANTOR_CHANNELS, "channels"),
        "endpoint_add" | "endpoint" => ("outputs", DESK_OUTPUTS, "desk outputs"),
        "snapshot_order" => ("names", CANTOR_MAX_SNAPSHOTS, "snapshots"),
        "route" => ("changes", CANTOR_INPUTS, "channels"),
        _ => return Ok(()),
    };
    let Some(list) = body.get(key).and_then(Value::as_array) else {
        return Ok(());
    };
    if list.len() > max {
        return Err(invalid(cmd, &format!("{key}: at most {max} {what}")));
    }
    let mut seen: Vec<&Value> = Vec::with_capacity(list.len());
    for v in list {
        // A route names its receiver channel in `ch`.
        let id = if cmd == "route" { &v["ch"] } else { v };
        if seen.contains(&id) {
            return Err(invalid(cmd, &format!("{key}: {id} is given twice")));
        }
        seen.push(id);
    }
    Ok(())
}

/// A command's per-place lists, checked before the engine sees them: no more places than
/// there are (the engine ignores the rest without a word): an FX return's `aux_sends` (the
/// aux buses); a channel's `sends` (the aux buses), `fx_sends` (the FX buses), `dca` and
/// `mute_groups`; a matrix mix's `sources` (main, the auxes, the groups, the FX returns); the
/// EQ bands, the graphic EQ's gains and the talkback's `aux`.
fn check_places(cmd: &str, body: &Value) -> Result<(), ApiError> {
    use idn_mixer::desk::{AUX, DCA, EQ_BANDS, FX, MATRIX_SOURCES, MUTE_GROUPS};
    const EQ: (&str, usize, &str) = ("eq", EQ_BANDS, "EQ band");
    const GEQ: (&str, usize, &str) = ("geq/gains", idn_mixer::fx::GEQ_BANDS.len(), "band");
    let lists: &[(&str, usize, &str)] = match cmd {
        "fx" => &[("aux_sends", AUX, "aux bus"), EQ],
        "channel" | "channels" => &[
            ("sends", AUX, "aux bus"),
            ("fx_sends", FX, "FX bus"),
            ("dca", DCA, "DCA"),
            ("mute_groups", MUTE_GROUPS, "mute group"),
            EQ,
        ],
        "matrix" => &[("sources", MATRIX_SOURCES, "source"), EQ, GEQ],
        "bus" => &[EQ, GEQ],
        "group" => &[EQ],
        "talkback" => &[("aux", AUX, "aux bus")],
        _ => return Ok(()),
    };
    for (key, max, what) in lists {
        if let Some(list) = body.pointer(&format!("/{key}")).and_then(Value::as_array)
            && list.len() > *max
        {
            return Err(invalid(
                cmd,
                &format!("{key}: {max} places at most (one per {what})"),
            ));
        }
    }
    Ok(())
}

/// `loudness` on the main mix or the stream bus: refused (the desk always meters both).
fn check_loudness(cmd: &str, body: &Value) -> Result<(), ApiError> {
    if cmd == "bus"
        && body.get("loudness").is_some()
        && let Some(b @ ("main" | "stream")) = body.get("bus").and_then(Value::as_str)
    {
        let which = if b == "main" {
            "the main mix"
        } else {
            "the stream bus"
        };
        return Err(invalid(
            cmd,
            &format!("loudness: {which} is always metered (only the other buses have the switch)"),
        ));
    }
    Ok(())
}

/// A channel's keys that are routing or recall setup (admins).
const ADMIN_CHANNEL_KEYS: &[&str] = &["source", "input_b", "use_b", "failover", "link", "safe"];

/// A bus's keys that are recall setup (admins).
const ADMIN_BUS_KEYS: &[&str] = &["safe"];

/// The role command `cmd` with `body` needs, once it is checked to be one Vesper Cantor
/// takes (`400` with why not). `snapshot_save`'s `fade_s` is Vesper's and is left out of
/// the check ([`engine_body`]).
pub fn needed(cmd: &str, body: &Value) -> Result<SiteRole, ApiError> {
    match cmd {
        SNAPSHOT_FADE => {
            snapshot_fade(body)?;
            return Ok(SiteRole::Admin);
        }
        TALK => {
            talk(body)?;
            return Ok(SiteRole::Operator);
        }
        WEDGES => {
            wedges(body)?;
            return Ok(SiteRole::Admin);
        }
        PACKS => {
            packs(body)?;
            return Ok(SiteRole::Operator);
        }
        TALKBACK_CHANNEL => {
            talkback_channel(body)?;
            return Ok(SiteRole::Admin);
        }
        LAYERS => {
            layers(body)?;
            return Ok(SiteRole::Admin);
        }
        RECALL_DEFAULTS => {
            recall_defaults(body)?;
            return Ok(SiteRole::Admin);
        }
        OUTPUT_LIMITER => {
            output_limiter(body, OutputLimiter::default())?;
            return Ok(SiteRole::Admin);
        }
        STARTERS_DISMISS => return Ok(SiteRole::Operator),
        RECORDING_STOPPED_DISMISS => {
            stopped_id(body)?;
            return Ok(SiteRole::Operator);
        }
        AUTO_MARKERS => {
            auto_markers(body)?;
            return Ok(SiteRole::Admin);
        }
        _ => {}
    }
    check_offered(cmd, body)?;
    check_lists(cmd, body)?;
    check_places(cmd, body)?;
    check_loudness(cmd, body)?;
    let typed = idn_mixer::engine::typed::parse(cmd, &engine_body(cmd, body))
        .map_err(|e| invalid(cmd, &e))?;
    use Command as C;
    Ok(match typed {
        C::Channel { .. } | C::Channels { .. } if touches(body, ADMIN_CHANNEL_KEYS) => {
            SiteRole::Admin
        }
        C::Bus { .. } | C::Group { .. } | C::Matrix { .. } | C::Fx { .. }
            if touches(body, ADMIN_BUS_KEYS) =>
        {
            SiteRole::Admin
        }
        C::Talkback { .. } if touches(body, ADMIN_TALKBACK_KEYS) => SiteRole::Admin,
        C::Desk { .. } if only(body, OPERATOR_DESK_KEYS) => SiteRole::Operator,
        C::Channel { .. }
        | C::Channels { .. }
        | C::Bus { .. }
        | C::Group { .. }
        | C::Matrix { .. }
        | C::Fx { .. }
        | C::Dca { .. }
        | C::MuteGroup { .. }
        | C::Send { .. }
        | C::Talkback { .. }
        | C::ClearSolo { .. }
        | C::SnapshotRecall { .. }
        | C::CopyChannel { .. }
        | C::ChannelReset { .. }
        | C::PresetSave { .. }
        | C::PresetLoad { .. }
        | C::PresetDelete { .. }
        | C::Insert { .. }
        | C::PluginSet { .. }
        | C::LoudnessReset { .. }
        | C::Preamp { .. }
        | C::IdentifyInput { .. }
        | C::IdentifyReceiver { .. }
        | C::IemMix { .. }
        | C::RecordStart { .. }
        | C::RecordStop { .. }
        | C::Soundcheck { .. }
        | C::SoundcheckTransport(..)
        | C::SoundcheckLive { .. }
        | C::SoundcheckLoop { .. }
        | C::SnapshotFromRecording { .. }
        | C::PeaksMake { .. }
        | C::FeedbackClear { .. }
        | C::DenoiseLearn { .. }
        | C::Starter { .. } => SiteRole::Operator,
        C::Desk { .. }
        | C::Output { .. }
        | C::Route { .. }
        | C::ReceiverLatency { .. }
        | C::EndpointAdd { .. }
        | C::Endpoint { .. }
        | C::EndpointRemove { .. }
        | C::SnapshotSave { .. }
        | C::SnapshotDelete { .. }
        | C::SnapshotOrder { .. }
        | C::SwitcherFeed { .. }
        | C::SwitcherInputs { .. }
        | C::SwitcherInput { .. }
        | C::PluginsScan { .. }
        | C::IemMixAdd { .. }
        | C::IemMixDelete { .. } => SiteRole::Admin,
        _ => return Err(invalid(cmd, "not a command Vesper Cantor takes")),
    })
}

/// The body the engine is given: `snapshot_save` without Vesper's `fade_s`; an absent body
/// is `{}`.
pub fn engine_body(cmd: &str, body: &Value) -> Value {
    let mut b = if body.is_null() {
        Value::Object(Default::default())
    } else {
        body.clone()
    };
    if cmd == "snapshot_save"
        && let Value::Object(m) = &mut b
    {
        m.remove("fade_s");
    }
    b
}

/// A `fade_s` as given (`Ok(None)`: absent or null), within 0 to [`CANTOR_MAX_FADE_S`].
pub fn fade_of(body: &Value) -> Result<Option<f32>, ApiError> {
    match body.get("fade_s") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|f| f.is_finite() && (0.0..=f64::from(CANTOR_MAX_FADE_S)).contains(f))
            .map(|f| Some(f as f32))
            .ok_or_else(|| {
                ApiError::invalid(
                    "fade_s",
                    format!("a snapshot's fade is 0 to {CANTOR_MAX_FADE_S} seconds"),
                )
            }),
    }
}

/// A snapshot's name in a body (trimmed, not empty).
pub fn snapshot_name(body: &Value) -> Result<String, ApiError> {
    body.get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .ok_or_else(|| ApiError::invalid("name", "a snapshot's name"))
}

/// Whether `name` may be saved as a `what` (`"snapshot"` or `"preset"`) beside the names
/// `kept`: saving over a kept one always may; a new one is at most
/// [`CANTOR_MAX_SNAPSHOT_NAME`] characters and not past [`CANTOR_MAX_SNAPSHOTS`] (the
/// engine's limits, said here in words for the app).
pub fn check_new_name(what: &str, name: &str, kept: &[String]) -> Result<(), ApiError> {
    if kept.iter().any(|k| k == name) {
        return Ok(());
    }
    if name.chars().count() > CANTOR_MAX_SNAPSHOT_NAME {
        return Err(ApiError::invalid(
            "name",
            format!("a {what}'s name is at most {CANTOR_MAX_SNAPSHOT_NAME} characters"),
        ));
    }
    if kept.len() >= CANTOR_MAX_SNAPSHOTS {
        return Err(ApiError::invalid(
            "name",
            format!(
                "the desk keeps at most {CANTOR_MAX_SNAPSHOTS} {what}s: delete one, or save over one it keeps"
            ),
        ));
    }
    Ok(())
}

/// The names the desk keeps of `list` (`"snapshots"` or `"presets"`) in its state.
pub fn kept_names(state: &Value, list: &str) -> Vec<String> {
    state
        .get(list)
        .or_else(|| state.get("settings").and_then(|s| s.get(list)))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// [`SNAPSHOT_FADE`]'s body: the snapshot's name and its fade (`None`: the default).
pub fn snapshot_fade(body: &Value) -> Result<(String, Option<f32>), ApiError> {
    Ok((snapshot_name(body)?, fade_of(body)?))
}

/// Whether a body sets only keys among `keys` (and at least one).
fn only(body: &Value, keys: &[&str]) -> bool {
    body.as_object()
        .is_some_and(|m| !m.is_empty() && m.keys().all(|k| keys.contains(&k.as_str())))
}

/// Whether a merge patch (or a `channels` body) sets any of `keys`.
fn touches(body: &Value, keys: &[&str]) -> bool {
    body.as_object()
        .is_some_and(|m| keys.iter().any(|k| m.contains_key(*k)))
}

fn invalid(cmd: &str, why: &str) -> ApiError {
    ApiError::invalid("commands", format!("{cmd}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn new_names_within_the_engines_limits() {
        let kept: Vec<String> = vec!["Sunday".into()];
        assert!(check_new_name("snapshot", "Evening", &kept).is_ok());
        let long = "x".repeat(CANTOR_MAX_SNAPSHOT_NAME + 1);
        let e = check_new_name("snapshot", &long, &kept).unwrap_err();
        assert!(e.message.contains("at most 64 characters"), "{e:?}");
        assert!(
            check_new_name("preset", &"é".repeat(64), &kept).is_ok(),
            "characters"
        );
        let full: Vec<String> = (0..CANTOR_MAX_SNAPSHOTS).map(|i| format!("S{i}")).collect();
        let e = check_new_name("preset", "One more", &full).unwrap_err();
        assert!(e.message.contains("at most 256 presets"), "{e:?}");
        assert!(
            check_new_name("snapshot", "S7", &full).is_ok(),
            "saving over one kept"
        );
        let mut over = full.clone();
        over.push(long.clone());
        assert!(
            check_new_name("snapshot", &long, &over).is_ok(),
            "an old long name"
        );
        let st = json!({"snapshots": ["A", "B"], "settings": {"presets": ["P"]}});
        assert_eq!(kept_names(&st, "snapshots"), ["A", "B"]);
        assert_eq!(kept_names(&st, "presets"), ["P"]);
        assert!(kept_names(&json!({}), "presets").is_empty());
    }

    #[test]
    fn roles_follow_the_allow_list() {
        let op = |cmd: &str, body: Value| {
            assert_eq!(
                needed(cmd, &body).unwrap(),
                SiteRole::Operator,
                "{cmd} {body}"
            )
        };
        let admin = |cmd: &str, body: Value| {
            assert_eq!(needed(cmd, &body).unwrap(), SiteRole::Admin, "{cmd} {body}")
        };
        op("channel", json!({"n": 3, "fader": -6.0, "mute": true}));
        op("channel", json!({"n": 3, "eq": [null, {"gain": 3.0}]}));
        op("bus", json!({"bus": "main", "fader": 0.0}));
        // An FX return into the aux buses and loudness per bus (IDN Beta63): an operator's,
        // as the other FX and bus settings.
        op(
            "fx",
            json!({"fx": 1, "aux_sends": [null, {"on": true, "level": -6.0}]}),
        );
        op("bus", json!({"bus": 3, "loudness": true}));
        op("group", json!({"group": 2, "loudness": true}));
        op("matrix", json!({"matrix": 1, "loudness": false}));
        op("fx", json!({"fx": 4, "loudness": true}));
        op("loudness_reset", json!({}));
        op("denoise_learn", json!({"channel": 3, "step": "start"}));
        op("denoise_learn", json!({"bus": "stream", "step": "clear"}));
        op("dca", json!({"dca": 1, "fader": -6.0}));
        op("snapshot_recall", json!({"name": "Sunday"}));
        op("clear_solo", json!({}));
        op("clear_solo", Value::Null);
        admin("channel", json!({"n": 3, "source": 12}));
        admin("channel", json!({"n": 1, "link": true}));
        admin("bus", json!({"bus": 2, "safe": true}));
        admin("desk", json!({"net_wait": "auto"}));
        admin("desk", json!({"net_wait": "ceiling", "net_wait_ms": 20}));
        admin("output", json!({"out": 1, "source": "bus:1"}));
        admin("snapshot_save", json!({"name": "Sunday", "fade_s": 2.0}));
        admin("snapshot_delete", json!({"name": "Sunday"}));
        admin(SNAPSHOT_FADE, json!({"name": "Sunday", "fade_s": 1.5}));
        op("desk", json!({"solo_afl": true}));
        admin("desk", json!({"solo_afl": true, "net_wait": "auto"}));
        op("talkback", json!({"on": true}));
        admin("talkback", json!({"channel": 4}));
        op(
            TALK,
            json!({"on": true, "wedges": true, "room": false, "dim_db": -10}),
        );
        op(TALK, Value::Null);
        admin(WEDGES, json!({"aux": [3, 1, 3]}));
        admin(TALKBACK_CHANNEL, json!({"n": 30}));
        op("iem_mix", json!({"id": "drums", "master_db": -3}));
        admin("iem_mix_add", json!({"name": "Drums"}));
        assert!(needed(TALK, &json!({"dim_db": -50})).is_err());
        assert!(needed(TALK, &json!({"loud": true})).is_err());
        assert!(needed(WEDGES, &json!({"aux": [17]})).is_err());
        assert!(needed(WEDGES, &json!({})).is_err());
        let r = needed(PACKS, &json!({"aux": [5, 3]}));
        assert_eq!(r.unwrap(), SiteRole::Operator);
        assert!(needed(PACKS, &json!({"aux": [0]})).is_err());
        assert!(needed(TALKBACK_CHANNEL, &json!({"n": 33})).is_err());
        assert_eq!(wedges(&json!({"aux": [3, 1, 3]})).unwrap(), vec![1, 3]);
        // Cantor Live: recording and the virtual soundcheck are the operators'.
        op("record_start", json!({}));
        op(
            "record_start",
            json!({"channels": [1, 2, 5], "name": "Rehearsal"}),
        );
        op("record_stop", json!({}));
        op("soundcheck", json!({"name": "Rehearsal"}));
        op("soundcheck", json!({}));
        op("soundcheck_transport", json!({"action": "play"}));
        op(
            "soundcheck_transport",
            json!({"action": "locate", "seconds": 12.5}),
        );
        op("soundcheck_live", json!({"n": 3, "live": true}));
        op(
            "soundcheck_loop",
            json!({"from": 10.0, "to": 20.0, "speed": 0.5, "on": true}),
        );
        op(
            "snapshot_from_recording",
            json!({"recording": "Rehearsal", "name": "As rehearsed"}),
        );
        op("peaks_make", json!({"recording": "Rehearsal"}));
        // Cantor Live 2: the auto-mix, feedback and starters are the operators'; the
        // detector's thresholds the admins'. Audio follows video and channels for the ears only
        // aren't taken at all.
        op("desk", json!({"automix": true}));
        op(
            "channel",
            json!({"n": 3, "automix": true, "automix_weight": 3.0}),
        );
        op("bus", json!({"bus": 2, "feedback": "notch"}));
        op("bus", json!({"bus": "main", "feedback": "detect"}));
        op("feedback_clear", json!({}));
        op("feedback_clear", json!({"bus": 2}));
        op("starter", json!({"name": "Worship band"}));
        op(STARTERS_DISMISS, json!({}));
        op(RECORDING_STOPPED_DISMISS, json!({"id": 5}));
        admin(
            "desk",
            json!({"automix": true, "solo_afl": true, "net_wait": "auto"}),
        );
        admin("desk", json!({"feedback": {"notch_db": 6.0}}));
        for (cmd, body) in [
            ("desk", json!({"afv": {"on": true}})),
            ("desk", json!({"automix": true, "afv": {"off": -20.0}})),
            ("channel", json!({"n": 3, "follows": "Cam 1"})),
            ("channels", json!({"n": [3, 4], "follows": ""})),
            ("channel", json!({"n": 3, "iem_only": true})),
            ("desk", json!({"record_buffer_s": 4})),
        ] {
            let e = needed(cmd, &body).unwrap_err();
            assert!(e.message.contains("isn't offered"), "{e:?}");
        }
        // The output limiter: an admin's, by Vesper's own command alone.
        admin(OUTPUT_LIMITER, json!({"on": true}));
        admin(OUTPUT_LIMITER, json!({"ceiling_db": -3}));
        for body in [
            json!({}),
            Value::Null,
            json!({"on": 1}),
            json!({"ceiling_db": 1}),
            json!({"ceiling_db": -30}),
            json!({"on": true, "look_ahead_ms": 5}),
        ] {
            assert!(needed(OUTPUT_LIMITER, &body).is_err(), "{body}");
        }
        let e = needed("desk", &json!({"last_stage": {"on": true}})).unwrap_err();
        assert!(e.message.contains(OUTPUT_LIMITER), "{e:?}");
        let on = OutputLimiter {
            on: true,
            ceiling_db: -3.0,
        };
        assert_eq!(
            output_limiter(&json!({"ceiling_db": -6.0}), on).unwrap(),
            OutputLimiter {
                on: true,
                ceiling_db: -6.0
            }
        );
        assert_eq!(
            output_limiter(&json!({"on": false}), on).unwrap(),
            OutputLimiter {
                on: false,
                ceiling_db: -3.0
            }
        );
        for (cmd, body) in [
            ("lock", json!({"on": true})),
            ("restart", json!({})),
            ("channel_count", json!({"n": 16})),
            ("record_marker", json!({"name": "Here"})),
            ("recording_move", json!({"recording": "R", "to": "folder"})),
            ("marker_add", json!({"recording": "R", "at": 1.0})),
            ("render", json!({"what": "main", "format": "wav"})),
            ("plugin_window", json!({"channel": 1, "index": 0})),
            ("player_load", json!({"tracks": ["Song A"]})),
            ("player_play", json!({})),
            ("player_patch", json!({"role": "click", "channel": 2})),
            ("no_such_command", json!({})),
        ] {
            let e = needed(cmd, &body).unwrap_err();
            assert_eq!(e.code, protocol::ErrorCode::BadRequest, "{cmd}: {e:?}");
        }
        // Cantor Live 3: the automatic markers' switch is an admin's.
        admin(AUTO_MARKERS, json!({"on": false}));
        assert!(needed(AUTO_MARKERS, &json!({})).is_err());
        assert!(needed(SNAPSHOT_FADE, &json!({"name": "x", "fade_s": 11})).is_err());
        assert!(needed(SNAPSHOT_FADE, &json!({"name": " "})).is_err());
        assert_eq!(
            engine_body("snapshot_save", &json!({"name": "a", "fade_s": 1})),
            json!({"name": "a"})
        );
    }

    /// Bug run 4: per-place lists never longer than the desk's places (the engine dropped the
    /// rest without a word); `loudness` is refused on the always-metered main and stream buses,
    /// and taken on the headphones and the other buses.
    #[test]
    fn place_lists_are_bounded_and_main_and_stream_are_always_metered() {
        let places = |n: usize| -> Vec<Value> {
            (0..n).map(|_| json!({"on": true, "level": -6.0})).collect()
        };
        for (cmd, body, why) in [
            (
                "fx",
                json!({"fx": 1, "aux_sends": places(17)}),
                "aux_sends: 16 places",
            ),
            (
                "channel",
                json!({"n": 3, "sends": places(17)}),
                "sends: 16 places",
            ),
            (
                "channels",
                json!({"n": [3, 4], "fx_sends": places(9)}),
                "fx_sends: 8 places",
            ),
            (
                "matrix",
                json!({"matrix": 1, "sources": places(34)}),
                "sources: 33 places",
            ),
            (
                "channel",
                json!({"n": 3, "mute_groups": vec![Value::Null; 9]}),
                "mute_groups: 8 places",
            ),
            (
                "channel",
                json!({"n": 3, "dca": vec![Value::Null; 17]}),
                "dca: 16 places",
            ),
            (
                "group",
                json!({"group": 1, "eq": vec![Value::Null; 9]}),
                "eq: 8 places",
            ),
            (
                "bus",
                json!({"bus": 2, "geq": {"on": true, "gains": vec![0.0; 32]}}),
                "geq/gains: 31 places",
            ),
            (
                "talkback",
                json!({"aux": vec![Value::Null; 17]}),
                "aux: 16 places",
            ),
            (
                "bus",
                json!({"bus": "main", "loudness": false}),
                "the main mix is always metered",
            ),
            (
                "bus",
                json!({"bus": "stream", "loudness": true}),
                "the stream bus is always metered",
            ),
        ] {
            let e = needed(cmd, &body).unwrap_err();
            assert_eq!(e.code, protocol::ErrorCode::BadRequest, "{cmd}: {e:?}");
            assert!(e.message.contains(why), "{cmd}: {}", e.message);
        }
        for (cmd, body) in [
            ("fx", json!({"fx": 1, "aux_sends": places(16)})),
            (
                "channel",
                json!({"n": 3, "sends": places(16), "fx_sends": places(8)}),
            ),
            ("matrix", json!({"matrix": 1, "sources": places(33)})),
            ("bus", json!({"bus": "headphones", "loudness": true})),
            ("bus", json!({"bus": 3, "loudness": true})),
            ("bus", json!({"bus": "main", "fader": -3.0})),
        ] {
            assert_eq!(
                needed(cmd, &body).unwrap(),
                SiteRole::Operator,
                "{cmd} {body}"
            );
        }
    }

    /// Bug run 2: lists of ids are bounded and given once each (a `channels` with 100 000
    /// entries held the desk for 12 s); the talkback microphone never takes Vesper's pair.
    #[test]
    fn lists_of_ids_are_bounded_and_given_once() {
        let many: Vec<usize> = std::iter::repeat_n(1, 100_000).collect();
        for (cmd, body, why) in [
            ("channels", json!({"n": many, "fader": -3}), "at most 32"),
            (
                "channels",
                json!({"n": [1, 2, 1], "fader": -3}),
                "1 is given twice",
            ),
            (
                "channels",
                json!({"n": (1..=33).collect::<Vec<_>>(), "mute": true}),
                "at most 32",
            ),
            (
                "endpoint_add",
                json!({"name": "Lobby", "outputs": [3, 4, 3]}),
                "3 is given twice",
            ),
            (
                "endpoint_add",
                json!({"name": "Lobby", "outputs": (1..=65).collect::<Vec<_>>()}),
                "at most 64",
            ),
            (
                "endpoint",
                json!({"id": "e1", "outputs": [7, 7]}),
                "given twice",
            ),
            (
                "snapshot_order",
                json!({"names": ["A", "B", "A"]}),
                "\"A\" is given twice",
            ),
            (
                "route",
                json!({"receiver": "Cantor", "changes": [{"ch": 2, "tx": "STAGE (Box)", "tx_ch": 0}, {"ch": 2}]}),
                "2 is given twice",
            ),
        ] {
            let e = needed(cmd, &body).unwrap_err();
            assert_eq!(e.code, protocol::ErrorCode::BadRequest, "{cmd}: {e:?}");
            assert!(e.message.contains(why), "{cmd}: {}", e.message);
        }
        assert_eq!(
            needed("channels", &json!({"n": [1, 2, 3], "fader": -3})).unwrap(),
            SiteRole::Operator
        );
        assert_eq!(
            needed(
                "endpoint_add",
                &json!({"name": "Lobby", "outputs": [61, 62]})
            )
            .unwrap(),
            SiteRole::Admin
        );
        for n in [CANTOR_VESPER_CHANNEL, CANTOR_VESPER_CHANNEL + 1] {
            let e = needed(TALKBACK_CHANNEL, &json!({ "n": n })).unwrap_err();
            assert!(e.message.contains("Vesper's sound"), "{n}: {}", e.message);
        }
        assert_eq!(talkback_channel(&json!({"n": 0})).unwrap(), 0);
        assert_eq!(talkback_channel(&json!({"n": 30})).unwrap(), 30);
    }

    #[test]
    fn config_layers_and_recall_defaults_are_checked() {
        let l = layers(&json!({"layers": [
            {"name": "  Band ", "strips": [3, 4, "dca:2", " dca: 5"]},
            {"name": "Speech", "strips": [16]}
        ]}))
        .unwrap();
        assert_eq!(l[0].name, "Band");
        assert_eq!(
            l[0].strips,
            vec![
                CantorLayerStrip::Channel(3),
                CantorLayerStrip::Channel(4),
                CantorLayerStrip::Dca("dca:2".into()),
                CantorLayerStrip::Dca("dca:5".into()),
            ]
        );
        assert!(layers(&json!({"layers": []})).unwrap().is_empty(), "none");
        for bad in [
            json!({}),
            json!({"layers": [{"name": "", "strips": [1]}]}),
            json!({"layers": [{"name": "x".repeat(33), "strips": [1]}]}),
            json!({"layers": [{"name": "A", "strips": []}]}),
            json!({"layers": [{"name": "A", "strips": [33]}]}),
            json!({"layers": [{"name": "A", "strips": [0]}]}),
            json!({"layers": [{"name": "A", "strips": ["dca:17"]}]}),
            json!({"layers": [{"name": "A", "strips": ["aux:1"]}]}),
            json!({"layers": [{"name": "A", "strips": [2, 2]}]}),
            json!({"layers": (0..17).map(|i| json!({"name": format!("L{i}"), "strips": [1]})).collect::<Vec<_>>()}),
        ] {
            assert!(layers(&bad).is_err(), "{bad}");
            assert!(needed(LAYERS, &bad).is_err(), "{bad}");
        }
        assert_eq!(
            needed(LAYERS, &json!({"layers": [{"name": "A", "strips": [1]}]})).unwrap(),
            SiteRole::Admin
        );

        let (scope, fade) = recall_defaults(
            &json!({"scope": {"channels": true, "buses": false, "outputs": false}, "fade_s": 2.5}),
        )
        .unwrap();
        let scope = scope.unwrap();
        assert!(!scope.is_all());
        assert_eq!(fade, Some(Some(2.5)));
        assert_eq!(
            scope_body(&scope),
            json!({"channels": true, "buses": false, "outputs": false})
        );
        // The engine takes the scope Vesper puts on a recall.
        idn_mixer::engine::typed::parse(
            "snapshot_recall",
            &json!({"name": "Sunday", "scope": scope_body(&scope), "fade_s": 2.5}),
        )
        .unwrap();
        assert_eq!(
            recall_defaults(&json!({"fade_s": null})).unwrap(),
            (None, Some(None))
        );
        for bad in [
            json!({}),
            json!({"fade_s": 11}),
            json!({"scope": {"channels": true}}),
            json!({"scope": true}),
            json!({"loud": 1}),
        ] {
            assert!(recall_defaults(&bad).is_err(), "{bad}");
        }
        assert_eq!(
            needed(RECALL_DEFAULTS, &json!({"fade_s": 1})).unwrap(),
            SiteRole::Admin
        );
    }

    #[test]
    fn talk_goes_to_the_wedges_the_room_and_the_in_ears() {
        let t = talk(
            &json!({"on": true, "wedges": true, "room": false, "in_ears": true, "dim_db": -12, "iem_db": -3, "iem_dim_db": -15}),
        )
        .unwrap();
        let p = t.engine_patch(&[2, 5]);
        assert_eq!(p["on"], true);
        assert_eq!(p["main"], false);
        assert!(
            p.get("to_iem").is_none(),
            "the in-ears go by the phones' mixes"
        );
        assert_eq!(
            (&p["iem_db"], &p["iem_dim_db"]),
            (&json!(-3.0), &json!(-15.0))
        );
        assert!(talk(&json!({"iem_db": 11})).is_err());
        assert!(talk(&json!({"iem_dim_db": 1})).is_err());
        // Not into the room: no dim, whatever was asked (the engine keeps its dim).
        assert_eq!(p["dim_main"], 0.0);
        let aux = p["aux"].as_array().unwrap();
        assert_eq!(aux.len(), CANTOR_AUX_BUSES);
        let on: Vec<usize> = aux
            .iter()
            .enumerate()
            .filter(|(_, v)| **v == true)
            .map(|(i, _)| i + 1)
            .collect();
        assert_eq!(on, vec![2, 5]);
        // Into the room: the PA dimmed as asked.
        let room = talk(&json!({"on": true, "room": true, "dim_db": -12}))
            .unwrap()
            .engine_patch(&[2]);
        assert_eq!(
            (&room["main"], &room["dim_main"]),
            (&json!(true), &json!(-12.0))
        );
        idn_mixer::engine::typed::parse("talkback", &room).unwrap();
        // What Cantor adds for the in-ears, as the engine takes it (every mix, `"all"`, isn't
        // checked here: the typed parser refuses it while the JSON command takes it; queued).
        for reach in [
            json!({"to_iem": true, "iem_mixes": ["drums", "keys"]}),
            json!({"to_iem": false}),
        ] {
            let mut q = p.clone();
            q.as_object_mut()
                .unwrap()
                .extend(reach.as_object().unwrap().clone());
            idn_mixer::engine::typed::parse("talkback", &q).unwrap();
        }
        // Off: only `on` changes; wedges off: every aux off.
        assert_eq!(
            talk(&json!({"on": false})).unwrap().engine_patch(&[2]),
            json!({"on": false})
        );
        let off = talk(&json!({"wedges": false})).unwrap().engine_patch(&[2]);
        assert!(off["aux"].as_array().unwrap().iter().all(|v| *v == false));
        // Each patch is one the engine takes.
        idn_mixer::engine::typed::parse("talkback", &p).unwrap();
        // Bug run 1: not into the room, the PA isn't dimmed, whatever dim is given (a dim
        // set for the room no longer carries into a talk to the wedges alone).
        let stage = talk(&json!({"on": true, "wedges": true, "room": false}))
            .unwrap()
            .engine_patch(&[2]);
        assert_eq!(stage["dim_main"], 0.0, "{stage}");
        let stage = talk(&json!({"on": true, "room": false, "dim_db": -10}))
            .unwrap()
            .engine_patch(&[]);
        assert_eq!(stage["dim_main"], 0.0, "{stage}");
        let room = talk(&json!({"on": true, "room": true}))
            .unwrap()
            .engine_patch(&[]);
        assert!(room.get("dim_main").is_none(), "{room}");
    }
}

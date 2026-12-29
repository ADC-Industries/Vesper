//! Vesper Transept on Cantor's desk: the desk's buses taken in process for the stream
//! ([`Cantor::tap_buses`]), and the stream bus as Transept's stream mix strip shows and moves
//! it ([`Cantor::stream_view`], [`Cantor::stream_level`], [`Cantor::stream_meters`], from the
//! engine's typed meters).
//! Transept's sound uses them while the desk runs; `docs/CANTOR-PLAN.md`, "Transept
//! on Cantor", has the why.
//!
//! - **The sound** is the desk's own output, tapped (`Console::output().tap`, no network
//!   hop and no IDN Node needed): each bus asked for is found on two desk outputs by the
//!   output patch (`bus:J`: the engine's bus channels in processing order, from 0),
//!   or put on the two free outputs nearest the top when no output carries it, as the
//!   engine's own `switcher_feed` does (only unpatched outputs: never the two the headphone
//!   bus was given, [`super::monitor`]). The stream bus is the desk's dedicated stereo bus
//!   for the livestream (each channel's `stream` send, on at 0 dB after its fader on a new
//!   desk, so it starts as the main mix).
//! - **The strip** is the desk's channels on the desk (a stereo pair once, by its first
//!   channel), each with its send into the stream bus, and the stream bus's fader as the
//!   master. Moves are the engine's own commands (`channel {n, stream: {level, on}}`,
//!   `bus {bus: "stream", fader, mute}`), run as an operator's.

use super::{Cantor, Desk};
use crate::lock;
use idn_mixer::desk::{AUX, GROUPS, MATRIX, STREAM, group_out, matrix_out};
use idn_open_protocol::api::{Tap, TappedFrame};
use protocol::{
    ApiError, CantorCommand, ErrorCode, PatchTranseptSoundLevel, TRANSEPT_SOUND_MAX_DB,
    TRANSEPT_SOUND_MIN_DB, TranseptCantorChannel, TranseptCantorMix,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Weak;

/// The engine's "off" for a fader or a send, dB (its faders: "−144 and below is off").
pub const DESK_OFF_DB: f64 = -144.0;

// The desk's stream bus, as [`bus_pair`] names it.
pub use vesper_core::cantor::STREAM_BUS;

/// The output patch's labels (`bus:J`, left then right) of a desk bus: `stream`, `main`,
/// `aux:N` (1–16), `group:N` (1–8) or `matrix:N` (1–8). `None` for anything else.
pub fn bus_pair(bus: &str) -> Option<[String; 2]> {
    let first = match bus {
        STREAM_BUS => STREAM,
        "main" => 0,
        _ => {
            let (family, n) = bus.split_once(':')?;
            let n: usize = n.parse().ok().filter(|_| !n.starts_with('+'))?;
            match family {
                "aux" if (1..=AUX).contains(&n) => 2 + 2 * (n - 1),
                "group" if (1..=GROUPS).contains(&n) => group_out(n - 1),
                "matrix" if (1..=MATRIX).contains(&n) => matrix_out(n - 1),
                _ => return None,
            }
        }
    };
    Some([format!("bus:{first}"), format!("bus:{}", first + 1)])
}

/// The desk's settings in its state: the object holding `channels` (an array) and `stream`
/// (an object), at the top or one level down.
pub fn settings_of(state: &Value) -> Option<&Map<String, Value>> {
    let is = |v: &Value| {
        v.as_object()
            .filter(|m| m.get("channels").is_some_and(Value::is_array))
            .filter(|m| m.get("stream").is_some_and(Value::is_object))
            .is_some()
    };
    if is(state) {
        return state.as_object();
    }
    state.as_object()?.values().find(|v| is(v))?.as_object()
}

/// The outputs (from 1, left and right) carrying each of `labels` in the output patch
/// `outputs`: the first output with the left label and the first with the right one.
fn find_pair(outputs: &[Value], labels: &[String; 2]) -> Option<[usize; 2]> {
    let at = |l: &str| outputs.iter().position(|o| o.as_str() == Some(l));
    Some([at(&labels[0])? + 1, at(&labels[1])? + 1])
}

/// Two free outputs side by side (from 1), nearest the top, not in `taken`.
fn free_pair(outputs: &[Value], taken: &[usize]) -> Option<[usize; 2]> {
    let free =
        |i: usize| outputs[i].as_str().is_some_and(str::is_empty) && !taken.contains(&(i + 1));
    (0..outputs.len().saturating_sub(1))
        .rev()
        .filter(|i| i % 2 == 0)
        .find(|&i| free(i) && free(i + 1))
        .map(|i| [i + 1, i + 2])
}

/// The pairs a tap takes and the outputs it patches first ([`plan_taps`]).
type TapPlan = (Vec<[usize; 2]>, Vec<(usize, String)>);

/// Where each of `buses` is taken from in the output patch `outputs`: the pairs (from 1, in
/// the order asked) and the outputs to patch first (output, label) for the buses no output
/// carries (the free ones nearest the top).
fn plan_taps(outputs: &[Value], buses: &[String]) -> Result<TapPlan, ApiError> {
    let mut pairs: Vec<[usize; 2]> = Vec::new();
    let mut patch = Vec::new();
    for b in buses {
        let labels = bus_pair(b)
            .ok_or_else(|| ApiError::invalid("bus", format!("{b} isn't a bus of the desk")))?;
        let pair = match find_pair(outputs, &labels) {
            Some(p) => p,
            None => {
                let taken: Vec<usize> = pairs.iter().flatten().copied().collect();
                let p = free_pair(outputs, &taken).ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::Conflict,
                        format!("no two free desk outputs to carry {b}"),
                    )
                })?;
                for (o, l) in p.iter().zip(labels) {
                    patch.push((*o, l));
                }
                p
            }
        };
        pairs.push(pair);
    }
    Ok((pairs, patch))
}

/// The outputs of `patched` (output from 1, label) that still carry their label in `outputs`
/// (one moved by hand since is left alone).
fn still_patched(outputs: &[Value], patched: &[(usize, String)]) -> Vec<usize> {
    patched
        .iter()
        .filter(|(o, l)| {
            o.checked_sub(1)
                .and_then(|i| outputs.get(i))
                .and_then(Value::as_str)
                == Some(l.as_str())
        })
        .map(|(o, _)| *o)
        .collect()
}

/// The level a fader shows for a desk level: at or under the strip's floor, the floor.
fn shown_db(db: f64) -> f64 {
    if db.is_finite() && db > TRANSEPT_SOUND_MIN_DB {
        db.min(TRANSEPT_SOUND_MAX_DB)
    } else {
        TRANSEPT_SOUND_MIN_DB
    }
}

/// The desk level for a strip level: at or under the strip's floor, off.
fn desk_db(db: f64) -> f64 {
    if db <= TRANSEPT_SOUND_MIN_DB {
        DESK_OFF_DB
    } else {
        db.min(TRANSEPT_SOUND_MAX_DB)
    }
}

/// The strip's view of the desk from its settings (`vertical_bus`: what the vertical
/// version takes now).
pub fn view_of(settings: &Map<String, Value>, vertical_bus: &str) -> TranseptCantorMix {
    let mut channels = Vec::new();
    let all = settings
        .get("channels")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for (i, c) in all.iter().enumerate() {
        if c["shown"] == Value::Bool(false) {
            continue;
        }
        // A pair's second: the pair is shown once, by its first.
        if i % 2 == 1 && all[i - 1]["link"] == Value::Bool(true) {
            continue;
        }
        let n = i + 1;
        let name = c["name"].as_str().unwrap_or_default().trim();
        channels.push(TranseptCantorChannel {
            id: format!("desk:{n}"),
            n: n as u16,
            name: if name.is_empty() {
                format!("Ch {n}")
            } else {
                name.to_string()
            },
            level_db: shown_db(c["stream"]["level"].as_f64().unwrap_or(0.0)),
            muted: c["stream"]["on"] == Value::Bool(false),
        });
    }
    let bus = &settings["stream"];
    TranseptCantorMix {
        channels,
        master_db: shown_db(bus["fader"].as_f64().unwrap_or(0.0)),
        master_muted: bus["mute"] == Value::Bool(true),
        vertical_bus: vertical_bus.to_string(),
    }
}

/// The desk commands a strip move makes (`id`: `desk:N`, or `None` for the master).
pub fn level_commands(
    id: Option<&str>,
    patch: &PatchTranseptSoundLevel,
) -> Result<Vec<CantorCommand>, ApiError> {
    if patch.solo.is_some() {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the stream is mixed in Cantor: solo on the desk",
        ));
    }
    if let Some(v) = patch.level_db
        && !v.is_finite()
    {
        return Err(ApiError::invalid("levelDb", "levelDb must be a number"));
    }
    let mut send = Map::new();
    let cmd = match id {
        None => {
            send.insert("bus".into(), json!(STREAM_BUS));
            if let Some(v) = patch.level_db {
                send.insert("fader".into(), json!(desk_db(v)));
            }
            if let Some(m) = patch.muted {
                send.insert("mute".into(), json!(m));
            }
            CantorCommand {
                cmd: "bus".into(),
                body: Value::Object(send),
            }
        }
        Some(id) => {
            let n = id
                .strip_prefix("desk:")
                .and_then(|n| n.parse::<u16>().ok())
                .filter(|n| *n >= 1 && usize::from(*n) <= protocol::CANTOR_CHANNELS)
                .ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::NotFound,
                        format!("no source {id} in the stream mix: it is mixed in Cantor"),
                    )
                })?;
            if let Some(v) = patch.level_db {
                send.insert("level".into(), json!(desk_db(v)));
            }
            if let Some(m) = patch.muted {
                send.insert("on".into(), json!(!m));
            }
            CantorCommand {
                cmd: "channel".into(),
                body: json!({"n": n, "stream": Value::Object(send)}),
            }
        }
    };
    Ok(vec![cmd])
}

/// Desk buses on desk outputs, for one who takes the desk's sound ([`Cantor::take_buses`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenBuses {
    /// The buses, in the order asked.
    pub buses: Vec<String>,
    /// The outputs (from 1, left and right) each is on.
    pub outputs: Vec<[usize; 2]>,
    /// The outputs patched for it (free before) and the label each carries now.
    pub patched: Vec<(usize, String)>,
}

/// Puts `buses` on outputs of `desk` where none carries them yet.
fn take(desk: &Desk, buses: &[String]) -> Result<TakenBuses, ApiError> {
    let state = desk.console.state();
    let outputs = settings_of(&state)
        .and_then(|s| s.get("outputs"))
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| {
            ApiError::new(ErrorCode::Unavailable, "the desk's output patch isn't read")
        })?;
    let (pairs, patch) = plan_taps(&outputs, buses)?;
    let mut patched: Vec<(usize, String)> = Vec::new();
    for (o, l) in patch {
        if let Err(e) = desk.console.patch_output(o, &l) {
            // (What was patched so far goes again.)
            for (o, _) in &patched {
                let _ = desk.console.patch_output(*o, "");
            }
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!("patching {l}: {e}"),
            ));
        }
        patched.push((o, l));
    }
    if !patched.is_empty() {
        tracing::info!(outputs = ?patched, "Cantor: buses put on desk outputs for Transept");
    }
    Ok(TakenBuses {
        buses: buses.to_vec(),
        outputs: pairs,
        patched,
    })
}

/// Frees the outputs of `patched` that still carry what was put there (taking other buses
/// would otherwise use two more free outputs each time, until none are left).
fn free(desk: &Desk, patched: &[(usize, String)]) {
    if patched.is_empty() {
        return;
    }
    let state = desk.console.state();
    let Some(outputs) = settings_of(&state)
        .and_then(|s| s.get("outputs"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for o in still_patched(outputs, patched) {
        if let Err(e) = desk.console.patch_output(o, "") {
            tracing::warn!(
                output = o,
                "Cantor: freeing a desk output Transept used: {e}"
            );
        }
    }
}

/// A running tap of desk buses; drop it to stop.
pub struct BusTap {
    desk: Weak<Desk>,
    /// The outputs (from 1, left and right) each bus is taken from, in the order asked.
    pub outputs: Vec<[usize; 2]>,
    /// The buses, in the order asked.
    pub buses: Vec<String>,
    /// The outputs this tap patched (free before) and the label each carries now.
    patched: Vec<(usize, String)>,
    _tap: Tap,
}

impl BusTap {
    /// Stops the tap and frees the outputs patched for it.
    pub fn release(self) {
        let BusTap {
            desk,
            patched,
            _tap,
            ..
        } = self;
        drop(_tap);
        if let Some(desk) = desk
            .upgrade()
            .filter(|d| !d.stop.load(std::sync::atomic::Ordering::Relaxed))
        {
            free(&desk, &patched);
        }
    }

    /// The desk it taps still runs.
    pub fn alive(&self) -> bool {
        self.desk
            .upgrade()
            .is_some_and(|d| !d.stop.load(std::sync::atomic::Ordering::Relaxed))
    }
}

/// Each channel's level after its fader (`desk:N` from 1 → peak and RMS, dBFS) in the
/// engine's typed meters.
fn channel_meters(view: &idn_mixer::MetersView) -> Vec<(String, f64, f64)> {
    view.channels
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                format!("desk:{}", i + 1),
                f64::from(c.output.peak),
                f64::from(c.output.rms),
            )
        })
        .collect()
}

impl Cantor {
    /// The strip's view of the desk's stream bus (`None`: the desk doesn't run, or its state
    /// isn't readable).
    pub fn stream_view(&self, vertical_bus: &str) -> Option<TranseptCantorMix> {
        let desk = lock(&self.inner).desk.clone()?;
        let state = desk.console.state();
        drop(desk);
        Some(view_of(settings_of(&state)?, vertical_bus))
    }

    /// The desk's version (0 while it doesn't run).
    pub fn desk_version(&self) -> u64 {
        lock(&self.inner)
            .desk
            .as_ref()
            .map_or(0, |d| d.console.version())
    }

    /// A strip move on the desk (`id`: `desk:N`, `None` for the stream bus's fader). The
    /// caller checked the operator role. `409` while the desk doesn't run or for a solo.
    pub fn stream_level(
        &self,
        id: Option<&str>,
        patch: &PatchTranseptSoundLevel,
    ) -> Result<(), ApiError> {
        let cmds = level_commands(id, patch)?;
        if let Some(c) = cmds.first() {
            super::commands::needed(&c.cmd, &c.body)?;
        }
        self.run(&cmds).map(|_| ())
    }

    /// Each desk channel's meters after its fader (`desk:N` → peak and RMS, dBFS), from the
    /// engine's typed meters (`Console::meters_view()`, each channel's `output`); empty while
    /// the desk doesn't run.
    pub fn stream_meters(&self) -> Vec<(String, f64, f64)> {
        let Some(desk) = lock(&self.inner).desk.clone() else {
            return Vec::new();
        };
        let view = desk.console.meters_view();
        drop(desk);
        channel_meters(&view)
    }

    /// The outputs (from 1) carrying each of `buses` now (`None`: the desk doesn't run, a
    /// bus isn't a desk bus, or one isn't on any output).
    pub fn bus_outputs(&self, buses: &[String]) -> Option<Vec<[usize; 2]>> {
        let desk = lock(&self.inner).desk.clone()?;
        let state = desk.console.state();
        drop(desk);
        let outputs = settings_of(&state)?.get("outputs")?.as_array()?.clone();
        buses
            .iter()
            .map(|b| find_pair(&outputs, &bus_pair(b)?))
            .collect()
    }

    /// Puts `buses` on desk outputs for a taker in another process, which receives the desk's
    /// IDN source; its port is answered too (on this machine). [`Cantor::free_buses`] frees
    /// them. Refused as [`Cantor::tap_buses`].
    pub fn take_buses(&self, buses: &[String]) -> Result<(TakenBuses, u16), ApiError> {
        let desk = self.desk()?;
        Ok((take(&desk, buses)?, desk.console.output().port()))
    }

    /// Frees what [`Cantor::take_buses`] patched.
    pub fn free_buses(&self, taken: &TakenBuses) {
        if let Ok(desk) = self.desk() {
            free(&desk, &taken.patched);
        }
    }

    /// Taps desk `buses` (each as [`bus_pair`] names it): each found on two desk outputs, or
    /// put on two free ones from the top. `f` gets each block of the desk's output with each
    /// bus's left and right, in the order asked, and the block's rate (on the output's
    /// thread: it must return at once). `409` while the desk doesn't run; `400` for a bus
    /// that isn't one, or no free outputs.
    pub fn tap_buses(
        &self,
        buses: &[String],
        f: impl Fn(&[[&[f32]; 2]], u32) + Send + Sync + 'static,
    ) -> Result<BusTap, ApiError> {
        let desk = self.desk()?;
        let TakenBuses {
            buses,
            outputs,
            patched,
        } = take(&desk, buses)?;
        let idx = outputs.clone();
        let tap = desk.console.output().tap(move |fr: &TappedFrame| {
            let silent: &[f32] = &[];
            let ch = |o: usize| fr.audio.get(o - 1).map_or(silent, |c| &c[..]);
            let got: Vec<[&[f32]; 2]> = idx.iter().map(|[l, r]| [ch(*l), ch(*r)]).collect();
            f(&got, fr.sample_rate);
        });
        Ok(BusTap {
            desk: std::sync::Arc::downgrade(&desk),
            outputs,
            buses,
            patched,
            _tap: tap,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strips_meters_are_each_channels_output() {
        use idn_mixer::engine::typed::views::{ChannelMeters, Level};
        let view = idn_mixer::MetersView {
            channels: vec![
                ChannelMeters {
                    input: Level {
                        peak: -3.0,
                        rms: -9.0,
                    },
                    output: Level {
                        peak: -12.5,
                        rms: -18.0,
                    },
                    ..Default::default()
                },
                ChannelMeters::default(),
            ],
            ..Default::default()
        };
        assert_eq!(
            channel_meters(&view),
            [
                ("desk:1".to_string(), -12.5, -18.0),
                ("desk:2".to_string(), 0.0, 0.0)
            ]
        );
    }

    #[test]
    fn buses_on_the_output_patch() {
        // The engine numbers `bus:J` in processing order from 0: main, the 16 auxes, the
        // headphones, the 8 groups, the 8 matrix mixes, the 8 FX returns, the stream bus.
        assert_eq!(
            bus_pair("stream").unwrap(),
            ["bus:84".to_string(), "bus:85".into()]
        );
        assert_eq!(
            bus_pair("main").unwrap(),
            ["bus:0".to_string(), "bus:1".into()]
        );
        assert_eq!(bus_pair("group:1").unwrap()[0], "bus:36");
        assert_eq!(bus_pair("matrix:1").unwrap()[0], "bus:52");
        assert!(bus_pair("matrix:8").is_some());
        assert!(bus_pair("aux:16").is_some());
        for bad in ["matrix:0", "matrix:9", "aux:17", "fx:1", "nope", "group:+1"] {
            assert!(bus_pair(bad).is_none(), "{bad}");
        }
    }

    /// A tap of a bus no output carries patches two free outputs; released, they are free
    /// again: the vertical version's bus changed over and over never runs out of outputs.
    #[test]
    fn released_taps_free_their_outputs() {
        let mut outs: Vec<Value> = ["bus:0", "bus:1", "bus:84", "bus:85", "", "", "", ""]
            .iter()
            .map(|s| json!(s))
            .collect();
        for round in 0..20 {
            let bus = format!("matrix:{}", round % 8 + 1);
            let (pairs, patch) = plan_taps(&outs, &[STREAM_BUS.to_string(), bus.clone()])
                .unwrap_or_else(|e| panic!("round {round}: {}", e.message));
            assert_eq!(pairs[0], [3, 4], "the stream bus is found");
            assert_eq!(patch.len(), 2);
            for (o, l) in &patch {
                outs[o - 1] = json!(l);
            }
            // Released: what it patched is free again.
            for o in still_patched(&outs, &patch) {
                outs[o - 1] = json!("");
            }
        }
        // An output moved by hand since is left alone.
        let (_, patch) = plan_taps(&outs, &["matrix:1".to_string()]).unwrap();
        for (o, l) in &patch {
            outs[o - 1] = json!(l);
        }
        outs[patch[0].0 - 1] = json!("bus:2");
        assert_eq!(still_patched(&outs, &patch), vec![patch[1].0]);
    }

    #[test]
    fn found_or_free_outputs() {
        let outs: Vec<Value> = ["bus:0", "bus:1", "", "", "bus:84", "bus:85", "", ""]
            .iter()
            .map(|s| json!(s))
            .collect();
        let stream = bus_pair("stream").unwrap();
        assert_eq!(find_pair(&outs, &stream), Some([5, 6]));
        assert_eq!(find_pair(&outs, &bus_pair("matrix:1").unwrap()), None);
        // From the top; outputs taken by another bus of the same tap are skipped.
        assert_eq!(free_pair(&outs, &[]), Some([7, 8]));
        assert_eq!(free_pair(&outs, &[7, 8]), Some([3, 4]));
        assert_eq!(free_pair(&outs, &[3, 7]), None);
    }

    /// The headphone bus (lane C3, patched on a new desk before Transept sees it) and the buses
    /// Transept takes never share desk outputs, whichever is patched first: both take only
    /// unpatched outputs.
    #[test]
    fn headphones_and_transept_take_different_outputs() {
        let (hl, hr) = crate::monitor::monitor_sources();
        // A new desk's patch: the first 52 outputs carry buses, the rest free.
        let mut outs: Vec<String> = (0..64)
            .map(|i| {
                if i < 52 {
                    format!("bus:{i}")
                } else {
                    String::new()
                }
            })
            .collect();
        // The headphone bus is in the first 52 on a new desk: found, not patched again.
        assert!(crate::monitor::monitor_pair(&outs).is_some());
        // A patch without it: C3 patches it first, then Transept takes the stream bus and a
        // matrix.
        for o in &mut outs {
            if *o == hl || *o == hr {
                o.clear();
            }
        }
        let (a, b) = crate::monitor::free_output_pair(&outs).unwrap();
        outs[a] = hl.clone();
        outs[b] = hr.clone();
        let vals = |o: &[String]| o.iter().map(|s| json!(s)).collect::<Vec<Value>>();
        let stream = free_pair(&vals(&outs), &[]).unwrap();
        let matrix = free_pair(&vals(&outs), &stream).unwrap();
        for p in [stream, matrix] {
            for o in p {
                assert!(
                    o - 1 != a && o - 1 != b,
                    "{o} is the headphones' ({a}, {b})"
                );
            }
        }
        // The other way round: Transept's buses first, then the headphone bus.
        let mut outs: Vec<String> = (0..64)
            .map(|i| {
                if i < 52 && i != 2 && i != 3 {
                    format!("bus:{i}")
                } else {
                    String::new()
                }
            })
            .collect();
        for o in &mut outs {
            if *o == hl || *o == hr {
                o.clear();
            }
        }
        let stream = free_pair(&vals(&outs), &[]).unwrap();
        let labels = bus_pair(STREAM_BUS).unwrap();
        outs[stream[0] - 1] = labels[0].clone();
        outs[stream[1] - 1] = labels[1].clone();
        let (a, b) = crate::monitor::free_output_pair(&outs).unwrap();
        assert!(![a + 1, b + 1].iter().any(|o| stream.contains(o)));
    }

    #[test]
    fn the_strip_from_the_desk() {
        let state = json!({"version": 3, "settings": {
            "channels": [
                {"name": "Pulpit", "shown": true, "stream": {"on": true, "level": -6.0}},
                {"name": "", "shown": false, "stream": {"on": true, "level": 0.0}},
                {"name": "Vesper", "shown": true, "link": true, "stream": {"on": false, "level": 0.0}},
                {"name": "Vesper", "shown": true, "stream": {"on": true, "level": 0.0}},
                {"name": "", "shown": true, "stream": {"on": true, "level": -144.0}},
            ],
            "stream": {"fader": -3.0, "mute": true},
            "outputs": [],
        }});
        let v = view_of(settings_of(&state).unwrap(), "stream");
        let names: Vec<&str> = v.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Pulpit", "Vesper", "Ch 5"]);
        assert_eq!(v.channels[0].id, "desk:1");
        assert_eq!(v.channels[0].level_db, -6.0);
        assert!(v.channels[1].muted);
        assert_eq!(v.channels[1].n, 3);
        assert_eq!(v.channels[2].level_db, TRANSEPT_SOUND_MIN_DB);
        assert_eq!((v.master_db, v.master_muted), (-3.0, true));
        assert_eq!(v.vertical_bus, "stream");
    }

    #[test]
    fn strip_moves_as_desk_commands() {
        let p =
            |level: Option<f64>, muted: Option<bool>, solo: Option<bool>| PatchTranseptSoundLevel {
                level_db: level,
                muted,
                solo,
            };
        let c = level_commands(Some("desk:3"), &p(Some(-6.0), Some(true), None)).unwrap();
        assert_eq!(c[0].cmd, "channel");
        assert_eq!(
            c[0].body,
            json!({"n": 3, "stream": {"level": -6.0, "on": false}})
        );
        let c = level_commands(None, &p(Some(-60.0), Some(false), None)).unwrap();
        assert_eq!(c[0].cmd, "bus");
        assert_eq!(
            c[0].body,
            json!({"bus": "stream", "fader": DESK_OFF_DB, "mute": false})
        );
        let e = level_commands(Some("desk:1"), &p(None, None, Some(true))).unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        let e = level_commands(Some("vesper"), &p(Some(0.0), None, None)).unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
        let e = level_commands(Some("desk:99"), &p(Some(0.0), None, None)).unwrap_err();
        assert_eq!(e.code, ErrorCode::NotFound);
    }
}

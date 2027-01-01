//! Cantor Live's desk helpers (lane CANTOR-LIVE-2): the auto-mix is the engine's own (`desk
//! {"automix"}`, a channel's `automix` and `automix_weight`) and needs nothing here; the rest:
//!
//! - **What Vesper doesn't offer is kept off** ([`keep_unoffered_off`]), since a desk, snapshot
//!   or recording saved with it on would change what is heard with no control showing it: audio
//!   follows video (the engine's `afv`: a channel opened and closed with a camera of a switcher;
//!   off, a channel that has a camera set is heard as any other, IDN: "following channels stay
//!   up") and channels for the ears only (`iem_only`: silent in every mix but the in-ears').
//! - **What Vesper sets itself is kept so** ([`keep_ours`]): the limiter on the desk's outputs
//!   (the engine's `last_stage`, on by default there) is as Vesper's own setting says, off until
//!   a person turns it on; and a recording may wait [`RECORD_BUFFER_S`] for a slow disk.
//! - **Starters:** before one is applied the desk as it was is kept as a snapshot ("Before
//!   Worship band", [`before_starter_name`]): IDN's starter doesn't keep one.
//! - **Feedback:** the buses ringing or holding notches, from the engine's typed view, for
//!   Vesper's status ([`feedback_of`]): frequencies to 10 Hz and depths to whole dB, so a
//!   ring's level moving doesn't send an event each time.

use idn_mixer::Console;
use protocol::{CantorFeedback, CantorNotch, OutputLimiter};
use serde_json::json;

/// A notch shallower than this (dB) is gliding out, or an empty place: not listed.
const NOTCH_SHOWN_DB: f32 = 0.5;

/// How much sound of a recording can wait for a disk that stalls, seconds (IDN's default is 4;
/// about 90 MB for 32 channels, only while the disk is behind).
pub const RECORD_BUFFER_S: u64 = 15;

/// To the nearest 10 Hz.
fn to_10_hz(hz: f32) -> f32 {
    (hz / 10.0).round() * 10.0
}

/// The buses ringing now or holding notches.
pub fn feedback_of(console: &Console) -> Vec<CantorFeedback> {
    console
        .feedback()
        .buses
        .into_iter()
        .filter_map(|b| {
            let notches: Vec<CantorNotch> = b
                .notches
                .iter()
                .filter(|n| n.depth_db.abs() >= NOTCH_SHOWN_DB)
                .map(|n| CantorNotch {
                    hz: to_10_hz(n.hz),
                    depth_db: n.depth_db.abs().round(),
                })
                .collect();
            if b.rings.is_empty() && notches.is_empty() {
                return None;
            }
            let mode = serde_json::to_value(b.mode)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            Some(CantorFeedback {
                bus: b.bus,
                name: b.name,
                mode,
                rings: b.rings.iter().map(|r| to_10_hz(r.hz)).collect(),
                notches,
            })
        })
        .collect()
}

/// The snapshot the desk is kept as before starter `starter`: "Before <starter>", numbered
/// when the desk keeps that name already ("Before Worship band (2)"); within the engine's
/// name length.
pub fn before_starter_name(starter: &str, kept: &[String]) -> String {
    let base: String = format!("Before {}", starter.trim())
        .chars()
        .take(protocol::CANTOR_MAX_SNAPSHOT_NAME - 5)
        .collect();
    if !kept.contains(&base) {
        return base;
    }
    (2..)
        .map(|k| format!("{base} ({k})"))
        .find(|n| !kept.contains(n))
        .unwrap_or(base)
}

/// Turns off what `settings` have on that Vesper doesn't offer: audio follows video, and channels
/// for the ears only.
pub fn keep_unoffered_off(console: &Console, settings: &idn_mixer::Settings) {
    let off = |what: &str, cmd: &str, body: serde_json::Value| {
        if let Err(e) = console.command(cmd, &body) {
            tracing::warn!("Cantor: {what} couldn't be turned off: {e}");
        }
    };
    if settings.afv.on {
        off("audio follows video", "desk", json!({"afv": {"on": false}}));
    }
    let ears: Vec<usize> = (1..)
        .zip(&settings.channels)
        .filter(|(_, c)| c.iem_only)
        .map(|(n, _)| n)
        .collect();
    if !ears.is_empty() {
        let body = json!({"n": ears, "iem_only": false});
        off("channels for the ears only", "channels", body);
    }
}

/// The engine's outputs limited as `limiter` says.
pub fn limit_outputs(console: &Console, limiter: &OutputLimiter) -> Result<(), String> {
    let stage = json!({"on": limiter.on, "ceiling": limiter.ceiling_db});
    console.command("desk", &json!({"last_stage": stage}))
}

/// Sets what Vesper sets on every desk where `settings` have it otherwise: the outputs' limiter
/// (`limiter`: Vesper's own setting) and [`RECORD_BUFFER_S`]. A desk new, made before the engine
/// had them, reset or restored has the engine's defaults.
pub fn keep_ours(console: &Console, settings: &idn_mixer::Settings, limiter: &OutputLimiter) {
    let last = &settings.last_stage;
    // (The ceiling is a tenth of a dB fine; it counts only while the limiter is on.)
    let as_set =
        last.on == limiter.on && (!limiter.on || (last.ceiling - limiter.ceiling_db).abs() < 0.05);
    if !as_set && let Err(e) = limit_outputs(console, limiter) {
        tracing::warn!("Cantor: the output limiter couldn't be set: {e}");
    }
    if settings.record_buffer_s != RECORD_BUFFER_S
        && let Err(e) = console.command("desk", &json!({"record_buffer_s": RECORD_BUFFER_S}))
    {
        tracing::warn!("Cantor: how long a recording waits for its disk couldn't be set: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_before_a_starter_gets_a_free_name() {
        assert_eq!(
            before_starter_name("Worship band", &[]),
            "Before Worship band"
        );
        let kept = vec![
            "Before Worship band".to_string(),
            "Before Worship band (2)".to_string(),
        ];
        assert_eq!(
            before_starter_name(" Worship band ", &kept),
            "Before Worship band (3)"
        );
        let long = "x".repeat(200);
        let n = before_starter_name(&long, &[]);
        assert!(
            n.chars().count() <= protocol::CANTOR_MAX_SNAPSHOT_NAME,
            "{n}"
        );
        let n2 = before_starter_name(&long, std::slice::from_ref(&n));
        assert!(
            n2.chars().count() <= protocol::CANTOR_MAX_SNAPSHOT_NAME,
            "{n2}"
        );
        assert_ne!(n, n2);
    }

    #[test]
    fn a_ring_is_said_to_10_hz() {
        assert_eq!(to_10_hz(2467.0), 2470.0);
    }
}

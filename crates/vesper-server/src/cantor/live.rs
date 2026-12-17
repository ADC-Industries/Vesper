//! Cantor Live's desk helpers (lane CANTOR-LIVE-2): the auto-mix is the engine's own (`desk
//! {"automix"}`, a channel's `automix` and `automix_weight`) and needs nothing here; the rest:
//!
//! - **Audio follows video:** a channel follows a camera of the switcher this server runs
//!   (Vesper Transept), by the camera's name (the engine's channel `follows`: the switcher input
//!   by its label; a camera's input is labelled with its name). The desk hears what is on air
//!   from the switcher's program (`afv.switcher`, `HOST (Transept)`), which Vesper points at its
//!   own switcher whenever a channel is given a camera ([`ensure_afv`]). With no switcher here a
//!   camera can't be chosen; one that stops leaves the following channels up (IDN: "while it
//!   isn't heard from, following channels stay up").
//! - **Starters:** before one is applied the desk as it was is kept as a snapshot ("Before
//!   Worship band", [`before_starter_name`]): IDN's starter doesn't keep one.
//! - **Feedback:** the buses ringing or holding notches, from the engine's typed view, for
//!   Vesper's status ([`feedback_of`]): frequencies to 10 Hz and depths to whole dB, so a
//!   ring's level moving doesn't send an event each time.

use idn_mixer::Console;
use protocol::{ApiError, CantorFeedback, CantorNotch, CantorSwitcher, ErrorCode};
use serde_json::json;
use std::sync::Arc;

/// Asks for the switcher this server runs (`None`: none runs here).
pub type SwitcherSource = Arc<dyn Fn() -> Option<CantorSwitcher> + Send + Sync>;

/// A notch shallower than this (dB) is gliding out, or an empty place: not listed.
const NOTCH_SHOWN_DB: f32 = 0.5;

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

/// Points the desk's audio follows video at switcher `name` and turns it on (nothing when it
/// already is).
pub fn ensure_afv(console: &Console, name: &str) -> Result<(), ApiError> {
    let afv = console.settings().afv.clone();
    if afv.on && afv.switcher == name {
        return Ok(());
    }
    console
        .command("desk", &json!({"afv": {"on": true, "switcher": name}}))
        .map_err(|e| {
            ApiError::new(
                ErrorCode::BadRequest,
                format!("audio follows video couldn't be pointed at this server's switcher: {e}"),
            )
        })
}

/// A channel command's camera to follow (`Some("")`: none; `None`: not given).
pub fn follows(body: &serde_json::Value) -> Option<String> {
    body.get("follows")
        .map(|v| v.as_str().unwrap_or("").trim().to_string())
}

/// Checks camera `camera` against the switcher this server runs.
pub fn check_camera(switcher: Option<&CantorSwitcher>, camera: &str) -> Result<String, ApiError> {
    let Some(sw) = switcher else {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this server runs no switcher: turn Transept on to have a channel follow a camera",
        ));
    };
    if !sw.cameras.iter().any(|c| c == camera) {
        return Err(ApiError::invalid(
            "follows",
            format!("Transept has no camera named \"{camera}\""),
        ));
    }
    Ok(sw.name.clone())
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
    fn a_camera_is_one_of_the_switchers() {
        let e = check_camera(None, "Cam 1").unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains("runs no switcher"), "{e:?}");
        let sw = CantorSwitcher {
            name: "BOX (Transept)".into(),
            cameras: vec!["Cam 1".into(), "Pulpit".into()],
        };
        assert_eq!(check_camera(Some(&sw), "Pulpit").unwrap(), "BOX (Transept)");
        let e = check_camera(Some(&sw), "Cam 9").unwrap_err();
        assert!(e.message.contains("no camera named \"Cam 9\""), "{e:?}");
        assert_eq!(
            follows(&json!({"n": 1, "follows": " Cam 1 "})).as_deref(),
            Some("Cam 1")
        );
        assert_eq!(
            follows(&json!({"n": 1, "follows": null})).as_deref(),
            Some("")
        );
        assert_eq!(follows(&json!({"n": 1})), None);
        assert_eq!(to_10_hz(2467.0), 2470.0);
    }
}

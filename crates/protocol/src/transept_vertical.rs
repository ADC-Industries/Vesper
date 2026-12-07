//! Transept's **vertical version**: a second mix, 1080 × 1920, for Shorts and Reels, made beside
//! the program (capability `transeptVertical`). In its `follow` mode (the default) it follows
//! program, centre-cropped (the engine's `add_following_mix`): no second operator. In its
//! `separate` mode (`add_mix`) it has its own buses, transition, cut and take, and its own
//! framing of every scene: by default a centre crop of the scene, each layer's place and crop
//! editable per scene. Streams and the
//! recording can take it (a destination's `mix`, the recording's `vertical`). See the README,
//! "Vertical version".

use crate::{SwitcherStatus, TranseptTransition};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The vertical version's size: width, height.
pub const TRANSEPT_VERTICAL_SIZE: (u32, u32) = (1080, 1920);

/// Where one layer of a scene sits in the vertical version: its place and crop there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VerticalFrame {
    /// The layer's number in its scene (`SceneLayer::id`).
    pub layer: u32,
    /// x, y, width, height as fractions of the vertical frame.
    pub rect: [f32; 4],
    /// The part of its source shown: x0, y0, x1, y1 as fractions of it.
    pub crop: [f32; 4],
}

/// `PUT /api/v1/transept/scenes/{id}/vertical` (admins): a scene's vertical framing. Layers
/// left out (or `layers` absent: all of them) take the default, a centre crop of the scene.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutVerticalFraming {
    /// The layers placed by hand (absent or `null`: none, all centre-cropped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub layers: Option<Vec<VerticalFrame>>,
}

/// How the vertical version is switched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum VerticalMode {
    /// It follows program (its scenes and transitions), the centre of program's frame cropped
    /// to 9:16: no second operator, no buses of its own, the scenes' vertical framing unused.
    #[default]
    Follow,
    /// Switched on its own: its own preview, program, cut, take and transition, each scene
    /// in its vertical framing.
    Separate,
}

/// `PUT /api/v1/transept/vertical` (admins): the vertical version on or off, and its mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutTranseptVertical {
    /// Make the vertical version beside the program.
    pub enabled: bool,
    /// How it is switched (absent: as it is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mode: Option<VerticalMode>,
}

/// The vertical version in `TranseptStatus`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VerticalStatus {
    /// The setting: make a vertical version.
    pub enabled: bool,
    /// How it is switched.
    #[serde(default)]
    pub mode: VerticalMode,
    /// The engine makes it now (enabled, the engine running and the program landscape).
    pub running: bool,
    /// Why it isn't made while enabled (a vertical or square program, the engine refused).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Its size in pixels (width, height).
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its next transition (kept while it isn't made).
    pub transition: TranseptTransition,
    /// Its buses and transition while it is made (`ftb` is always off: fade to black is the
    /// program's). Following program: program's buses and transition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub switcher: Option<SwitcherStatus>,
}

/// Which picture a stream destination sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StreamMix {
    /// The program.
    #[default]
    Main,
    /// The vertical version (Shorts, Reels): it must be on to go live.
    Vertical,
}

impl StreamMix {
    /// `true` for the default ([`StreamMix::Main`]): left out of JSON.
    pub fn is_main(&self) -> bool {
        *self == StreamMix::Main
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_and_mix_read_and_write() {
        let p: PutVerticalFraming = serde_json::from_str("{}").unwrap();
        assert_eq!(p.layers, None);
        let p: PutVerticalFraming = serde_json::from_str(
            r#"{"layers":[{"layer":1,"rect":[0,0,1,1],"crop":[0.3,0,0.6,1]}]}"#,
        )
        .unwrap();
        assert_eq!(p.layers.unwrap()[0].crop, [0.3, 0.0, 0.6, 1.0]);
        assert_eq!(
            serde_json::to_string(&StreamMix::Vertical).unwrap(),
            "\"vertical\""
        );
        assert!(StreamMix::default().is_main());
    }
}

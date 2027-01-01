//! The mix page (`/mix/`, `GET /api/v1/phones/packs`): a musician sets the mix of their own
//! in-ear pack from a phone or tablet of the site, in its browser. The pack is a normal radio
//! pack fed by an aux bus of the desk; the device plays nothing. See the README, "In-ear packs".
//!
//! - **An operator says which aux buses feed packs** (the desk command `packs`) and which of
//!   them a device may set (`PATCH /cantor/voice/devices/{id}` `packs`).
//! - **The device's socket** shows that pack and nothing else of the desk ([`PackSays`]) and
//!   takes that pack's levels and nothing else ([`PackAsk`]). Every message is checked against
//!   what the device was given at that moment.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where the server has the mix page. A browser's pairing link is this and `#CODE`.
pub const MIX_PAGE: &str = "/mix/";

/// The loudest a send or a pack goes, dB.
pub const PACK_MAX_DB: f32 = 10.0;

/// A send or a pack at this level or below is off, dB.
pub const PACK_OFF_DB: f32 = -144.0;

/// How often a pack's meters are sent, a second.
pub const PACK_METERS_PER_SECOND: u32 = 10;

/// The mix socket's close code while the sound desk isn't there: ask again.
pub const PACK_CLOSE_NO_DESK: u16 = 4004;

/// An in-ear pack: an aux bus of the desk that an operator marked as one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PhonePack {
    /// The aux bus (from 1).
    pub bus: u16,
    /// Its name on the desk.
    pub name: String,
}

/// A text message of the mix socket to the device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PackSays {
    /// What it has now: first, and whenever something in it changed.
    State(PackState),
    /// The open pack's meters, [`PACK_METERS_PER_SECOND`] times a second.
    Meters(PackMeters),
    /// A change wasn't done (a [`PackSays::State`] follows with what holds).
    Refused {
        /// Why, for people.
        message: String,
    },
}

/// The device's packs, and the one that is open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackState {
    /// The device's name in the site.
    pub name: String,
    /// The desk runs. Without it there is nothing to set now.
    pub running: bool,
    /// The packs it may set, in the desk's order.
    pub packs: Vec<PhonePack>,
    /// The open one: the pack asked for last while it may set it, else its first.
    pub mix: Option<PackMix>,
    /// The highest [`PackAsk::seq`] done so far: a state that doesn't have the device's own
    /// last change yet has a lower one.
    pub done: u32,
}

/// A pack's mix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackMix {
    /// The aux bus (from 1).
    pub bus: u16,
    /// Its name.
    pub name: String,
    /// It is stereo: a channel has a place between left and right in it.
    pub stereo: bool,
    /// The pack's level, dB (off: [`PACK_OFF_DB`]).
    pub level: f32,
    /// The whole pack is muted.
    pub mute: bool,
    /// The channels on the desk, in its order (a linked pair is one; the talkback channels
    /// are left out: they are the sound desk's to set).
    pub channels: Vec<PackChannel>,
}

/// A channel in a pack's mix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackChannel {
    /// The desk channel (from 1).
    pub n: u16,
    /// Its name.
    pub name: String,
    /// It is in the pack.
    pub on: bool,
    /// Its level in the pack, dB (off: [`PACK_OFF_DB`]).
    pub level: f32,
    /// Its place in the pack, −1 (left) to +1 (right). Absent where it has none to set: the
    /// pack is mono, or the channel is a pair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pan: Option<f32>,
}

/// The open pack's meters: peaks, dBFS (`null`: no sound).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackMeters {
    /// The aux bus they are of.
    pub bus: u16,
    /// The pack's own, the louder side.
    pub level: Option<f32>,
    /// Each of [`PackMix::channels`]'s as it reaches the pack, in that order.
    pub channels: Vec<Option<f32>>,
}

/// What the device asks for: pack `bus` opened, with the changes given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackAsk {
    /// The aux bus (from 1) of one of its packs.
    pub bus: u16,
    /// The device's number for this message, higher than the one before.
    #[serde(default)]
    pub seq: u32,
    /// The pack's level, dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level: Option<f32>,
    /// The whole pack muted or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mute: Option<bool>,
    /// Channels changed in it.
    #[serde(default)]
    pub channels: Vec<PackSend>,
}

/// A channel changed in a pack: what is given changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackSend {
    /// The desk channel, one of [`PackMix::channels`].
    pub n: u16,
    /// In the pack or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on: Option<bool>,
    /// Its level in the pack, dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub level: Option<f32>,
    /// Its place, −1 to +1 (only where [`PackChannel::pan`] is given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pan: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_sockets_messages_have_their_shapes() {
        let s = PackSays::State(PackState {
            name: "Drums".into(),
            running: true,
            ..PackState::default()
        });
        assert_eq!(
            serde_json::to_value(s).unwrap(),
            json!({"type": "state", "name": "Drums", "running": true, "packs": [], "mix": null, "done": 0})
        );
        let a: PackAsk =
            serde_json::from_value(json!({"bus": 3, "channels": [{"n": 1, "level": -6}]})).unwrap();
        assert_eq!((a.bus, a.channels[0].level), (3, Some(-6.0)));
        // Nothing of the desk's own commands fits in it.
        for not in [
            json!({"cmd": "bus", "body": {"bus": 3}}),
            json!({"bus": "main"}),
            json!({"bus": 3, "eq_on": true}),
            json!({"bus": 3, "channels": [{"n": 1, "main": true}]}),
        ] {
            assert!(
                serde_json::from_value::<PackAsk>(not.clone()).is_err(),
                "{not}"
            );
        }
    }
}

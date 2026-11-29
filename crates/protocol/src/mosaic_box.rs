//! The API of a Vesper Mosaic Display box (`docs/MOSAIC-DISPLAY-PLAN.md`, "Management
//! protocol"): what the site's server asks and tells a display box running Vesper's own
//! display program, shared by the box and the server so the two can't drift.
//!
//! Served under [`API_BASE`]: HTTPS on [`HTTPS_PORT`] with the box's site LAN certificate,
//! plain HTTP on `127.0.0.1:`[`LOOPBACK_PORT`] for the Launcher's health check and diagnostics.
//! Calls from the network carry a site token for [`AUDIENCE`], pinned to the box's
//! fingerprint.
//!
//! | Call | Body / answer |
//! |---|---|
//! | `GET box` | [`BoxInfo`] |
//! | `GET state` | [`BoxState`] |
//! | `GET thumbnail?screen=N&width=W` | a JPEG ([`ThumbnailQuery`]) |
//! | `POST feed` | [`BoxFeed`] |
//! | `POST settings` | [`BoxSettings`] (only the fields sent change) |
//! | `POST identify` | [`BoxIdentify`] |
//! | `POST test_pattern` | [`BoxTestPattern`] |
//! | `POST power` | [`BoxPower`] |
//! | `GET media` | [`BoxMediaList`] |
//! | `PUT` / `DELETE media/{name}` | the file's bytes / nothing |
//! | `GET diagnostics` | [`BoxDiagnostics`] |
//!
//! The screen types reuse the site's Mosaic types ([`crate::mosaic`]): fit, sound, fallback,
//! a wall's tile, status and sync. No TypeScript bindings: Oriel shows boxes through the site's
//! server (`/api/v1/mosaic`), never these types directly.

use crate::edit::double;
use crate::mosaic::{
    MosaicFallback, MosaicFit, MosaicIdentify, MosaicScreenSettings, MosaicScreenStatus,
    MosaicSound, MosaicSync, MosaicTestPattern, MosaicTile,
};
use model::DisplayMode;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The product identifier a box answers in [`BoxInfo::product`].
pub const PRODUCT: &str = "vesper-mosaic-display";
/// The API version this module describes ([`BoxInfo::api`]).
pub const API_VERSION: u32 = 1;
/// The path every call is under.
pub const API_BASE: &str = "/api/v1/";
/// The box's HTTPS port on the network.
pub const HTTPS_PORT: u16 = 5557;
/// The box's plain HTTP port on loopback (health check, diagnostics).
pub const LOOPBACK_PORT: u16 = 5558;
/// The audience of the site tokens the box accepts.
pub const AUDIENCE: &str = "app:vesper-mosaic-display";
/// The name the site's logo is kept under in the box's media folder (`PUT media/logo.png`):
/// a screen whose fallback is the logo shows this file, the new one as soon as it is whole.
pub const LOGO_MEDIA: &str = "logo.png";

/// What a box can do beyond showing one source per screen: the site's server sends only what
/// a box says it can do and asks for an update otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BoxCapability {
    /// Video wall tiles ([`MosaicTile`]).
    Walls,
    /// Frame sync across boxes (a wall's tiles on several boxes).
    Sync,
    /// HDMI-CEC power.
    Cec,
    /// The signage fallback slideshow.
    Slideshow,
    /// A feed's sound on a sound card ([`MosaicSound`]).
    Audio,
    /// Keeps files Vesper puts (`GET media`, `PUT media/{name}`: the site's logo). A box
    /// without it isn't sent the logo.
    Media,
    /// A capability of a newer box this version doesn't know.
    #[serde(other)]
    Unknown,
}

/// `GET box`: what the box is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxInfo {
    /// The product ([`PRODUCT`]).
    pub product: String,
    /// The program's version.
    pub version: String,
    /// The API version it speaks ([`API_VERSION`]).
    pub api: u32,
    /// What it can do.
    #[serde(default)]
    pub capabilities: Vec<BoxCapability>,
    /// Its fingerprint in the site (its embedded Node's); absent while not enrolled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fingerprint: Option<String>,
    /// Its Launcher machine ID (it keeps the box's screens across a re-join).
    pub machine: String,
}

/// `GET state`: the box's screens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxState {
    /// Every screen it knows, connected or not, by number.
    pub screens: Vec<BoxScreen>,
    /// The address its embedded Node reports to the site (absent: not known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_address: Option<String>,
    /// How the box drives its screens: `kms` (no desktop), `window` (a desktop holds the
    /// display card), `fake`, `none` (absent: an older box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub displays: Option<String>,
    /// What is wrong with the box as a whole, for people (a desktop on the display card, no
    /// GPU, not in a site); each screen's own problem is on the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub warning: Option<String>,
}

/// A screen's settings on a box: the site's Mosaic settings plus its display mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxScreenSettings {
    /// Fit, rotation, overscan, sound, fallback and wall tile.
    #[serde(flatten)]
    pub mosaic: MosaicScreenSettings,
    /// The display mode chosen (absent: the display's preferred mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mode: Option<DisplayMode>,
}

/// A screen's figures since its feed started.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxScreenStats {
    /// Pictures shown per second, lately.
    pub fps: f32,
    /// Pictures received but not shown (late, or the screen busy).
    pub dropped: u64,
    /// Pictures that could not be decoded.
    pub decode_errors: u64,
}

/// One screen of a box: a connector of its display card, kept (with its settings) while
/// unplugged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxScreen {
    /// Its connector (`HDMI-A-1`): the key its feed and settings are kept by.
    pub connector: String,
    /// Its number on the box, from 1.
    pub number: u32,
    /// Its name: the display's model, else the connector.
    pub name: String,
    /// A display is plugged in.
    pub connected: bool,
    /// The display's modes, largest first (empty while not connected).
    #[serde(default)]
    pub modes: Vec<DisplayMode>,
    /// The mode it shows in now (absent: not showing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_mode: Option<DisplayMode>,
    /// The source it shows (`HOST (name)`; absent: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub feed: Option<String>,
    /// Its settings.
    pub settings: BoxScreenSettings,
    /// Its state (a screen whose display is unplugged: `connected` false).
    pub status: MosaicScreenStatus,
    /// What is wrong, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// A test pattern is up on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub test_pattern: bool,
    /// Its figures (absent: no feed yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stats: Option<BoxScreenStats>,
    /// Its frame sync (a wall's tile in a sync group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sync: Option<MosaicSync>,
}

/// `POST feed`: what a screen shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxFeed {
    /// The screen's number.
    pub screen: u32,
    /// The source (`HOST (name)`, also a channel's router); absent or `null`: none (the
    /// screen shows its fallback).
    #[serde(default)]
    pub source: Option<String>,
}

/// `POST settings`: a screen's settings; only the fields sent change. `null` puts `mode`
/// back to the preferred mode and takes `sound` / `tile` away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxSettings {
    /// The screen's number.
    pub screen: u32,
    /// Fit, fill or stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fit: Option<MosaicFit>,
    /// Rotation: 0, 90, 180 or 270 degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rotation: Option<u16>,
    /// Overscan, percent (0 to 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub overscan: Option<f32>,
    /// The display mode (`null`: the display's preferred mode).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional)]
    pub mode: Option<Option<DisplayMode>>,
    /// The feed's sound on a sound card (`null`: no sound).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional)]
    pub sound: Option<Option<MosaicSound>>,
    /// What to show when the feed goes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback: Option<MosaicFallback>,
    /// Seconds of the last picture before the fallback (0 to 3600).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback_after_seconds: Option<u32>,
    /// Its tile of a video wall (`null`: not in a wall).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double"
    )]
    #[ts(optional)]
    pub tile: Option<Option<MosaicTile>>,
}

impl BoxSettings {
    /// Applies the fields sent to `s`, leaving the others as they are.
    pub fn apply(&self, s: &mut BoxScreenSettings) {
        let m = &mut s.mosaic;
        if let Some(v) = self.fit {
            m.fit = v;
        }
        if let Some(v) = self.rotation {
            m.rotation = v;
        }
        if let Some(v) = self.overscan {
            m.overscan = v;
        }
        if let Some(v) = &self.sound {
            m.sound = v.clone();
        }
        if let Some(v) = self.fallback {
            m.fallback = v;
        }
        if let Some(v) = self.fallback_after_seconds {
            m.fallback_after_seconds = v;
        }
        if let Some(v) = &self.tile {
            m.tile = v.clone();
        }
        if let Some(v) = self.mode {
            s.mode = v;
        }
    }
}

/// `POST identify`: shows the identify label (box, screen, a wall tile's place) over the
/// picture.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxIdentify {
    /// The screen's number (absent: every screen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen: Option<u32>,
    /// For how long.
    #[serde(flatten)]
    pub identify: MosaicIdentify,
}

/// `POST test_pattern`: puts a test pattern up or takes it down.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxTestPattern {
    /// The screen's number (absent: every screen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen: Option<u32>,
    /// Up or down, and for how long.
    #[serde(flatten)]
    pub pattern: MosaicTestPattern,
}

/// `POST power`: turns displays on or off (DPMS, or HDMI-CEC where the box has it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxPower {
    /// The screen's number (absent: every screen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen: Option<u32>,
    /// On (`true`) or standby.
    pub on: bool,
}

/// `GET thumbnail` query: a JPEG of what a screen shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailQuery {
    /// The screen's number.
    pub screen: u32,
    /// Its width in pixels (absent: the box's default; the height keeps the aspect).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub width: Option<u32>,
}

/// A file in the box's media folder (the logo, slideshow stills).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxMedia {
    /// Its name (`media/{name}`).
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256, lowercase hex.
    pub sha256: String,
}

/// `GET media`: what the box has, by hash (the site's server sends only what differs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BoxMediaList {
    /// Its files.
    pub media: Vec<BoxMedia>,
}

/// `GET diagnostics`: the box's section of the diagnostics report. A placeholder until the
/// shared report type (`DiagReport`, plan "Diagnostics") exists; any JSON until then.
pub type BoxDiagnostics = serde_json::Value;

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) -> Value {
        let j = serde_json::to_value(v).unwrap();
        let back: T = serde_json::from_value(j.clone()).unwrap();
        assert_eq!(&back, v, "round trip of {j}");
        j
    }

    fn hd() -> DisplayMode {
        DisplayMode {
            width: 1920,
            height: 1080,
            refresh_mhz: 60000,
        }
    }

    fn tile() -> MosaicTile {
        MosaicTile {
            rows: 2,
            columns: 3,
            row: 1,
            column: 2,
            bezel_mm: [12.0, 8.5],
            screen_mm: Some([1210.0, 680.0]),
            group: Some("wall:Front".into()),
        }
    }

    #[test]
    fn box_info_round_trips_and_tolerates_new_capabilities() {
        let info = BoxInfo {
            product: PRODUCT.into(),
            version: "0.1.0".into(),
            api: API_VERSION,
            capabilities: vec![BoxCapability::Walls, BoxCapability::Sync],
            fingerprint: Some("fp-0123".into()),
            machine: "machine-a".into(),
        };
        let j = round_trip(&info);
        assert_eq!(
            j,
            json!({"product": "vesper-mosaic-display", "version": "0.1.0", "api": 1,
                   "capabilities": ["walls", "sync"], "fingerprint": "fp-0123",
                   "machine": "machine-a"})
        );
        // A newer box's capability doesn't break an older server; not enrolled: no fingerprint.
        let newer: BoxInfo = serde_json::from_value(json!({
            "product": "vesper-mosaic-display", "version": "0.2.0", "api": 1,
            "capabilities": ["cec", "teleport"], "machine": "machine-b"
        }))
        .unwrap();
        assert_eq!(
            newer.capabilities,
            vec![BoxCapability::Cec, BoxCapability::Unknown]
        );
        assert_eq!(newer.fingerprint, None);
    }

    #[test]
    fn state_round_trips_with_flattened_settings() {
        let mut settings = BoxScreenSettings {
            mode: Some(hd()),
            ..Default::default()
        };
        settings.mosaic.rotation = 90;
        settings.mosaic.tile = Some(tile());
        let state = BoxState {
            screens: vec![
                BoxScreen {
                    connector: "HDMI-A-1".into(),
                    number: 1,
                    name: "Example Monitor".into(),
                    connected: true,
                    modes: vec![hd()],
                    current_mode: Some(hd()),
                    feed: Some("STUDIO (Program)".into()),
                    settings,
                    status: MosaicScreenStatus::Showing,
                    problem: None,
                    test_pattern: false,
                    stats: Some(BoxScreenStats {
                        fps: 59.9,
                        dropped: 3,
                        decode_errors: 0,
                    }),
                    sync: Some(MosaicSync {
                        group: "wall:Front".into(),
                        mode: "auto".into(),
                        delay_ms: 50.0,
                        late: 1,
                        late_recently: 0,
                    }),
                },
                BoxScreen {
                    connector: "HDMI-A-2".into(),
                    number: 2,
                    name: "HDMI-A-2".into(),
                    connected: false,
                    modes: vec![],
                    current_mode: None,
                    feed: None,
                    settings: BoxScreenSettings::default(),
                    status: MosaicScreenStatus::Idle,
                    problem: None,
                    test_pattern: false,
                    stats: None,
                    sync: None,
                },
            ],
            site_address: Some("192.0.2.40".into()),
            displays: Some("kms".into()),
            warning: None,
        };
        let j = round_trip(&state);
        let s = &j["screens"][0]["settings"];
        // The Mosaic settings sit beside `mode`, not nested.
        assert_eq!(s["rotation"], 90);
        assert_eq!(s["fit"], "fit");
        assert_eq!(s["mode"]["refreshMhz"], 60000);
        assert_eq!(s["tile"]["bezelMm"], json!([12.0, 8.5]));
        assert_eq!(j["screens"][0]["currentMode"]["width"], 1920);
        // Unset optional fields are left out.
        let unplugged = j["screens"][1].as_object().unwrap();
        assert!(!unplugged.contains_key("feed") && !unplugged.contains_key("stats"));
        assert!(!unplugged.contains_key("testPattern"));
        assert_eq!(j["siteAddress"], "192.0.2.40");
        assert_eq!(j["displays"], "kms");
        assert!(!j.as_object().unwrap().contains_key("warning"));
    }

    #[test]
    fn settings_change_only_the_fields_sent() {
        let mut s = BoxScreenSettings {
            mode: Some(hd()),
            ..Default::default()
        };
        s.mosaic.sound = Some(MosaicSound {
            device: "default".into(),
            volume_db: -6.0,
            mute: false,
        });
        s.mosaic.tile = Some(tile());
        let before = s.clone();

        // Only `rotation`: the rest stays.
        let p: BoxSettings = serde_json::from_value(json!({"screen": 1, "rotation": 180})).unwrap();
        assert_eq!(p.sound, None);
        p.apply(&mut s);
        assert_eq!(s.mosaic.rotation, 180);
        assert_eq!(
            (&s.mosaic.sound, &s.mosaic.tile, s.mode),
            (&before.mosaic.sound, &before.mosaic.tile, before.mode)
        );

        // `null` clears the clearable fields.
        let p: BoxSettings =
            serde_json::from_value(json!({"screen": 1, "mode": null, "sound": null, "tile": null}))
                .unwrap();
        assert_eq!(
            (p.mode, p.sound.clone(), p.tile.clone()),
            (Some(None), Some(None), Some(None))
        );
        p.apply(&mut s);
        assert_eq!(
            (s.mode, &s.mosaic.sound, &s.mosaic.tile),
            (None, &None, &None)
        );
        assert_eq!(s.mosaic.rotation, 180);

        // Round trip of a full patch (a cleared field is sent as null).
        let full = BoxSettings {
            screen: 2,
            fit: Some(MosaicFit::Fill),
            rotation: Some(270),
            overscan: Some(2.5),
            mode: Some(Some(hd())),
            sound: Some(None),
            fallback: Some(MosaicFallback::Black),
            fallback_after_seconds: Some(10),
            tile: Some(Some(tile())),
        };
        let j = round_trip(&full);
        assert_eq!(j["sound"], Value::Null);
        assert_eq!(j["fallbackAfterSeconds"], 10);
        assert_eq!(round_trip(&BoxSettings::default()), json!({"screen": 0}));
    }

    #[test]
    fn commands_round_trip() {
        let feed = BoxFeed {
            screen: 1,
            source: Some("STUDIO (Program)".into()),
        };
        assert_eq!(
            round_trip(&feed),
            json!({"screen": 1, "source": "STUDIO (Program)"})
        );
        let off: BoxFeed = serde_json::from_value(json!({"screen": 2})).unwrap();
        assert_eq!(off.source, None);

        let all = BoxIdentify {
            screen: None,
            identify: MosaicIdentify { seconds: Some(5.0) },
        };
        assert_eq!(round_trip(&all), json!({"seconds": 5.0}));
        let tp = BoxTestPattern {
            screen: Some(3),
            pattern: MosaicTestPattern {
                on: true,
                seconds: Some(60),
            },
        };
        assert_eq!(
            round_trip(&tp),
            json!({"screen": 3, "on": true, "seconds": 60})
        );
        assert_eq!(
            round_trip(&BoxPower {
                screen: None,
                on: false
            }),
            json!({"on": false})
        );
        assert_eq!(
            round_trip(&ThumbnailQuery {
                screen: 1,
                width: Some(320)
            }),
            json!({"screen": 1, "width": 320})
        );
        let media = BoxMediaList {
            media: vec![BoxMedia {
                name: "logo-a.png".into(),
                size: 1234,
                sha256: "ab".repeat(32),
            }],
        };
        assert_eq!(round_trip(&media)["media"][0]["sha256"], "ab".repeat(32));
    }
}

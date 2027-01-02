//! Vesper Mosaic (`docs/MOSAIC-DISPLAY-PLAN.md`): the site's display boxes, their screens and the
//! site-wide channels, managed by the site's server (`/api/v1/mosaic/…`).
//!
//! A **display box** is a machine of the site running Vesper Mosaic (found through its
//! Vesper Launcher's report); Vesper sets each of its **screens**' feed (a source, a channel, or
//! nothing) and settings through the box's API ([`crate::mosaic_box`]). A **channel** is a site-wide named feed pointing at one source: every screen following
//! it moves when its source changes. A **video wall** is a grid of screens (of one box or
//! several) showing one picture across them, in step.

use crate::site::DeviceHealth;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a screen shows (`PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/feed`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MosaicFeed {
    /// Nothing: the screen goes back to the box's desktop.
    #[default]
    None,
    /// A network video source, as sources are listed (`HOST (name)`).
    Source {
        /// The source.
        source: String,
    },
    /// A site-wide channel (its id): the screen shows whatever the channel points at.
    Channel {
        /// The channel's id.
        channel: String,
    },
}

/// How the picture fills a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicFit {
    /// The whole picture, its aspect kept, black around.
    #[default]
    Fit,
    /// The whole screen, its aspect kept, the edges cut.
    Fill,
    /// The whole screen, stretched.
    Stretch,
}

/// What a screen shows when its feed goes (after `fallbackAfterSeconds` of the last picture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicFallback {
    /// The site's logo (pushed to the box's media folder and given to each screen; black
    /// without one).
    #[default]
    Logo,
    /// The last picture, for good.
    Last,
    /// Black.
    Black,
}

/// A screen's sound: the feed's sound on one of the box's sound cards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicSound {
    /// The sound card (`default`: the system's), e.g. an HDMI projector's speakers.
    pub device: String,
    /// Volume, dB (−60 to 12).
    pub volume_db: f32,
    /// Muted.
    #[serde(default)]
    pub mute: bool,
}

/// One of a display box's sound cards, for a screen's [`MosaicSound`] (`GET
/// /api/v1/mosaic/boxes/{machine}/sound/devices`, the box's `GET sound/devices`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicSoundDevice {
    /// What [`MosaicSound::device`] names it by (on Linux the ALSA device,
    /// `hw:CARD=PCH,DEV=3`).
    pub id: String,
    /// Its name for people (`HDA Intel PCH, HDMI 0`; told apart from another of the same
    /// name).
    pub name: String,
    /// Its channels, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub channels: Option<u32>,
    /// The box's default sound card (what `default` plays on).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub default: bool,
}

/// A display box's sound cards (none: an empty list; the box's default, `default`, isn't
/// listed).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicSoundDevices {
    /// Its sound cards, as the system lists them.
    pub devices: Vec<MosaicSoundDevice>,
}

/// A screen's tile of a video wall: its place in the wall's grid, the bezels and the screen's
/// visible size (IDN's `settings.wall`). Every tile of a wall has the same geometry and group,
/// and the wall shows one feed. A screen in a [`MosaicWall`] gets its tile from the wall.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicTile {
    /// The wall's rows (1 to 16).
    pub rows: u16,
    /// The wall's columns (1 to 16).
    pub columns: u16,
    /// Its row, from 0.
    pub row: u16,
    /// Its column, from 0.
    pub column: u16,
    /// The bezels between screens, horizontal and vertical, millimetres (0 to 10000).
    pub bezel_mm: [f32; 2],
    /// The screen's visible width and height, millimetres (needed with a bezel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen_mm: Option<[f32; 2]>,
    /// The wall's sync group (default: `wall:` and the feed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub group: Option<String>,
}

/// A screen's settings (`PUT …/screens/{n}/settings`, admins).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct MosaicScreenSettings {
    /// Fit, fill or stretch.
    pub fit: MosaicFit,
    /// Rotation: 0, 90, 180 or 270 degrees.
    pub rotation: u16,
    /// Overscan, percent (0 to 20).
    pub overscan: f32,
    /// The feed's sound on a sound card (none: no sound).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sound: Option<MosaicSound>,
    /// What to show when the feed goes.
    pub fallback: MosaicFallback,
    /// Seconds of the last picture before the fallback (default 5, 0 to 3600).
    pub fallback_after_seconds: u32,
    /// Its tile of a video wall (set by the wall it is in; see [`MosaicWall`]; ignored in a
    /// `PUT …/settings`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tile: Option<MosaicTile>,
    /// "Keep in step": screens with the same group show their pictures in step, within a
    /// refresh of each other, even with different feeds, as long as the feeds come from one
    /// Vesper server whose outputs share the group (IDN's display rule: one sender per group).
    /// The box gets a 1×1 wall tile with the sync group `step:` and the name ([`STEP_PREFIX`]);
    /// a screen in a video wall keeps its wall's. Absent or empty: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub step_group: Option<String>,
}

/// The sync group of a "Keep in step" screen on its box: this, then the group's name.
pub const STEP_PREFIX: &str = "step:";

impl Default for MosaicScreenSettings {
    fn default() -> Self {
        MosaicScreenSettings {
            fit: MosaicFit::Fit,
            rotation: 0,
            overscan: 0.0,
            sound: None,
            fallback: MosaicFallback::Logo,
            fallback_after_seconds: 5,
            tile: None,
            step_group: None,
        }
    }
}

/// A screen's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicScreenStatus {
    /// Its feed's pictures arrive.
    Showing,
    /// Connecting to its feed.
    Connecting,
    /// Its feed went; the last picture holds (`fallbackAfterSeconds`).
    Lost,
    /// Its feed is gone: it shows its fallback.
    Fallback,
    /// No feed (the box's desktop).
    Idle,
    /// The box doesn't answer, or is offline in the site (as last known).
    Offline,
    /// The box refused the last change, or the screen has a problem (`problem`).
    Error,
    /// A state of a newer box this version doesn't know ("Unknown state").
    #[serde(other)]
    Unknown,
}

/// One screen of a display box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicScreen {
    /// Its number on the box, from 1.
    pub number: u32,
    /// Its name, as the box gives it (its connector's name, `HDMI-A-1`).
    pub name: String,
    /// Its size in pixels, when the box says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub width: Option<u32>,
    /// Its height in pixels, when the box says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub height: Option<u32>,
    /// What Vesper has it show (`none` also while Vesper never set it: the box keeps its own,
    /// `showing`).
    pub feed: MosaicFeed,
    /// The feed the box has now (empty: none), as it last said.
    pub showing: String,
    /// A test pattern is up on it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub test_pattern: bool,
    /// Its settings: Vesper's, or the box's own (as it last said) while Vesper never set them.
    pub settings: MosaicScreenSettings,
    /// Its state.
    pub status: MosaicScreenStatus,
    /// Why the last change failed (`error`), or why the box can't be reached (`offline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The video wall it is a tile of (its id): the wall sets its feed and its `tile`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub wall: Option<String>,
    /// Its frame sync, as the box last said (a wall's tile that shows a picture).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sync: Option<MosaicSync>,
    /// A display is plugged in (absent: the box doesn't say; Vesper Mosaic does).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub connected: Option<bool>,
    /// The display's modes, largest first (Vesper Mosaic; empty: not known).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<model::DisplayMode>>")]
    pub modes: Vec<model::DisplayMode>,
    /// The mode Vesper set (`PUT …/screens/{n}/mode`), else the box's own choice as it last
    /// said (absent: the display's preferred mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mode: Option<model::DisplayMode>,
    /// The mode it shows in now (absent: not known, or not showing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_mode: Option<model::DisplayMode>,
    /// Waiting for the box: its box is away and Vesper keeps a change for this screen it hasn't
    /// taken (a feed, settings, its mode, the box's power), sent when the box answers again.
    /// A change made while the box is away answers as done and shows this; one the box
    /// refused is an error (`problem`), as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub waiting: bool,
    /// Its display's power (a Vesper Mosaic box that switches displays off; absent:
    /// the box can't).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub power: Option<MosaicScreenPower>,
    /// Its fallback slideshow (Vesper Mosaic boxes; absent: a display-service box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub slideshow: Option<MosaicSlideshow>,
}

/// A screen's fallback slideshow (`docs/MOSAIC-DISPLAY-PLAN.md` §5): when its feed shows a
/// signage channel of this server, the site's server renders the channel's current playlist
/// as stills at the screen's size and puts them on the box, which plays them when the feed is
/// lost beyond the hold, before the logo and black.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicSlideshow {
    /// The admin's switch (`PUT …/screens/{n}/slideshow`; on unless switched off).
    pub on: bool,
    /// The box draws a small "offline" mark in the screen's corner while the stills play
    /// (`PUT …/screens/{n}/slideshow` with `mark`; on unless switched off).
    pub mark: bool,
    /// The signage channel its feed shows (absent: none, so there is nothing to put).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub channel: Option<String>,
    /// The box keeps slideshows (its version can).
    pub supported: bool,
    /// Stills on the box for this screen (0: none).
    pub images: u32,
    /// Their size, bytes.
    pub bytes: u64,
    /// When they were put, Unix seconds (absent: none on the box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pushed_at: Option<u64>,
    /// The box plays it now (the feed is lost).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub playing: bool,
    /// Why it isn't on the box as it should be (rendering or putting failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/slideshow` (admins): a screen's fallback
/// slideshow on or off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicSlideshow {
    /// On (the site's server keeps the screen's slideshow on its box) or off (taken off).
    pub on: bool,
    /// The "offline" mark over the stills while they play, on or off (absent: as it was).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mark: Option<bool>,
}

/// A screen's frame sync (IDN's `stats.sync`): every tile of a wall shows each picture at the
/// source's time plus a shared delay, within one refresh of each other.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicSync {
    /// The sync group it is in (a wall's: `wall:` and the wall's name).
    pub group: String,
    /// The service's sync mode, as it says.
    pub mode: String,
    /// The shared delay, milliseconds.
    pub delay_ms: f32,
    /// Pictures that came too late to show in step (dropped), as the box counts them.
    pub late: u64,
    /// Of those, the ones since the read before (a few seconds).
    pub late_recently: u64,
}

/// Where a display box's address came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicAddressFrom {
    /// An admin set it (it overrides the others).
    Admin,
    /// The Site Manager sees the box's IDN Node at it (its trust connection).
    Site,
    /// The box asked to join the site from it.
    Join,
    /// The machine's Vesper Launcher reported from it (a Vesper Mosaic box whose
    /// embedded Node hasn't said its site address yet).
    Launcher,
}

/// A display box: a machine of the site running Vesper Mosaic, found through its
/// Launcher's report (`LauncherReport.mosaicDisplay`), or a display driven through the site
/// (`viaSite`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicBox {
    /// The machine's fingerprint (its id in the site).
    pub machine: String,
    /// Its name in the site.
    pub name: String,
    /// Its health in the site.
    pub health: DeviceHealth,
    /// A display with no Vesper Mosaic on it, driven through the site (an Android display): it
    /// takes a source, identify and a test pattern, and nothing else.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub via_site: bool,
    /// Where Vesper reaches the box: an address (`192.0.2.40`, its port 5557) or a full URL;
    /// absent until known (one an admin set, else where it was last read, the address its
    /// embedded Node reports to the site, its Launcher's or the Site Manager's for its Node).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
    /// Where the site's logo (`MosaicState.logo`) is with this box (absent: no logo, or not
    /// sent yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub logo_state: Option<MosaicLogoState>,
    /// Where `address` came from (absent while there is none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address_from: Option<MosaicAddressFrom>,
    /// It answered the last time Vesper asked.
    pub reachable: bool,
    /// Why it can't be reached or used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// Its screens (as last known).
    pub screens: Vec<MosaicScreen>,
    /// Its Vesper Mosaic's version, when known (its `GET box`, else its
    /// Launcher's report).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    /// Its Vesper Launcher's machine ID (the box's screens and walls are kept by it as well,
    /// across a re-join).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub launcher_machine: Option<String>,
    /// What Vesper wants of it that its version can't do ("update this box").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub update_needed: Option<String>,
    /// What the box said it can do beyond one source per screen (empty: not read yet):
    /// Oriel offers a screen's sound only with `audio`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<crate::mosaic_box::BoxCapability>>")]
    pub capabilities: Vec<crate::mosaic_box::BoxCapability>,
    /// A note about how it is managed that isn't a problem reaching it: the box says it is
    /// another machine's than the Launcher reporting it (driven by its fingerprint), or another
    /// box reports the same Launcher machine ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
    /// Its displays' power: the weekly schedule and what it wants now (a Vesper Mosaic
    /// box; absent: another kind of box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub power: Option<MosaicPower>,
    /// The box's IDN Node's latest site switch or revocation, as the box last said it (a box
    /// back in this site by itself after a while in another, one another site revoked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_notice: Option<crate::IdnSiteNotice>,
    /// The other sites the box remembers (their names; it can be switched to them on the box).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub other_sites: Vec<String>,
}

/// A site-wide channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicChannel {
    /// Its id.
    pub id: String,
    /// Its name ("Main", "Lobby").
    pub name: String,
    /// The source it points at (empty: none: its screens show their fallback).
    pub source: String,
    /// How many screens follow it.
    pub screens: u32,
    /// The IDN router carrying it on the site's server (`HOST (Channel Main)`): the screens
    /// following it show that, and a new source is one change there. Absent: no IDN Node on the
    /// site's server (or not set yet): each screen gets the channel's source itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub router: Option<String>,
}

/// A cell of a video wall with the screen in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicWallCell {
    /// Its row, from 0 (the top).
    pub row: u16,
    /// Its column, from 0 (the left).
    pub column: u16,
    /// The display box (its fingerprint).
    pub machine: String,
    /// The box's screen, from 1.
    pub screen: u32,
}

/// A video wall: screens of one or several display boxes, side by side in a grid, showing one
/// picture across them (each screen its tile, with the bezels left out), in step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicWall {
    /// Its id.
    pub id: String,
    /// Its name ("Front wall"); its sync group is `wall:` and the name (at most 64 bytes).
    pub name: String,
    /// Rows (1 to 16).
    pub rows: u16,
    /// Columns (1 to 16).
    pub columns: u16,
    /// The bezels between screens, horizontal and vertical, millimetres (0 to 10000).
    pub bezel_mm: [f32; 2],
    /// A screen's visible width and height, millimetres (needed with a bezel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen_mm: Option<[f32; 2]>,
    /// What the wall shows (every tile the same).
    pub feed: MosaicFeed,
    /// The cells with a screen (a cell may stay empty).
    pub cells: Vec<MosaicWallCell>,
    /// The wall's state: its tiles' worst.
    pub status: MosaicScreenStatus,
    /// Every tile showing is in the wall's sync group, and none dropped late pictures lately.
    pub synced: bool,
    /// What is wrong (a tile's problem, tiles out of step), for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The largest sync delay of its tiles, milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub delay_ms: Option<f32>,
    /// Late pictures of all its tiles since the read before.
    pub late_recently: u64,
}

/// `POST /api/v1/mosaic/walls` and `PUT /api/v1/mosaic/walls/{id}` (admins): a wall, whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicWall {
    /// Its name (1 to 48 characters, unique; `wall:` and the name at most 64 bytes).
    pub name: String,
    /// Rows (1 to 16).
    pub rows: u16,
    /// Columns (1 to 16).
    pub columns: u16,
    /// The bezels, horizontal and vertical, millimetres (default none).
    #[serde(default)]
    pub bezel_mm: [f32; 2],
    /// A screen's visible width and height, millimetres (needed with a bezel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub screen_mm: Option<[f32; 2]>,
    /// What the wall shows (default nothing).
    #[serde(default)]
    #[ts(optional, as = "Option<MosaicFeed>")]
    pub feed: MosaicFeed,
    /// The cells with a screen.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<MosaicWallCell>>")]
    pub cells: Vec<MosaicWallCell>,
}

/// `GET /api/v1/mosaic`: every display box with its screens, the channels and the walls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicState {
    /// This server manages the site's displays (it is the site's server).
    pub managed: bool,
    /// The display boxes, by name.
    pub boxes: Vec<MosaicBox>,
    /// The channels, by name.
    pub channels: Vec<MosaicChannel>,
    /// The video walls, by name (absent from a server before walls).
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<MosaicWall>>")]
    pub walls: Vec<MosaicWall>,
    /// Why the channels aren't on routers on the site's server's IDN Node (they are resolved
    /// per screen meanwhile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub routing_problem: Option<String>,
    /// The site's logo the boxes show while their feed is gone (`PUT /mosaic/logo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub logo: Option<MosaicLogo>,
    /// Why the logo can't be pushed to the boxes now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub logo_problem: Option<String>,
    /// The site's other machines with an IDN Node that could be display boxes (with their
    /// Launcher's display box role): neither boxes yet nor Vesper machines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<MosaicMachine>>")]
    pub machines: Vec<MosaicMachine>,
}

/// The site's logo for the display boxes' fallback (kept as PNG on the site's server, put on
/// each box that keeps media: `PUT media/logo.png`, [`crate::mosaic_box::LOGO_MEDIA`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicLogo {
    /// Its content's hash (changes with it: a cache key for `GET /mosaic/logo`).
    pub hash: String,
    /// Width, pixels.
    pub width: u32,
    /// Height, pixels.
    pub height: u32,
}

/// The site's logo on a display box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicLogoState {
    /// The box has it (its screens show it as their fallback logo).
    OnBox,
    /// The box didn't take it (`MosaicState.logoProblem`).
    Failed,
    /// The box's version doesn't keep a logo (a Vesper Mosaic box without the `media`
    /// capability): not sent; a note, not a problem.
    NotKept,
}

/// A machine of the site with an IDN Node that isn't a display box (yet): its Vesper Launcher's
/// "Display box (Mosaic)" role makes it one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicMachine {
    /// Its fingerprint.
    pub machine: String,
    /// Its name in the site.
    pub name: String,
    /// Its health in the site.
    pub health: DeviceHealth,
}

/// `PUT /api/v1/mosaic/boxes/{machine}` (admins): where a display box is reached (an admin's
/// address overrides the ones Vesper finds).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicBox {
    /// An address (`192.0.2.40`, `host:port`) or a full URL; absent or empty: the addresses
    /// Vesper finds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub address: Option<String>,
}

/// `PUT /api/v1/mosaic/boxes/{machine}/screens/{n}/mode` (admins): a Vesper Mosaic
/// screen's display mode, one of its `modes`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicMode {
    /// The mode (absent or `null`: the display's preferred mode).
    #[serde(default)]
    pub mode: Option<model::DisplayMode>,
}

/// `POST /api/v1/mosaic/channels` (admins) and `PUT /api/v1/mosaic/channels/{id}` (a new name:
/// admins; only the source: operators).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicChannel {
    /// Its name (needed to create one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// The source it points at (empty: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub source: Option<String>,
}

/// `POST /api/v1/mosaic/boxes/{machine}/screens/{n}/identify` and `POST /api/v1/mosaic/identify`
/// (every screen of every box): the screens show their number and name (optional body).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicIdentify {
    /// How long, seconds (0.5 to 600; default 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seconds: Option<f32>,
}

/// `POST /api/v1/mosaic/boxes/{machine}/screens/{n}/test-pattern` and
/// `POST /api/v1/mosaic/test-pattern` (every screen of every box).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicTestPattern {
    /// Up (`true`) or down.
    pub on: bool,
    /// For how long, seconds (1 to 3600; absent: until taken down).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seconds: Option<u32>,
}

/// A display's power, as a box knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicPowerState {
    /// Showing.
    On,
    /// Switched off (DPMS) or in standby (HDMI-CEC).
    Standby,
    /// Not known (the TV doesn't answer over CEC, or a newer box's word).
    #[default]
    #[serde(other)]
    Unknown,
}

/// One change of a weekly power schedule: at `minute` on each of `days`, the displays go on or
/// off (the site server's time zone).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicPowerEvent {
    /// The days, Monday = 0 … Sunday = 6 (empty: every day).
    #[serde(default)]
    pub days: Vec<u8>,
    /// Minutes after midnight (0 to 1439), local time.
    pub minute: u16,
    /// On (`true`) or off.
    pub on: bool,
}

/// The next scheduled change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicPowerNext {
    /// When (RFC 3339).
    pub at: String,
    /// On or off.
    pub on: bool,
}

/// A display box's power ([`MosaicBox::power`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicPower {
    /// The box takes power commands (its version switches displays off).
    pub supported: bool,
    /// The weekly schedule (empty: always on).
    #[serde(default)]
    pub schedule: Vec<MosaicPowerEvent>,
    /// What the box's displays should be now: the schedule's, or a manual command's.
    pub on: bool,
    /// A manual command for the whole box holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub manual: bool,
    /// Until when it holds (RFC 3339: the next scheduled change; absent: until changed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub manual_until: Option<String>,
    /// The next scheduled change (absent: no schedule).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next: Option<MosaicPowerNext>,
}

/// A screen's power ([`MosaicScreen::power`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicScreenPower {
    /// What Vesper wants of it now (the box's, or the screen's own manual command).
    pub on: bool,
    /// A manual command for this screen alone holds (until the box's next scheduled change).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub manual: bool,
    /// What the box says of the display (`unknown` while not read).
    pub state: MosaicPowerState,
    /// The box has an HDMI-CEC device for this screen's display.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub cec_present: bool,
    /// HDMI-CEC is used for it (off by default: DPMS alone).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub cec: bool,
    /// The HDMI-CEC device an admin chose for it (`/dev/cec1`; absent: `auto`, the adapter on
    /// its connector, else one left over). Only with `cec`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cec_set: Option<String>,
    /// The box's HDMI-CEC devices (empty: none, or a Windows box: none there).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub cec_devices: Vec<String>,
    /// Its TV over HDMI-CEC, as the box last asked it (absent: CEC not used for it, or no
    /// device for it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tv: Option<MosaicTv>,
    /// What went wrong switching it, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
}

/// A TV's power as it says it over HDMI-CEC (*Report Power Status*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicTvPower {
    /// On.
    On,
    /// In standby.
    Standby,
    /// Coming out of standby.
    TurningOn,
    /// Going to standby.
    TurningOff,
}

/// What a TV was asked (`POST …/screens/{n}/tv`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicTvAsk {
    /// Out of standby (*Image View On*).
    On,
    /// On, and to this box's input (*Image View On*, then *Active Source*).
    Input,
    /// To standby (*Standby*).
    Standby,
}

/// A screen's TV over HDMI-CEC ([`MosaicScreenPower::tv`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MosaicTv {
    /// As the TV last said it (absent: it didn't answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub power: Option<MosaicTvPower>,
    /// Why it couldn't be asked, or didn't answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Its power before its last change (the `tv` event), and when that was (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub was: Option<MosaicTvPower>,
    /// When its power last changed, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub changed_at: Option<u64>,
    /// What it was last asked (the `tv_asked` event), and when (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub asked: Option<MosaicTvAsk>,
    /// When it was last asked, Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub asked_at: Option<u64>,
    /// Its volume, 0–100, where the TV says it (*Report Audio Status*; many TVs don't, or only
    /// while their own speakers play).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub volume: Option<u8>,
    /// Whether it is muted, where the TV says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub muted: Option<bool>,
}

/// The most volume key presses one `tv` command takes (`steps`).
pub const TV_STEPS_MOST: u8 = 20;

/// `POST /api/v1/mosaic/boxes/{machine}/screens/{n}/tv` (operators) and the box's `POST tv`:
/// asks a screen's TV over HDMI-CEC (IDN's `tv {screen, power?, input?, volume?, steps?,
/// mute?}`): `power` on or standby, or `input` (on, and to this box's input); `volume` up or
/// down, the remote's key pressed `steps` times (1–20, default 1); `mute` true, false or
/// `"toggle"` (the remote's mute key; for true or false the sound is asked first and the key
/// pressed only when it differs; where it isn't said, the remote's *Mute Function* or *Restore
/// Volume Function*). At least one; standby with input, volume or mute is refused (a TV in
/// standby takes no keys), and so are volume or mute alone while the TV says standby. Keys
/// after `power` on or `input` wait a few seconds for the TV to say it is on, and are not sent
/// (refused, with why) when it doesn't. There is no volume set to a number (HDMI-CEC has no
/// such message).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PostMosaicTv {
    /// On or standby.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub power: Option<MosaicTvPowerAsk>,
    /// On, and switched to this box's input.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub input: bool,
    /// The remote's volume key, up or down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub volume: Option<MosaicTvVolume>,
    /// How many times the volume key is pressed (1 to [`TV_STEPS_MOST`]; absent: once). Only
    /// with `volume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub steps: Option<u8>,
    /// Muted (`true`), not muted (`false`), or the other of what it is (`"toggle"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "boolean | \"toggle\"")]
    pub mute: Option<MosaicTvMute>,
}

impl PostMosaicTv {
    /// The power part of it (`None`: neither `power` nor `input`). [`PostMosaicTv::check`]
    /// refuses standby with input.
    pub fn ask(&self) -> Option<MosaicTvAsk> {
        match (self.power, self.input) {
            (_, true) => Some(MosaicTvAsk::Input),
            (Some(MosaicTvPowerAsk::On), false) => Some(MosaicTvAsk::On),
            (Some(MosaicTvPowerAsk::Standby), false) => Some(MosaicTvAsk::Standby),
            (None, false) => None,
        }
    }

    /// Whether it asks something that can be sent; `Err` why not, for people.
    pub fn check(&self) -> Result<(), String> {
        if self.power.is_none() && !self.input && self.volume.is_none() && self.mute.is_none() {
            return Err(
                "power (on or standby), input: true, volume (up or down) or mute (true, false \
                 or \"toggle\")"
                    .into(),
            );
        }
        if self.power == Some(MosaicTvPowerAsk::Standby)
            && (self.input || self.volume.is_some() || self.mute.is_some())
        {
            return Err(
                "standby goes with no input, volume or mute (a TV in standby takes no keys)".into(),
            );
        }
        match self.steps {
            Some(_) if self.volume.is_none() => Err("steps: only with volume".into()),
            Some(s) if !(1..=TV_STEPS_MOST).contains(&s) => {
                Err(format!("steps: 1 to {TV_STEPS_MOST}"))
            }
            _ => Ok(()),
        }
    }

    /// How many times the volume key is pressed.
    pub fn steps(&self) -> u8 {
        self.steps.unwrap_or(1)
    }

    /// It asks for the TV's sound (`volume` or `mute`): a box needs
    /// [`crate::mosaic_box::BoxCapability::TvVolume`].
    pub fn asks_sound(&self) -> bool {
        self.volume.is_some() || self.mute.is_some()
    }
}

/// The remote's volume key ([`PostMosaicTv::volume`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicTvVolume {
    /// Volume up.
    Up,
    /// Volume down.
    Down,
}

/// What a TV's mute is asked to be ([`PostMosaicTv::mute`]): `true`, `false` or `"toggle"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MuteWord", into = "MuteWord")]
pub enum MosaicTvMute {
    /// Muted (`true`).
    Muted,
    /// Not muted (`false`).
    Unmuted,
    /// The other of what it is (`"toggle"`: the remote's mute key).
    Toggle,
}

/// [`MosaicTvMute`] as JSON has it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum MuteWord {
    Set(bool),
    Word(String),
}

impl TryFrom<MuteWord> for MosaicTvMute {
    type Error = String;
    fn try_from(w: MuteWord) -> Result<Self, String> {
        match w {
            MuteWord::Set(true) => Ok(MosaicTvMute::Muted),
            MuteWord::Set(false) => Ok(MosaicTvMute::Unmuted),
            MuteWord::Word(t) if t == "toggle" => Ok(MosaicTvMute::Toggle),
            MuteWord::Word(_) => Err("mute: true, false or \"toggle\"".into()),
        }
    }
}

impl From<MosaicTvMute> for MuteWord {
    fn from(m: MosaicTvMute) -> MuteWord {
        match m {
            MosaicTvMute::Muted => MuteWord::Set(true),
            MosaicTvMute::Unmuted => MuteWord::Set(false),
            MosaicTvMute::Toggle => MuteWord::Word("toggle".into()),
        }
    }
}

/// A TV's power asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MosaicTvPowerAsk {
    /// On.
    On,
    /// Standby.
    Standby,
}

/// `POST /api/v1/mosaic/boxes/{machine}/power` and `…/screens/{n}/power` (operators): turns
/// the displays on or off until the next scheduled change; `cec` (a screen, admins): HDMI-CEC
/// for it, IDN's setting: `auto` (the adapter on its connector, else one left over), `off`, or
/// a device (`/dev/cec1`: a USB adapter, or a connector its adapter doesn't name).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicPower {
    /// On (`true`) or off (absent: unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub on: Option<bool>,
    /// HDMI-CEC for this screen: `auto`, `off` or a device (absent: unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cec: Option<String>,
}

/// A screen's HDMI-CEC setting ([`PutMosaicPower::cec`]): `None` off, `Some(None)` auto,
/// `Some(Some(device))` that device; `Err` why it isn't one.
#[allow(clippy::type_complexity)]
pub fn parse_cec(v: &str) -> Result<Option<Option<String>>, String> {
    let v = v.trim();
    match v {
        "off" => Ok(None),
        "auto" | "" => Ok(Some(None)),
        d if is_cec_device(d) => Ok(Some(Some(d.to_string()))),
        _ => Err("cec: auto, off or a device /dev/cecN".into()),
    }
}

/// `/dev/cec` and a number.
pub fn is_cec_device(d: &str) -> bool {
    d.strip_prefix("/dev/cec")
        .is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `PUT /api/v1/mosaic/power-schedule` (admins): one weekly schedule for a group of boxes
/// (each box keeps its own copy; empty `events`: always on).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PutMosaicPowerSchedule {
    /// The boxes (fingerprints).
    pub machines: Vec<String>,
    /// The changes.
    #[serde(default)]
    pub events: Vec<MosaicPowerEvent>,
}

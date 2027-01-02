//! Vesper Mosaic on the site's server (`docs/MOSAIC-DISPLAY-PLAN.md`): the site's display boxes
//! (machines running Vesper Mosaic), their screens' feeds and settings, and the
//! site-wide channels. Routes: [`crate::api`]'s `mosaic` area.
//!
//! - **Display boxes** are found through their machine's Launcher report (`mosaicDisplay
//!   {fingerprint, port, version}`, [`Mosaic::note_launcher`]) and matched to the site's devices
//!   by fingerprint ([`Mosaic::refresh`]). A machine running a Vesper server is never one on a
//!   claim the box hasn't confirmed: its screens are Vesper's own display outputs
//!   ([`vesper_machine`]).
//! - **Android displays** (IDN's display library, no Launcher; `MosaicBox.viaSite`) are found by
//!   asking the site's other machines over the link whether they offer IDN's display API
//!   ([`Mosaic::displays_to_ask`], at most every [`PROBE_EVERY`]), and driven through it
//!   ([`client::DisplayClient`]): a source, identify, a test pattern, a thumbnail. They are kept,
//!   and listed while away, as the boxes are; walls, settings, sound and power are the boxes'.
//! - **Kept** in `<data>/machine/mosaic.json`: each box's address, what each screen should show
//!   and its settings, and the channels. Each box keeps its own feeds and settings as well, so it
//!   keeps showing while this server is down. Boxes are kept by their Launcher's machine ID as
//!   well as their fingerprint, so a re-joined box keeps its screens and walls.
//! - **Every `poll`** (5 s) each box's state is read; a screen whose feed isn't the one Vesper set
//!   is set again (a box replaced or restarted), and a change of what `GET /mosaic` answers is
//!   announced with `siteChanged` (`mosaic`). A screen whose feed Vesper never set keeps the
//!   feed the box gives it; settings a box didn't take when they changed (it was away) are sent
//!   again until it does.
//! - **A box away** (it didn't answer at its last read): a change for it (a feed, settings, a
//!   mode, a wall, a channel's new source, its power) is kept and answers as done, its screens
//!   shown waiting for the box (`MosaicScreen.waiting`) until a read finds it again, and that
//!   round sends it. Vesper resends its state itself, so IDN's held `to/` messages (its link)
//!   aren't needed. Instant things (identify, a test pattern) don't wait: they fail, as stale
//!   later; signage's override is drawn on the server's channel output and ends at its time,
//!   so a box back late never shows an old one.
//! - **Channels** are IDN routers on this server's own Node (`routers.list`, [`node`]): a screen
//!   following a channel shows the router; without the routers each screen gets the channel's
//!   source itself, and a channel's new source is set on every screen following it.
//! - **Video walls** ([`Mosaic::create_wall`]): a grid of screens (of one box or several)
//!   showing one picture. Applying a wall gives each of its screens the same `settings.wall`
//!   geometry with its own row and column, the same explicit sync group (`wall:` and the wall's
//!   name) and the wall's feed; a screen leaving the wall loses its tile and keeps the feed. The
//!   wall's state is its tiles' worst, and its sync comes from their `stats.sync`. The poll sets
//!   lost settings (a tile's geometry) again, as it does feeds.
//! - **Tokens:** one per box, issued by the Site Manager this server hosts (audience
//!   `app:vesper-mosaic-display`, the box's fingerprint, scope `control`, an hour), renewed ten
//!   minutes before they end.
//! - **Over the site's link** (`docs/REMOTE-ACCESS-PLAN.md`, L3c): every call to a box goes
//!   to its link service `vesper.mosaic` through the Site Manager ([`client::SiteLink`]),
//!   control calls in the normal class, files in bulk. A box not on the link yet reads as
//!   unreachable with the plain reason ([`client::NOT_ON_LINK`]) and is handed its link token
//!   ([`Mosaic::link_box`]).
//! - **Addresses** are for that token alone (`POST link`, the one call straight to a box): the
//!   address its embedded Node reports to the site, else its Launcher's or the Site Manager's
//!   for its Node (an admin's address overrides them), over HTTPS accepting only its own LAN
//!   certificate (`Authority::lan_client_config` with its fingerprint), at any address
//!   ([`client`]); one that doesn't answer moves on to the next.
//! - **The logo** goes to each box that keeps media (`PUT media/logo.png`).
//!
//! Only the site's server (the one running the Site Manager) manages displays.

pub mod client;
pub mod node;
pub mod power;
pub mod slideshow;

pub use node::{IdnNodes, Nodes};

use client::BoxApi;
use model::DisplayMode;
use protocol::mosaic_box::{self, BoxInfo};

use crate::site::Site;
use crate::{Shared, lock};
use idn_site_manager::typed::TokenAud;
use protocol::{
    ApiError, DeviceHealth, ErrorCode, MosaicAddressFrom, MosaicBox, MosaicChannel, MosaicFeed,
    MosaicLogo, MosaicLogoState, MosaicMachine, MosaicScreen, MosaicScreenSettings,
    MosaicScreenStatus, MosaicState, MosaicSync, MosaicTile, MosaicWall, MosaicWallCell,
    PutMosaicWall, SiteDevice, SitePart,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The site user the boxes' tokens are issued to.
pub const TOKEN_USER: &str = "vesper-mosaic";
/// A box's token lives this long …
const TOKEN_TTL: Duration = Duration::from_secs(3600);
/// … and is renewed when less than this is left.
const TOKEN_RENEW: Duration = Duration::from_secs(600);
/// How often each box is read by default.
pub const DEFAULT_POLL: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredScreen {
    /// `None`: never set from Vesper (the box's own feed is left alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    feed: Option<MosaicFeed>,
    /// `None`: never set from Vesper (the box's own are left alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<MosaicScreenSettings>,
    /// Its settings command ([`Store::settings_command`], a wall's tile going included) changed
    /// and the box hasn't taken it yet: the poll sends it until it does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unsent: bool,
    /// The display mode Vesper set (Vesper Mosaic; `None` with `mode_set`: the
    /// display's preferred one).
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<DisplayMode>,
    /// `mode` was set from Vesper (else the box's own is left alone).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mode_set: bool,
    /// An admin switched its fallback slideshow off ([`slideshow`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    slideshow_off: bool,
    /// An admin switched the "offline" mark over its slideshow's stills off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    slideshow_no_mark: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredBox {
    /// Set by an admin.
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    /// The address its join request came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    joined_from: Option<String>,
    screens: BTreeMap<u32, StoredScreen>,
    /// The hash of the site's logo it has ([`Mosaic::put_logo`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    logo: Option<String>,
    /// Its Vesper Launcher's machine ID (format 2): the box is kept by it as well, so a box
    /// re-joined under a new fingerprint keeps its screens and walls ([`Store::rekey`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    machine_id: Option<String>,
    /// Its displays' power: schedule, manual commands, HDMI-CEC per screen ([`power`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    power: Option<power::StoredPower>,
    /// It is a display driven through the site (an Android display), as it last answered.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    display: bool,
}

/// Vesper Mosaic on a Launcher's machine, as its Launcher last reported it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredLauncher {
    /// The box's fingerprint in the site.
    fingerprint: String,
    /// Its HTTPS port.
    port: u16,
    /// Its version.
    version: String,
    /// The address the report came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    /// When (Unix seconds).
    seen: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredChannel {
    id: String,
    name: String,
    source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredWall {
    id: String,
    name: String,
    rows: u16,
    columns: u16,
    bezel_mm: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen_mm: Option<[f32; 2]>,
    #[serde(default)]
    feed: MosaicFeed,
    #[serde(default)]
    cells: Vec<MosaicWallCell>,
}

/// The longest sync group a box takes, bytes.
const GROUP_MAX: usize = 64;

/// The tile a "Keep in step" screen (`stepGroup`, not in a wall) gets on its box: a 1×1 wall
/// whose sync group is `step:` and the group's name (IDN: different feeds from one sender stay
/// in step when every screen has the same explicit group; a lone screen uses a 1×1 wall).
/// `None`: no group.
pub fn step_tile(s: &MosaicScreenSettings) -> Option<MosaicTile> {
    let g = s.step_group.as_deref()?.trim();
    (!g.is_empty()).then(|| MosaicTile {
        rows: 1,
        columns: 1,
        row: 0,
        column: 0,
        bezel_mm: [0.0, 0.0],
        screen_mm: None,
        group: Some(format!("{}{g}", protocol::STEP_PREFIX)),
    })
}

/// A screen's "Keep in step" group as people may give it: trimmed (empty: none), at most
/// [`model::STEP_GROUP_MAX`] bytes, no control characters.
pub fn check_step_group(g: Option<&str>) -> Result<Option<String>, String> {
    let Some(g) = g.map(str::trim).filter(|g| !g.is_empty()) else {
        return Ok(None);
    };
    if g.len() > model::STEP_GROUP_MAX || g.chars().any(char::is_control) {
        return Err(format!(
            "stepGroup: at most {} bytes, without control characters",
            model::STEP_GROUP_MAX
        ));
    }
    Ok(Some(g.to_string()))
}

impl StoredWall {
    /// Its sync group: one per wall, named after it (cut to [`GROUP_MAX`] bytes for a wall named
    /// before names were limited to fit).
    fn group(&self) -> String {
        let mut g = format!("wall:{}", self.name);
        if g.len() > GROUP_MAX {
            let mut end = GROUP_MAX;
            while !g.is_char_boundary(end) {
                end -= 1;
            }
            g.truncate(end);
        }
        g
    }

    /// The tile of the screen in `cell`.
    fn tile(&self, cell: &MosaicWallCell) -> MosaicTile {
        MosaicTile {
            rows: self.rows,
            columns: self.columns,
            row: cell.row,
            column: cell.column,
            bezel_mm: self.bezel_mm,
            screen_mm: self.screen_mm,
            group: Some(self.group()),
        }
    }

    fn has(&self, machine: &str, n: u32) -> bool {
        self.cells
            .iter()
            .any(|c| c.machine == machine && c.screen == n)
    }
}

/// `mosaic.json`'s format: 1 since a screen's feed can be "never set" (absent); 2 since boxes
/// carry their Launcher's machine ID (`machineId`) and the Launchers' Vesper Mosaic
/// boxes are kept (`launchers`). Both only add fields: the release before reads a format 2 file
/// (it ignores what it doesn't know), the server's one-release rule for data formats.
const STORE_VERSION: u32 = 2;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Store {
    version: u32,
    boxes: BTreeMap<String, StoredBox>,
    channels: Vec<StoredChannel>,
    walls: Vec<StoredWall>,
    /// The IDN Nodes of the site's Vesper boxes, by the reporting box's fingerprint, as each
    /// box reports its own ([`Mosaic::note_vesper_node`]): not display boxes while the box keeps
    /// reporting. (The older `vesperNodes`, kept forever and without a reporter, is dropped:
    /// a running box reports again within [`crate::codex::site_presence::REPORT_EVERY`].)
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    vesper_boxes: BTreeMap<String, VesperNode>,
    /// The Vesper Mosaic boxes the site's Launchers report, by machine ID (format 2).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    launchers: BTreeMap<String, StoredLauncher>,
}

/// A Vesper box's IDN Node, as the box last reported it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct VesperNode {
    /// The Node's fingerprint.
    node: String,
    /// The box's name.
    name: String,
    /// When it last reported (Unix seconds).
    seen: u64,
}

/// A machine stops counting as a Vesper machine this long after its Vesper server was last
/// heard from (its presence report, or its `(Vesper)` device online): it no longer runs one.
pub const VESPER_GONE: Duration = Duration::from_secs(15 * 60);
/// A Vesper server reporting within this long still runs (it reports every 20 s): what counts
/// on a machine whose Launcher has the display role.
const VESPER_LIVE: Duration = Duration::from_secs(60);

/// What says which machines run a Vesper server ([`vesper_machine`]): the site's Vesper boxes'
/// names and Nodes, all (heard from within [`VESPER_GONE`]) and live (running now), and the
/// machines whose Launcher has the display role (for them only live evidence counts).
#[derive(Clone, Debug, Default)]
struct VesperEvidence {
    names: Vec<String>,
    names_live: Vec<String>,
    nodes: Vec<String>,
    nodes_live: Vec<String>,
    display_boxes: Vec<String>,
}

impl VesperEvidence {
    /// Whether `d` runs a Vesper server.
    fn runs_vesper(&self, d: &SiteDevice, own_name: &str) -> bool {
        let display_box = self
            .display_boxes
            .iter()
            .any(|n| n.eq_ignore_ascii_case(d.name.trim()));
        if display_box {
            vesper_machine(d, &self.names_live, own_name, &self.nodes_live)
        } else {
            vesper_machine(d, &self.names, own_name, &self.nodes)
        }
    }
}

/// An RFC 3339 time's Unix seconds.
fn unix_of(t: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .and_then(|t| u64::try_from(t.timestamp()).ok())
}

impl Store {
    /// A file of a format before [`STORE_VERSION`]: a feed of "none" outside a wall was also
    /// what a screen got when only its settings were set, so it is taken as never set.
    fn upgrade(&mut self) {
        if self.version < 1 {
            let walled: Vec<(String, u32)> = self
                .walls
                .iter()
                .flat_map(|w| w.cells.iter().map(|c| (c.machine.clone(), c.screen)))
                .collect();
            for (m, b) in &mut self.boxes {
                for (n, sc) in &mut b.screens {
                    if sc.feed == Some(MosaicFeed::None) && !walled.contains(&(m.clone(), *n)) {
                        sc.feed = None;
                    }
                }
            }
        }
        // Format 2 only adds fields: a box gets its machine ID from its Launcher's next report.
        self.version = STORE_VERSION;
    }

    /// Box `fp` is machine `machine_id`'s (its Launcher said it, and the box itself confirmed
    /// it over its own pinned certificate: [`Mosaic::confirm_claim`]): the box kept under
    /// another fingerprint for that machine (re-joined, or migrated) moves to `fp` with its
    /// screens, its address and its walls' cells (its logo is sent again). The fingerprint it
    /// moved from, if it did.
    ///
    /// Nothing kept is ever dropped (R9 X1-1): the old box stays where it is when `fp` already
    /// has screens of its own, or when the old fingerprint is still a machine online in the
    /// site (`online`: two boxes imaged with the same Launcher machine ID would otherwise take
    /// each other's screens on every report).
    ///
    /// `fp` is bound to the machine only once nothing is left to move to it: while the old
    /// fingerprint is still online it isn't (and a binding to another machine it no longer says
    /// it is goes), so the move is tried again on the next confirmation, once the old one has
    /// gone offline (R10 B4-3).
    fn rekey(
        &mut self,
        machine_id: &str,
        fp: &str,
        online: impl Fn(&str) -> bool,
    ) -> Option<String> {
        let old = self
            .boxes
            .iter()
            .find(|(k, b)| k.as_str() != fp && b.machine_id.as_deref() == Some(machine_id))
            .map(|(k, _)| k.clone());
        let mut moved = None;
        let new_has_screens = self.boxes.get(fp).is_some_and(|n| !n.screens.is_empty());
        if let Some(old) = &old
            && !new_has_screens
            && online(old)
        {
            if let Some(b) = self.boxes.get_mut(fp)
                && b.machine_id.as_deref().is_some_and(|m| m != machine_id)
            {
                b.machine_id = None;
            }
            return None;
        }
        if let Some(old) = old
            && !new_has_screens
            && let Some(mut b) = self.boxes.remove(&old)
        {
            b.logo = None;
            b.joined_from = None;
            for sc in b.screens.values_mut() {
                sc.unsent = sc.settings.is_some() || sc.mode_set;
            }
            self.boxes.insert(fp.to_string(), b);
            for w in &mut self.walls {
                for c in &mut w.cells {
                    if c.machine == old {
                        c.machine = fp.to_string();
                    }
                }
            }
            moved = Some(old);
        }
        self.boxes.entry(fp.to_string()).or_default().machine_id = Some(machine_id.to_string());
        moved
    }

    /// The Launchers' Vesper Mosaic boxes, by fingerprint. Per box, a confirmed claim
    /// (the box is bound to that machine) first, then one the box hasn't `refused` lately, then
    /// the latest (R9 A2-2). What counts:
    /// - each machine's latest report (kept in the file), heard from within [`VESPER_GONE`];
    /// - an earlier report of the same machine naming another box (`recent`, this run's), while
    ///   that box's Node is `live` in the site: two boxes reporting one machine ID (a copied
    ///   system image, or a box's old identity still online after it re-joined) both stay, each
    ///   with its own screens (R10 B4-4);
    /// - a box bound to a machine with a report (confirmed earlier, kept in the file), while its
    ///   Node is `live`, however long its Launcher has been quiet: also right after a restart
    ///   (R10 B4-2, R9 X2-6).
    ///
    /// `twin`: another box claimed for the same machine.
    fn claims(
        &self,
        recent: &[(String, StoredLauncher)],
        refused: &HashMap<String, (String, Instant)>,
        live: &[String],
        now: u64,
    ) -> HashMap<String, Claim> {
        let gone = VESPER_GONE.as_secs();
        let is_live = |fp: &str| live.iter().any(|f| f == fp);
        let bound_to = |fp: &str| self.boxes.get(fp).and_then(|b| b.machine_id.clone());
        let mut found: Vec<(String, StoredLauncher)> = Vec::new();
        for (m, l) in &self.launchers {
            if l.seen + gone > now {
                found.push((m.clone(), l.clone()));
            }
        }
        for (m, l) in recent {
            let latest = self
                .launchers
                .get(m)
                .is_some_and(|x| x.fingerprint == l.fingerprint);
            if !latest && l.seen + gone > now && is_live(&l.fingerprint) {
                found.push((m.clone(), l.clone()));
            }
        }
        for (fp, b) in &self.boxes {
            let Some(m) = &b.machine_id else { continue };
            let Some(l) = self.launchers.get(m) else {
                continue;
            };
            if is_live(fp)
                && !found
                    .iter()
                    .any(|(fm, fl)| fm == m && fl.fingerprint == *fp)
            {
                let mut l = l.clone();
                if l.fingerprint != *fp {
                    // Its port and version as its machine's latest report says; the address
                    // is the other box's.
                    l.fingerprint = fp.clone();
                    l.address = None;
                }
                found.push((m.clone(), l));
            }
        }
        let mut out: HashMap<String, Claim> = HashMap::new();
        for (m, l) in &found {
            let fresh = !refused.get(m).is_some_and(|(f, _)| *f == l.fingerprint);
            let confirmed = bound_to(&l.fingerprint).as_deref() == Some(m.as_str());
            let rank = (confirmed, fresh, l.seen);
            if out.get(&l.fingerprint).is_none_or(|c| rank > c.rank) {
                out.insert(
                    l.fingerprint.clone(),
                    Claim {
                        machine: m.clone(),
                        launcher: l.clone(),
                        confirmed,
                        rank,
                        twin: None,
                    },
                );
            }
        }
        let by_machine: Vec<(String, String)> = out
            .iter()
            .map(|(fp, c)| (fp.clone(), c.machine.clone()))
            .collect();
        for (fp, c) in &mut out {
            c.twin = by_machine
                .iter()
                .filter(|(f, m)| f != fp && *m == c.machine)
                .map(|(f, _)| f.clone())
                .min();
        }
        out
    }

    fn screen_mut(&mut self, machine: &str, n: u32) -> &mut StoredScreen {
        self.boxes
            .entry(machine.to_string())
            .or_default()
            .screens
            .entry(n)
            .or_default()
    }

    /// The settings Vesper set for a screen (not its wall's tile).
    fn own_settings(&self, machine: &str, n: u32) -> Option<&MosaicScreenSettings> {
        self.boxes
            .get(machine)
            .and_then(|b| b.screens.get(&n))
            .and_then(|s| s.settings.as_ref())
    }

    /// The tile of a screen in a wall.
    fn tile_of(&self, machine: &str, n: u32) -> Option<MosaicTile> {
        self.wall_of(machine, n).and_then(|w| {
            w.cells
                .iter()
                .find(|c| c.machine == machine && c.screen == n)
                .map(|c| w.tile(c))
        })
    }

    /// The settings `GET /mosaic` reports for a screen: Vesper's ([`Store::settings_of`]), else
    /// the box's own as it last said (`has`), with its wall's tile when it is in one.
    fn reported_settings(
        &self,
        machine: &str,
        n: u32,
        has: Option<&serde_json::Value>,
    ) -> MosaicScreenSettings {
        if self.own_settings(machine, n).is_some() {
            return self.settings_of(machine, n).unwrap_or_default();
        }
        let mut s = has.map(client::read_settings).unwrap_or_default();
        if let Some(t) = self.tile_of(machine, n) {
            s.tile = Some(t);
        }
        s
    }

    /// The wall a screen is a tile of.
    fn wall_of(&self, machine: &str, n: u32) -> Option<&StoredWall> {
        self.walls.iter().find(|w| w.has(machine, n))
    }

    /// The settings a screen should have: its own, with its wall's tile when it is in one
    /// (`None`: never set from Vesper and in no wall).
    fn settings_of(&self, machine: &str, n: u32) -> Option<MosaicScreenSettings> {
        let own = self
            .boxes
            .get(machine)
            .and_then(|b| b.screens.get(&n))
            .and_then(|s| s.settings.clone());
        match self.wall_of(machine, n) {
            Some(w) => {
                let cell = w
                    .cells
                    .iter()
                    .find(|c| c.machine == machine && c.screen == n)?;
                let mut s = own.unwrap_or_default();
                s.tile = Some(w.tile(cell));
                Some(s)
            }
            // A lone screen kept in step: a 1×1 wall in its group.
            None => own.map(|mut s| {
                s.tile = step_tile(&s);
                s
            }),
        }
    }

    /// The box's `settings` command for a screen: Vesper's settings whole when they were set
    /// from Vesper (with its wall's tile), else only its wall tile, so the box's own settings
    /// are left alone (`wall: null` when it is `leaving` a wall); `None`: nothing to send.
    fn settings_command(&self, machine: &str, n: u32, leaving: bool) -> Option<serde_json::Value> {
        let cmd = if self.own_settings(machine, n).is_some() {
            self.settings_of(machine, n)
                .map(|st| client::settings_body(n, &st))
        } else {
            match self.tile_of(machine, n) {
                Some(t) => Some(serde_json::json!({"screen": n, "wall": client::wall_json(&t)})),
                None if leaving => Some(serde_json::json!({"screen": n, "wall": null})),
                None => None,
            }
        };
        // The screen's display mode, when Vesper set it.
        match self.boxes.get(machine).and_then(|b| b.screens.get(&n)) {
            Some(sc) if sc.mode_set => {
                let mut c = cmd.unwrap_or_else(|| serde_json::json!({"screen": n}));
                c["mode"] = serde_json::json!(sc.mode);
                Some(c)
            }
            _ => cmd,
        }
    }
}

/// A Launcher's claim on a box ([`Store::claims`]).
#[derive(Clone, Debug)]
struct Claim {
    machine: String,
    launcher: StoredLauncher,
    /// The box said it is that machine's (it is bound to it).
    confirmed: bool,
    /// (confirmed, not refused lately, when heard from): the highest wins.
    rank: (bool, bool, u64),
    /// Another box claimed for the same machine (R10 B4-4).
    twin: Option<String>,
}

/// A display box of the site, as last seen.
#[derive(Clone, Debug)]
struct Candidate {
    device: SiteDevice,
    /// The address the Site Manager sees its IDN Node at (its trust connection).
    reported: Option<String>,
    /// Its Launcher's report of Vesper Mosaic (machine ID and what it said); `None`: a display
    /// driven through the site ([`client::DisplayClient`]).
    launcher: Option<(String, StoredLauncher)>,
    /// Another box claimed for the same machine ID (R10 B4-4).
    twin: Option<String>,
}

/// What the last read of a box gave.
#[derive(Clone, Debug, Default)]
struct Live {
    /// It answered.
    reachable: bool,
    problem: Option<String>,
    screens: Vec<client::ScreenState>,
    /// The last change a screen refused, and when (cleared when one is taken, or when the box
    /// is read as Vesper wants it after that).
    errors: BTreeMap<u32, (String, Instant)>,
    /// Each screen's late pictures (`stats.sync.late`) at the read before, and since then.
    late_before: BTreeMap<u32, u64>,
    late_recently: BTreeMap<u32, u64>,
    /// What the box said it is (`GET box`).
    info: Option<BoxInfo>,
    /// The address the box's embedded Node reports to the site.
    site_address: Option<String>,
    /// The sites the box's IDN Node remembers and its latest site notice, as last read.
    sites: Vec<protocol::IdnSite>,
    site_notice: Option<protocol::IdnSiteNotice>,
    /// Where the box was last read, and where that address came from (it is tried first).
    reached: Option<(String, MosaicAddressFrom)>,
    /// The addresses it didn't answer at since it last did (the next one is tried: R9 A2-1).
    failed: Vec<String>,
    /// The screens (0: the whole box) with a change kept while the box didn't answer: shown
    /// as waiting for the box while it is away (cleared when it is read again, as that round
    /// sends what was kept).
    waiting: std::collections::BTreeSet<u32>,
    /// The box said it is another machine's than the Launcher reporting it (what it said):
    /// driven by its fingerprint, the claim not confirmed (R10 X1-1).
    other_machine: Option<String>,
}

impl Live {
    /// What each screen Vesper keeps came to in a read begun at `started`: what it refused, or
    /// `None`, as Vesper wants it.
    fn note_outcomes(&mut self, outcomes: Vec<(u32, Option<String>)>, started: Instant) {
        for (n, refused) in outcomes {
            match refused {
                Some(e) => {
                    self.errors.insert(n, (e, Instant::now()));
                }
                // As Vesper wants it: an error noted before this read is over (a change that
                // timed out but was taken), one noted since stays.
                None => {
                    if self.errors.get(&n).is_some_and(|(_, at)| *at <= started) {
                        self.errors.remove(&n);
                    }
                }
            }
        }
    }
}

/// Where a box is reached ([`Mosaic::target`]): over the site's link, and its address for
/// the token it joins the link with.
struct Target<'s> {
    link: client::SiteLink<'s>,
    /// Its direct address (`POST link` alone), when known.
    base: Option<String>,
    token: String,
    tls: Option<Arc<rustls::ClientConfig>>,
    /// What the box said it is, last time.
    info: Option<BoxInfo>,
    /// The machine whose Launcher reported the box.
    launcher_machine: String,
    /// The address tried, unless it is an admin's.
    tried: Option<(String, MosaicAddressFrom)>,
}

impl Target<'_> {
    fn client(&self) -> client::VesperClient<'_> {
        client::VesperClient {
            over: &self.link,
            base: self.base.as_deref().unwrap_or_default(),
            token: &self.token,
            tls: self.tls.as_ref(),
            info: self.info.as_ref(),
        }
    }
}

/// Mosaic on this server.
pub struct Mosaic {
    path: PathBuf,
    /// How often each box is read.
    pub poll: Duration,
    managed: AtomicBool,
    store: Mutex<Store>,
    candidates: Mutex<Vec<Candidate>>,
    live: Mutex<HashMap<String, Live>>,
    tokens: Mutex<HashMap<String, (String, Instant)>>,
    /// Link tokens handed out but not delivered yet (the box didn't answer at its address):
    /// sent again each round until it does, or [`PENDING_LINK_TOKEN`] has passed.
    link_tokens: Mutex<HashMap<String, (String, Instant)>>,
    /// When each box last took a link token (`POST link` answered): it isn't sent again; while
    /// the box isn't on the link, its `GET link` says how the join went.
    link_taken: Mutex<HashMap<String, Instant>>,
    last: Mutex<Option<MosaicState>>,
    /// Wakes the poll loop (a box added, its address changed).
    pub kick: tokio::sync::Notify,
    /// This machine's IDN Node and other machines' Node settings.
    nodes: Arc<dyn Nodes>,
    /// The channels' routers on this server's Node.
    routing: Mutex<Routing>,
    /// The site's other Node machines (not boxes, not Vesper's).
    machines: Mutex<Vec<MosaicMachine>>,
    /// The site's logo as kept (`None`: none).
    logo: Mutex<Option<MosaicLogo>>,
    /// Machines whose Launcher reports the display role (lower-case machine name → when).
    display_roles: Mutex<HashMap<String, Instant>>,
    /// How pushing the logo went lately.
    logo_push: Mutex<LogoPush>,
    /// Launcher claims a box refused (it said it is another machine's): machine ID → (the
    /// box's fingerprint, when), put after the other claims on that box for [`CLAIM_RETRY`].
    refused_claims: Mutex<HashMap<String, (String, Instant)>>,
    /// Every Launcher report of a box this run, by (machine ID, the box's fingerprint): two
    /// boxes reporting one machine ID both keep a claim ([`Store::claims`], R10 B4-4).
    recent_launchers: Mutex<HashMap<(String, String), StoredLauncher>>,
    /// Claims the box hasn't confirmed and that can't drive it yet (it is bound to another
    /// machine): (fingerprint, machine,
    /// report), each read once in a while to let the box confirm it ([`Mosaic::probe_claims`],
    /// R10 B4-1).
    probes: Mutex<Vec<(String, String, StoredLauncher)>>,
    /// When each box was last read for [`Mosaic::probe_claims`].
    probed: Mutex<HashMap<String, Instant>>,
    /// The machines of the site online that are nothing else, each asked once in a while whether
    /// it is a display ([`Mosaic::displays_to_ask`]), with whether it is on the site's link; and
    /// when each was asked, on the link or not.
    maybe_displays: Mutex<Vec<(String, bool)>>,
    asked_displays: Mutex<HashMap<String, (Instant, bool)>>,
    /// The boxes' fallback slideshows ([`slideshow`]).
    slideshows: Mutex<slideshow::Pushes>,
    /// The boxes being read or waiting for a reader ([`Mosaic::read_boxes`]).
    reads: Mutex<BoxReads>,
    /// Told each time a box's read ends.
    read_done: std::sync::Condvar,
}

/// The poll's box reads ([`Mosaic::read_boxes`]): the boxes queued or being read, the queue,
/// and how many reader threads run.
#[derive(Default)]
struct BoxReads {
    busy: std::collections::HashSet<String>,
    queue: std::collections::VecDeque<String>,
    readers: usize,
}

/// At most this many boxes are read at once, each on a reader thread of its own.
pub const READ_AT_ONCE: usize = 8;
/// How long a round waits for its boxes' reads before it goes on (a read still going on, a
/// box that doesn't answer, ends on its own: the box is read again in the first round after).
const ROUND_WAIT: Duration = Duration::from_secs(2);

/// What a display driven through the site says to what only Vesper Mosaic has.
const NOT_ON_A_DISPLAY: &str =
    "this display is driven through the site: it takes a source, identify and a test pattern";

/// How often a claim the box hasn't confirmed and that can't drive it is read
/// ([`Mosaic::probe_claims`]), and a machine is asked whether it is a display
/// ([`Mosaic::displays_to_ask`]).
const PROBE_EVERY: Duration = Duration::from_secs(30);
/// A link token a box didn't answer for is sent again for this long (it lives an hour), then
/// a new one is asked for.
const PENDING_LINK_TOKEN: Duration = Duration::from_secs(1800);

/// Why a display box whose link state is `st` isn't on the site's link (`None`: it joined;
/// its link is connecting).
fn link_why(st: &protocol::mosaic_box::BoxLinkState) -> Option<String> {
    if st.enrolled {
        None
    } else if st.joining {
        Some("it is joining the site's link".into())
    } else {
        Some(format!(
            "it didn't join: {}",
            st.error.as_deref().unwrap_or("no reason given")
        ))
    }
}

/// How long a Launcher's claim on a box that said it is another machine's comes after the
/// other claims on that box (the box may have been set up again since).
const CLAIM_RETRY: Duration = Duration::from_secs(300);

/// How pushing the logo went lately.
#[derive(Default)]
struct LogoPush {
    /// Why it can't be pushed now.
    problem: Option<String>,
    /// The boxes it was tried on lately (tried again after [`LOGO_RETRY`]).
    tried: HashMap<String, Instant>,
    /// Each box's refusal.
    refused: HashMap<String, String>,
}

/// The largest logo taken, bytes.
pub const LOGO_MAX: usize = 8 << 20;
/// A box that didn't take the logo is tried again after this.
const LOGO_RETRY: Duration = Duration::from_secs(60);

/// The same `routers.list`, whatever the separators and order.
fn same_routers(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let mut v: Vec<String> = s
            .split([';', '\n'])
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
        v.sort();
        v
    };
    norm(a) == norm(b)
}

/// Box `fp` isn't listed yet (a poll lists it).
fn was_new_box(candidates: &Mutex<Vec<Candidate>>, fp: &str) -> bool {
    !lock(candidates).iter().any(|c| c.device.fingerprint == fp)
}

/// Unix seconds now.
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A logo's hash (its PNG's).
fn logo_hash(png: &[u8]) -> String {
    use sha2::Digest;
    let d = sha2::Sha256::digest(png);
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The channels' routers on the site server's IDN Node, as last set by this run.
#[derive(Clone, Debug, Default)]
struct Routing {
    /// The Node they are on (its fingerprint).
    host: Option<String>,
    /// The `routers.list` it took. `None`: none set.
    applied: Option<Routers>,
    /// Why they aren't set.
    problem: Option<String>,
    /// The list last refused, and when.
    tried: Option<(Routers, Instant)>,
}

/// Routers on the site server's Node: router name → (channel id, source).
type Routers = BTreeMap<String, (String, String)>;

/// A refused `routers.list` is sent again after this (or at once when the channels change).
const ROUTERS_RETRY: Duration = Duration::from_secs(30);

/// A channel's router name on the site server's Node (`Channel Main`, published as `HOST
/// (Channel Main)`): "Channel" before it, so it can't take the name of one of the server's own
/// sources; no `=`, `;`, brackets or control characters (the setting's syntax).
fn router_name(channel: &str) -> String {
    let clean: String = channel
        .chars()
        .map(|c| {
            if matches!(c, '=' | ';' | '(' | ')') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("Channel {clean}").trim().to_string()
}

/// Whether a source can go into `routers.list` / `routers.route` (`Name=SOURCE; …`): not
/// with a `;` (the entries' separator) or a line break in its name.
fn routable(source: &str) -> bool {
    !source.contains([';', '\n', '\r'])
}

/// The routers the channels need: router name → (channel id, source); a channel whose router
/// name another one has already, or whose source can't be written in the setting
/// ([`routable`]), isn't on a router (it is resolved per screen).
fn wanted_routers(store: &Store) -> Routers {
    let mut chs: Vec<&StoredChannel> = store
        .channels
        .iter()
        .filter(|c| routable(&c.source))
        .collect();
    chs.sort_by(|a, b| a.id.cmp(&b.id));
    let mut out = BTreeMap::new();
    for c in chs {
        out.entry(router_name(&c.name))
            .or_insert_with(|| (c.id.clone(), c.source.clone()));
    }
    out
}

/// `routers.list`'s value: `Name=SOURCE; …` (an empty source: nowhere yet).
fn routers_list(want: &Routers) -> String {
    want.iter()
        .map(|(name, (_, src))| format!("{name}={src}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// What a feed shows now ([`Mosaic::source_of`]).
fn resolve(store: &Store, routing: &Routing, nodes: &dyn Nodes, feed: &MosaicFeed) -> String {
    match feed {
        MosaicFeed::None => String::new(),
        MosaicFeed::Source { source } => source.clone(),
        MosaicFeed::Channel { channel } => {
            let Some(c) = store.channels.iter().find(|c| &c.id == channel) else {
                return String::new();
            };
            match routed(routing, channel) {
                Some(router) => nodes.source_name(&router),
                None => c.source.clone(),
            }
        }
    }
}

/// The router a channel is on, if it is.
fn routed(routing: &Routing, channel: &str) -> Option<String> {
    routing.host.as_ref()?;
    routing
        .applied
        .as_ref()?
        .iter()
        .find(|(_, (id, _))| id == channel)
        .map(|(name, _)| name.clone())
}

fn api(code: ErrorCode, m: impl Into<String>) -> ApiError {
    ApiError::new(code, m)
}

/// Whether a device runs a Vesper server (see the module docs): a Vesper box of the site
/// (`<name> (Vesper)`), the IDN Node of one (`vesper_nodes`: each Vesper server reads its own
/// Node's fingerprint and reports it), a Node reporting a Vesper service, this server's own
/// machine, or a Node named like one of the site's Vesper boxes (for a box that doesn't report
/// its Node: an older one, or one without a Node yet).
pub fn vesper_machine(
    d: &SiteDevice,
    vesper_names: &[String],
    own_name: &str,
    vesper_nodes: &[String],
) -> bool {
    let name = d.name.trim();
    crate::site::is_vesper_box(&d.kind, &d.name)
        || vesper_nodes.iter().any(|f| f == &d.fingerprint)
        || d.built_in
        || d.services.iter().any(|s| {
            s.id.to_ascii_lowercase().contains("vesper")
                || s.name.to_ascii_lowercase().contains("vesper")
        })
        || name.eq_ignore_ascii_case(own_name.trim())
        || vesper_names.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Where a box is reached as last known, and where that came from (an admin's address aside):
/// the first of where it was last read, the address its embedded Node reports to the site,
/// where its Launcher last reported from and where the Site Manager sees its Node, that it
/// hasn't failed to answer at since it last answered (all failed: the first again). So a box
/// whose address changed is found again at its Launcher's or its Node's new one (R9 A2-1).
fn reported_of(c: &Candidate, live: Option<&Live>) -> Option<(String, MosaicAddressFrom)> {
    let mut options: Vec<(String, MosaicAddressFrom)> = Vec::new();
    let mut add = |a: Option<String>, from: MosaicAddressFrom| {
        if let Some(a) = a
            && !options.iter().any(|(o, _)| *o == a)
        {
            options.push((a, from));
        }
    };
    if let Some((a, from)) = live.and_then(|l| l.reached.clone()) {
        // Where its Node says it is, when that is where it was read.
        let site = live.and_then(|l| l.site_address.as_deref()) == Some(a.as_str());
        add(Some(a), if site { MosaicAddressFrom::Site } else { from });
    }
    add(
        live.and_then(|l| l.site_address.clone()),
        MosaicAddressFrom::Site,
    );
    add(
        c.launcher.as_ref().and_then(|(_, l)| l.address.clone()),
        MosaicAddressFrom::Launcher,
    );
    add(c.reported.clone(), MosaicAddressFrom::Site);
    let failed = live.map(|l| l.failed.as_slice()).unwrap_or_default();
    options
        .iter()
        .find(|(a, _)| !failed.contains(a))
        .or(options.first())
        .cloned()
}

/// Whether `token` names site `site_id` (its `site` claim, read without checking it: IDN's
/// `trust::token::site_of`, for a holder of keys of several sites). The box checks it.
fn token_is_for_site(token: &str, site_id: &str) -> bool {
    idn_open_protocol::trust::token::site_of(token).is_some_and(|s| s == site_id)
}

/// The names of the sites a box remembers besides its active one (a revoked one is left out:
/// it can't be switched to).
fn other_sites(sites: &[protocol::IdnSite]) -> Vec<String> {
    sites
        .iter()
        .filter(|s| !s.active && !s.revoked && s.joined)
        .map(|s| {
            if s.name.trim().is_empty() {
                s.id.clone().unwrap_or_else(|| s.server.clone())
            } else {
                s.name.clone()
            }
        })
        .collect()
}

/// A note on how box `c` is managed ([`MosaicBox::note`]): it says it is another machine's
/// than its Launcher (R10 X1-1), or another box reports the same machine ID (R10 B4-4).
fn box_note(c: &Candidate, lv: &Live, all: &[Candidate]) -> Option<String> {
    let (machine, _) = c.launcher.as_ref()?;
    if let Some(said) = &lv.other_machine {
        return Some(format!(
            "Its Launcher reports it as machine {machine}, but the box says it is machine {said}: it is driven as this box alone, and its screens won't follow it if it joins the site again. Restart its service (vesper-mosaic-display) so it takes its Launcher's machine ID."
        ));
    }
    let twin = c.twin.as_ref()?;
    let name = all
        .iter()
        .find(|o| &o.device.fingerprint == twin)
        .map(|o| o.device.name.clone())
        .unwrap_or_else(|| "another machine of the site".to_string());
    Some(format!(
        "Another display box, {name}, reports the same Launcher machine ID (a copied system image, or this box's old identity in the site, still online): each keeps its own screens while both are online. Give each box its own Launcher machine ID."
    ))
}

/// A box was read at `tried` (not an admin's address): `answered`, it is tried there
/// first from now on; else the next address is tried (all failed: from the first again).
fn note_reached(l: &mut Live, tried: (String, MosaicAddressFrom), answered: bool) {
    let a = tried.0.clone();
    if answered {
        l.reached = Some(tried);
        l.failed.clear();
        return;
    }
    if l.reached.as_ref().is_some_and(|(r, _)| *r == a) {
        l.reached = None;
    }
    if l.failed.contains(&a) {
        // Every address failed and the first was tried again: go round once more.
        l.failed.clear();
    }
    l.failed.push(a);
}

/// Whether a box keeps media Vesper puts (the site's logo), as it said (`None`: not
/// read yet).
fn keeps_media(info: Option<&BoxInfo>) -> Option<bool> {
    info.map(|i| i.capabilities.contains(&mosaic_box::BoxCapability::Media))
}

impl Mosaic {
    /// Reads `<data>/machine/mosaic.json` (a damaged one is kept aside and started afresh).
    pub fn load(data_dir: &Path, poll: Duration, nodes: Arc<dyn Nodes>) -> Self {
        let path = data_dir.join("machine").join("mosaic.json");
        let store = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                tracing::warn!(
                    "{}: {e}; starting afresh (kept as .damaged)",
                    path.display()
                );
                let _ = std::fs::rename(&path, path.with_extension("json.damaged"));
                Store::default()
            }),
            Err(_) => Store::default(),
        };
        let mut store = store;
        store.upgrade();
        Mosaic {
            path,
            poll,
            managed: AtomicBool::new(false),
            store: Mutex::new(store),
            candidates: Mutex::new(Vec::new()),
            live: Mutex::new(HashMap::new()),
            tokens: Mutex::new(HashMap::new()),
            link_tokens: Mutex::new(HashMap::new()),
            link_taken: Mutex::new(HashMap::new()),
            last: Mutex::new(None),
            kick: tokio::sync::Notify::new(),
            nodes,
            routing: Mutex::new(Routing::default()),
            machines: Mutex::new(Vec::new()),
            logo: Mutex::new(None),
            logo_push: Mutex::new(LogoPush::default()),
            display_roles: Mutex::new(HashMap::new()),
            refused_claims: Mutex::new(HashMap::new()),
            recent_launchers: Mutex::new(HashMap::new()),
            probes: Mutex::new(Vec::new()),
            probed: Mutex::new(HashMap::new()),
            maybe_displays: Mutex::new(Vec::new()),
            asked_displays: Mutex::new(HashMap::new()),
            slideshows: Mutex::new(slideshow::Pushes::default()),
            reads: Mutex::new(BoxReads::default()),
            read_done: std::sync::Condvar::new(),
        }
        .with_logo()
    }

    fn logo_path(&self) -> PathBuf {
        self.path.with_file_name("mosaic-logo.png")
    }

    /// Reads the kept logo's details.
    fn with_logo(self) -> Self {
        if let Ok(png) = std::fs::read(self.logo_path())
            && let Ok(img) = image::load_from_memory(&png)
        {
            *lock(&self.logo) = Some(MosaicLogo {
                hash: logo_hash(&png),
                width: img.width(),
                height: img.height(),
            });
        }
        self
    }

    /// `GET /mosaic/logo`: the site's logo (PNG).
    pub fn logo_png(&self) -> Option<Vec<u8>> {
        lock(&self.logo).as_ref()?;
        std::fs::read(self.logo_path()).ok()
    }

    /// `PUT /mosaic/logo` (blocking): the site's logo (PNG or JPEG, kept as PNG), pushed to every
    /// box on the next rounds.
    pub fn put_logo(&self, site: &Site, bytes: &[u8]) -> Result<(), ApiError> {
        self.require_managed()?;
        if bytes.len() > LOGO_MAX {
            return Err(api(ErrorCode::BadRequest, "the logo: at most 8 MB"));
        }
        let img = image::load_from_memory(bytes).map_err(|e| {
            api(
                ErrorCode::BadRequest,
                format!("the logo: a PNG or JPEG ({e})"),
            )
        })?;
        if img.width() > 7680 || img.height() > 4320 {
            return Err(api(
                ErrorCode::BadRequest,
                "the logo: at most 7680 × 4320 pixels",
            ));
        }
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| api(ErrorCode::Internal, format!("the logo: {e}")))?;
        let path = self.logo_path();
        let tmp = path.with_extension("png.tmp");
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
            .and_then(|()| std::fs::write(&tmp, &png))
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| api(ErrorCode::Internal, format!("the logo: {e}")))?;
        *lock(&self.logo) = Some(MosaicLogo {
            hash: logo_hash(&png),
            width: img.width(),
            height: img.height(),
        });
        {
            let mut lp = lock(&self.logo_push);
            lp.tried.clear();
            lp.refused.clear();
        }
        self.kick.notify_one();
        self.announce(site);
        Ok(())
    }

    /// `DELETE /mosaic/logo`: no logo pushed any more (the boxes keep the one they have).
    pub fn delete_logo(&self, site: &Site) -> Result<(), ApiError> {
        self.require_managed()?;
        if lock(&self.logo).take().is_none() {
            return Err(api(ErrorCode::NotFound, "no logo"));
        }
        let _ = std::fs::remove_file(self.logo_path());
        self.announce(site);
        Ok(())
    }

    /// Puts the site's logo on every box online that keeps media and doesn't have it (`PUT
    /// media/logo.png`, [`mosaic_box::LOGO_MEDIA`]; what it has is asked first, by hash): its
    /// screens show it as soon as it is whole (blocking). A box that refused it is tried
    /// again after [`LOGO_RETRY`]; the first refusal is the logo's problem.
    fn push_logo(&self, site: &Site) {
        let Some(info) = lock(&self.logo).clone() else {
            lock(&self.logo_push).problem = None;
            return;
        };
        let Some(png) = self.logo_png() else { return };
        let info = &info;
        let png = &png[..];
        // Only a box that keeps media (R9 X2-2): what each said it can do, last read.
        let keeps: Vec<String> = lock(&self.live)
            .iter()
            .filter(|(_, l)| keeps_media(l.info.as_ref()) == Some(true))
            .map(|(fp, _)| fp.clone())
            .collect();
        // One that doesn't isn't a failure (one before it said so is forgotten).
        lock(&self.logo_push)
            .refused
            .retain(|fp, _| keeps.contains(fp));
        let targets: Vec<(String, String)> = {
            let s = lock(&self.store);
            let lp = lock(&self.logo_push);
            lock(&self.candidates)
                .iter()
                .filter(|c| {
                    keeps.contains(&c.device.fingerprint)
                        && matches!(
                            c.device.health,
                            DeviceHealth::Online | DeviceHealth::NeedsAttention
                        )
                        && s.boxes
                            .get(&c.device.fingerprint)
                            .and_then(|b| b.logo.as_ref())
                            != Some(&info.hash)
                        && lp
                            .tried
                            .get(&c.device.fingerprint)
                            .is_none_or(|t| t.elapsed() >= LOGO_RETRY)
                })
                .map(|c| (c.device.fingerprint.clone(), c.device.name.clone()))
                .collect()
        };
        let sha = {
            use sha2::Digest;
            let d = sha2::Sha256::digest(png);
            d.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let mut failed = None;
        for (fp, name) in targets {
            let r = self.target(site, &fp).and_then(|t| {
                let c = t.client();
                let has = c
                    .media()?
                    .media
                    .iter()
                    .any(|m| m.name == mosaic_box::LOGO_MEDIA && m.sha256 == sha);
                if !has {
                    c.put_media(mosaic_box::LOGO_MEDIA, png)?;
                }
                Ok(())
            });
            match r {
                Ok(()) => {
                    lock(&self.logo_push).refused.remove(&fp);
                    let mut s = lock(&self.store);
                    let b = s.boxes.entry(fp).or_default();
                    b.logo = Some(info.hash.clone());
                    let _ = self.save(&s);
                }
                Err(e) => {
                    tracing::warn!("mosaic: the logo wasn't put on {name}: {e}");
                    let text = format!("{name} didn't take the logo: {e}");
                    let mut lp = lock(&self.logo_push);
                    lp.tried.insert(fp.clone(), Instant::now());
                    lp.refused.insert(fp, text.clone());
                    failed.get_or_insert(text);
                }
            }
        }
        lock(&self.logo_push).problem = failed;
    }

    /// `409` for a machine that runs a Vesper server.
    fn not_vesper(&self, site: &Site, own_name: &str, d: &SiteDevice) -> Result<(), ApiError> {
        if self.evidence(&site.devices()).runs_vesper(d, own_name) {
            return Err(api(
                ErrorCode::Conflict,
                "this machine runs a Vesper server: its screens are driven by Vesper's own outputs (Configure Screens), not by Mosaic",
            ));
        }
        Ok(())
    }

    /// This machine's IDN Node's fingerprint (blocking: connects to it the first time).
    pub fn own_node(&self) -> Option<String> {
        self.nodes.own()
    }

    /// The site's media library over this machine's IDN Node's link, the one the server hosts
    /// ([`Nodes::link_library`]; blocking).
    pub fn link_library(&self, timeout: Duration) -> std::io::Result<idn_library::Library> {
        self.nodes.link_library(timeout)
    }

    /// Opens a stream to the site's Codex over this machine's IDN Node's link
    /// ([`Nodes::open_codex_stream`]).
    pub fn open_codex_stream(&self, bulk: bool) -> vesper_codex::link_stream::LinkOpening {
        self.nodes.open_codex_stream(bulk)
    }

    /// Serves `library` to the site over this machine's IDN Node's link
    /// ([`Nodes::serve_library_on_link`]; blocking).
    pub fn serve_library_on_link(
        &self,
        library: &Arc<idn_library::server::LibraryServer>,
    ) -> std::io::Result<()> {
        self.nodes.serve_library_on_link(library)
    }

    /// Offers link service `name` (bulk) from this machine's IDN Node, the one the server
    /// hosts ([`Nodes::serve_link`]; blocking).
    pub fn serve_link(&self, name: &'static str, handler: node::LinkService) -> Result<(), String> {
        self.nodes
            .serve_link(name, vesper_idn_host::StreamClass::Bulk, handler)
    }

    /// This machine's IDN Node (the one the server hosts) joins its site's link with enrolment
    /// token `token`, handed over by the site's server ([`Nodes::enrol_link`]; blocking).
    pub fn enrol_link(&self, token: &str) -> Result<(), String> {
        self.nodes.enrol_link(token)
    }

    /// The connection to this machine's IDN Node (`None`: no Node here, or not reached), for
    /// Transept's engine.
    pub fn machine_node(&self) -> Option<Arc<idn_open_protocol::node::Node>> {
        self.nodes.doctor_node()
    }

    /// Whether this machine is to have an IDN Node, there now or not ([`Nodes::awaited`]).
    pub fn node_awaited(&self) -> bool {
        self.nodes.awaited()
    }

    /// What is wrong on this machine now, by the IDN Node this server hosts
    /// ([`Nodes::faults`]; blocking).
    pub fn node_faults(&self) -> Vec<vesper_idn_host::Fault> {
        self.nodes.faults()
    }

    /// Vesper box `from` (its fingerprint, checked by the Codex link) said which IDN Node is
    /// its machine's: that machine isn't a display box while the box keeps reporting
    /// ([`VESPER_GONE`]). One Node per box: a new one replaces the box's last.
    pub fn note_vesper_node(&self, from: &str, node: &str, name: &str) {
        let node = node.trim();
        if node.is_empty() || node.len() > 128 || from.is_empty() {
            return;
        }
        let now = unix_now();
        let mut s = lock(&self.store);
        let gone = VESPER_GONE.as_secs();
        let before = s.vesper_boxes.len();
        s.vesper_boxes.retain(|_, v| v.seen + gone > now);
        let was = s.vesper_boxes.get(from).cloned();
        let entry = VesperNode {
            node: node.to_string(),
            name: name.to_string(),
            seen: now,
        };
        // Saved when it changes, and once a minute for its time.
        let save = before != s.vesper_boxes.len()
            || was
                .as_ref()
                .is_none_or(|w| w.node != entry.node || w.name != entry.name || w.seen + 60 <= now);
        s.vesper_boxes.insert(from.to_string(), entry);
        if save {
            let _ = self.save(&s);
        }
    }

    /// A Launcher reported (`from`: the address the report came from): its machine's roles,
    /// and its Vesper Mosaic box ([`Mosaic::note_mosaic_display`]). A machine whose
    /// display box role is gone and whose report carries no box (the Launcher's `mosaicOff`)
    /// is no longer claiming one: its claim goes ([`Mosaic::drop_claim`]). A report that has the
    /// role but no box (the box didn't answer the Launcher in time) changes nothing.
    pub fn note_launcher_report(
        &self,
        r: &protocol::LauncherReport,
        from: Option<std::net::IpAddr>,
    ) {
        self.note_launcher(&r.machine_name, &r.roles);
        if let Some(md) = &r.mosaic_display {
            self.note_mosaic_display(&r.machine_id, md, from);
        } else if !r.roles.iter().any(|x| x == "display") {
            self.drop_claim(&r.machine_id);
        }
    }

    /// Machine `machine_id` no longer claims a Vesper Mosaic box: its Launcher's claims
    /// go (the kept one and this run's), so its box is no longer listed through them. What is
    /// kept for the box itself (its screens, walls, the machine it was bound to) stays, as for
    /// any box that went offline: the box is found again with all of it if the role comes back.
    pub fn drop_claim(&self, machine_id: &str) {
        let machine_id = machine_id.trim();
        lock(&self.recent_launchers).retain(|(m, _), _| m != machine_id);
        let mut s = lock(&self.store);
        if s.launchers.remove(machine_id).is_some() {
            let _ = self.save(&s);
            drop(s);
            self.kick.notify_one();
        }
    }

    /// Machine `machine_id`'s Launcher reported its Vesper Mosaic box (`from`: where
    /// the report came from). Only a claim: the Launcher's key proves the machine, not the
    /// box's fingerprint (R9 A2-2). The claim is kept, and the box is reached through it only
    /// where that can't take another machine's box ([`Mosaic::refresh`]); its screens and walls
    /// follow it from another fingerprint ([`Store::rekey`]) once the box itself, over its own
    /// pinned site certificate, says it is that machine's ([`Mosaic::confirm_claim`]).
    pub fn note_mosaic_display(
        &self,
        machine_id: &str,
        md: &protocol::LauncherMosaicDisplay,
        from: Option<std::net::IpAddr>,
    ) {
        let Some(fp) = md
            .fingerprint
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty() && f.len() <= 128)
        else {
            return;
        };
        let machine_id = machine_id.trim();
        if machine_id.is_empty() || machine_id.len() > 128 {
            return;
        }
        let now = unix_now();
        let entry = StoredLauncher {
            fingerprint: fp.to_string(),
            port: if md.port == 0 {
                mosaic_box::HTTPS_PORT
            } else {
                md.port
            },
            version: md.version.chars().take(64).collect(),
            address: from.map(|a| a.to_string()),
            seen: now,
        };
        {
            let mut r = lock(&self.recent_launchers);
            r.retain(|_, l| l.seen + VESPER_GONE.as_secs() > now);
            r.insert((machine_id.to_string(), fp.to_string()), entry.clone());
        }
        {
            let mut s = lock(&self.store);
            let was = s.launchers.insert(machine_id.to_string(), entry.clone());
            // Saved when it changes, and once a minute for its time.
            let changed = was.as_ref().is_none_or(|w| {
                w.fingerprint != entry.fingerprint
                    || w.port != entry.port
                    || w.version != entry.version
                    || w.address != entry.address
                    || w.seen + 60 <= now
            });
            if changed {
                let _ = self.save(&s);
            }
        }
        if was_new_box(&self.candidates, fp) {
            self.kick.notify_one();
        }
    }

    /// Box `fp`, read over its own pinned certificate as the box machine `claimed`'s Launcher
    /// reported, said it is machine `said`'s (`GET box`). The same machine: the claim is
    /// confirmed (the box is bound to that machine, and what was kept for the machine under
    /// another fingerprint follows it, [`Store::rekey`]); `true`. Another: the claim is put after other claims for [`CLAIM_RETRY`]
    /// and the box no longer counts as that machine's; `false` (it is still driven by its
    /// fingerprint, as before claims: R10 X1-1).
    fn confirm_claim(&self, site: &Site, fp: &str, claimed: &str, said: &str) -> bool {
        if said.trim() != claimed {
            let first = lock(&self.refused_claims)
                .insert(claimed.to_string(), (fp.to_string(), Instant::now()))
                .is_none_or(|(f, _)| f != fp);
            if first {
                tracing::warn!(machine = %claimed, box = %fp, says = %said, "mosaic: a Launcher reported a display box that says it is another machine's: driven by its fingerprint, its screens don't follow it to another one");
            }
            let mut s = lock(&self.store);
            if let Some(b) = s.boxes.get_mut(fp)
                && b.machine_id.as_deref() == Some(claimed)
            {
                b.machine_id = None;
                let _ = self.save(&s);
            }
            return false;
        }
        if lock(&self.store)
            .boxes
            .get(fp)
            .is_some_and(|b| b.machine_id.as_deref() == Some(claimed))
        {
            return true;
        }
        let online: Vec<String> = site
            .devices()
            .into_iter()
            .filter(|d| {
                matches!(
                    d.health,
                    DeviceHealth::Online | DeviceHealth::NeedsAttention
                )
            })
            .map(|d| d.fingerprint)
            .collect();
        let moved = {
            let mut s = lock(&self.store);
            let before = s.boxes.get(fp).map(|b| b.machine_id.clone());
            // Tried on every confirmation until it is bound: the old fingerprint may have gone
            // offline since (R10 B4-3).
            let moved = s.rekey(claimed, fp, |old| online.iter().any(|f| f == old));
            let after = s.boxes.get(fp).map(|b| b.machine_id.clone());
            if moved.is_some() || before != after {
                let _ = self.save(&s);
            }
            moved
        };
        if let Some(old) = moved {
            tracing::info!(machine = %claimed, from = %old, to = %fp, "mosaic: a Launcher's display box has a new fingerprint: its screens and walls follow it");
            self.drop_tokens(&old);
            lock(&self.live).remove(&old);
        }
        true
    }

    /// A Launcher reported the roles of machine `machine_name`: with the display role (and no
    /// presentation server), the machine no longer runs Vesper unless it is heard from live.
    pub fn note_launcher(&self, machine_name: &str, roles: &[String]) {
        let name = machine_name.trim().to_lowercase();
        if name.is_empty() {
            return;
        }
        let display =
            roles.iter().any(|r| r == "display") && !roles.iter().any(|r| r == "presentation");
        let mut m = lock(&self.display_roles);
        m.retain(|_, t| t.elapsed() < VESPER_GONE);
        if display {
            m.insert(name, Instant::now());
        } else {
            m.remove(&name);
        }
    }

    /// What says which of `devices` run a Vesper server ([`VesperEvidence`]).
    fn evidence(&self, devices: &[SiteDevice]) -> VesperEvidence {
        let now = unix_now();
        let mut ev = VesperEvidence::default();
        for d in devices {
            if !crate::site::is_vesper_box(&d.kind, &d.name) || d.health == DeviceHealth::Removed {
                continue;
            }
            let Some(n) = d
                .name
                .strip_suffix(&format!(" ({})", protocol::PRODUCT_NAME))
                .map(|n| n.trim().to_string())
            else {
                continue;
            };
            let live = d.health != DeviceHealth::Offline;
            let recent = live
                || d.last_seen
                    .as_deref()
                    .and_then(unix_of)
                    .is_some_and(|t| t + VESPER_GONE.as_secs() > now);
            if live {
                ev.names_live.push(n.clone());
            }
            if recent {
                ev.names.push(n);
            }
        }
        for v in lock(&self.store).vesper_boxes.values() {
            if v.seen + VESPER_GONE.as_secs() > now {
                ev.nodes.push(v.node.clone());
            }
            if v.seen + VESPER_LIVE.as_secs() > now {
                ev.nodes_live.push(v.node.clone());
            }
        }
        // This server's own Node.
        if let Some(own) = self.nodes.own() {
            ev.nodes.push(own.clone());
            ev.nodes_live.push(own);
        }
        ev.display_boxes = lock(&self.display_roles)
            .iter()
            .filter(|(_, t)| t.elapsed() < VESPER_GONE)
            .map(|(n, _)| n.clone())
            .collect();
        ev
    }

    fn save(&self, s: &Store) -> Result<(), ApiError> {
        let r = (|| {
            if let Some(d) = self.path.parent() {
                std::fs::create_dir_all(d)?;
            }
            let tmp = self.path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
            std::fs::rename(&tmp, &self.path)
        })();
        r.map_err(|e: std::io::Error| api(ErrorCode::Internal, format!("mosaic.json: {e}")))
    }

    /// This server manages the site's displays (it runs the Site Manager).
    pub fn managed(&self) -> bool {
        self.managed.load(Ordering::Acquire)
    }

    /// `409` unless this server manages the displays.
    pub fn require_managed(&self) -> Result<(), ApiError> {
        if self.managed() {
            Ok(())
        } else {
            Err(api(
                ErrorCode::Conflict,
                "the site's displays are managed on the site's server",
            ))
        }
    }

    /// Looks at the site's devices again (blocking: the Site Manager). Notes the address each
    /// machine asked to join from.
    pub fn refresh(&self, site: &Site, own_name: &str) {
        let managed = site.handle().is_some();
        self.managed.store(managed, Ordering::Release);
        if !managed {
            lock(&self.candidates).clear();
            lock(&self.machines).clear();
            lock(&self.maybe_displays).clear();
            return;
        }
        let devices = site.devices();
        let evidence = self.evidence(&devices);
        let reported = site.node_addresses();
        let refused = {
            let mut r = lock(&self.refused_claims);
            r.retain(|_, (_, t)| t.elapsed() < CLAIM_RETRY);
            r.clone()
        };
        // The machines whose IDN Node is live in the site.
        let live: Vec<String> = devices
            .iter()
            .filter(|d| {
                matches!(
                    d.health,
                    DeviceHealth::Online | DeviceHealth::NeedsAttention
                )
            })
            .map(|d| d.fingerprint.clone())
            .collect();
        let recent: Vec<(String, StoredLauncher)> = lock(&self.recent_launchers)
            .iter()
            .map(|((m, _), l)| (m.clone(), l.clone()))
            .collect();
        let mut store = lock(&self.store);
        let launchers = store.claims(&recent, &refused, &live, unix_now());
        let mut out = Vec::new();
        let mut others = Vec::new();
        let mut probes = Vec::new();
        let mut maybe = Vec::new();
        for d in devices {
            if d.health == DeviceHealth::Removed {
                continue;
            }
            let runs_vesper = evidence.runs_vesper(&d, own_name);
            let bound = store
                .boxes
                .get(&d.fingerprint)
                .is_some_and(|b| b.machine_id.is_some());
            // A machine whose Launcher reports Vesper Mosaic is a display box (its
            // Launcher's role keeps the Vesper server off there). A claim the box hasn't
            // confirmed yet counts only for a machine that is nothing else: not bound to
            // another machine, no Vesper server (R9 A2-2: one machine's Launcher can't take
            // another's box).
            let claim = launchers.get(&d.fingerprint);
            let launcher = claim
                .filter(|cl| cl.confirmed || !(bound || runs_vesper))
                .map(|cl| (cl.machine.clone(), cl.launcher.clone()));
            // Bound to another machine: the box may still confirm the claim when read through
            // it (R10 B4-1).
            if launcher.is_none()
                && !runs_vesper
                && d.health != DeviceHealth::Offline
                && let Some(cl) = claim
            {
                probes.push((
                    d.fingerprint.clone(),
                    cl.machine.clone(),
                    cl.launcher.clone(),
                ));
            }
            // A machine with no Vesper program on it may be a display driven through the site.
            // One away is listed as long as a box whose Launcher went quiet.
            let other = claim.is_none() && !bound && !runs_vesper && !d.built_in && d.pc.is_none();
            let display = other && store.boxes.get(&d.fingerprint).is_some_and(|b| b.display);
            let away = d.health == DeviceHealth::Offline;
            if other && !display && !away {
                let linked = d.connections.contains(&protocol::DeviceConnection::Link);
                maybe.push((d.fingerprint.clone(), linked));
            }
            let here = !away
                || d.last_seen
                    .as_deref()
                    .and_then(unix_of)
                    .is_some_and(|t| t + VESPER_GONE.as_secs() > unix_now());
            match launcher {
                Some(launcher) => out.push(Candidate {
                    twin: claim.and_then(|cl| cl.twin.clone()),
                    launcher: Some(launcher),
                    reported: reported.get(&d.fingerprint).map(|a| a.to_string()),
                    device: d,
                }),
                None if display && here => out.push(Candidate {
                    twin: None,
                    launcher: None,
                    reported: None,
                    device: d,
                }),
                None if !runs_vesper && d.node => others.push(MosaicMachine {
                    machine: d.fingerprint.clone(),
                    name: d.name.clone(),
                    health: d.health,
                }),
                None => {}
            }
        }
        // Where each asked to join from (the site's recent events).
        let mut noted = false;
        for e in site.recent_events(500) {
            if let (Some(fp), Some(addr)) = (&e.fingerprint, &e.address)
                && out.iter().any(|c| &c.device.fingerprint == fp)
            {
                let b = store.boxes.entry(fp.clone()).or_default();
                if b.joined_from.is_none() {
                    b.joined_from = Some(addr.clone());
                    noted = true;
                }
            }
        }
        if noted {
            let _ = self.save(&store);
        }
        out.sort_by_key(|c| c.device.name.to_lowercase());
        *lock(&self.candidates) = out;
        *lock(&self.probes) = probes;
        *lock(&self.maybe_displays) = maybe;
        others.sort_by_key(|m| m.name.to_lowercase());
        *lock(&self.machines) = others;
    }

    /// A box's token, issued or renewed through the Site Manager (blocking): for `engine`
    /// (Vesper Mosaic: [`mosaic_box::AUDIENCE`]; a display driven through the site:
    /// [`client::DISPLAY_ENGINE`]), for that box's fingerprint alone.
    /// A token kept from another site (this server's site made again, or restored from a
    /// backup) is never sent: its `site` ([`token_is_for_site`]) must be this site's.
    fn token(&self, site: &Site, engine: &str, machine: &str) -> Result<String, String> {
        let key = format!("{engine} {machine}");
        let h = site
            .handle()
            .ok_or("the site's Site Manager isn't running here")?;
        let site_id = h.authority().site_id();
        if let Some((t, until)) = lock(&self.tokens).get(&key)
            && until.saturating_duration_since(Instant::now()) > TOKEN_RENEW
            && token_is_for_site(t, &site_id)
        {
            return Ok(t.clone());
        }
        let aud = TokenAud {
            engine: engine.into(),
            machine: Some(machine.to_string()),
        };
        let v = h
            .issue_token(TOKEN_USER, &aud, "control", Some(TOKEN_TTL))
            .map_err(|e| format!("no token for the box: {e}"))?;
        let t = v["token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .ok_or("no token for the box")?
            .to_string();
        lock(&self.tokens).insert(key, (t.clone(), Instant::now() + TOKEN_TTL));
        Ok(t)
    }

    /// Forgets a box's tokens (a new one is issued next).
    fn drop_tokens(&self, machine: &str) {
        let suffix = format!(" {machine}");
        lock(&self.tokens).retain(|k, _| !k.ends_with(&suffix));
    }

    /// Where a managed box is reached (over the site's link), its token, and for its link token
    /// its address and how its certificate is checked (only its own LAN certificate,
    /// `lan_client_config`), or why not (blocking).
    fn target<'s>(&self, site: &'s Site, machine: &str) -> Result<Target<'s>, String> {
        let c = lock(&self.candidates)
            .iter()
            .find(|c| c.device.fingerprint == machine)
            .cloned()
            .ok_or("not a display box of the site")?;
        let Some((launcher_machine, launcher)) = c.launcher.clone() else {
            return Err(NOT_ON_A_DISPLAY.into());
        };
        if c.device.health == DeviceHealth::Offline {
            return Err("offline in the site".into());
        }
        let (info, reported) = {
            let live = lock(&self.live);
            let l = live.get(machine);
            (l.and_then(|l| l.info.clone()), reported_of(&c, l))
        };
        let addressed = {
            let s = lock(&self.store);
            address_of(s.boxes.get(machine), reported)
        };
        let tls = site
            .handle()
            .and_then(|h| h.authority().lan_client_config(machine).ok())
            .map(Arc::new);
        Ok(Target {
            link: client::SiteLink {
                site,
                machine: machine.to_string(),
            },
            base: addressed
                .as_ref()
                .map(|(a, _)| client::base_url_on(a, launcher.port)),
            token: self.token(site, mosaic_box::AUDIENCE, machine)?,
            tls,
            info,
            launcher_machine,
            tried: addressed.filter(|(_, from)| *from != MosaicAddressFrom::Admin),
        })
    }

    /// Whether the listed box `machine` is a display driven through the site.
    fn via_site(&self, machine: &str) -> bool {
        lock(&self.candidates)
            .iter()
            .any(|c| c.device.fingerprint == machine && c.launcher.is_none())
    }

    /// Display `machine` through the site, or why not (blocking: its token).
    fn display<'a>(
        &'a self,
        site: &'a Site,
        machine: &'a str,
    ) -> Result<client::DisplayClient<'a>, String> {
        let offline = lock(&self.candidates)
            .iter()
            .any(|c| c.device.fingerprint == machine && c.device.health == DeviceHealth::Offline);
        if offline {
            return Err("offline in the site".into());
        }
        Ok(client::DisplayClient {
            nodes: &*self.nodes,
            site,
            machine,
            token: self.token(site, client::DISPLAY_ENGINE, machine)?,
        })
    }

    /// The machines to ask now whether they are displays driven through the site, each at most
    /// every [`PROBE_EVERY`], and at once when it comes onto the site's link (it can't answer
    /// before); [`Mosaic::sync_box`] asks them.
    fn displays_to_ask(&self) -> Vec<String> {
        let maybe = lock(&self.maybe_displays).clone();
        let mut asked = lock(&self.asked_displays);
        asked.retain(|fp, (at, linked)| {
            at.elapsed() < PROBE_EVERY && maybe.iter().any(|(f, l)| f == fp && l == linked)
        });
        let mut due = Vec::new();
        for (fp, linked) in maybe {
            if !asked.contains_key(&fp) {
                asked.insert(fp.clone(), (Instant::now(), linked));
                due.push(fp);
            }
        }
        due
    }

    /// Notes whether `machine` is a display driven through the site: the next round, run at
    /// once, lists it or no longer does. What is kept for it stays either way.
    fn note_display(&self, machine: &str, is: bool) {
        let mut s = lock(&self.store);
        if s.boxes.get(machine).is_some_and(|b| b.display) == is {
            return;
        }
        s.boxes.entry(machine.to_string()).or_default().display = is;
        let _ = self.save(&s);
        drop(s);
        tracing::info!(machine, is, "mosaic: a display driven through the site");
        self.kick.notify_one();
    }

    /// Reads a display driven through the site, or asks a machine whether it is one, and sets
    /// each screen's feed that isn't as Vesper wants it (blocking).
    fn sync_display(&self, site: &Site, machine: &str) {
        let started = Instant::now();
        let listed = self.via_site(machine);
        let display = self.display(site, machine);
        let read = match &display {
            Ok(d) => d.screens(),
            Err(e) => Err(client::DisplayError::Failed(e.clone())),
        };
        match &read {
            Ok(_) => self.note_display(machine, true),
            Err(client::DisplayError::NoService) => self.note_display(machine, false),
            Err(client::DisplayError::TokenRefused(_)) => self.drop_tokens(machine),
            Err(client::DisplayError::Failed(_)) => {}
        }
        if !listed {
            return;
        }
        let mut outcomes: Vec<(u32, Option<String>)> = Vec::new();
        let read = match (display, read) {
            (Ok(d), Ok(mut screens)) => {
                let wanted: Vec<(u32, String)> = {
                    let s = lock(&self.store);
                    s.boxes
                        .get(machine)
                        .map(|b| {
                            b.screens
                                .iter()
                                .filter_map(|(n, sc)| {
                                    Some((*n, self.source_of(&s, sc.feed.as_ref()?)))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                for (n, source) in wanted {
                    let Some(sc) = screens.iter_mut().find(|s| s.number == n) else {
                        continue;
                    };
                    let mut refused = None;
                    if sc.feed != source {
                        match d.feed(n, &source) {
                            Ok(()) => sc.feed = source,
                            Err(e) => refused = Some(e),
                        }
                    }
                    outcomes.push((n, refused));
                }
                Ok(screens)
            }
            (_, Err(e)) => Err(String::from(e)),
            (Err(e), Ok(_)) => Err(e),
        };
        let mut live = lock(&self.live);
        let l = live.entry(machine.to_string()).or_default();
        l.reachable = read.is_ok();
        match read {
            Ok(screens) => {
                l.problem = None;
                // This round sent what was kept for it.
                l.waiting.clear();
                l.screens = screens;
            }
            Err(e) => l.problem = Some(e),
        }
        l.note_outcomes(outcomes, started);
    }

    /// The source a feed shows now: a channel on its router is the router's source
    /// (`HOST (Channel Main)`), else the channel's own source.
    fn source_of(&self, store: &Store, feed: &MosaicFeed) -> String {
        resolve(store, &lock(&self.routing), &*self.nodes, feed)
    }

    /// Keeps the channels' routers on this server's IDN Node (`routers.list`, through the Site
    /// Manager): sent when the channels changed or the Node is new; a refusal is tried again
    /// after [`ROUTERS_RETRY`] (blocking). Without a Node here channels stay resolved per screen.
    fn sync_routers(&self, site: &Site) {
        let want = wanted_routers(&lock(&self.store));
        let Some(host) = self.nodes.own() else {
            *lock(&self.routing) = Routing::default();
            return;
        };
        {
            let r = lock(&self.routing);
            let same =
                r.host.as_deref() == Some(host.as_str()) && r.applied.as_ref() == Some(&want);
            // Nothing to put there, and nothing put there by this run: the Node's own routers
            // are left alone.
            let nothing = want.is_empty() && r.applied.is_none();
            let waiting = r
                .tried
                .as_ref()
                .is_some_and(|(w, at)| w == &want && at.elapsed() < ROUTERS_RETRY);
            if same || nothing || waiting {
                return;
            }
        }
        // Sending the list puts every router back to the sources in it (the IDN maintainers,
        // 2026-11-26): it always carries each channel's current source (`want`, from the
        // store), and at this run's start it isn't sent when the Node's report already shows
        // the same list (routes made before are in it).
        let list = routers_list(&want);
        let fresh = lock(&self.routing).applied.is_none();
        if fresh
            && let Some(has) = self.nodes.report(site, &host).and_then(|r| {
                r.child("routers")
                    .and_then(|x| x.attr("list"))
                    .map(str::to_string)
            })
            && same_routers(&has, &list)
        {
            *lock(&self.routing) = Routing {
                host: Some(host),
                applied: Some(want),
                problem: None,
                tried: None,
            };
            return;
        }
        let mut settings = serde_json::Map::new();
        settings.insert("routers.list".into(), list.into());
        let r = self.nodes.apply(site, &host, settings);
        let mut ro = lock(&self.routing);
        match r {
            Ok(()) => {
                *ro = Routing {
                    host: Some(host),
                    applied: Some(want),
                    problem: None,
                    tried: None,
                };
            }
            Err(e) => {
                tracing::warn!("mosaic: the channels' routers weren't set: {e}");
                // The routers as they were may be gone with the Node (or point at old
                // sources): screens get each channel's source itself until the list is taken.
                ro.host = Some(host);
                ro.applied = None;
                ro.problem = Some(format!(
                    "The channels' routers on this server's IDN Node weren't set ({e}): each screen gets the channel's source itself"
                ));
                ro.tried = Some((want, Instant::now()));
            }
        }
    }

    /// Points a channel's router at `source` (`routers.route`, one change for every screen
    /// following it); `Ok(false)`: the channel isn't on a router (blocking).
    fn route(&self, site: &Site, id: &str, source: &str) -> Result<bool, String> {
        let router = {
            let r = lock(&self.routing);
            let Some(applied) = &r.applied else {
                return Ok(false);
            };
            match applied.iter().find(|(_, (ch, _))| ch == id) {
                Some((name, _)) => (name.clone(), r.host.clone().unwrap_or_default()),
                None => return Ok(false),
            }
        };
        if !routable(source) {
            // Can't be written in the setting: off its router ([`Mosaic::sync_routers`]).
            return Ok(false);
        }
        let mut settings = serde_json::Map::new();
        settings.insert(
            "routers.route".into(),
            format!("{}={source}", router.0).into(),
        );
        if let Err(e) = self.nodes.apply(site, &router.1, settings) {
            // Screens get the channels' sources themselves until the list is taken again (the
            // next round sends it, with this source).
            tracing::warn!("mosaic: the channel's router didn't take its new source: {e}");
            let mut ro = lock(&self.routing);
            ro.applied = None;
            ro.tried = None;
            ro.problem = Some(format!(
                "The channels' routers on this server's IDN Node didn't take a change ({e}): each screen gets the channel's source itself"
            ));
            return Err(e);
        }
        if let Some(a) = lock(&self.routing).applied.as_mut()
            && let Some(e) = a.get_mut(&router.0)
        {
            e.1 = source.to_string();
        }
        Ok(true)
    }

    /// Hands display box `machine`, not on the site's link yet, the token its IDN Node joins
    /// the link with (`docs/REMOTE-ACCESS-PLAN.md`, L3b): `POST link`, the one call straight
    /// to the box's address (it can't be reached over the link before it has joined it). A
    /// token the box didn't answer for is sent again each round (the next address tried) for
    /// [`PENDING_LINK_TOKEN`]; else a new one from [`Site::machine_link_token`] (none within
    /// its retry time). A token the box took (`202`: it joins in the background) isn't sent
    /// again: until the next one, the box's `GET link` says how its join went. Whether the box
    /// answered at its address (`None`: nothing was asked), and why it isn't on the link, if
    /// it said or didn't answer (blocking).
    fn link_box(
        &self,
        site: &Site,
        machine: &str,
        t: &Target<'_>,
    ) -> (Option<bool>, Option<String>) {
        let pending = lock(&self.link_tokens)
            .get(machine)
            .filter(|(_, at)| at.elapsed() < PENDING_LINK_TOKEN)
            .map(|(tk, _)| tk.clone());
        let token = match pending {
            Some(tk) => Some(tk),
            None => {
                let name = lock(&self.candidates)
                    .iter()
                    .find(|x| x.device.fingerprint == machine)
                    .map(|x| x.device.name.clone())
                    .unwrap_or_else(|| machine.chars().take(12).collect());
                match site.machine_link_token(machine, &name, None) {
                    Some(tk) => {
                        lock(&self.link_tokens)
                            .insert(machine.to_string(), (tk.clone(), Instant::now()));
                        Some(tk)
                    }
                    None => {
                        lock(&self.link_tokens).remove(machine);
                        None
                    }
                }
            }
        };
        let Some(token) = token else {
            // No token to send: one the box took lately is still joining, or its join failed.
            let taken = lock(&self.link_taken)
                .get(machine)
                .is_some_and(|at| at.elapsed() < PENDING_LINK_TOKEN);
            if !taken || t.base.is_none() {
                return (None, None);
            }
            return match t.client().link_state() {
                Ok(st) => (Some(true), link_why(&st)),
                // An older box (no `GET link`), or not answering now: nothing more to say.
                Err(e) => {
                    tracing::debug!(machine, "Mosaic: the display box's link state: {e}");
                    (None, None)
                }
            };
        };
        if t.base.is_none() {
            return (
                None,
                Some("its address isn't known yet: set it in Vesper Site Manager ▸ Devices".into()),
            );
        }
        match t.client().link(&token) {
            Ok(st) => {
                // Taken (`202`, or an older box's `200` after its join): never sent again.
                lock(&self.link_tokens).remove(machine);
                lock(&self.link_taken).insert(machine.to_string(), Instant::now());
                let why = link_why(&st);
                match &why {
                    None => tracing::info!(
                        machine,
                        connected = st.connected,
                        "Mosaic: the display box joined the site's link"
                    ),
                    Some(why) => tracing::info!(
                        machine,
                        "Mosaic: the display box took its link token: {why}"
                    ),
                }
                (Some(true), why)
            }
            Err(client::LinkRefusal::NoAnswer(e)) => {
                tracing::warn!(
                    machine,
                    "Mosaic: the display box's link token didn't reach it: {e}"
                );
                (
                    Some(false),
                    Some(format!("its link token didn't reach it: {e}")),
                )
            }
            Err(client::LinkRefusal::Refused(e)) => {
                lock(&self.link_tokens).remove(machine);
                tracing::warn!(
                    machine,
                    "Mosaic: the display box didn't take its link token: {e}"
                );
                (
                    Some(true),
                    Some(format!("it didn't take its link token: {e}")),
                )
            }
        }
    }

    /// Reads one box over the site's link and sets what isn't as Vesper wants it; a box not on
    /// the link yet is handed its link token ([`Mosaic::link_box`]) (blocking). What it found
    /// is merged into the box's live entry at the end: a change made through the API
    /// meanwhile keeps its outcome.
    fn sync_box(&self, site: &Site, machine: &str) {
        // A display driven through the site, or a machine to ask whether it is one: no box of
        // a Launcher's.
        let of_launcher = lock(&self.candidates)
            .iter()
            .any(|c| c.device.fingerprint == machine && c.launcher.is_some());
        if !of_launcher {
            return self.sync_display(site, machine);
        }
        let started = Instant::now();
        let mut reachable = false;
        let problem: Option<String>;
        let mut read: Option<Vec<client::ScreenState>> = None;
        // What the box said: what it is, its site address, its remembered sites and notice.
        #[allow(clippy::type_complexity)]
        let mut said: Option<(
            Option<BoxInfo>,
            Option<String>,
            Vec<protocol::IdnSite>,
            Option<protocol::IdnSiteNotice>,
        )> = None;
        // The address read (not an admin's), and whether the box answered there.
        let mut tried: Option<((String, MosaicAddressFrom), bool)> = None;
        // Each screen Vesper keeps: `Some`: what it refused; `None`: as Vesper wants it.
        let mut outcomes: Vec<(u32, Option<String>)> = Vec::new();
        // `Some`: the box was read through its Launcher's claim (`Some(what it said)`: it says
        // it is another machine's).
        let mut other_machine: Option<Option<String>> = None;
        match self.target(site, machine) {
            Err(e) => problem = Some(e),
            Ok(mut t) => {
                let mut first = t.client().state();
                // Not on the site's link yet: its link token, straight to its address (the
                // address tried is the one noted).
                if let Err(e) = &mut first
                    && e.not_on_link
                {
                    let (answered, why) = self.link_box(site, machine, &t);
                    tried = t.tried.take().zip(answered);
                    if let Some(why) = why {
                        e.message = format!("{}: {why}", e.message);
                    }
                }
                // A box read for the first time: what it can do decides what is sent.
                let state = match first {
                    Ok(st) if t.info.is_none() && st.info.is_some() => {
                        t.info = st.info.clone();
                        Ok(st)
                    }
                    other => other,
                };
                // The box confirms the Launcher's claim on it (R9 A2-2). One it doesn't is not
                // confirmed: nothing follows the box from another fingerprint, and it is driven
                // by its own fingerprint as before claims (R10 X1-1).
                if let Ok(st) = &state
                    && let Some(i) = &st.info
                {
                    other_machine = Some(
                        (!self.confirm_claim(site, machine, &t.launcher_machine, &i.machine))
                            .then(|| i.machine.trim().chars().take(128).collect()),
                    );
                }
                let c = t.client();
                match state {
                    Err(e) => {
                        problem = Some(e.message);
                        if e.token_refused {
                            // Expired, or the site's keys changed: a new one next.
                            self.drop_tokens(machine);
                        }
                    }
                    Ok(state) => {
                        reachable = true;
                        said = Some((
                            state.info.clone(),
                            state.site_address.clone(),
                            state.sites.clone(),
                            state.site_notice.clone(),
                        ));
                        problem = None;
                        type Wanted = (u32, Option<String>, Option<serde_json::Value>, bool);
                        let wanted: Vec<Wanted> = {
                            let s = lock(&self.store);
                            s.boxes
                                .get(machine)
                                .map(|b| {
                                    b.screens
                                        .iter()
                                        .map(|(n, sc)| {
                                            (
                                                *n,
                                                sc.feed.as_ref().map(|f| self.source_of(&s, f)),
                                                s.settings_command(machine, *n, sc.unsent),
                                                sc.unsent,
                                            )
                                        })
                                        .collect()
                                })
                                .unwrap_or_default()
                        };
                        let mut screens = state.screens;
                        for (n, source, settings, unsent) in wanted {
                            let Some(sc) = screens.iter_mut().find(|s| s.number == n) else {
                                continue;
                            };
                            let mut refused = None;
                            // Settings first: a wall's tile is cut right from its first picture.
                            if let Some(body) = settings {
                                let lost = unsent
                                    || sc
                                        .settings
                                        .as_ref()
                                        .is_some_and(|has| client::settings_lost(&body, has));
                                if lost {
                                    match c.post("settings", &body) {
                                        Ok(()) => {
                                            client::took_settings(&mut sc.settings, &body);
                                            self.settings_taken(machine, n, &body);
                                        }
                                        Err(e) => refused = Some(e),
                                    }
                                }
                            }
                            // A feed Vesper never set is the box's own.
                            if let Some(source) = source
                                && sc.feed != source
                            {
                                match c.feed(n, &source) {
                                    Ok(()) => sc.feed = source,
                                    Err(e) => refused = refused.or(Some(e)),
                                }
                            }
                            outcomes.push((n, refused));
                        }
                        self.sync_power(machine, &c, t.info.as_ref(), &mut screens);
                        read = Some(screens);
                    }
                }
            }
        }
        let mut live = lock(&self.live);
        let l = live.entry(machine.to_string()).or_default();
        l.reachable = reachable;
        l.problem = problem;
        if reachable {
            // This round sent what was kept for it.
            l.waiting.clear();
        }
        if let Some((info, address, sites, notice)) = said {
            l.info = info;
            l.site_address = address;
            l.sites = sites;
            l.site_notice = notice;
        }
        if let Some(o) = other_machine {
            l.other_machine = o;
        }
        if let Some((at, answered)) = tried {
            note_reached(l, at, answered);
        }
        if let Some(screens) = read {
            for sc in &screens {
                if let Some(y) = &sc.sync {
                    let before = l.late_before.insert(sc.number, y.late);
                    let since = match before {
                        Some(b) if b <= y.late => y.late - b,
                        // First read, or the box started counting again.
                        _ => 0,
                    };
                    l.late_recently.insert(sc.number, since);
                } else {
                    l.late_before.remove(&sc.number);
                    l.late_recently.remove(&sc.number);
                }
            }
            l.screens = screens;
        }
        l.note_outcomes(outcomes, started);
    }

    /// A screen's box took settings command `body`: unless the command changed since, it is
    /// sent; the box's settings as last read are what it has now.
    fn settings_taken(&self, machine: &str, n: u32, body: &serde_json::Value) {
        if let Some(sc) = lock(&self.live)
            .get_mut(machine)
            .and_then(|l| l.screens.iter_mut().find(|s| s.number == n))
        {
            client::took_settings(&mut sc.settings, body);
        }
        let mut s = lock(&self.store);
        let unsent = s
            .boxes
            .get(machine)
            .and_then(|b| b.screens.get(&n))
            .is_some_and(|sc| sc.unsent);
        if unsent && s.settings_command(machine, n, true).as_ref() == Some(body) {
            s.screen_mut(machine, n).unsent = false;
            let _ = self.save(&s);
        }
    }

    /// Reads each box whose Launcher's claim can't drive it yet ([`Mosaic::refresh`]: it is
    /// bound to another machine), at most every [`PROBE_EVERY`]: `GET box` only, over the
    /// site's link to the box's own machine (IDN authenticates it). A box that says it is the
    /// claiming machine's confirms the claim ([`Mosaic::confirm_claim`]), and is then driven
    /// through it (R10 B4-1). Nothing is sent to it here (blocking).
    fn probe_claims(&self, site: &Site) {
        let probes = lock(&self.probes).clone();
        {
            let mut p = lock(&self.probed);
            p.retain(|fp, t| t.elapsed() < PROBE_EVERY && probes.iter().any(|(f, _, _)| f == fp));
        }
        for (fp, machine, _) in probes {
            if lock(&self.probed).contains_key(&fp) {
                continue;
            }
            lock(&self.probed).insert(fp.clone(), Instant::now());
            let Ok(token) = self.token(site, mosaic_box::AUDIENCE, &fp) else {
                continue;
            };
            let link = client::SiteLink {
                site,
                machine: fp.clone(),
            };
            let c = client::VesperClient {
                over: &link,
                base: "",
                token: &token,
                tls: None,
                info: None,
            };
            let Ok(info) = c.info() else { continue };
            if info.machine.trim() == machine {
                tracing::info!(machine = %machine, box = %fp, "mosaic: a display box confirmed its Launcher's claim");
                self.confirm_claim(site, &fp, &machine, &info.machine);
                self.kick.notify_one();
            }
        }
    }

    /// One round: the devices again, then every box, and the machines that may be displays
    /// ([`Mosaic::read_boxes`]) (blocking).
    /// Announces a change.
    pub fn tick(sh: &Arc<Shared>, own_name: &str) {
        let (m, site) = (&sh.mosaic, &sh.site);
        m.refresh(site, own_name);
        if m.managed() {
            m.approve_vesper_nodes(site);
            m.sync_routers(site);
        }
        let mut boxes: Vec<String> = lock(&m.candidates)
            .iter()
            .map(|c| c.device.fingerprint.clone())
            .collect();
        lock(&m.live).retain(|k, _| boxes.contains(k));
        boxes.extend(m.displays_to_ask());
        m.probe_claims(site);
        Self::read_boxes(sh, boxes);
        m.push_logo(site);
        m.announce(site);
    }

    /// Reads `boxes` ([`Mosaic::sync_box`]) on up to [`READ_AT_ONCE`] reader threads and waits
    /// up to [`ROUND_WAIT`] for them, so a box that doesn't answer (each call waits up to
    /// [`client::CALL_WITHIN`]) holds up only its own read: a box still queued or being read
    /// from an earlier round isn't queued again, and its read announces what it found when it
    /// ends after the round. One read per box at a time (blocking).
    fn read_boxes(sh: &Arc<Shared>, boxes: Vec<String>) {
        let m = &sh.mosaic;
        let mut r = lock(&m.reads);
        let mine: Vec<String> = boxes
            .into_iter()
            .filter(|b| r.busy.insert(b.clone()))
            .collect();
        r.queue.extend(mine.iter().cloned());
        while r.readers < READ_AT_ONCE.min(r.queue.len()) {
            let sh = sh.clone();
            let spawned = std::thread::Builder::new()
                .name("mosaic-box".into())
                .spawn(move || Self::reader(&sh));
            match spawned {
                Ok(_) => r.readers += 1,
                Err(e) => {
                    tracing::warn!("Mosaic: no thread to read display boxes: {e}");
                    break;
                }
            }
        }
        if r.readers == 0 {
            // No reader could start: this round reads them itself.
            let left: Vec<String> = r.queue.drain(..).collect();
            drop(r);
            for b in left {
                m.sync_box(&sh.site, &b);
                lock(&m.reads).busy.remove(&b);
            }
            return;
        }
        let deadline = Instant::now() + ROUND_WAIT;
        while mine.iter().any(|b| r.busy.contains(b)) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            r = m
                .read_done
                .wait_timeout(r, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// A reader thread of [`Mosaic::read_boxes`]: reads queued boxes until the queue is empty.
    /// A read that ends after its round has gone on announces what it found.
    fn reader(sh: &Arc<Shared>) {
        let m = &sh.mosaic;
        loop {
            let next = {
                let mut r = lock(&m.reads);
                match r.queue.pop_front() {
                    Some(b) => b,
                    None => {
                        r.readers -= 1;
                        return;
                    }
                }
            };
            let started = Instant::now();
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                m.sync_box(&sh.site, &next)
            }));
            if read.is_err() {
                tracing::error!(machine = %next, "Mosaic: reading a display box panicked");
            }
            lock(&m.reads).busy.remove(&next);
            m.read_done.notify_all();
            if started.elapsed() >= ROUND_WAIT {
                m.announce(&sh.site);
            }
        }
    }

    /// This machine's IDN Node.
    pub(crate) fn nodes(&self) -> Arc<dyn Nodes> {
        self.nodes.clone()
    }

    /// Lets this server's own hosted IDN Node into the site unless it was told the Site
    /// Manager beside it is its own ([`Site::own_node_told`]: in the site with no code or
    /// approval) (its fingerprint from the Node
    /// itself: its enrollment, else its connection's; [`Site::admit_own_node`], which opens the
    /// approval window for it while it isn't in, or gives it a join code through
    /// [`Nodes::join_own_site`] on a site whose join mode needs one) and approves the join requests of the hosted
    /// Nodes the site's Vesper servers report as theirs (each through its own authenticated
    /// presence report, [`Mosaic::note_vesper_node`], while it is a live device of the site),
    /// so the channels' routers, applied through the Site Manager by fingerprint, work
    /// (blocking). Never a fingerprint a client gives. The own Node still a device of the site
    /// (not removed) but active in another site it remembers is switched back first
    /// ([`Nodes::own_site_back`]).
    fn approve_vesper_nodes(&self, site: &Site) {
        if let Some(own) = self.nodes.own() {
            site.note_own_node(&own);
            let member = site
                .devices()
                .iter()
                .any(|d| d.fingerprint == own && !matches!(d.health, DeviceHealth::Removed));
            if member {
                self.nodes.own_site_back(site);
            }
            // A hosted Node told the Site Manager beside it is its own is in the site without
            // a code or approval (IDN's `set_own_site_manager`); the server's join steps are
            // for a Node it couldn't tell so.
            if !site.own_node_told() {
                site.admit_own_node(&own, &|code| self.nodes.join_own_site(site, code));
            }
        }
        let mut nodes: Vec<String> = Vec::new();
        let now = unix_now();
        let reported: Vec<(String, String)> = lock(&self.store)
            .vesper_boxes
            .iter()
            .filter(|(_, v)| v.seen + VESPER_LIVE.as_secs() > now)
            .map(|(from, v)| (from.clone(), v.node.clone()))
            .collect();
        if !reported.is_empty() {
            let devices = site.devices();
            for (from, node) in reported {
                let member = devices.iter().any(|d| {
                    d.fingerprint == from
                        && !matches!(d.health, DeviceHealth::Removed | DeviceHealth::Offline)
                });
                if member {
                    nodes.push(node);
                }
            }
        }
        if !nodes.is_empty() {
            site.approve_machine_nodes(&nodes);
        }
    }

    /// `siteChanged` (`mosaic`) when what `GET /mosaic` answers changed.
    pub fn announce(&self, site: &Site) {
        let now = self.state();
        let mut last = lock(&self.last);
        if last.as_ref() != Some(&now) {
            *last = Some(now);
            drop(last);
            site.changed([SitePart::Mosaic]);
        }
    }

    /// `GET /api/v1/mosaic`.
    pub fn state(&self) -> MosaicState {
        let managed = self.managed();
        let logo = lock(&self.logo).clone();
        let logo_failed = lock(&self.logo_push).refused.clone();
        let cands = lock(&self.candidates).clone();
        let store = lock(&self.store).clone();
        let live = lock(&self.live).clone();
        let boxes = cands
            .iter()
            .map(|c| {
                let fp = &c.device.fingerprint;
                let sb = store.boxes.get(fp).cloned().unwrap_or_default();
                let lv = live.get(fp).cloned().unwrap_or_default();
                let offline = !lv.reachable;
                let via_site = c.launcher.is_none();
                // Where it is reached: nowhere but through the site, for a display there.
                let address =
                    address_of(Some(&sb), reported_of(c, Some(&lv))).filter(|_| !via_site);
                let mut numbers: Vec<u32> = lv.screens.iter().map(|s| s.number).collect();
                for n in sb.screens.keys() {
                    if !numbers.contains(n) {
                        numbers.push(*n);
                    }
                }
                numbers.sort_unstable();
                let screens = {
                    numbers
                        .into_iter()
                        .map(|n| {
                            let seen = lv.screens.iter().find(|s| s.number == n);
                            let stored = sb.screens.get(&n).cloned().unwrap_or_default();
                            let error = lv.errors.get(&n).map(|(e, _)| e.clone());
                            let (status, problem) = if offline {
                                (MosaicScreenStatus::Offline, lv.problem.clone())
                            } else if let Some(e) = error {
                                (MosaicScreenStatus::Error, Some(e))
                            } else {
                                match seen {
                                    Some(s) => (s.status, s.problem.clone()),
                                    None => (
                                        MosaicScreenStatus::Error,
                                        Some("the box doesn't list this screen now".into()),
                                    ),
                                }
                            };
                            MosaicScreen {
                                number: n,
                                name: seen.map(|s| s.name.clone()).unwrap_or_default(),
                                width: seen.and_then(|s| s.width),
                                height: seen.and_then(|s| s.height),
                                feed: stored.feed.unwrap_or_default(),
                                showing: seen.map(|s| s.feed.clone()).unwrap_or_default(),
                                test_pattern: seen.is_some_and(|s| s.test_pattern),
                                settings: store.reported_settings(
                                    fp,
                                    n,
                                    seen.and_then(|s| s.settings.as_ref()),
                                ),
                                status,
                                problem,
                                wall: store.wall_of(fp, n).map(|w| w.id.clone()),
                                connected: seen.and_then(|s| s.connected),
                                modes: seen.map(|s| s.modes.clone()).unwrap_or_default(),
                                mode: if stored.mode_set {
                                    stored.mode
                                } else {
                                    seen.and_then(|s| s.settings.as_ref())
                                        .and_then(|x| x.get("mode"))
                                        .and_then(|m| serde_json::from_value(m.clone()).ok())
                                },
                                current_mode: seen.and_then(|s| s.current_mode),
                                waiting: offline
                                    && (stored.unsent
                                        || lv.waiting.contains(&n)
                                        || lv.waiting.contains(&0)),
                                power: power::screen_power(&sb, n, seen, offline),
                                slideshow: self.slideshow_of(
                                    c,
                                    n,
                                    stored.slideshow_off,
                                    stored.slideshow_no_mark,
                                ),
                                sync: seen.filter(|_| !offline).and_then(|s| {
                                    s.sync.as_ref().map(|y| MosaicSync {
                                        group: y.group.clone(),
                                        mode: y.mode.clone(),
                                        // Whole milliseconds: what people read, and fewer changes.
                                        delay_ms: y.delay_ms.round(),
                                        late: y.late,
                                        late_recently: lv
                                            .late_recently
                                            .get(&n)
                                            .copied()
                                            .unwrap_or(0),
                                    })
                                }),
                            }
                        })
                        .collect()
                };
                MosaicBox {
                    machine: fp.clone(),
                    name: c.device.name.clone(),
                    health: c.device.health,
                    via_site,
                    address_from: address.as_ref().map(|(_, f)| *f),
                    address: address.map(|(a, _)| a),
                    logo_state: logo.as_ref().and_then(|l| {
                        // A box that doesn't keep media isn't sent it: a note.
                        if keeps_media(lv.info.as_ref()) == Some(false) {
                            return Some(MosaicLogoState::NotKept);
                        }
                        if logo_failed.contains_key(fp) {
                            return Some(MosaicLogoState::Failed);
                        }
                        (sb.logo.as_deref() == Some(l.hash.as_str()))
                            .then_some(MosaicLogoState::OnBox)
                    }),
                    reachable: lv.reachable,
                    problem: lv.problem.clone(),
                    screens,
                    version: lv
                        .info
                        .as_ref()
                        .map(|i| i.version.clone())
                        .or_else(|| c.launcher.as_ref().map(|(_, l)| l.version.clone())),
                    launcher_machine: sb
                        .machine_id
                        .clone()
                        .or_else(|| c.launcher.as_ref().map(|(m, _)| m.clone())),
                    update_needed: lv
                        .errors
                        .values()
                        .map(|(e, _)| e)
                        .find(|e| e.starts_with("update this box"))
                        .cloned(),
                    note: box_note(c, &lv, &cands),
                    capabilities: lv
                        .info
                        .as_ref()
                        .map(|i| i.capabilities.clone())
                        .unwrap_or_default(),
                    power: if via_site {
                        None
                    } else {
                        power::box_power(&sb, lv.info.as_ref())
                    },
                    site_notice: lv.site_notice.clone(),
                    other_sites: other_sites(&lv.sites),
                }
            })
            .collect::<Vec<MosaicBox>>();
        let mut walls: Vec<MosaicWall> =
            store.walls.iter().map(|w| wall_state(w, &boxes)).collect();
        walls.sort_by_key(|w| w.name.to_lowercase());
        let routing = lock(&self.routing).clone();
        let mut channels: Vec<MosaicChannel> = store
            .channels
            .iter()
            .map(|ch| MosaicChannel {
                id: ch.id.clone(),
                name: ch.name.clone(),
                source: ch.source.clone(),
                router: routed(&routing, &ch.id).map(|r| self.nodes.source_name(&r)),
                screens: store
                    .boxes
                    .values()
                    .flat_map(|b| b.screens.values())
                    .filter(|s| {
                        matches!(&s.feed, Some(MosaicFeed::Channel { channel }) if *channel == ch.id)
                    })
                    .count() as u32,
            })
            .collect();
        channels.sort_by_key(|c| c.name.to_lowercase());
        MosaicState {
            managed,
            boxes,
            channels,
            walls,
            routing_problem: routing.problem.filter(|_| !store.channels.is_empty()),
            logo_problem: logo
                .as_ref()
                .and_then(|_| lock(&self.logo_push).problem.clone()),
            logo,
            machines: lock(&self.machines).clone(),
        }
    }

    /// A managed box, or `404`/`409`.
    fn managed_box(&self, machine: &str) -> Result<(), ApiError> {
        self.require_managed()?;
        if lock(&self.candidates)
            .iter()
            .any(|c| c.device.fingerprint == machine)
        {
            Ok(())
        } else {
            Err(api(ErrorCode::NotFound, "no such display box"))
        }
    }

    /// A managed box running Vesper Mosaic, or `404`/`409`: what a display driven through the
    /// site doesn't have is refused for it.
    fn mosaic_box(&self, machine: &str) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        if self.via_site(machine) {
            return Err(api(ErrorCode::Conflict, NOT_ON_A_DISPLAY));
        }
        Ok(())
    }

    /// A screen the box has (as last read), or any number while it can't be read.
    fn check_screen(&self, machine: &str, n: u32) -> Result<(), ApiError> {
        if n == 0 {
            return Err(api(ErrorCode::BadRequest, "screens count from 1"));
        }
        let live = lock(&self.live);
        match live.get(machine) {
            Some(l)
                if l.reachable
                    && l.problem.is_none()
                    && !l.screens.iter().any(|s| s.number == n) =>
            {
                Err(api(ErrorCode::NotFound, "the box has no such screen"))
            }
            _ => Ok(()),
        }
    }

    /// Runs `f` against a box now (blocking); its refusal or silence is `503` with
    /// `kept`'s words (what was kept is set again when the box answers).
    fn on_box<T>(
        &self,
        site: &Site,
        machine: &str,
        kept: &str,
        f: impl FnOnce(&dyn BoxApi) -> Result<T, String>,
    ) -> Result<T, ApiError> {
        let r = if self.via_site(machine) {
            self.display(site, machine).and_then(|d| f(&d))
        } else {
            self.target(site, machine).and_then(|t| f(&t.client()))
        };
        r.map_err(|e| api(ErrorCode::Unavailable, format!("{kept}{e}")))
    }

    /// Sets a screen's feed now (blocking), noting its outcome.
    fn push_feed(&self, site: &Site, machine: &str, n: u32, source: &str) -> Result<(), ApiError> {
        let r = self.on_box(site, machine, "Kept; the box didn't take it now: ", |c| {
            c.feed(n, source)
        });
        let mut live = lock(&self.live);
        let l = live.entry(machine.to_string()).or_default();
        match &r {
            Ok(()) => {
                l.errors.remove(&n);
                if let Some(s) = l.screens.iter_mut().find(|s| s.number == n) {
                    s.feed = source.to_string();
                }
            }
            Err(e) => {
                if l.reachable {
                    l.errors.insert(n, (e.message.clone(), Instant::now()));
                }
                // Shown as waiting for the box once it is read as away.
                l.waiting.insert(n);
            }
        }
        r
    }

    /// Whether box `machine` didn't answer at its last read (or wasn't read yet).
    fn away(&self, machine: &str) -> bool {
        lock(&self.live).get(machine).is_none_or(|l| !l.reachable)
    }

    /// The outcome of a kept change sent to box `machine` (screen `n`; 0: the whole box). A box
    /// away doesn't refuse it: the change waits for the box (`MosaicScreen.waiting`) and the
    /// poll sends it when the box answers again, so it answers as done. A box that answers and
    /// refuses it is the error, as before.
    fn kept(&self, machine: &str, n: u32, r: Result<(), ApiError>) -> Result<(), ApiError> {
        match r {
            Err(_) if self.away(machine) => {
                lock(&self.live)
                    .entry(machine.to_string())
                    .or_default()
                    .waiting
                    .insert(n);
                Ok(())
            }
            r => r,
        }
    }

    /// `PUT …/screens/{n}/feed` (blocking): kept, then set on the box.
    pub fn set_feed(
        &self,
        site: &Site,
        machine: &str,
        n: u32,
        feed: MosaicFeed,
    ) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        self.check_screen(machine, n)?;
        let source = {
            let mut s = lock(&self.store);
            if let Some(w) = s.wall_of(machine, n) {
                return Err(api(
                    ErrorCode::Conflict,
                    format!(
                        "this screen is a tile of the wall \"{}\": change the wall's feed",
                        w.name
                    ),
                ));
            }
            match &feed {
                MosaicFeed::Channel { channel } if !s.channels.iter().any(|c| &c.id == channel) => {
                    return Err(api(ErrorCode::NotFound, "no such channel"));
                }
                MosaicFeed::Source { source } if !valid_source(source) => {
                    return Err(api(
                        ErrorCode::BadRequest,
                        "source: a source's name, at most 256 bytes, no control characters",
                    ));
                }
                _ => {}
            }
            s.screen_mut(machine, n).feed = Some(feed.clone());
            self.save(&s)?;
            self.source_of(&s, &feed)
        };
        let r = self.push_feed(site, machine, n, &source);
        let r = self.kept(machine, n, r);
        self.announce(site);
        r
    }

    /// `PUT …/screens/{n}/settings` (blocking).
    pub fn set_settings(
        &self,
        site: &Site,
        machine: &str,
        n: u32,
        settings: MosaicScreenSettings,
    ) -> Result<(), ApiError> {
        self.mosaic_box(machine)?;
        self.check_screen(machine, n)?;
        let settings = {
            let mut s = lock(&self.store);
            // Tiles come only from the walls (the wall designer): a `tile` sent is ignored,
            // neither checked nor kept (a screen in a wall keeps its wall's).
            let mut settings = settings;
            settings.tile = None;
            settings.step_group = check_step_group(settings.step_group.as_deref())
                .map_err(|e| api(ErrorCode::BadRequest, e))?;
            client::check_settings(&settings).map_err(|e| api(ErrorCode::BadRequest, e))?;
            let sc = s.screen_mut(machine, n);
            sc.settings = Some(settings);
            sc.unsent = true;
            self.save(&s)?;
            s.settings_command(machine, n, true).unwrap_or_else(|| {
                client::settings_body(n, &s.settings_of(machine, n).unwrap_or_default())
            })
        };
        let r = self.on_box(site, machine, "Kept; the box didn't take it now: ", |c| {
            c.post("settings", &settings)
        });
        if r.is_ok() {
            self.settings_taken(machine, n, &settings);
        }
        let r = self.kept(machine, n, r);
        self.announce(site);
        r
    }

    /// `PUT …/screens/{n}/mode` (blocking): a Vesper Mosaic screen's display mode,
    /// one of the modes its display offers (`None`: the preferred one).
    pub fn set_mode(
        &self,
        site: &Site,
        machine: &str,
        n: u32,
        mode: Option<DisplayMode>,
    ) -> Result<(), ApiError> {
        self.mosaic_box(machine)?;
        self.check_screen(machine, n)?;
        if let Some(m) = mode {
            let offered = lock(&self.live)
                .get(machine)
                .and_then(|l| l.screens.iter().find(|s| s.number == n))
                .map(|s| s.modes.clone())
                .unwrap_or_default();
            if !offered.is_empty() && !offered.contains(&m) {
                return Err(api(
                    ErrorCode::BadRequest,
                    "mode: one of the screen's modes (its display doesn't offer that one)",
                ));
            }
            if m.width == 0 || m.height == 0 || m.refresh_mhz == 0 {
                return Err(api(
                    ErrorCode::BadRequest,
                    "mode: width, height and refresh",
                ));
            }
        }
        let cmd = {
            let mut s = lock(&self.store);
            let sc = s.screen_mut(machine, n);
            sc.mode = mode;
            sc.mode_set = true;
            sc.unsent = true;
            self.save(&s)?;
            s.settings_command(machine, n, true)
                .unwrap_or_else(|| serde_json::json!({"screen": n, "mode": mode}))
        };
        let r = self.on_box(site, machine, "Kept; the box didn't take it now: ", |c| {
            c.post("settings", &cmd)
        });
        if r.is_ok() {
            self.settings_taken(machine, n, &cmd);
        }
        let r = self.kept(machine, n, r);
        self.announce(site);
        r
    }

    /// `identify` or `test_pattern` on one screen (`Some(n)`) or all of a box's (blocking).
    pub fn command(
        &self,
        site: &Site,
        machine: &str,
        n: Option<u32>,
        cmd: &str,
        mut body: serde_json::Value,
    ) -> Result<(), ApiError> {
        self.managed_box(machine)?;
        if let Some(n) = n {
            self.check_screen(machine, n)?;
        }
        body["screen"] = n.map_or(serde_json::json!("all"), serde_json::Value::from);
        self.on_box(site, machine, "", |c| c.post(cmd, &body))
    }

    /// `identify` or `test_pattern` on every screen of every box (blocking): the boxes that
    /// didn't take it, by name.
    pub fn command_all(
        &self,
        site: &Site,
        cmd: &str,
        body: serde_json::Value,
    ) -> Result<(), ApiError> {
        self.require_managed()?;
        let boxes: Vec<(String, String)> = lock(&self.candidates)
            .iter()
            .map(|c| (c.device.fingerprint.clone(), c.device.name.clone()))
            .collect();
        let failed: Vec<String> = boxes
            .iter()
            .filter_map(|(m, name)| {
                self.command(site, m, None, cmd, body.clone())
                    .err()
                    .map(|e| format!("{name}: {}", e.message))
            })
            .collect();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(api(ErrorCode::Unavailable, failed.join("; ")))
        }
    }

    /// `GET …/screens/{n}/thumbnail` (blocking): a JPEG, or `404` when it shows nothing.
    pub fn thumbnail(
        &self,
        site: &Site,
        machine: &str,
        n: u32,
        width: u32,
    ) -> Result<Vec<u8>, ApiError> {
        self.managed_box(machine)?;
        self.on_box(site, machine, "", |c| c.thumbnail(n, width))?
            .ok_or_else(|| api(ErrorCode::NotFound, "the screen shows nothing"))
    }

    /// `GET /mosaic/boxes/{machine}/diagnostics` (blocking): a Vesper Mosaic box's
    /// diagnostics, fetched from the box now (plan §8). `503` the box didn't answer.
    pub fn box_diagnostics(
        &self,
        site: &Site,
        machine: &str,
    ) -> Result<protocol::DiagReport, ApiError> {
        self.mosaic_box(machine)?;
        let t = self
            .target(site, machine)
            .map_err(|e| api(ErrorCode::Unavailable, e))?;
        t.client().diagnostics().map_err(|e| {
            if e.token_refused {
                self.drop_tokens(machine);
            }
            api(
                ErrorCode::Unavailable,
                format!("the box's diagnostics: {}", e.message),
            )
        })
    }

    /// `GET /mosaic/boxes/{machine}/sound/devices` (blocking): a Vesper Mosaic box's
    /// sound cards, fetched from the box now, for a screen's sound. `409` for a box whose
    /// version can't play sound (no `audio`), `503` the box didn't answer.
    pub fn box_sound_devices(
        &self,
        site: &Site,
        machine: &str,
    ) -> Result<protocol::MosaicSoundDevices, ApiError> {
        self.mosaic_box(machine)?;
        let t = self
            .target(site, machine)
            .map_err(|e| api(ErrorCode::Unavailable, e))?;
        if t.info
            .as_ref()
            .is_some_and(|i| !i.capabilities.contains(&mosaic_box::BoxCapability::Audio))
        {
            return Err(api(
                ErrorCode::Conflict,
                "update this box: its version doesn't play a screen's sound",
            ));
        }
        t.client().sound_devices().map_err(|e| {
            if e.token_refused {
                self.drop_tokens(machine);
            }
            api(
                ErrorCode::Unavailable,
                format!("the box's sound cards: {}", e.message),
            )
        })
    }

    /// `PUT /mosaic/boxes/{machine}` (blocking): sets the address a machine of the site is
    /// reached at as a display box (an admin's, overriding the ones found).
    pub fn put_box(
        &self,
        site: &Site,
        own_name: &str,
        machine: &str,
        address: Option<String>,
    ) -> Result<(), ApiError> {
        self.require_managed()?;
        let d = site.device(machine)?;
        self.not_vesper(site, own_name, &d)?;
        if self.via_site(machine) {
            return Err(api(ErrorCode::Conflict, NOT_ON_A_DISPLAY));
        }
        if d.health == DeviceHealth::Removed {
            return Err(api(
                ErrorCode::Conflict,
                "the machine was removed from the site",
            ));
        }
        let address = address
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty());
        if let Some(a) = &address
            && (a.len() > 256 || a.chars().any(|c| c.is_control() || c.is_whitespace()))
        {
            return Err(api(
                ErrorCode::BadRequest,
                "address: a host, host:port or URL",
            ));
        }
        {
            let mut s = lock(&self.store);
            s.boxes.entry(machine.to_string()).or_default().address = address;
            self.save(&s)?;
        }
        self.drop_tokens(machine);
        self.refresh(site, own_name);
        self.kick.notify_one();
        Ok(())
    }

    /// `DELETE /mosaic/boxes/{machine}`: forgets what Vesper kept for a box (its address, its
    /// screens' feeds and settings; the box keeps showing what it shows).
    pub fn forget_box(&self, site: &Site, own_name: &str, machine: &str) -> Result<(), ApiError> {
        self.require_managed()?;
        let had = {
            let mut s = lock(&self.store);
            let had = s.boxes.remove(machine).is_some();
            if had {
                // Its screens leave the walls they were in.
                for w in &mut s.walls {
                    w.cells.retain(|c| c.machine != machine);
                }
                self.save(&s)?;
            }
            had
        };
        if !had {
            return Err(api(ErrorCode::NotFound, "nothing kept for that machine"));
        }
        lock(&self.live).remove(machine);
        self.refresh(site, own_name);
        self.announce(site);
        Ok(())
    }

    /// `POST /mosaic/channels` (blocking): a new channel.
    pub fn create_channel(
        &self,
        site: &Site,
        name: &str,
        source: &str,
    ) -> Result<MosaicChannel, ApiError> {
        self.require_managed()?;
        let name = channel_name(name)?;
        if !source.is_empty() && !valid_source(source) {
            return Err(api(ErrorCode::BadRequest, "source: a source's name"));
        }
        let ch = {
            let mut s = lock(&self.store);
            if s.channels
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&name))
            {
                return Err(api(ErrorCode::Conflict, "a channel has that name"));
            }
            let ch = StoredChannel {
                id: uuid::Uuid::new_v4().to_string(),
                name,
                source: source.to_string(),
            };
            s.channels.push(ch.clone());
            self.save(&s)?;
            ch
        };
        // Its router on this server's Node, at once.
        self.sync_routers(site);
        self.announce(site);
        let router = routed(&lock(&self.routing), &ch.id).map(|r| self.nodes.source_name(&r));
        Ok(MosaicChannel {
            id: ch.id,
            name: ch.name,
            source: ch.source,
            screens: 0,
            router,
        })
    }

    /// `PUT /mosaic/channels/{id}` (blocking): renames it and / or points it at another source,
    /// which every screen following it shows then. The screens that didn't take it are named in
    /// a `503` (they are set again when their box answers).
    pub fn put_channel(
        &self,
        site: &Site,
        id: &str,
        name: Option<&str>,
        source: Option<&str>,
    ) -> Result<(), ApiError> {
        self.require_managed()?;
        let name = name.map(channel_name).transpose()?;
        if let Some(src) = source
            && !src.is_empty()
            && !valid_source(src)
        {
            return Err(api(ErrorCode::BadRequest, "source: a source's name"));
        }
        let feed = MosaicFeed::Channel {
            channel: id.to_string(),
        };
        let (followers, before, moved, renamed) = {
            let mut s = lock(&self.store);
            if let Some(n) = &name
                && s.channels
                    .iter()
                    .any(|c| c.id != id && c.name.eq_ignore_ascii_case(n))
            {
                return Err(api(ErrorCode::Conflict, "a channel has that name"));
            }
            let before = self.source_of(&s, &feed);
            let ch = s
                .channels
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| api(ErrorCode::NotFound, "no such channel"))?;
            let renamed = name.as_ref().is_some_and(|n| *n != ch.name);
            if let Some(n) = name {
                ch.name = n;
            }
            let moved = match source {
                Some(src) if src != ch.source => {
                    ch.source = src.to_string();
                    Some(src.to_string())
                }
                _ => None,
            };
            self.save(&s)?;
            let followers: Vec<(String, u32)> = s
                .boxes
                .iter()
                .flat_map(|(m, b)| {
                    b.screens
                        .iter()
                        .filter(|(_, sc)| sc.feed.as_ref() == Some(&feed))
                        .map(move |(n, _)| (m.clone(), *n))
                })
                .collect();
            (followers, before, moved, renamed)
        };
        let mut failed: Vec<String> = Vec::new();
        // On its router: one change on this server's Node moves every screen following it.
        // Refused, the screens are given the source themselves (below) and the routers are set
        // again on a later round.
        let mut off_router = false;
        if let Some(src) = &moved {
            match self.route(site, id, src) {
                Ok(on) => off_router = !on && !routable(src),
                Err(e) => tracing::warn!("mosaic: channel {id}: {e}"),
            }
        }
        if renamed || off_router {
            // Its router's new name, or the channel leaves its router.
            self.sync_routers(site);
        }
        // Screens move themselves only when what they are given changes (not on a router, or
        // its router renamed).
        let after = self.source_of(&lock(&self.store), &feed);
        if after != before {
            let names: HashMap<String, String> = lock(&self.candidates)
                .iter()
                .map(|c| (c.device.fingerprint.clone(), c.device.name.clone()))
                .collect();
            failed.extend(
                followers
                    .iter()
                    .filter(|(m, _)| names.contains_key(m))
                    .filter_map(|(m, n)| {
                        let r = self.push_feed(site, m, *n, &after);
                        self.kept(m, *n, r)
                            .err()
                            .map(|e| format!("{} screen {n}: {}", names[m], e.message))
                    }),
            );
        }
        self.announce(site);
        if failed.is_empty() {
            Ok(())
        } else {
            Err(api(ErrorCode::Unavailable, failed.join("; ")))
        }
    }

    /// `DELETE /mosaic/channels/{id}`: refused (`409`) while screens follow it.
    pub fn delete_channel(&self, site: &Site, id: &str) -> Result<(), ApiError> {
        self.require_managed()?;
        {
            let mut s = lock(&self.store);
            if !s.channels.iter().any(|c| c.id == id) {
                return Err(api(ErrorCode::NotFound, "no such channel"));
            }
            let following = s
                .boxes
                .values()
                .flat_map(|b| b.screens.values())
                .filter(
                    |sc| matches!(&sc.feed, Some(MosaicFeed::Channel { channel }) if channel == id),
                )
                .count();
            if following > 0 {
                return Err(api(
                    ErrorCode::Conflict,
                    format!(
                        "{following} screen(s) follow this channel: give them another feed first"
                    ),
                ));
            }
            if let Some(w) = s
                .walls
                .iter()
                .find(|w| matches!(&w.feed, MosaicFeed::Channel { channel } if channel == id))
            {
                return Err(api(
                    ErrorCode::Conflict,
                    format!(
                        "the wall \"{}\" follows this channel: give it another feed first",
                        w.name
                    ),
                ));
            }
            s.channels.retain(|c| c.id != id);
            self.save(&s)?;
        }
        self.sync_routers(site);
        self.announce(site);
        Ok(())
    }

    /// Checks a wall against the rules (`id`: the wall it replaces) and makes it.
    fn check_wall(
        &self,
        store: &Store,
        id: Option<&str>,
        w: &PutMosaicWall,
    ) -> Result<StoredWall, ApiError> {
        let bad = |m: &str| api(ErrorCode::BadRequest, m);
        let name = w.name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err(bad("name: 1 to 48 characters"));
        }
        // Its sync group is `wall:` and the name, at most 64 bytes on the boxes.
        if "wall:".len() + name.len() > GROUP_MAX {
            return Err(bad(
                "name: too long in this script for the wall's sync group: make it shorter",
            ));
        }
        if store
            .walls
            .iter()
            .any(|x| Some(x.id.as_str()) != id && x.name.eq_ignore_ascii_case(name))
        {
            return Err(api(ErrorCode::Conflict, "a wall has that name"));
        }
        if !(1..=16).contains(&w.rows) || !(1..=16).contains(&w.columns) {
            return Err(bad("rows and columns: 1 to 16"));
        }
        if !w
            .bezel_mm
            .iter()
            .all(|b| b.is_finite() && (0.0..=10000.0).contains(b))
        {
            return Err(bad("bezelMm: 0 to 10000 mm"));
        }
        let screen_mm = w.screen_mm.filter(|[a, b]| *a > 0.0 || *b > 0.0);
        if let Some([sw, sh]) = screen_mm
            && !(sw.is_finite()
                && sh.is_finite()
                && sw > 0.0
                && sh > 0.0
                && sw <= 100_000.0
                && sh <= 100_000.0)
        {
            return Err(bad("screenMm: the screen's visible width and height, mm"));
        }
        if w.bezel_mm != [0.0, 0.0] && screen_mm.is_none() {
            return Err(bad(
                "screenMm: with a bezel, the screen's visible width and height are needed",
            ));
        }
        match &w.feed {
            MosaicFeed::Channel { channel } if !store.channels.iter().any(|c| &c.id == channel) => {
                return Err(api(ErrorCode::NotFound, "no such channel"));
            }
            MosaicFeed::Source { source } if !valid_source(source) => {
                return Err(bad(
                    "feed: a source's name, at most 256 bytes, no control characters",
                ));
            }
            _ => {}
        }
        let old = id.and_then(|id| store.walls.iter().find(|x| x.id == id));
        let mut cells: Vec<MosaicWallCell> = Vec::new();
        for c in &w.cells {
            if c.row >= w.rows || c.column >= w.columns {
                return Err(bad(&format!(
                    "the cell at row {}, column {} is outside the wall",
                    c.row + 1,
                    c.column + 1
                )));
            }
            if cells.iter().any(|x| x.row == c.row && x.column == c.column) {
                return Err(bad(&format!(
                    "the cell at row {}, column {} has two screens",
                    c.row + 1,
                    c.column + 1
                )));
            }
            if cells
                .iter()
                .any(|x| x.machine == c.machine && x.screen == c.screen)
            {
                return Err(bad("a screen can fill only one cell"));
            }
            // A screen in the wall already stays (its box removed from the site, or not listing
            // it now): the rest of the wall can still be changed.
            if !old.is_some_and(|o| o.has(&c.machine, c.screen)) {
                self.mosaic_box(&c.machine)?;
                self.check_screen(&c.machine, c.screen)?;
            }
            if let Some(other) = store
                .walls
                .iter()
                .find(|x| Some(x.id.as_str()) != id && x.has(&c.machine, c.screen))
            {
                return Err(api(
                    ErrorCode::Conflict,
                    format!(
                        "screen {} of that box is in the wall \"{}\" already",
                        c.screen, other.name
                    ),
                ));
            }
            cells.push(c.clone());
        }
        cells.sort_by_key(|c| (c.row, c.column));
        Ok(StoredWall {
            id: id.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string),
            name: name.to_string(),
            rows: w.rows,
            columns: w.columns,
            bezel_mm: w.bezel_mm,
            screen_mm,
            feed: w.feed.clone(),
            cells,
        })
    }

    /// Keeps a wall (new, or replacing the one with its id) and what it means for its screens:
    /// each tile follows the wall's feed and gets its tile; `left` (screens no longer in it)
    /// lose their tile and keep their feed. Then sets them on the boxes: settings before the
    /// feed. The screens that didn't take it are named in a `503` (they are set again when
    /// their box answers).
    fn apply_wall(
        &self,
        site: &Site,
        wall: StoredWall,
        left: Vec<(String, u32)>,
        settings_too: bool,
    ) -> Result<(), ApiError> {
        type Push = (String, u32, Option<serde_json::Value>, Option<String>);
        let pushes: Vec<Push> = {
            let mut s = lock(&self.store);
            match s.walls.iter_mut().find(|w| w.id == wall.id) {
                Some(w) => *w = wall.clone(),
                None => s.walls.push(wall.clone()),
            }
            for c in &wall.cells {
                let sc = s.screen_mut(&c.machine, c.screen);
                sc.feed = Some(wall.feed.clone());
                sc.unsent |= settings_too;
            }
            for (m, n) in &left {
                let sc = s.screen_mut(m, *n);
                if let Some(st) = sc.settings.as_mut() {
                    st.tile = None;
                }
                // Its tile goes, also when its box is away now.
                sc.unsent = true;
            }
            self.save(&s)?;
            let source = self.source_of(&s, &wall.feed);
            let mut out: Vec<Push> = wall
                .cells
                .iter()
                .map(|c| {
                    (
                        c.machine.clone(),
                        c.screen,
                        settings_too
                            .then(|| s.settings_command(&c.machine, c.screen, false))
                            .flatten(),
                        Some(source.clone()),
                    )
                })
                .collect();
            for (m, n) in left {
                let st = s.settings_command(&m, n, true);
                out.push((m, n, st, None));
            }
            out
        };
        let names: HashMap<String, String> = lock(&self.candidates)
            .iter()
            .map(|c| (c.device.fingerprint.clone(), c.device.name.clone()))
            .collect();
        let mut failed = Vec::new();
        for (m, n, settings, source) in pushes {
            let Some(name) = names.get(&m) else {
                continue;
            };
            let mut r = Ok(());
            if let Some(cmd) = settings {
                r = self.on_box(site, &m, "", |c| c.post("settings", &cmd));
                match &r {
                    Ok(()) => self.settings_taken(&m, n, &cmd),
                    Err(e) => {
                        let mut live = lock(&self.live);
                        let l = live.entry(m.clone()).or_default();
                        if l.reachable {
                            l.errors.insert(n, (e.message.clone(), Instant::now()));
                        }
                    }
                }
            }
            if r.is_ok()
                && let Some(src) = source
            {
                r = self.push_feed(site, &m, n, &src);
            }
            // A box away takes it when it answers again (its settings are unsent, its feed kept).
            if let Err(e) = self.kept(&m, n, r) {
                failed.push(format!("{name} screen {n}: {}", e.message));
            }
        }
        self.announce(site);
        if failed.is_empty() {
            Ok(())
        } else {
            Err(api(
                ErrorCode::Unavailable,
                format!("Kept; not every screen took it now: {}", failed.join("; ")),
            ))
        }
    }

    /// `POST /mosaic/walls` (blocking): a new wall, applied to its screens; its id. A `503`
    /// still made it (its screens are set when their boxes answer).
    pub fn create_wall(&self, site: &Site, w: &PutMosaicWall) -> Result<String, ApiError> {
        self.require_managed()?;
        let wall = {
            let s = lock(&self.store);
            self.check_wall(&s, None, w)?
        };
        let id = wall.id.clone();
        self.apply_wall(site, wall, Vec::new(), true)?;
        Ok(id)
    }

    /// `PUT /mosaic/walls/{id}` (blocking): the wall, whole. Screens moved get their new tile,
    /// screens taken out lose theirs.
    pub fn put_wall(&self, site: &Site, id: &str, w: &PutMosaicWall) -> Result<(), ApiError> {
        self.require_managed()?;
        let (wall, left) = {
            let s = lock(&self.store);
            let old = s
                .walls
                .iter()
                .find(|x| x.id == id)
                .ok_or_else(|| api(ErrorCode::NotFound, "no such wall"))?;
            let wall = self.check_wall(&s, Some(id), w)?;
            let left: Vec<(String, u32)> = old
                .cells
                .iter()
                .filter(|c| !wall.has(&c.machine, c.screen))
                .map(|c| (c.machine.clone(), c.screen))
                .collect();
            (wall, left)
        };
        self.apply_wall(site, wall, left, true)
    }

    /// `PUT /mosaic/walls/{id}/feed` (blocking): what the whole wall shows.
    pub fn set_wall_feed(&self, site: &Site, id: &str, feed: MosaicFeed) -> Result<(), ApiError> {
        self.require_managed()?;
        let wall = {
            let s = lock(&self.store);
            let mut wall = s
                .walls
                .iter()
                .find(|x| x.id == id)
                .cloned()
                .ok_or_else(|| api(ErrorCode::NotFound, "no such wall"))?;
            match &feed {
                MosaicFeed::Channel { channel } if !s.channels.iter().any(|c| &c.id == channel) => {
                    return Err(api(ErrorCode::NotFound, "no such channel"));
                }
                MosaicFeed::Source { source } if !valid_source(source) => {
                    return Err(api(
                        ErrorCode::BadRequest,
                        "source: a source's name, at most 256 bytes, no control characters",
                    ));
                }
                _ => {}
            }
            wall.feed = feed;
            wall
        };
        self.apply_wall(site, wall, Vec::new(), false)
    }

    /// `DELETE /mosaic/walls/{id}` (blocking): its screens lose their tiles and keep showing
    /// the wall's feed, each whole.
    pub fn delete_wall(&self, site: &Site, id: &str) -> Result<(), ApiError> {
        self.require_managed()?;
        let cells = {
            let mut s = lock(&self.store);
            let i = s
                .walls
                .iter()
                .position(|w| w.id == id)
                .ok_or_else(|| api(ErrorCode::NotFound, "no such wall"))?;
            let w = s.walls.remove(i);
            for c in &w.cells {
                let sc = s.screen_mut(&c.machine, c.screen);
                if let Some(st) = sc.settings.as_mut() {
                    st.tile = None;
                }
                // Its tile goes, also when its box is away now.
                sc.unsent = true;
            }
            self.save(&s)?;
            w.cells
        };
        let mut failed = Vec::new();
        for c in cells {
            let Some(cmd) = lock(&self.store).settings_command(&c.machine, c.screen, true) else {
                continue;
            };
            if self.managed_box(&c.machine).is_ok() {
                let r = self.on_box(site, &c.machine, "", |cl| cl.post("settings", &cmd));
                if r.is_ok() {
                    self.settings_taken(&c.machine, c.screen, &cmd);
                }
                if let Err(e) = self.kept(&c.machine, c.screen, r) {
                    failed.push(format!("screen {}: {}", c.screen, e.message));
                }
            }
        }
        self.announce(site);
        if failed.is_empty() {
            Ok(())
        } else {
            Err(api(
                ErrorCode::Unavailable,
                format!(
                    "Deleted; not every screen took it now (set again when it answers): {}",
                    failed.join("; ")
                ),
            ))
        }
    }

    /// `POST /mosaic/walls/{id}/identify` (blocking): every tile's screen shows who it is.
    pub fn identify_wall(
        &self,
        site: &Site,
        id: &str,
        body: serde_json::Value,
    ) -> Result<(), ApiError> {
        self.require_managed()?;
        let cells = lock(&self.store)
            .walls
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.cells.clone())
            .ok_or_else(|| api(ErrorCode::NotFound, "no such wall"))?;
        let failed: Vec<String> = cells
            .iter()
            .filter_map(|c| {
                self.command(site, &c.machine, Some(c.screen), "identify", body.clone())
                    .err()
                    .map(|e| format!("row {}, column {}: {}", c.row + 1, c.column + 1, e.message))
            })
            .collect();
        if failed.is_empty() {
            Ok(())
        } else {
            Err(api(ErrorCode::Unavailable, failed.join("; ")))
        }
    }
}

/// How bad a state is, for a wall's worst.
fn badness(s: MosaicScreenStatus) -> u8 {
    match s {
        MosaicScreenStatus::Showing => 0,
        MosaicScreenStatus::Idle => 1,
        MosaicScreenStatus::Connecting | MosaicScreenStatus::Unknown => 2,
        MosaicScreenStatus::Lost => 3,
        MosaicScreenStatus::Fallback => 4,
        MosaicScreenStatus::Offline => 5,
        MosaicScreenStatus::Error => 6,
    }
}

/// A wall's state from its tiles' (as `GET /mosaic` lists the boxes).
fn wall_state(w: &StoredWall, boxes: &[MosaicBox]) -> MosaicWall {
    let group = w.group();
    let mut status = if w.cells.is_empty() {
        MosaicScreenStatus::Idle
    } else {
        MosaicScreenStatus::Showing
    };
    let mut problem: Option<(u8, String)> = w
        .cells
        .is_empty()
        .then(|| (0, "No screens in the wall yet".to_string()));
    let mut showing = 0;
    let mut out_of_step: Option<String> = None;
    let mut delay: Option<f32> = None;
    let mut late = 0;
    for c in &w.cells {
        let b = boxes.iter().find(|b| b.machine == c.machine);
        let sc = b.and_then(|b| b.screens.iter().find(|s| s.number == c.screen));
        let at = format!(
            "Row {}, column {} ({} · {})",
            c.row + 1,
            c.column + 1,
            b.map_or("a box no longer in the site", |b| b.name.as_str()),
            sc.filter(|s| !s.name.is_empty())
                .map_or_else(|| format!("screen {}", c.screen), |s| s.name.clone())
        );
        let (st, why) = match sc {
            Some(s) => (s.status, s.problem.clone()),
            None => (
                MosaicScreenStatus::Offline,
                Some("not a display box of the site now".into()),
            ),
        };
        if badness(st) > badness(status) {
            status = st;
        }
        if st != MosaicScreenStatus::Showing {
            let bad = badness(st);
            if problem.as_ref().is_none_or(|(p, _)| bad > *p) {
                let what = why.unwrap_or_else(|| format!("{st:?}").to_lowercase());
                problem = Some((bad, format!("{at}: {what}")));
            }
            continue;
        }
        showing += 1;
        match sc.and_then(|s| s.sync.as_ref()) {
            Some(y) => {
                delay = Some(delay.map_or(y.delay_ms, |d: f32| d.max(y.delay_ms)));
                late += y.late_recently;
                if y.group != group && out_of_step.is_none() {
                    out_of_step = Some(format!(
                        "{at} is in another sync group ({})",
                        if y.group.is_empty() { "none" } else { &y.group }
                    ));
                }
            }
            None => {
                if out_of_step.is_none() {
                    out_of_step = Some(format!("{at} reports no frame sync"));
                }
            }
        }
    }
    let synced = showing > 0 && out_of_step.is_none() && late == 0;
    let problem = problem.map(|(_, p)| p).or(out_of_step).or_else(|| {
        (late > 0)
            .then(|| format!("{late} late picture(s) dropped lately: the tiles may be out of step"))
    });
    MosaicWall {
        id: w.id.clone(),
        name: w.name.clone(),
        rows: w.rows,
        columns: w.columns,
        bezel_mm: w.bezel_mm,
        screen_mm: w.screen_mm,
        feed: w.feed.clone(),
        cells: w.cells.clone(),
        status,
        synced,
        problem,
        delay_ms: delay,
        late_recently: late,
    }
}

/// Where a box is reached, and where that came from: the address an admin set (an override),
/// else the ones found ([`reported_of`]), else the one it asked to join from.
fn address_of(
    b: Option<&StoredBox>,
    reported: Option<(String, MosaicAddressFrom)>,
) -> Option<(String, MosaicAddressFrom)> {
    let b = b.cloned().unwrap_or_default();
    b.address
        .map(|a| (a, MosaicAddressFrom::Admin))
        .or(reported)
        .or_else(|| b.joined_from.map(|a| (a, MosaicAddressFrom::Join)))
}

fn valid_source(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}

fn channel_name(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 60 || n.chars().any(char::is_control) {
        return Err(api(ErrorCode::BadRequest, "name: 1 to 60 characters"));
    }
    Ok(n.to_string())
}

/// Reads every box every `poll` (and when kicked) until the server stops.
pub fn start(shared: &Arc<Shared>, mut stop: tokio::sync::watch::Receiver<bool>) {
    let sh = shared.clone();
    tokio::spawn(async move {
        loop {
            let s = sh.clone();
            let own = sh.auth.identity().name.clone();
            if tokio::task::spawn_blocking(move || Mosaic::tick(&s, &own))
                .await
                .is_err()
            {
                break;
            }
            tokio::select! {
                _ = tokio::time::sleep(sh.mosaic.poll) => {}
                _ = sh.mosaic.kick.notified() => {}
                _ = stop.wait_for(|s| *s) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::DeviceService;

    fn dev(name: &str, kind: &str, services: &[&str]) -> SiteDevice {
        SiteDevice {
            fingerprint: format!("fp-{name}"),
            name: name.into(),
            kind: kind.into(),
            health: DeviceHealth::Online,
            reason: None,
            problems: vec![],
            faults: None,
            last_seen: None,
            version: None,
            restarting: vec![],
            services: services
                .iter()
                .map(|s| DeviceService {
                    id: s.to_string(),
                    name: s.to_string(),
                    state: "running".into(),
                })
                .collect(),
            updating: None,
            update_managed_by: None,
            node: true,
            node_started_at: None,
            machine: None,
            built_in: false,
            relay: false,
            connections: vec![],
            idn_compat: None,
            pc: None,
            link: None,
        }
    }

    #[test]
    fn vesper_machines_are_never_display_boxes() {
        let names = vec!["Chapel Box".to_string()];
        assert!(!vesper_machine(
            &dev("Lobby", "output", &["display"]),
            &names,
            "Booth",
            &[]
        ));
        // The Vesper app itself, a Node reporting Vesper, this server's own Node, the Node of
        // a Vesper box (by its name).
        assert!(vesper_machine(
            &dev("Chapel Box (Vesper)", "app", &[]),
            &names,
            "Booth",
            &[]
        ));
        assert!(vesper_machine(
            &dev("Side", "output", &["display", "vesper"]),
            &names,
            "Booth",
            &[]
        ));
        assert!(vesper_machine(
            &dev("booth", "output", &["display"]),
            &names,
            "Booth",
            &[]
        ));
        assert!(vesper_machine(
            &dev("Chapel Box", "output", &["display"]),
            &names,
            "Booth",
            &[]
        ));
        // M3-2: a Node a Vesper box reported as its own (by fingerprint), whatever its name.
        assert!(vesper_machine(
            &dev("mini-7", "output", &["display"]),
            &names,
            "Booth",
            &["fp-mini-7".to_string()]
        ));
    }

    /// No IDN Node here (unit tests).
    #[derive(Debug)]
    struct NoNodes;

    impl Nodes for NoNodes {
        fn own(&self) -> Option<String> {
            None
        }
        fn source_name(&self, name: &str) -> String {
            format!("SITE ({name})")
        }
        fn apply(
            &self,
            _: &Site,
            _: &str,
            _: serde_json::Map<String, serde_json::Value>,
        ) -> Result<(), String> {
            Err("no Node".into())
        }
        fn report(&self, _: &Site, _: &str) -> Option<idn_open_protocol::xml::Element> {
            None
        }
    }

    /// X1-2 / X2-4 / H01-2 (bug run 6): a machine is a Vesper machine only while it runs one:
    /// a removed or long-offline `(Vesper)` device and a box that stopped reporting its Node no
    /// longer count, and on a machine whose Launcher has the display role only live evidence
    /// does. One reported Node per box.
    #[test]
    fn a_machine_stops_being_a_vesper_machine_when_it_no_longer_runs_vesper() {
        let dir = std::env::temp_dir().join(format!("vesper-mosaic-ev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Mosaic::load(&dir, Duration::from_secs(5), Arc::new(NoNodes));
        let chapel = dev("Chapel", "output", &["display"]);
        let mini = dev("mini-7", "output", &["display"]);
        let mut app = dev("Chapel (Vesper)", "app", &[]);
        let runs = |m: &Mosaic, app: &SiteDevice, d: &SiteDevice| {
            m.evidence(std::slice::from_ref(app))
                .runs_vesper(d, "Booth")
        };
        // By name: online, recently offline, long offline, removed.
        assert!(runs(&m, &app, &chapel));
        app.health = DeviceHealth::Offline;
        let ago = |s: u64| {
            let t = std::time::SystemTime::now() - Duration::from_secs(s);
            crate::auth::rfc3339(t, true)
        };
        app.last_seen = Some(ago(120));
        assert!(runs(&m, &app, &chapel));
        app.last_seen = Some(ago(VESPER_GONE.as_secs() + 60));
        assert!(!runs(&m, &app, &chapel));
        app.last_seen = None;
        assert!(!runs(&m, &app, &chapel));
        app.health = DeviceHealth::Removed;
        assert!(!runs(&m, &app, &chapel));
        // Re-roled by its Launcher: a server that stopped a minute ago doesn't count, a running
        // one does; the presentation role again drops that.
        app.health = DeviceHealth::Offline;
        app.last_seen = Some(ago(120));
        m.note_launcher("CHAPEL", &["display".into()]);
        assert!(!runs(&m, &app, &chapel));
        app.health = DeviceHealth::Online;
        assert!(runs(&m, &app, &chapel));
        app.health = DeviceHealth::Offline;
        m.note_launcher("Chapel", &["presentation".into()]);
        assert!(runs(&m, &app, &chapel));

        // By the Node a box reports: while it reports; one Node per box.
        let none = dev("Other (Vesper)", "app", &[]);
        m.note_vesper_node("fp-box", "fp-mini-7", "Chapel");
        assert!(runs(&m, &none, &mini));
        let age = |m: &Mosaic, s: u64| {
            lock(&m.store).vesper_boxes.get_mut("fp-box").unwrap().seen -= s;
        };
        age(&m, 120);
        assert!(runs(&m, &none, &mini));
        m.note_launcher("mini-7", &["display".into()]);
        assert!(!runs(&m, &none, &mini), "re-roled, and not reporting live");
        m.note_launcher("mini-7", &[]);
        age(&m, VESPER_GONE.as_secs());
        assert!(!runs(&m, &none, &mini), "the box stopped reporting");
        m.note_vesper_node("fp-box", "fp-mini-7", "Chapel");
        assert!(runs(&m, &none, &mini));
        m.note_vesper_node("fp-box", "fp-other", "Chapel");
        assert!(!runs(&m, &none, &mini), "the box's Node is another one now");
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("machine/mosaic.json")).unwrap())
                .unwrap();
        assert_eq!(kept["vesperBoxes"]["fp-box"]["node"], "fp-other");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kept change a box away didn't take waits for the box (answered as done, the screen
    /// marked); a box that answers and refuses it is the error; reading the box again clears
    /// the mark (that round sends what was kept).
    #[test]
    fn a_change_for_a_box_away_waits_for_it() {
        let dir = std::env::temp_dir().join(format!("vesper-mosaic-wait-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Mosaic::load(&dir, Duration::from_secs(5), Arc::new(NoNodes));
        let no = || Err(api(ErrorCode::Unavailable, "no answer"));
        // Never read: away.
        assert!(m.away("box"));
        assert!(m.kept("box", 2, no()).is_ok());
        assert!(lock(&m.live)["box"].waiting.contains(&2));
        assert!(m.kept("box", 0, no()).is_ok(), "the box's power");
        // Answering, it refused: the error, nothing waits.
        lock(&m.live).get_mut("box").unwrap().reachable = true;
        assert!(!m.away("box"));
        assert_eq!(
            m.kept("box", 3, no()).unwrap_err().code,
            ErrorCode::Unavailable
        );
        assert!(!lock(&m.live)["box"].waiting.contains(&3));
        assert!(m.kept("box", 3, Ok(())).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// H01-1 (bug run 6): a tile-only command (or a screen leaving a wall) taken counts as sent,
    /// so it isn't posted again every poll.
    #[test]
    fn a_tile_command_taken_counts_as_sent() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("vesper-mosaic-sent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = Mosaic::load(&dir, Duration::from_secs(5), Arc::new(NoNodes));
        lock(&m.store).screen_mut("box", 1).unsent = true;
        let cmd = lock(&m.store).settings_command("box", 1, true).unwrap();
        assert_eq!(cmd, json!({"screen": 1, "wall": null}));
        // Another command taken (it changed since) leaves it unsent.
        m.settings_taken("box", 1, &json!({"screen": 1, "wall": {"rows": 1}}));
        assert!(lock(&m.store).boxes["box"].screens[&1].unsent);
        m.settings_taken("box", 1, &cmd);
        assert!(!lock(&m.store).boxes["box"].screens[&1].unsent);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A machine that may be a display driven through the site is asked at once, then once in a
    /// while, and at once again when it comes onto the site's link; that it is one is kept.
    #[test]
    fn a_machine_is_asked_once_in_a_while_whether_it_is_a_display() {
        let dir =
            std::env::temp_dir().join(format!("vesper-mosaic-displays-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let m = Mosaic::load(&dir, Duration::from_secs(5), Arc::new(NoNodes));
        let none: Vec<String> = Vec::new();
        assert_eq!(m.displays_to_ask(), none);
        *lock(&m.maybe_displays) = vec![("fp-tv".into(), false)];
        assert_eq!(m.displays_to_ask(), ["fp-tv"]);
        assert_eq!(m.displays_to_ask(), none, "just asked");
        *lock(&m.maybe_displays) = vec![("fp-tv".into(), true)];
        assert_eq!(m.displays_to_ask(), ["fp-tv"], "it came onto the link");
        assert_eq!(m.displays_to_ask(), none);
        // Gone, and back: asked at once.
        lock(&m.maybe_displays).clear();
        assert_eq!(m.displays_to_ask(), none);
        *lock(&m.maybe_displays) = vec![("fp-tv".into(), true)];
        assert_eq!(m.displays_to_ask(), ["fp-tv"]);

        // Not one: nothing is kept for it. One: kept, with its choice, over a restart.
        m.note_display("fp-tv", false);
        assert!(!lock(&m.store).boxes.contains_key("fp-tv"));
        m.note_display("fp-tv", true);
        lock(&m.store).screen_mut("fp-tv", 1).feed = Some(MosaicFeed::Source {
            source: "BOOTH (Program)".into(),
        });
        m.save(&lock(&m.store)).unwrap();
        let again = Mosaic::load(&dir, Duration::from_secs(5), Arc::new(NoNodes));
        assert!(lock(&again.store).boxes["fp-tv"].display);
        // No longer one: its choice stays kept.
        again.note_display("fp-tv", false);
        let s = lock(&again.store);
        assert!(!s.boxes["fp-tv"].display);
        assert!(s.boxes["fp-tv"].screens[&1].feed.is_some());
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// M3b (the IDN maintainers, 2026-11-26): router lists compare whatever their separators.
    #[test]
    fn router_lists_compare_whatever_their_separators() {
        assert!(same_routers(
            "Channel Main=A; Channel Side=",
            "Channel Side=\nChannel Main=A"
        ));
        assert!(!same_routers("Channel Main=A", "Channel Main=B"));
    }

    /// M3-2: an admin's address overrides the one the Site Manager sees the Node at, which
    /// comes before the one the box asked to join from.
    #[test]
    fn a_boxs_address_comes_from_the_site() {
        let mut b = StoredBox {
            joined_from: Some("192.0.2.9".into()),
            ..Default::default()
        };
        assert_eq!(
            address_of(Some(&b), None),
            Some(("192.0.2.9".into(), MosaicAddressFrom::Join))
        );
        assert_eq!(
            address_of(
                Some(&b),
                Some(("192.0.2.40".into(), MosaicAddressFrom::Site))
            ),
            Some(("192.0.2.40".into(), MosaicAddressFrom::Site))
        );
        b.address = Some("lobby.local".into());
        assert_eq!(
            address_of(
                Some(&b),
                Some(("192.0.2.40".into(), MosaicAddressFrom::Site))
            ),
            Some(("lobby.local".into(), MosaicAddressFrom::Admin))
        );
        assert_eq!(address_of(None, None), None);
    }

    #[test]
    fn a_channel_resolves_to_its_source() {
        let s = Store {
            channels: vec![StoredChannel {
                id: "c1".into(),
                name: "Main".into(),
                source: "BOOTH (Program)".into(),
            }],
            ..Default::default()
        };
        let ch = |c: &str| MosaicFeed::Channel { channel: c.into() };
        let nodes = IdnNodes::new(false);
        let none = Routing::default();
        assert_eq!(resolve(&s, &none, &nodes, &ch("c1")), "BOOTH (Program)");
        assert_eq!(resolve(&s, &none, &nodes, &ch("gone")), "");
        assert_eq!(resolve(&s, &none, &nodes, &MosaicFeed::None), "");
        // M3-3: on its router, a channel is the router's source on this server.
        let want = wanted_routers(&s);
        assert_eq!(routers_list(&want), "Channel Main=BOOTH (Program)");
        let on = Routing {
            host: Some("fp-site".into()),
            applied: Some(want),
            ..Default::default()
        };
        assert_eq!(
            resolve(&s, &on, &nodes, &ch("c1")),
            format!(
                "{} (Channel Main)",
                idn_open_protocol::discovery::hostname()
            )
        );
        assert_eq!(router_name("Lobby = (East); 2"), "Channel Lobby East 2");
    }

    /// H01-1: a file from before "never set" feeds: a "none" feed outside a wall is taken as
    /// never set (it was what a settings change left), a wall tile's stays.
    #[test]
    fn an_older_file_takes_none_feeds_as_never_set() {
        let mut s: Store = serde_json::from_value(serde_json::json!({
            "boxes": {"fp-a": {"screens": {
                "1": {"feed": {"kind": "none"}, "settings": {"fit": "fill"}},
                "2": {"feed": {"kind": "none"}},
                "3": {"feed": {"kind": "source", "source": "BOOTH (Program)"}},
            }}},
            "walls": [{"id": "w", "name": "Front", "rows": 1, "columns": 1, "bezelMm": [0.0, 0.0],
                "cells": [{"row": 0, "column": 0, "machine": "fp-a", "screen": 2}]}],
        }))
        .unwrap();
        s.upgrade();
        let sc = &s.boxes["fp-a"].screens;
        assert_eq!(sc[&1].feed, None);
        assert_eq!(sc[&2].feed, Some(MosaicFeed::None), "a wall's tile");
        assert!(matches!(sc[&3].feed, Some(MosaicFeed::Source { .. })));
        // Saved as the new format: read again, nothing changes.
        let again: Store = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(again.version, STORE_VERSION);
        assert_eq!(again.boxes["fp-a"].screens[&2].feed, Some(MosaicFeed::None));
        let mut again = again;
        again.upgrade();
        assert_eq!(again.boxes["fp-a"].screens[&2].feed, Some(MosaicFeed::None));
    }

    /// X3-1: a screen that left a wall, with no settings of its own, is told `wall: null` while
    /// that hasn't reached its box; R1-7: a wall's group fits the service's 64 bytes.
    #[test]
    fn a_tile_leaving_is_sent_until_taken_and_groups_fit() {
        let mut s = Store::default();
        s.screen_mut("fp-a", 1).feed = Some(MosaicFeed::None);
        assert_eq!(s.settings_command("fp-a", 1, false), None);
        assert_eq!(
            s.settings_command("fp-a", 1, true),
            Some(serde_json::json!({"screen": 1, "wall": null}))
        );
        let w = StoredWall {
            id: "w".into(),
            name: "Ж".repeat(48),
            rows: 1,
            columns: 1,
            bezel_mm: [0.0, 0.0],
            screen_mm: None,
            feed: MosaicFeed::None,
            cells: vec![],
        };
        let g = w.group();
        assert!(g.len() <= GROUP_MAX && g.starts_with("wall:ЖЖ"), "{g}");
    }

    /// D3: a box is kept by its Launcher's machine ID too: re-joined under a new fingerprint,
    /// it keeps its screens, its address and its walls' cells (its logo is sent again, its
    /// settings sent again); a format 1 file reads, and is written as format 2.
    #[test]
    fn a_rejoined_box_keeps_its_screens_and_walls() {
        let v1 = serde_json::json!({
            "version": 1,
            "boxes": {"fp-old": {"address": "192.0.2.40", "logo": "abcd",
                "screens": {"1": {"feed": {"kind": "source", "source": "STUDIO (Program)"},
                                  "settings": {"rotation": 90}}}}},
            "walls": [{"id": "w", "name": "Front", "rows": 1, "columns": 2, "bezelMm": [0, 0],
                       "cells": [{"row": 0, "column": 0, "machine": "fp-old", "screen": 1}]}],
        });
        let mut s: Store = serde_json::from_value(v1).unwrap();
        s.upgrade();
        assert_eq!(s.version, 2);
        // Its first Launcher report: the box gets the machine ID, nothing moves.
        let gone = |_: &str| false;
        assert_eq!(s.rekey("machine-1", "fp-old", gone), None);
        assert_eq!(s.boxes["fp-old"].machine_id.as_deref(), Some("machine-1"));
        // Re-joined: a new fingerprint for the same machine.
        // (Not while the old one is still online in the site: two boxes, nothing moves, and
        // the new one isn't bound yet, so the move is tried again: R10 B4-3.)
        assert_eq!(s.rekey("machine-1", "fp-new", |f| f == "fp-old"), None);
        assert!(s.boxes["fp-old"].screens.contains_key(&1));
        assert!(s.boxes.get("fp-new").is_none_or(|b| b.machine_id.is_none()));
        assert_eq!(s.rekey("machine-1", "fp-new", gone), Some("fp-old".into()));
        assert!(!s.boxes.contains_key("fp-old"));
        let b = &s.boxes["fp-new"];
        assert_eq!(b.machine_id.as_deref(), Some("machine-1"));
        assert_eq!(b.address.as_deref(), Some("192.0.2.40"));
        assert_eq!(b.logo, None, "the logo goes again");
        let sc = &b.screens[&1];
        assert_eq!(
            sc.feed,
            Some(MosaicFeed::Source {
                source: "STUDIO (Program)".into()
            })
        );
        assert!(sc.unsent, "its settings go to the new box");
        assert_eq!(s.walls[0].cells[0].machine, "fp-new");
        // Written as format 2 with the machine ID; the format before reads it (unknown
        // fields ignored, its upgrade a no-op past 1).
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["version"], 2);
        assert_eq!(j["boxes"]["fp-new"]["machineId"], "machine-1");
        // Another machine's report doesn't take it.
        assert_eq!(s.rekey("machine-2", "fp-other", gone), None);
        assert!(s.boxes.contains_key("fp-new"));
        // R9 X1-1: a new fingerprint that has screens of its own leaves the old box as it is
        // (before, the old box and its screens were dropped, its wall cells left dangling).
        s.screen_mut("fp-third", 2).feed = Some(MosaicFeed::None);
        assert_eq!(s.rekey("machine-1", "fp-third", gone), None);
        assert!(s.boxes["fp-new"].screens.contains_key(&1), "kept");
        assert_eq!(s.walls[0].cells[0].machine, "fp-new");
    }

    /// R9 A2-1: a Vesper box whose address changed (DHCP) is found again: the old address,
    /// failing, gives way to the Launcher's latest and then the Site Manager's for its Node.
    #[test]
    fn a_box_whose_address_changed_is_found_again() {
        use MosaicAddressFrom::{Launcher, Site};
        let launcher = |a: &str| StoredLauncher {
            fingerprint: "fp-LOBBY".into(),
            port: mosaic_box::HTTPS_PORT,
            version: "0.1.0".into(),
            address: Some(a.into()),
            seen: 0,
        };
        let mut c = Candidate {
            device: dev("LOBBY", "app", &[]),
            reported: Some("192.0.2.40".into()),
            launcher: Some(("machine-1".into(), launcher("192.0.2.40"))),
            twin: None,
        };
        let at = |a: &str, f| Some((a.to_string(), f));
        let mut l = Live::default();
        // Not read yet: where its Launcher reported from.
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.40", Launcher));
        note_reached(&mut l, ("192.0.2.40".into(), Launcher), true);
        l.site_address = Some("192.0.2.40".into());
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.40", Site));
        // A new address after a power cut: its Launcher reports from it, the Site Manager sees
        // its Node there a little later.
        c.launcher = Some(("machine-1".into(), launcher("192.0.2.57")));
        note_reached(&mut l, ("192.0.2.40".into(), Site), false);
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.57", Launcher));
        note_reached(&mut l, ("192.0.2.57".into(), Launcher), true);
        l.site_address = Some("192.0.2.57".into());
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.57", Site));
        // Its Launcher quiet (its address stale), the Site Manager's for its Node next.
        c.launcher = Some(("machine-1".into(), launcher("192.0.2.57")));
        c.reported = Some("192.0.2.61".into());
        note_reached(&mut l, ("192.0.2.57".into(), Site), false);
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.61", Site));
        // Nowhere: round again from the first.
        note_reached(&mut l, ("192.0.2.61".into(), Site), false);
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.57", Site));
        note_reached(&mut l, ("192.0.2.57".into(), Site), false);
        assert_eq!(reported_of(&c, Some(&l)), at("192.0.2.61", Site));
    }

    /// R9 A2-2 / X2-6, R10 B4-2 / B4-4: which Launcher's claim on a box counts.
    #[test]
    fn a_confirmed_claim_wins_and_stays_while_the_box_is_online() {
        let now = 10_000_000;
        let gone = VESPER_GONE.as_secs();
        let claim = |fp: &str, seen: u64| StoredLauncher {
            fingerprint: fp.into(),
            port: mosaic_box::HTTPS_PORT,
            version: "0.1.0".into(),
            address: Some("192.0.2.40".into()),
            seen,
        };
        let none = HashMap::new();
        let mut s = Store::default();
        s.boxes.entry("fp-B".into()).or_default().machine_id = Some("machine-B".into());
        s.launchers
            .insert("machine-B".into(), claim("fp-B", now - 30));
        // Another machine claims B, later: B's own (confirmed) claim still wins.
        s.launchers
            .insert("machine-A".into(), claim("fp-B", now - 1));
        // A new box claimed by two machines: the one it refused comes last.
        s.launchers
            .insert("machine-C".into(), claim("fp-N", now - 1));
        s.launchers
            .insert("machine-D".into(), claim("fp-N", now - 5));
        let refused = HashMap::from([(
            "machine-C".to_string(),
            ("fp-N".to_string(), Instant::now()),
        )]);
        let c = s.claims(&[], &refused, &[], now);
        assert_eq!(c["fp-B"].machine, "machine-B");
        assert!(c["fp-B"].confirmed);
        assert_eq!(c["fp-N"].machine, "machine-D");
        assert!(!c["fp-N"].confirmed);
        assert_eq!(s.claims(&[], &none, &[], now)["fp-N"].machine, "machine-C");
        // B's Launcher quiet for longer than VESPER_GONE (also right after a restart, nothing
        // read yet: R10 B4-2): kept while B's Node is online in the site; an unconfirmed claim
        // that old isn't.
        s.launchers.remove("machine-A");
        s.launchers
            .insert("machine-B".into(), claim("fp-B", now - gone - 1));
        s.launchers
            .insert("machine-D".into(), claim("fp-N", now - gone - 1));
        s.launchers.remove("machine-C");
        assert!(s.claims(&[], &none, &[], now).is_empty());
        let online = ["fp-B".to_string(), "fp-N".to_string()];
        let c = s.claims(&[], &none, &online, now);
        assert_eq!(c.len(), 1);
        assert_eq!(c["fp-B"].machine, "machine-B");
        assert_eq!(c["fp-B"].launcher.address.as_deref(), Some("192.0.2.40"));

        // R10 B4-4: two boxes reporting one machine ID (a copied image). B is bound to it; its
        // twin T reported last. Both keep a claim while both are online, whichever reported
        // last, each naming the other.
        s.launchers.remove("machine-D");
        let b_report = claim("fp-B", now - 20);
        let t_report = claim("fp-T", now - 5);
        s.launchers.insert("machine-B".into(), t_report.clone());
        let recent = vec![
            ("machine-B".to_string(), b_report.clone()),
            ("machine-B".to_string(), t_report.clone()),
        ];
        let online = ["fp-B".to_string(), "fp-T".to_string()];
        for _ in 0..2 {
            let c = s.claims(&recent, &none, &online, now);
            assert_eq!(c.len(), 2, "{c:?}");
            assert!(c["fp-B"].confirmed);
            assert!(!c["fp-T"].confirmed);
            assert_eq!(c["fp-B"].twin.as_deref(), Some("fp-T"));
            assert_eq!(c["fp-T"].twin.as_deref(), Some("fp-B"));
            s.launchers.insert("machine-B".into(), b_report.clone());
        }
        // After a restart (no reports this run yet), the bound box still has its claim, its
        // address not the other box's.
        s.launchers.insert("machine-B".into(), t_report.clone());
        let c = s.claims(&[], &none, &online, now);
        assert!(c["fp-B"].confirmed);
        assert_eq!(c["fp-B"].launcher.address, None);
        // The earlier box gone offline (a re-joined box's old identity): only the latest.
        let c = s.claims(&recent, &none, &["fp-T".to_string()], now);
        assert_eq!(c.len(), 1);
        assert!(c["fp-T"].twin.is_none());
    }

    fn screen(n: u32, status: MosaicScreenStatus, sync: Option<(&str, u64)>) -> MosaicScreen {
        MosaicScreen {
            number: n,
            name: format!("HDMI-{n}"),
            width: None,
            height: None,
            feed: MosaicFeed::None,
            showing: String::new(),
            test_pattern: false,
            settings: MosaicScreenSettings::default(),
            status,
            problem: None,
            wall: Some("w".into()),
            sync: sync.map(|(g, late)| MosaicSync {
                group: g.into(),
                mode: "sync/1".into(),
                delay_ms: 40.0 + n as f32,
                late: late * 10,
                late_recently: late,
            }),
            connected: None,
            modes: Vec::new(),
            mode: None,
            current_mode: None,
            waiting: false,
            power: None,
            slideshow: None,
        }
    }

    /// A kept box token is used only for the site it names (two sites' tokens).
    #[test]
    fn a_kept_token_is_used_only_for_its_site() {
        use base64::Engine as _;
        let token = |site: &str| {
            let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
            let claims = serde_json::json!({"v": 1, "site": site, "sub": "vesper",
                "aud": {"engine": "app:vesper-mosaic-display", "machine": "fp"},
                "scope": "control", "iat": 1, "exp": 2, "jti": "0123456789abcdef"});
            format!(
                "idn1.{}.{}",
                b64.encode(claims.to_string()),
                b64.encode([0u8; 64])
            )
        };
        let (a, b) = ("00112233aabbccdd", "ffeeddccbbaa9988");
        assert!(token_is_for_site(&token(a), a));
        assert!(!token_is_for_site(&token(b), a));
        assert!(token_is_for_site(&token(b), b));
        assert!(!token_is_for_site("not a token", a));
    }

    /// Oriel lists the sites a box can be switched to: joined, not active, not revoked.
    #[test]
    fn a_boxs_other_sites_are_those_it_can_switch_to() {
        let site = |name: &str, active, joined, revoked| protocol::IdnSite {
            name: name.into(),
            id: Some("0123456789abcdef".into()),
            active,
            joined,
            revoked,
            ..Default::default()
        };
        let sites = [
            site("Here", true, true, false),
            site("Chapel", false, true, false),
            site("Old", false, true, true),
            site("Asked", false, false, false),
            site(" ", false, true, false),
        ];
        assert_eq!(other_sites(&sites), ["Chapel", "0123456789abcdef"]);
        assert!(other_sites(&[]).is_empty());
    }

    #[test]
    fn a_walls_state_is_its_tiles_worst_and_their_sync() {
        let wall = StoredWall {
            id: "w".into(),
            name: "Front".into(),
            rows: 1,
            columns: 2,
            bezel_mm: [0.0, 0.0],
            screen_mm: None,
            feed: MosaicFeed::None,
            cells: vec![
                MosaicWallCell {
                    row: 0,
                    column: 0,
                    machine: "fp-a".into(),
                    screen: 1,
                },
                MosaicWallCell {
                    row: 0,
                    column: 1,
                    machine: "fp-a".into(),
                    screen: 2,
                },
            ],
        };
        assert_eq!(
            wall.tile(&wall.cells[1]).group.as_deref(),
            Some("wall:Front")
        );
        let boxed = |screens: Vec<MosaicScreen>| {
            vec![MosaicBox {
                machine: "fp-a".into(),
                name: "Lobby".into(),
                health: DeviceHealth::Online,
                via_site: false,
                address: None,
                address_from: None,
                logo_state: None,
                reachable: true,
                problem: None,
                screens,
                version: None,
                launcher_machine: None,
                update_needed: None,
                note: None,
                capabilities: vec![],
                power: None,
                site_notice: None,
                other_sites: vec![],
            }]
        };
        let ok = wall_state(
            &wall,
            &boxed(vec![
                screen(1, MosaicScreenStatus::Showing, Some(("wall:Front", 0))),
                screen(2, MosaicScreenStatus::Showing, Some(("wall:Front", 0))),
            ]),
        );
        assert_eq!(ok.status, MosaicScreenStatus::Showing);
        assert!(ok.synced);
        assert_eq!(ok.delay_ms, Some(42.0));
        assert_eq!(ok.problem, None);
        let late = wall_state(
            &wall,
            &boxed(vec![
                screen(1, MosaicScreenStatus::Showing, Some(("wall:Front", 3))),
                screen(2, MosaicScreenStatus::Showing, Some(("wall:Front", 0))),
            ]),
        );
        assert!(!late.synced);
        assert_eq!(late.late_recently, 3);
        let lost = wall_state(
            &wall,
            &boxed(vec![
                screen(1, MosaicScreenStatus::Showing, Some(("wall:Front", 0))),
                screen(2, MosaicScreenStatus::Lost, None),
            ]),
        );
        assert_eq!(lost.status, MosaicScreenStatus::Lost);
        assert!(
            lost.problem
                .unwrap()
                .starts_with("Row 1, column 2 (Lobby · HDMI-2)")
        );
        let gone = wall_state(&wall, &[]);
        assert_eq!(gone.status, MosaicScreenStatus::Offline);
        assert!(!gone.synced);
    }

    #[test]
    fn a_lone_screen_kept_in_step_gets_a_one_by_one_wall_in_its_group() {
        let mut s = MosaicScreenSettings {
            step_group: Some(" Front ".into()),
            ..Default::default()
        };
        let t = step_tile(&s).expect("a tile");
        assert_eq!((t.rows, t.columns, t.row, t.column), (1, 1, 0, 0));
        assert_eq!(t.group.as_deref(), Some("step:Front"));
        assert_eq!(t.bezel_mm, [0.0, 0.0]);
        // As the box is told it, and as it reads back (the group too).
        s.tile = Some(t);
        let body = client::settings_body(2, &s);
        assert_eq!(
            body["wall"],
            serde_json::json!({"rows": 1, "cols": 1, "row": 0, "col": 0,
                               "bezel_mm": {"h": 0.0, "v": 0.0}, "group": "step:Front"})
        );
        let back = client::read_settings(&body);
        assert_eq!(back.step_group.as_deref(), Some("Front"));
        assert_eq!(back.tile, s.tile);
        assert!(client::check_settings(&back).is_ok());
        // No group, an empty one: no tile.
        s.step_group = Some("  ".into());
        assert_eq!(step_tile(&s), None);
        s.step_group = None;
        assert_eq!(step_tile(&s), None);
        // A wall's group isn't a step group.
        let wall = serde_json::json!({"wall": {"rows": 1, "cols": 2, "row": 0, "col": 1,
                                               "group": "wall:Side"}});
        assert_eq!(client::read_settings(&wall).step_group, None);
    }

    #[test]
    fn step_groups_are_checked_as_people_give_them() {
        assert_eq!(check_step_group(None), Ok(None));
        assert_eq!(check_step_group(Some("   ")), Ok(None));
        assert_eq!(
            check_step_group(Some(" Stage left ")),
            Ok(Some("Stage left".into()))
        );
        assert!(check_step_group(Some(&"x".repeat(model::STEP_GROUP_MAX + 1))).is_err());
        assert!(check_step_group(Some("a\nb")).is_err());
        // `step:` and the longest name fit IDN's 64-character sync group.
        assert!(protocol::STEP_PREFIX.len() + model::STEP_GROUP_MAX <= 64);
    }
}

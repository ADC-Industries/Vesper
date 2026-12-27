//! What this PC does (`docs/LAUNCHER-PLAN.md`, "Roles and products"): a **role** (Both on this
//! PC, Operator station, Server, Display box) ticks the **products** it needs by default (Oriel,
//! the Vesper server, Codex, Vesper Mosaic Display), and the person may tick or untick any of
//! them. The Launcher installs what is ticked and missing, removes what is unticked and
//! installed, and starts, stops and joins as the role needs ([`crate::roles`] runs the steps).
//!
//! **Codex is not a download**: it is the server's library, kept on this PC or not
//! ([`Library`]). A new site keeps it here by default; a server joining an existing site uses the
//! site's library, and may keep a copy here.
//!
//! Where products come from ([`Source`]): the site's update channel when this PC reaches the
//! site's server, else Vesper's releases on GitHub, signed and verified as every update; or the
//! signed installers a person downloaded and gave the Launcher (`POST /launcher/v1/packages`).
//!
//! The choice lives in `setup.json` ([`crate::setup::SetupFile`]): `role`, `products`
//! (overrides), `site`, `source`. A machine set up by an earlier Launcher (`roles`
//! `presentation` / `display`) is shown with the role that matches it ([`from_legacy`]) and
//! nothing on it changes until someone chooses here.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A product the person can tick: its key in the API, its package's product ID (none for
/// Codex, a setting of the server), its name and what it is for.
pub struct ProductDef {
    /// `oriel`, `site-manager`, `transept`, `cantor`, `server`, `codex`, `display`.
    pub key: &'static str,
    /// Its packages' product ID (`""`: Codex, the server's library).
    pub product: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it does, for people.
    pub what: &'static str,
}

/// The products, in the order the screens show them.
pub const PRODUCTS: &[ProductDef] = &[
    ProductDef {
        key: "oriel",
        product: "vesper-oriel",
        name: "Oriel",
        what: "The control app volunteers use during services",
    },
    ProductDef {
        key: "site-manager",
        product: "vesper-site-manager",
        name: "Site Manager",
        what: "Looks after the site: machines, PCs, users, backups and updates",
    },
    ProductDef {
        key: "transept",
        product: "vesper-transept",
        name: "Transept",
        what: "The livestream switcher: cameras, scenes and the stream",
    },
    ProductDef {
        key: "cantor",
        product: "vesper-cantor",
        name: "Cantor | Live",
        what: "The sound desk: channels, buses, monitors and the stream mix",
    },
    ProductDef {
        key: "server",
        product: protocol::PRODUCT_ID,
        name: "Vesper server",
        what: "Sends slides, lyrics and media to your screens",
    },
    ProductDef {
        key: "codex",
        product: "",
        name: "Codex",
        what: "The library: songs, media, themes and settings",
    },
    ProductDef {
        key: "display",
        product: crate::mosaic_display::PRODUCT_ID,
        name: "Mosaic Display",
        what: "Shows the screens your site sends to this box",
    },
];

/// The product of `key`.
pub fn product_def(key: &str) -> Option<&'static ProductDef> {
    PRODUCTS.iter().find(|p| p.key == key)
}

/// A role: its ID, name, what it's for and the products it ticks by default.
pub struct RoleDef {
    /// `both`, `operator`, `server`, `display`.
    pub id: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it's for.
    pub description: &'static str,
    /// The products ticked by default (Codex follows the site's library choice).
    pub products: &'static [&'static str],
}

/// The roles offered.
pub const ROLES: &[RoleDef] = &[
    RoleDef {
        id: "both",
        name: "Both on this PC",
        description: "The server and Oriel together. For a church running everything from one computer.",
        products: &["oriel", "site-manager", "server"],
    },
    RoleDef {
        id: "operator",
        name: "Operator station",
        description: "Volunteers run services here with Oriel. The server is another PC.",
        products: &["oriel"],
    },
    RoleDef {
        id: "server",
        name: "Server",
        description: "Sends the slides and video to your screens. Can live in a rack or closet with no one at it.",
        products: &["site-manager", "server"],
    },
    RoleDef {
        id: "display",
        name: "Display box",
        description: "A small PC behind a TV or projector that shows what the site sends it.",
        products: &["display"],
    },
];

/// Roles that come later (shown greyed): `(id, name)`.
pub const LATER_ROLES: &[(&str, &str)] = &[
    ("mixer", "Audio mixer"),
    ("switcher", "Video switcher"),
    ("intercom", "Intercom station"),
];

/// Why the display box role (and Mosaic Display) isn't offered on a platform with no package
/// of it (Linux and Windows have one).
pub const DISPLAY_LATER: &str = "Not available on this kind of PC yet.";

/// The role of `id`.
pub fn role_def(id: &str) -> Option<&'static RoleDef> {
    ROLES.iter().find(|r| r.id == id)
}

/// Where the site's library (Codex) is, for a server on this PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Library {
    /// The library is kept on this PC (a new site's default).
    #[default]
    Here,
    /// A new site whose library will be on another server.
    None,
    /// Joining a site: use the site's library (the default).
    Site,
    /// Joining a site: use the site's library and keep a copy here.
    Copy,
}

impl Library {
    /// Whether Codex is on this PC.
    pub fn here(self) -> bool {
        matches!(self, Library::Here | Library::Copy)
    }
}

/// The site a server on this PC is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SiteMode {
    /// It starts a new site.
    #[default]
    New,
    /// It joins an existing site as another server.
    Join,
    /// It takes the place of a lost server, from its backup ([`crate::restore`]).
    Restore,
}

/// The site step of the setup (servers only, besides `onTv`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SiteChoice {
    /// A new site, or join an existing one.
    #[serde(default)]
    pub mode: SiteMode,
    /// The new site's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The site's server to join (its host name or address: discovery is always port 5959).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The library (default: `here` for a new site, `site` when joining).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<Library>,
    /// A display box finishes joining on the TV (it shows a code there to approve): the
    /// Launcher doesn't join it.
    #[serde(default)]
    pub on_tv: bool,
}

impl SiteChoice {
    /// The library chosen, or the mode's default.
    pub fn library(&self) -> Library {
        self.library.unwrap_or(match self.mode {
            SiteMode::New | SiteMode::Restore => Library::Here,
            SiteMode::Join => Library::Site,
        })
    }
}

/// Where the products are installed from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The site's update channel when the site's server answers, else GitHub.
    #[default]
    Auto,
    /// The site's update channel only.
    Site,
    /// Vesper's releases on GitHub only.
    Internet,
    /// The signed packages a person gave the Launcher (`POST /launcher/v1/packages`) only.
    File,
}

/// What the person chose (`PUT /launcher/v1/machine`, `POST …/machine/review`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choice {
    /// The role.
    pub role: String,
    /// Products ticked (`true`) or unticked (`false`) against the role's defaults.
    #[serde(default)]
    pub products: BTreeMap<String, bool>,
    /// The site (servers), or finishing on the TV (display boxes).
    #[serde(default)]
    pub site: SiteChoice,
}

/// The products wanted on this PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wanted {
    /// Oriel.
    pub oriel: bool,
    /// Vesper Site Manager.
    #[serde(rename = "site-manager")]
    pub site_manager: bool,
    /// Vesper Transept (the livestream switcher app).
    pub transept: bool,
    /// Vesper Cantor (the sound desk app).
    pub cantor: bool,
    /// The Vesper server.
    pub server: bool,
    /// Codex (the library) on this PC: a server's setting.
    pub codex: bool,
    /// Vesper Mosaic Display.
    pub display: bool,
}

impl Wanted {
    /// Whether `key` is wanted.
    pub fn has(&self, key: &str) -> bool {
        match key {
            "oriel" => self.oriel,
            "site-manager" => self.site_manager,
            "transept" => self.transept,
            "cantor" => self.cantor,
            "server" => self.server,
            "codex" => self.codex,
            "display" => self.display,
            _ => false,
        }
    }

    /// The roles of earlier Launchers the services follow (`presentation`: the server runs,
    /// `display`: the display box is set up), for [`crate::roles::plan`].
    pub fn service_roles(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.display {
            v.push("display".to_string());
        }
        if self.server {
            v.push("presentation".to_string());
        }
        v
    }
}

/// The products that are apps with a window of their own: a server runs without them, so one
/// that can't be installed never fails a server's setup ([`crate::roles`]).
pub const APPS: &[&str] = &["oriel", "site-manager", "transept", "cantor"];

/// Whether `key` is a product a role can default to (by the role's defaults and the library).
/// `desktop`: this PC has a desktop ([`crate::launcher::Launcher::has_desktop`]); without one
/// a server gets no Vesper Site Manager by itself: its pages are at the server's `/admin/`.
fn default_on(role: &RoleDef, key: &str, library: Library, desktop: bool) -> bool {
    if key == "site-manager" && !desktop {
        return false;
    }
    if key == "codex" {
        return role.products.contains(&"server") && library.here();
    }
    role.products.contains(&key)
}

/// The keys of the products `role` ticks by default on a PC with (`desktop`) or without a
/// desktop (Codex aside, which follows the library).
pub fn role_products(role: &RoleDef, desktop: bool) -> Vec<&'static str> {
    role.products
        .iter()
        .copied()
        .filter(|k| default_on(role, k, Library::None, desktop))
        .collect()
}

/// The products ticked by default for `role` with `site` (the role's, and Codex by the
/// library) on a PC with or without a `desktop`.
pub fn defaults(role: &str, site: &SiteChoice, desktop: bool) -> Wanted {
    let Some(r) = role_def(role) else {
        return Wanted::default();
    };
    let lib = site.library();
    Wanted {
        oriel: default_on(r, "oriel", lib, desktop),
        site_manager: default_on(r, "site-manager", lib, desktop),
        transept: default_on(r, "transept", lib, desktop),
        cantor: default_on(r, "cantor", lib, desktop),
        server: default_on(r, "server", lib, desktop),
        codex: default_on(r, "codex", lib, desktop),
        display: default_on(r, "display", lib, desktop),
    }
}

/// What `c` wants on a machine where the display box can (`display_ok`) or can't be set up,
/// with or without a `desktop`:
/// the role's defaults with the person's ticks. Refused: an unknown role or product, a role
/// that comes later, a display box (or Mosaic Display) where it can't be set up, the server
/// and Mosaic Display together (a display box runs no Vesper server), Codex without the server.
pub fn wanted(c: &Choice, display_ok: bool, desktop: bool) -> Result<Wanted, String> {
    if LATER_ROLES.iter().any(|(id, _)| *id == c.role) {
        return Err(format!("{:?} comes in a later release", c.role));
    }
    let Some(_) = role_def(&c.role) else {
        return Err(format!("{:?} isn't a role", c.role));
    };
    if c.role == "display" && !display_ok {
        return Err(format!("a display box: {DISPLAY_LATER}"));
    }
    let mut w = defaults(&c.role, &c.site, desktop);
    for (k, on) in &c.products {
        match k.as_str() {
            "oriel" => w.oriel = *on,
            "site-manager" => w.site_manager = *on,
            "transept" => w.transept = *on,
            "cantor" => w.cantor = *on,
            "server" => w.server = *on,
            "codex" => w.codex = *on,
            "display" => w.display = *on,
            _ => return Err(format!("{k:?} isn't a product")),
        }
    }
    if w.display && !display_ok {
        return Err(format!("Mosaic Display: {DISPLAY_LATER}"));
    }
    if w.display && w.server {
        return Err(
            "a display box runs no Vesper server: untick the Vesper server or Mosaic Display"
                .into(),
        );
    }
    if w.codex && !w.server {
        return Err("Codex is the server's library: tick the Vesper server too".into());
    }
    if c.site.mode == SiteMode::New
        && w.server
        && c.site.name.as_deref().is_some_and(|n| n.trim().is_empty())
    {
        return Err("give the new site a name".into());
    }
    if c.site.mode == SiteMode::Join
        && w.server
        && c.site.server.as_deref().is_none_or(|s| s.trim().is_empty())
    {
        return Err("choose the site to join, or type its server's name or address".into());
    }
    Ok(w)
}

/// The library a server is set up with for `c` and what it wants (Codex ticked or not).
pub fn library_for(c: &Choice, w: &Wanted) -> Option<Library> {
    if !w.server {
        return None;
    }
    Some(match (c.site.mode, w.codex) {
        (SiteMode::New | SiteMode::Restore, true) => Library::Here,
        (SiteMode::New | SiteMode::Restore, false) => Library::None,
        (SiteMode::Join, true) => Library::Copy,
        (SiteMode::Join, false) => Library::Site,
    })
}

/// The role that matches the roles an earlier Launcher acted on: a presentation server with
/// Oriel installed is "Both on this PC", without it "Server"; a display box is a display box.
/// `None`: no role (nothing was chosen, or none of these).
pub fn from_legacy(roles: &[String], oriel_installed: bool) -> Option<&'static str> {
    if roles.iter().any(|r| r == "display") {
        Some("display")
    } else if roles.iter().any(|r| r == "presentation") {
        Some(if oriel_installed { "both" } else { "server" })
    } else {
        None
    }
}

/// What the machine has now, for [`review`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Have {
    /// Oriel is installed.
    pub oriel: bool,
    /// Vesper Site Manager is installed.
    pub site_manager: bool,
    /// Vesper Transept is installed.
    pub transept: bool,
    /// Vesper Cantor is installed.
    pub cantor: bool,
    /// The Vesper server is installed.
    pub server: bool,
    /// Codex is on this PC (a server with its library here).
    pub codex: bool,
    /// Vesper Mosaic Display is installed.
    pub display: bool,
}

impl Have {
    /// Whether `key` is here.
    pub fn has(&self, key: &str) -> bool {
        match key {
            "oriel" => self.oriel,
            "site-manager" => self.site_manager,
            "transept" => self.transept,
            "cantor" => self.cantor,
            "server" => self.server,
            "codex" => self.codex,
            "display" => self.display,
            _ => false,
        }
    }
}

/// One row of a review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRow {
    /// The product's key (`place` for the PC's place in its site).
    pub key: String,
    /// Its name.
    pub name: String,
    /// What happens to it, for people.
    pub detail: String,
    /// Its download's size, when known (installed rows).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

/// What a change of role does before anything happens (`POST /launcher/v1/machine/review`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    /// The role.
    pub role: String,
    /// Its name.
    pub role_name: String,
    /// The products wanted.
    pub wanted: Wanted,
    /// Stays installed, with its settings (and the PC's place in its site, when it is in one).
    pub kept: Vec<ReviewRow>,
    /// Installed (downloaded first).
    pub installed: Vec<ReviewRow>,
    /// Stopped, then uninstalled.
    pub removed: Vec<ReviewRow>,
    /// The library's setting for a server on this PC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<Library>,
    /// The downloads' size in all, when every one is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_bytes: Option<u64>,
    /// Warnings to read first (the server removed: its library leaves this PC).
    pub warnings: Vec<String>,
    /// The change needs `confirm: true` (it removes the server).
    pub needs_confirm: bool,
    /// Nothing changes.
    pub nothing: bool,
}

/// The removal's words for `key`.
fn removed_detail(key: &str) -> &'static str {
    match key {
        "oriel" => {
            "Stopped, then uninstalled. Your songs and playlists live on the server, so nothing is lost."
        }
        "site-manager" => {
            "Stopped, then uninstalled. The site's settings live on the server, so nothing is lost; its pages stay at the server's web address."
        }
        "transept" => {
            "Stopped, then uninstalled. Its cameras and scenes live on the server, so nothing is lost."
        }
        "cantor" => {
            "Stopped, then uninstalled. The desk and its snapshots live on the server, so nothing is lost."
        }
        "server" => {
            "Stopped, then uninstalled. A backup of its library and settings stays on this PC; the media files aren't in the backup: they stay in its data folder."
        }
        "codex" => {
            "The library is no longer kept on this PC. A backup of it stays here (without the media files: they stay in the server's data folder)."
        }
        _ => "Stopped, then uninstalled.",
    }
}

/// The review of going from `have` to `want` (`role`), `sizes` the downloads' sizes by key
/// where known; `site_name`: the site this PC is in (its place there is kept).
pub fn review(
    role: &str,
    have: Have,
    want: Wanted,
    library: Option<Library>,
    sizes: &BTreeMap<String, u64>,
    site_name: Option<&str>,
) -> Review {
    let mut r = Review {
        role: role.to_string(),
        role_name: role_def(role).map_or(role, |d| d.name).to_string(),
        wanted: want,
        library,
        ..Review::default()
    };
    let mut total = Some(0u64);
    for p in PRODUCTS {
        let (h, w) = (have.has(p.key), want.has(p.key));
        let row = |detail: String, size| ReviewRow {
            key: p.key.into(),
            name: p.name.into(),
            detail,
            size_bytes: size,
        };
        match (h, w) {
            (true, true) => r
                .kept
                .push(row("Stays installed and keeps its settings.".into(), None)),
            (false, true) if p.key == "codex" => r.installed.push(row(
                match library {
                    Some(Library::Copy) => "Keeps a copy of the site's library on this PC.".into(),
                    _ => "Keeps the site's library on this PC.".into(),
                },
                None,
            )),
            (false, true) => {
                let size = sizes.get(p.key).copied();
                total = total.and_then(|t| size.map(|s| t + s));
                r.installed.push(row(
                    match size {
                        Some(s) => format!("{}. {} MB to download.", p.what, s.div_ceil(1 << 20)),
                        None => format!("{}.", p.what),
                    },
                    size,
                ))
            }
            (true, false) => r.removed.push(row(removed_detail(p.key).into(), None)),
            (false, false) => {}
        }
    }
    if let Some(site) = site_name {
        r.kept.push(ReviewRow {
            key: "place".into(),
            name: format!("This PC's place in {site}"),
            detail: "It stays joined under the same name. No new approval is needed.".into(),
            size_bytes: None,
        });
    }
    if r.removed.iter().any(|x| x.key == "server") {
        r.needs_confirm = true;
        r.warnings.push(
            "The Vesper server leaves this PC. Screens it runs go dark, and Oriel on other PCs has to use another server of the site. A backup of its library and settings stays on this PC; the media files aren't in the backup: they stay in its data folder."
                .into(),
        );
    }
    r.download_bytes = if r.installed.iter().any(|x| x.key != "codex") {
        total
    } else {
        None
    };
    r.nothing = r.installed.is_empty() && r.removed.is_empty();
    r
}

/// How a product's install or removal stands, as the setup and the window show it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductProgress {
    /// The product's key (`oriel`, `server`, `display`; `site` for joining a site).
    pub key: String,
    /// Its name.
    pub name: String,
    /// `install`, `remove` or `join`.
    pub action: String,
    /// `waiting`, `downloading`, `installing`, `done`, `failed`, `stopped` (cancelled; carried
    /// on later), `later` (an app a server's setup couldn't install and went on without: tried
    /// again by itself), `removing`, `removed`, `joining`, `waitingForApproval`.
    pub phase: String,
    /// Bytes downloaded (with what an earlier try kept).
    pub received: u64,
    /// The download's size, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Percent of the whole (downloading counts to 70, installing to 100), for a bar.
    pub percent: u8,
    /// Where it comes from: `site`, `internet` or `file`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// What happened, in plain words (a failure: what to do).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The technical details of a failure (for "Details").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    /// How many times it was tried.
    pub attempt: u32,
}

/// A download's part of the bar: received of total, counted to 70 %.
pub fn download_percent(received: u64, total: Option<u64>) -> u8 {
    match total {
        Some(t) if t > 0 => ((received.min(t) * 70) / t) as u8,
        _ => 0,
    }
}

/// A failed install's plain words and details: `error` (what the Launcher said), the download
/// as far as it got (`received` of `total`), where from.
pub fn plain_install_error(
    name: &str,
    error: &str,
    received: u64,
    total: Option<u64>,
    source: Source,
) -> (String, String) {
    let pct = total
        .filter(|t| *t > 0)
        .map(|t| (received.min(t) * 100 / t) as u8);
    let lower = error.to_lowercase();
    let mb = |b: u64| b.div_ceil(1 << 20);
    let details = match total {
        Some(t) if received > 0 => format!("{error} · received {} of {} MB", mb(received), mb(t)),
        _ => error.to_string(),
    };
    let text = if lower.contains("refused")
        || lower.contains("signature")
        || lower.contains("isn't one of")
        || lower.contains("doesn't match")
    {
        format!(
            "{name} wasn't installed: its package isn't signed by Vesper (or was changed on the way). Nothing was installed. Get it again from your church's server or Vesper's releases."
        )
    } else if lower.contains("stopped") && !lower.contains("apt") {
        match pct {
            Some(p) => format!(
                "{name}: stopped at {p}%. What's downloaded is kept: it carries on from {p}%."
            ),
            None => format!("{name}: stopped. It carries on from where it stopped."),
        }
    } else if lower.contains("no ")
        && (lower.contains("package") || lower.contains("has none") || lower.contains("found"))
        || lower.contains("has no ")
    {
        match source {
            Source::File => format!(
                "{name}: no signed package of it was given to the Launcher. Choose its installer and its .minisig file."
            ),
            Source::Site => format!(
                "{name}: your church's server has no package of it for this PC. Add one in Vesper Site Manager (Updates), or install from the internet."
            ),
            _ => format!(
                "{name}: no package of it for this PC was found on your church's server or on the internet."
            ),
        }
    } else if lower.contains("download")
        || lower.contains("connection")
        || lower.contains("offline")
        || lower.contains("can't be reached")
        || lower.contains("timed out")
        || lower.contains("dropped")
    {
        match pct {
            Some(p) if p > 0 => format!(
                "The download stopped at {p}%. Check the cable or Wi-Fi, then try again. It carries on from {p}%, not from the start."
            ),
            _ => "The download didn't start: this PC can't reach your church's server or the internet. Check the cable or Wi-Fi, then try again.".to_string(),
        }
    } else {
        format!(
            "{name} couldn't be installed. Try again; if it fails again, copy the details for support."
        )
    };
    (text, details)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(role: &str, ticks: &[(&str, bool)], site: SiteChoice) -> Choice {
        Choice {
            role: role.into(),
            products: ticks.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            site,
        }
    }

    fn join(server: &str) -> SiteChoice {
        SiteChoice {
            mode: SiteMode::Join,
            server: Some(server.into()),
            ..SiteChoice::default()
        }
    }

    #[test]
    fn a_server_without_a_desktop_ticks_no_site_manager_by_itself() {
        for role in ["both", "server"] {
            let site = SiteChoice::default;
            let w = wanted(&choice(role, &[], site()), true, false).unwrap();
            assert!(w.server && !w.site_manager, "{role}");
            let by_hand = choice(role, &[("site-manager", true)], site());
            assert!(wanted(&by_hand, true, false).unwrap().site_manager);
            let def = role_def(role).unwrap();
            assert!(!role_products(def, false).contains(&"site-manager"));
            assert_eq!(role_products(def, true), def.products);
        }
    }

    #[test]
    fn each_role_ticks_its_products_and_codex_follows_the_library() {
        let new = SiteChoice::default();
        let w = wanted(&choice("both", &[], new.clone()), true, true).unwrap();
        assert_eq!(
            w,
            Wanted {
                oriel: true,
                site_manager: true,
                transept: false,
                cantor: false,
                server: true,
                codex: true,
                display: false
            }
        );
        assert_eq!(
            library_for(&choice("both", &[], new.clone()), &w),
            Some(Library::Here)
        );
        let w = wanted(&choice("operator", &[], new.clone()), true, true).unwrap();
        assert_eq!(
            w,
            Wanted {
                oriel: true,
                ..Wanted::default()
            }
        );
        assert_eq!(library_for(&choice("operator", &[], new.clone()), &w), None);
        // A server joining a site uses the site's library; ticking Codex keeps a copy here.
        let c = choice("server", &[], join("main.local"));
        let w = wanted(&c, true, true).unwrap();
        assert!(w.server && !w.codex && !w.oriel);
        assert_eq!(library_for(&c, &w), Some(Library::Site));
        let c = choice("server", &[("codex", true)], join("main.local"));
        let w = wanted(&c, true, true).unwrap();
        assert_eq!(library_for(&c, &w), Some(Library::Copy));
        // A new site's library elsewhere.
        let c = choice("server", &[("codex", false)], new.clone());
        let w = wanted(&c, true, true).unwrap();
        assert_eq!(library_for(&c, &w), Some(Library::None));
        let w = wanted(&choice("display", &[], new.clone()), true, true).unwrap();
        assert_eq!(w.service_roles(), vec!["display".to_string()]);
        // Any product may be ticked or unticked.
        let w = wanted(
            &choice("server", &[("oriel", true)], new.clone()),
            true,
            true,
        )
        .unwrap();
        assert!(w.oriel && w.server);
        assert_eq!(w.service_roles(), vec!["presentation".to_string()]);
        // Site Manager comes with a server, and any other role may add it.
        for (role, on) in [
            ("both", true),
            ("server", true),
            ("operator", false),
            ("display", false),
        ] {
            let w = wanted(&choice(role, &[], new.clone()), true, true).unwrap();
            assert_eq!(w.has("site-manager"), on, "{role}");
            let w = wanted(
                &choice(role, &[("site-manager", !on)], new.clone()),
                true,
                true,
            )
            .unwrap();
            assert_eq!(w.site_manager, !on, "{role}");
        }
        assert_eq!(
            serde_json::to_value(Wanted::default()).unwrap()["site-manager"],
            false
        );
        // Transept and Cantor: no role ticks them; any role may add them (apps, no service).
        for role in ["both", "operator", "server", "display"] {
            let w = wanted(&choice(role, &[], new.clone()), true, true).unwrap();
            assert!(!w.transept && !w.cantor, "{role}");
        }
        let w = wanted(
            &choice("operator", &[("cantor", true)], new.clone()),
            true,
            true,
        )
        .unwrap();
        assert!(w.oriel && w.cantor && w.has("cantor") && !w.transept);
        assert!(w.service_roles().is_empty());
        let w = wanted(
            &choice("operator", &[("transept", true)], new.clone()),
            true,
            true,
        )
        .unwrap();
        assert!(w.oriel && w.transept && w.has("transept"));
        assert!(w.service_roles().is_empty());
    }

    #[test]
    fn what_cant_be_set_up_is_refused() {
        let new = SiteChoice::default();
        assert!(wanted(&choice("display", &[], new.clone()), false, true).is_err());
        assert!(
            wanted(
                &choice("operator", &[("display", true)], new.clone()),
                false,
                true
            )
            .is_err()
        );
        assert!(
            wanted(
                &choice("display", &[("server", true)], new.clone()),
                true,
                true
            )
            .is_err()
        );
        assert!(
            wanted(
                &choice("operator", &[("codex", true)], new.clone()),
                true,
                true
            )
            .is_err()
        );
        assert!(
            wanted(&choice("mixer", &[], new.clone()), true, true)
                .unwrap_err()
                .contains("later")
        );
        assert!(wanted(&choice("nope", &[], new.clone()), true, true).is_err());
        assert!(wanted(&choice("both", &[("tray", true)], new.clone()), true, true).is_err());
        let unnamed = SiteChoice {
            name: Some("  ".into()),
            ..SiteChoice::default()
        };
        assert!(wanted(&choice("both", &[], unnamed), true, true).is_err());
        let nowhere = SiteChoice {
            mode: SiteMode::Join,
            ..SiteChoice::default()
        };
        assert!(wanted(&choice("server", &[], nowhere.clone()), true, true).is_err());
        // An operator station joins no site as a server: nothing to name.
        assert!(wanted(&choice("operator", &[], nowhere), true, true).is_ok());
    }

    #[test]
    fn earlier_roles_become_the_matching_role() {
        let v = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(from_legacy(&v(&["presentation"]), false), Some("server"));
        assert_eq!(from_legacy(&v(&["presentation"]), true), Some("both"));
        assert_eq!(from_legacy(&v(&["display"]), true), Some("display"));
        assert_eq!(from_legacy(&v(&[]), true), None);
        assert_eq!(from_legacy(&v(&["mixer"]), false), None);
    }

    #[test]
    fn a_review_says_what_is_kept_installed_and_removed() {
        let have = Have {
            oriel: true,
            site_manager: false,
            transept: false,
            cantor: false,
            server: true,
            codex: true,
            display: false,
        };
        let sizes: BTreeMap<String, u64> = [("oriel".to_string(), 310 << 20)].into();
        // Both → Operator station: the server and its library go; Oriel stays.
        let want = Wanted {
            oriel: true,
            ..Wanted::default()
        };
        let r = review("operator", have, want, None, &sizes, Some("Example Church"));
        let keys = |v: &[ReviewRow]| v.iter().map(|x| x.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&r.kept), ["oriel", "place"]);
        assert!(r.installed.is_empty());
        assert_eq!(keys(&r.removed), ["server", "codex"]);
        assert!(r.needs_confirm && !r.warnings.is_empty() && !r.nothing);
        assert!(r.removed[0].detail.contains("backup"));
        // Operator → Both: the server comes; its size unknown, so no total.
        let have = Have {
            oriel: true,
            ..Have::default()
        };
        let want = Wanted {
            oriel: true,
            site_manager: false,
            transept: false,
            cantor: false,
            server: true,
            codex: true,
            display: false,
        };
        let r = review("both", have, want, Some(Library::Here), &sizes, None);
        assert_eq!(keys(&r.installed), ["server", "codex"]);
        assert_eq!(r.download_bytes, None);
        assert!(!r.needs_confirm);
        // A first install with every size known.
        let r = review(
            "operator",
            Have::default(),
            Wanted {
                oriel: true,
                ..Wanted::default()
            },
            None,
            &sizes,
            None,
        );
        assert_eq!(r.download_bytes, Some(310 << 20));
        assert!(r.installed[0].detail.contains("310 MB"));
        // Nothing to do.
        let r = review(
            "operator",
            have,
            Wanted {
                oriel: true,
                ..Wanted::default()
            },
            None,
            &sizes,
            None,
        );
        assert!(r.nothing);
        // Transept added to an operator station, then taken away again.
        let want = Wanted {
            oriel: true,
            transept: true,
            ..Wanted::default()
        };
        let r = review("operator", have, want, None, &sizes, None);
        assert_eq!(keys(&r.installed), ["transept"]);
        assert_eq!(r.installed[0].name, "Transept");
        let with = Have {
            oriel: true,
            transept: true,
            ..Have::default()
        };
        let r = review(
            "operator",
            with,
            Wanted {
                oriel: true,
                ..Wanted::default()
            },
            None,
            &sizes,
            None,
        );
        assert_eq!(keys(&r.removed), ["transept"]);
        assert!(r.removed[0].detail.contains("cameras and scenes"));
        assert!(!r.needs_confirm);
        // Cantor too: installed after Transept (the products' order), removed with its words.
        let want = Wanted {
            oriel: true,
            transept: true,
            cantor: true,
            ..Wanted::default()
        };
        let r = review("operator", have, want, None, &sizes, None);
        assert_eq!(keys(&r.installed), ["transept", "cantor"]);
        assert_eq!(r.installed[1].name, "Cantor | Live");
        let with = Have {
            oriel: true,
            cantor: true,
            ..Have::default()
        };
        let want = Wanted {
            oriel: true,
            ..Wanted::default()
        };
        let r = review("operator", with, want, None, &sizes, None);
        assert_eq!(keys(&r.removed), ["cantor"]);
        assert!(r.removed[0].detail.contains("snapshots"));
    }

    #[test]
    fn failures_are_said_in_plain_words_with_details() {
        let (t, d) = plain_install_error(
            "Oriel",
            "download failed: the connection dropped after 201326592 of 325058560 bytes",
            201_326_592,
            Some(325_058_560),
            Source::Auto,
        );
        assert!(
            t.contains("stopped at 61%") && t.contains("carries on from 61%"),
            "{t}"
        );
        assert!(d.contains("received 192 of 310 MB"), "{d}");
        let (t, _) = plain_install_error(
            "Oriel",
            "refused: o.deb: the signature doesn't match",
            0,
            None,
            Source::File,
        );
        assert!(t.contains("isn't signed"), "{t}");
        let (t, _) = plain_install_error(
            "Oriel",
            "the site's update channel has no vesper-oriel 1.0 for linux-x86_64",
            0,
            None,
            Source::Site,
        );
        assert!(t.contains("Vesper Site Manager (Updates)"), "{t}");
        let (t, _) = plain_install_error("Oriel", "no package was given", 0, None, Source::File);
        assert!(t.contains(".minisig"), "{t}");
        let (t, _) = plain_install_error(
            "Oriel",
            "apt couldn't install it (exit 100): E: broken",
            0,
            None,
            Source::Auto,
        );
        assert!(t.contains("couldn't be installed"), "{t}");
        assert_eq!(download_percent(50, Some(100)), 35);
        assert_eq!(download_percent(5, None), 0);
    }
}

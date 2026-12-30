//! What this PC does, acted on ([`crate::machine`]): the person's choice saved and planned,
//! the review before anything happens, each product's install or removal as it stands (with
//! the download's progress, kept when it stops so the next try carries on), cancel and carry
//! on, the server's library backed up before it goes, and a server's site (a new one, or
//! joining one) with the Launcher in it. The steps themselves run in [`crate::roles`].

use crate::launcher::{Launcher, LauncherError, lock};
use crate::machine::{self, Choice, Have, Library, ProductProgress, Review, Source};
use crate::roles::{DisplayState, MachineHave, MachineWant};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A role, as the setup offers it (`GET /launcher/v1/machine`'s `roles`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleOption {
    /// Its ID.
    pub id: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it's for.
    pub description: &'static str,
    /// It can be chosen on this PC.
    pub available: bool,
    /// Why not, or what it installs by default.
    pub note: String,
    /// The products it ticks by default.
    pub products: Vec<&'static str>,
}

/// A product, as the setup and the window show it (`GET /launcher/v1/machine`'s `products`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductView {
    /// Its key: `oriel`, `site-manager`, `transept`, `cantor`, `server`, `codex`, `display`.
    pub key: &'static str,
    /// Its packages' product ID (none for Codex, the server's library).
    #[serde(skip_serializing_if = "str::is_empty")]
    pub product: &'static str,
    /// Its name.
    pub name: &'static str,
    /// What it does.
    pub what: &'static str,
    /// Ticked for this PC's role (with the person's ticks).
    pub wanted: bool,
    /// Ticked by the role's defaults.
    pub default: bool,
    /// On this PC now.
    pub installed: bool,
    /// Its installed version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// It can be installed on this PC.
    pub available: bool,
    /// Why not ([`machine::DISPLAY_LATER`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What this PC does and how its change stands (`GET /launcher/v1/machine`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineView {
    /// This PC's platform (`linux-x86_64`, `windows-x86_64`).
    pub platform: String,
    /// The role (chosen here, or matching what an earlier Launcher set up); `None`: none yet.
    pub role: Option<String>,
    /// The role was chosen with this Launcher (`false`: read from an earlier one's roles, and
    /// nothing is installed or removed for it until someone chooses).
    pub role_chosen: bool,
    /// The roles offered.
    pub roles: Vec<RoleOption>,
    /// The roles that come later (greyed): `{id, name}`.
    pub later_roles: Vec<serde_json::Value>,
    /// The products.
    pub products: Vec<ProductView>,
    /// The site step's choice (servers) and the library.
    pub site: machine::SiteChoice,
    /// The library set for the server here (`None`: no server here, or not set by the
    /// Launcher).
    pub library: Option<Library>,
    /// Where products are installed from.
    pub source: Source,
    /// Joining the site (the Launcher's own: `notJoined`, `waiting`, `joined`).
    pub join: crate::setup::JoinState,
    /// The change under way, or the last.
    pub run: RunView,
    /// The sites this PC's IDN Node remembers (hosted by Vesper Mosaic Display or the Vesper
    /// server here), as that program says on loopback; `None`: neither says (none here).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idn_sites: Option<IdnSitesView>,
    /// This PC has a desktop ([`Launcher::has_desktop`]); without one a server doesn't get
    /// Vesper Site Manager by itself.
    pub desktop: bool,
    /// The site's pages on the Vesper server here, for any web browser
    /// (`http://<this PC>:5555/admin/`); `None`: no server here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_url: Option<String>,
}

/// The sites this PC's IDN Node remembers, one active (This PC shows them; read-only).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdnSitesView {
    /// The program hosting the Node (`Vesper Mosaic Display`, `Vesper`).
    pub program: &'static str,
    /// The sites, one active.
    pub sites: Vec<protocol::IdnSite>,
    /// Its latest site switch, revocation or "too many sites".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<protocol::IdnSiteNotice>,
}

/// A role run as the screens show it (`GET /launcher/v1/machine/run`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    /// `idle` (nothing ever run), `applying`, `done`, `failed` (tried again in a minute, or
    /// now with retry), `cancelled` (until the person carries on).
    pub state: String,
    /// The services' roles it makes true.
    pub target: Vec<String>,
    /// Each product's install or removal (and a server's site join, key `site`).
    pub products: Vec<ProductProgress>,
    /// Every step, in order, with how it went.
    pub steps: Vec<crate::roles::RoleStep>,
    /// Notes for people.
    pub notes: Vec<String>,
    /// The apps the server here goes without for now, each with its note.
    pub missing: Vec<crate::roles::MissingApp>,
    /// When it last changed.
    pub at: Option<String>,
    /// The `restore` step waits for this Google sign-in ([`crate::restore`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google: Option<crate::restore::GoogleAsk>,
}

/// Names of the server's data folder left out of its backup: caches, spools, the update
/// packages it keeps (fetched again from GitHub or a site's channel) and the media library
/// (its files stay in the data folder, which removing the server keeps).
const BACKUP_SKIPS: &[&str] = &[
    "cache",
    "codex-cache",
    "export-spool",
    "codex-import",
    "codex-packages",
    "logs",
    "codex/library",
    "codex/media",
    "media",
    "updates",
];

/// The server's backups kept in the Launcher's `backups/` (the newest; older ones go).
const BACKUPS_KEPT: usize = 3;

/// Room a backup leaves on the disk for everything else on the PC.
const BACKUP_HEADROOM: u64 = 256 << 20;

/// The bytes [`copy_tree`] copies from `from`.
fn tree_size(from: &Path, rel: &Path) -> std::io::Result<u64> {
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let r = rel.join(e.file_name());
        let shown = r.to_string_lossy().replace('\\', "/");
        if BACKUP_SKIPS.contains(&shown.as_str()) {
            continue;
        }
        let t = e.file_type()?;
        if t.is_dir() {
            n += tree_size(&e.path(), &r)?;
        } else if t.is_file() {
            n += e.metadata()?.len();
        }
    }
    Ok(n)
}

/// Copies `from` into `to`, leaving out [`BACKUP_SKIPS`] (relative paths); the bytes copied.
fn copy_tree(from: &Path, to: &Path, rel: &Path) -> std::io::Result<u64> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let r = rel.join(e.file_name());
        let shown = r.to_string_lossy().replace('\\', "/");
        if BACKUP_SKIPS.contains(&shown.as_str()) {
            continue;
        }
        let t = e.file_type()?;
        if t.is_dir() {
            n += copy_tree(&e.path(), &to.join(e.file_name()), &r)?;
        } else if t.is_file() {
            n += std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(n)
}

/// Free bytes on the disk of `path` (`None`: not known here).
fn free_space(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        crate::health::statvfs(path).map(|(_, free)| free)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// The server's data folder `data` backed up into `backups/<name>` (blocking): only when the
/// disk has room for it (`free`: free bytes there, when known) and [`BACKUP_HEADROOM`]; a
/// failed copy is removed, and only the newest [`BACKUPS_KEPT`] backups are kept (R11 B3-4).
/// The backup's folder and the bytes copied.
fn backup_into(
    data: &Path,
    backups: &Path,
    name: &str,
    free: Option<u64>,
) -> Result<(std::path::PathBuf, u64), String> {
    let need = tree_size(data, Path::new(""))
        .map_err(|e| format!("can't read the server's data in {}: {e}", data.display()))?;
    if let Some(free) = free
        && need.saturating_add(BACKUP_HEADROOM) > free
    {
        return Err(format!(
            "there isn't room on the disk to back up the server's library and settings first: they need {} MB, and {} MB are free in {} (with {} MB kept free for the rest of the PC); the server isn't removed",
            need.div_ceil(1 << 20),
            free >> 20,
            backups.display(),
            BACKUP_HEADROOM >> 20
        ));
    }
    let to = backups.join(name);
    let n = match copy_tree(data, &to, Path::new("")) {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&to);
            return Err(format!("the backup into {} failed: {e}", to.display()));
        }
    };
    let mut old: Vec<std::path::PathBuf> = std::fs::read_dir(backups)
        .map(|d| {
            d.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("vesper-server-")
                        && e.file_type().is_ok_and(|t| t.is_dir())
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    // Named by their time: the oldest sort first.
    old.sort();
    let extra = old.len().saturating_sub(BACKUPS_KEPT);
    for p in &old[..extra] {
        if let Err(e) = std::fs::remove_dir_all(p) {
            tracing::warn!("can't remove the old backup {}: {e}", p.display());
        }
    }
    Ok((to, n))
}

impl Launcher {
    // ---- the choice -------------------------------------------------------------------

    /// Whether a display box can be set up here: on Linux and Windows alike since Vesper
    /// Mosaic Display has a Windows installer (other platforms have no package).
    pub(crate) fn display_ok(&self) -> bool {
        self.platform().starts_with("linux-") || self.platform().starts_with("windows-")
    }

    /// Whether this PC has a desktop someone can sign in to: Windows always; Linux with a
    /// display manager set up (`/etc/systemd/system/display-manager.service`, the link gdm,
    /// lightdm, sddm and greetd make when they are enabled, leading to a unit that is there).
    /// (Not the default target: Ubuntu Server's is `graphical.target` too.)
    pub fn has_desktop(&self) -> bool {
        if !self.platform().starts_with("linux-") {
            return true;
        }
        let unit = self
            .config()
            .system
            .systemd_dir
            .join("display-manager.service");
        // (Masked: a link to /dev/null, no file.)
        std::fs::metadata(unit).is_ok_and(|m| m.is_file())
    }

    /// Whether the roles tick Vesper Site Manager by themselves here: a desktop to open it on,
    /// or it is here already (never removed because the desktop went).
    pub(crate) fn desktop_apps(&self) -> bool {
        self.has_desktop() || self.product_installed("vesper-site-manager")
    }

    /// The address of the site's pages on the server here, for a browser on another PC
    /// (`None`: no Vesper server here).
    pub(crate) fn admin_url(&self) -> Option<String> {
        if !self.product_installed(protocol::PRODUCT_ID) {
            return None;
        }
        let base = self.local_server().ok()?;
        let port = base
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(protocol::DEFAULT_PORT);
        let host = gethostname::gethostname().to_string_lossy().into_owned();
        Some(format!("http://{host}:{port}/admin/"))
    }

    /// Whether `product` is managed here with an installed version.
    pub(crate) fn product_installed(&self, product: &str) -> bool {
        self.product(product).is_ok() && self.installed(product).version.is_some()
    }

    /// The person's choice, when made with this Launcher.
    pub(crate) fn machine_choice(&self) -> Option<Choice> {
        let s = lock(self.setup_file());
        Some(Choice {
            role: s.role.clone()?,
            products: s.products.clone(),
            site: s.site.clone(),
        })
    }

    /// What the person's choice wants (`None`: no role chosen with this Launcher, or it
    /// can't be set up here any more).
    pub(crate) fn machine_want(&self) -> Option<MachineWant> {
        let c = self.machine_choice()?;
        let wanted = machine::wanted(&c, self.display_ok(), self.desktop_apps()).ok()?;
        Some(MachineWant {
            wanted,
            library: machine::library_for(&c, &wanted),
            site: c.site,
        })
    }

    /// What the machine has now.
    pub(crate) async fn machine_have(&self, display: DisplayState) -> MachineHave {
        let f = lock(&self.roles_file).clone();
        let server = self.product_installed(protocol::PRODUCT_ID);
        let mosaic = self.mosaic_installed_now().await;
        MachineHave {
            applied: f.applied.clone(),
            display: Some(display),
            have: Have {
                oriel: self.product_installed("vesper-oriel"),
                site_manager: self.product_installed("vesper-site-manager"),
                transept: self.product_installed("vesper-transept"),
                cantor: self.product_installed("vesper-cantor"),
                server,
                codex: server && f.library.unwrap_or_default().here(),
                display: mosaic,
            },
            library: if server { f.library } else { None },
            server_site: f.server_site.clone(),
            joined: self.site().is_some(),
        }
    }

    /// Saves the person's choice (`setup.json`) and has it acted on: the services' roles
    /// follow it, products are installed and removed for it. `code`: a join code for a server
    /// joining a site (kept in memory only).
    ///
    /// On a PC an earlier Launcher set up (its role from its old roles, none chosen here), the
    /// first-run setup is over with it: that PC was never asked to set itself up, and Add or
    /// remove products there must not make it a first run that opens by itself (R12 B4-1).
    pub fn set_machine(
        &self,
        c: Choice,
        source: Option<Source>,
        code: Option<String>,
    ) -> Result<(), LauncherError> {
        self.save_choice(c, source, code, true)
    }

    /// [`Launcher::set_machine`]; `asked`: a person chose what this PC has (`false`: one
    /// product was added or uninstalled, which asks for no other).
    fn save_choice(
        &self,
        c: Choice,
        source: Option<Source>,
        code: Option<String>,
        asked: bool,
    ) -> Result<(), LauncherError> {
        let w = machine::wanted(&c, self.display_ok(), self.desktop_apps())
            .map_err(LauncherError::Invalid)?;
        let upgraded = matches!(self.machine_role(), (Some(_), false));
        {
            let mut s = lock(self.setup_file());
            let mut next = s.clone();
            if upgraded {
                next.done = true;
            }
            if asked {
                next.asked = machine::APPS
                    .iter()
                    .filter(|k| w.has(k))
                    .map(|k| k.to_string())
                    .collect();
            }
            next.role = Some(c.role);
            next.products = c.products;
            next.site = c.site;
            if let Some(src) = source {
                next.source = src;
            }
            next.roles = Some(w.service_roles());
            crate::setup::write(
                &crate::setup::setup_path(&self.config().state_dir),
                &next,
                false,
            )
            .map_err(|e| LauncherError::Io(e.to_string()))?;
            *s = next;
        }
        *lock(&self.site_code) = code.filter(|c| !c.trim().is_empty());
        // A new choice: planned afresh (an earlier run's finished steps aren't reused).
        // (Before `rechosen`: the pass that takes the choice sees both.)
        if asked {
            self.apps_asked.store(true, Ordering::SeqCst);
        }
        self.rechosen.store(true, Ordering::SeqCst);
        self.carry_on();
        Ok(())
    }

    /// The role shown: the one chosen here, else the one matching an earlier Launcher's roles.
    pub fn machine_role(&self) -> (Option<String>, bool) {
        if let Some(r) = lock(self.setup_file()).role.clone() {
            return (Some(r), true);
        }
        let legacy = self.roles();
        (
            machine::from_legacy(&legacy, self.product_installed("vesper-oriel"))
                .map(str::to_string),
            false,
        )
    }

    /// The role's products and their state, the roles offered, and how the change stands.
    pub async fn machine_view(&self) -> MachineView {
        let (role, role_chosen) = self.machine_role();
        let display_ok = self.display_ok();
        let site = lock(self.setup_file()).site.clone();
        let choice = self.machine_choice().unwrap_or_else(|| Choice {
            role: role.clone().unwrap_or_default(),
            products: BTreeMap::new(),
            site: site.clone(),
        });
        let desktop = self.desktop_apps();
        let defaults = machine::defaults(&choice.role, &choice.site, desktop);
        let wanted = machine::wanted(&choice, display_ok, desktop).unwrap_or(defaults);
        let mosaic = self.mosaic_installed_now().await;
        let f = lock(&self.roles_file).clone();
        let server = self.product_installed(protocol::PRODUCT_ID);
        let products = machine::PRODUCTS
            .iter()
            .map(|p| {
                let installed = match p.key {
                    "codex" => server && f.library.unwrap_or_default().here(),
                    "display" => mosaic,
                    _ => self.product_installed(p.product),
                };
                let unavailable = p.key == "display" && !display_ok;
                ProductView {
                    key: p.key,
                    product: p.product,
                    name: p.name,
                    what: p.what,
                    wanted: wanted.has(p.key),
                    default: defaults.has(p.key),
                    installed,
                    version: (!p.product.is_empty())
                        .then(|| self.installed(p.product).version)
                        .flatten()
                        .filter(|_| installed),
                    available: !unavailable,
                    note: unavailable.then(|| machine::DISPLAY_LATER.to_string()),
                }
            })
            .collect();
        let roles = machine::ROLES
            .iter()
            .map(|r| {
                let available = r.id != "display" || display_ok;
                let ticks = machine::role_products(r, desktop);
                RoleOption {
                    id: r.id,
                    name: r.name,
                    description: r.description,
                    available,
                    note: if available {
                        format!(
                            "Installs {} by default",
                            ticks
                                .iter()
                                .filter_map(|k| machine::product_def(k).map(|p| p.name))
                                .collect::<Vec<_>>()
                                .join(" and ")
                        )
                    } else {
                        machine::DISPLAY_LATER.into()
                    },
                    products: ticks,
                }
            })
            .collect();
        // (Not inside the literal: a lock taken there would be held through `setup_view()`.)
        let source = lock(self.setup_file()).source;
        let join = self.setup_view().join;
        let run = self.machine_run();
        let idn_sites = self.idn_sites(mosaic, server).await;
        MachineView {
            platform: self.platform().to_string(),
            role,
            role_chosen,
            roles,
            later_roles: machine::LATER_ROLES
                .iter()
                .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
                .collect(),
            products,
            site,
            library: if server { f.library } else { None },
            source,
            join,
            run,
            idn_sites,
            desktop: self.has_desktop(),
            admin_url: self.admin_url(),
        }
    }

    /// The sites this PC's IDN Node remembers: Vesper Mosaic Display's (`mosaic`: installed),
    /// else the Vesper server's (`server`), as each says on loopback (blocking, short).
    async fn idn_sites(&self, mosaic: bool, server: bool) -> Option<IdnSitesView> {
        let addr = self.config().system.mosaic_display_addr;
        let url = server
            .then(|| crate::diagnostics::server_site_url(self))
            .flatten();
        tokio::task::spawn_blocking(move || {
            let from_box = mosaic
                .then(|| crate::mosaic_display::sites_at(addr))
                .flatten()
                .filter(|(s, _)| !s.is_empty())
                .map(|(sites, notice)| IdnSitesView {
                    program: "Vesper Mosaic Display",
                    sites,
                    notice,
                });
            from_box.or_else(|| {
                let r =
                    crate::http::request("GET", &url?, &[], None, Duration::from_secs(1)).ok()?;
                (r.status == 200).then_some(())?;
                let (sites, notice) = crate::diagnostics::server_sites(&r.body)?;
                (!sites.is_empty()).then_some(IdnSitesView {
                    program: "Vesper",
                    sites,
                    notice,
                })
            })
        })
        .await
        .ok()
        .flatten()
    }

    /// What `c` would do here, before anything happens (with the downloads' sizes where the
    /// site's channel or GitHub says them: blocking network, short).
    pub async fn machine_review(
        self: &Arc<Self>,
        c: &Choice,
        source: Source,
    ) -> Result<Review, LauncherError> {
        let w = machine::wanted(c, self.display_ok(), self.desktop_apps())
            .map_err(LauncherError::Invalid)?;
        let display = DisplayState { mosaic: false };
        let mut h = self.machine_have(display).await;
        // A product the run under way is installing is reviewed as there: once its package is
        // in hand that run finishes the install before a new choice stops it, so a choice
        // without it removes it, and removing the server needs the person's word (R11 B4-2).
        h.have.oriel |= self.run_installing("oriel");
        h.have.site_manager |= self.run_installing("site-manager");
        h.have.transept |= self.run_installing("transept");
        h.have.cantor |= self.run_installing("cantor");
        h.have.server |= self.run_installing("server");
        h.have.display |= self.run_installing("display");
        let want: Vec<&'static str> = machine::PRODUCTS
            .iter()
            .filter(|p| !p.product.is_empty() && w.has(p.key) && !h.have.has(p.key))
            .map(|p| p.key)
            .collect();
        let l = self.clone();
        let sizes = tokio::task::spawn_blocking(move || l.sizes(&want, source))
            .await
            .unwrap_or_default();
        let site = self.site().map(|s| s.server_name);
        Ok(machine::review(
            &c.role,
            h.have,
            w,
            machine::library_for(c, &w),
            &sizes,
            site.as_deref(),
        ))
    }

    /// The download sizes of `keys`' newest packages for this PC, where known (blocking).
    fn sizes(&self, keys: &[&str], source: Source) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        if keys.is_empty() {
            return out;
        }
        let pkgs = if source == Source::Auto || source == Source::Site {
            self.channel()
                .and_then(|c| c.packages().ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let gh = if (source == Source::Auto || source == Source::Internet)
            && self.config().github.enabled
        {
            self.github_releases().ok()
        } else {
            None
        };
        for k in keys {
            let Some(def) = machine::product_def(k) else {
                continue;
            };
            let from_site = pkgs
                .iter()
                .filter(|p| p.product == def.product && p.platform == self.platform())
                .max_by(|a, b| vesper_releases::package::compare_versions(&a.version, &b.version))
                .map(|p| p.size);
            let size = from_site.or_else(|| {
                let (g, rs) = gh.as_ref()?;
                g.latest(rs, def.product, self.platform(), self.release_channel())
                    .ok()
                    .flatten()
                    .map(|c| c.file.size)
            });
            let size = if source == Source::File {
                self.newest_stored(def.product)
                    .and_then(|v| self.stored_package(def.product, &v))
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len())
            } else {
                size
            };
            if let Some(s) = size {
                out.insert(k.to_string(), s);
            }
        }
        out
    }

    /// The newest stored version of `product` (the packages given, or downloaded earlier).
    pub(crate) fn newest_stored(&self, product: &str) -> Option<String> {
        let dir = self.config().state_dir.join("packages").join(product);
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|v| self.stored_package(product, v).is_some())
            .max_by(|a, b| vesper_releases::package::compare_versions(a, b))
    }

    // ---- the run's state ----------------------------------------------------------------

    /// How the change stands.
    pub fn machine_run(&self) -> RunView {
        let f = lock(&self.roles_file).clone();
        let products = lock(&self.progress).values().cloned().collect();
        match f.run {
            Some(r) => RunView {
                state: if f.paused && r.state != "done" {
                    "cancelled".into()
                } else {
                    r.state
                },
                target: r.target,
                products,
                steps: r.steps,
                notes: r.notes,
                missing: self.missing_apps(),
                at: Some(r.at),
                google: self.google_ask(),
            },
            None => RunView {
                state: "idle".into(),
                target: Vec::new(),
                products,
                steps: Vec::new(),
                notes: Vec::new(),
                missing: self.missing_apps(),
                at: None,
                google: None,
            },
        }
    }

    /// Stops the run under way (a download within one read, else before its next step); what
    /// was downloaded is kept. It isn't tried again until [`Launcher::resume_run`]. With no run
    /// under way nothing is stopped: a failed run isn't tried again, and no other download (an
    /// update, the Launcher's own) is touched (R11 B3-2).
    pub fn cancel_machine_run(&self) {
        let mut f = lock(&self.roles_file);
        if f.run.as_ref().is_some_and(|r| r.state != "done") {
            f.paused = true;
            let f2 = f.clone();
            drop(f);
            if let Err(e) =
                crate::setup::write(&self.config().state_dir.join("roles.json"), &f2, false)
            {
                tracing::error!("can't save roles.json: {e}");
            }
        } else {
            drop(f);
        }
        // After `paused`: a run starting now either sees it or is seen here.
        if self.run_applying.load(Ordering::SeqCst) {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The person carries on (after a cancel or a failure): the run is tried again now, and
    /// the apps the server goes without are installed now.
    pub fn resume_run(&self) {
        self.apps_asked.store(true, Ordering::SeqCst);
        self.carry_on();
    }

    /// The run is tried again now.
    fn carry_on(&self) {
        self.cancel.store(false, Ordering::SeqCst);
        self.chose_again();
        let mut f = lock(&self.roles_file);
        if f.paused {
            f.paused = false;
            let f2 = f.clone();
            drop(f);
            if let Err(e) =
                crate::setup::write(&self.config().state_dir.join("roles.json"), &f2, false)
            {
                tracing::error!("can't save roles.json: {e}");
            }
        }
        self.roles_changed();
    }

    pub(crate) fn cancel_run(&self, on: bool) {
        self.cancel.store(on, Ordering::SeqCst);
    }

    pub(crate) fn run_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Where products are installed from, as chosen.
    pub fn run_source_now(&self) -> Source {
        self.run_source()
    }

    /// A display box finishes joining on the TV (`true`: the Launcher doesn't join it).
    pub fn set_on_tv(&self, on: bool) -> Result<(), LauncherError> {
        let mut s = lock(self.setup_file());
        let mut next = s.clone();
        next.site.on_tv = on;
        crate::setup::write(
            &crate::setup::setup_path(&self.config().state_dir),
            &next,
            false,
        )
        .map_err(|e| LauncherError::Io(e.to_string()))?;
        *s = next;
        drop(s);
        self.roles_changed();
        Ok(())
    }

    /// Where the role run installs from.
    pub(crate) fn run_source(&self) -> Source {
        lock(self.setup_file()).source
    }

    /// Where `product` is fetched from now: as the person chose while the role run installs
    /// it, else as any update ([`Source::Auto`]). Only the run under way counts: what an
    /// earlier run left in the progress doesn't (R11 B3-3).
    pub(crate) fn source_for(&self, product: &str) -> Source {
        let installing = machine::PRODUCTS
            .iter()
            .filter(|d| d.product == product && !d.product.is_empty())
            .any(|d| self.run_installing(d.key));
        if installing {
            self.run_source()
        } else {
            Source::Auto
        }
    }

    /// Whether the role run under way is downloading or installing `key` (so a download of
    /// its product is the run's own).
    fn run_installing(&self, key: &str) -> bool {
        self.run_applying.load(Ordering::SeqCst)
            && lock(&self.progress).get(key).is_some_and(|p| {
                p.action == "install" && matches!(p.phase.as_str(), "downloading" | "installing")
            })
    }

    pub(crate) fn clear_progress(&self) {
        lock(&self.progress).clear();
    }

    /// A product the run installs or removes, waiting its turn.
    pub(crate) fn progress_plan(&self, key: &str, action: &str) {
        let name = machine::product_def(key)
            .map_or(key, |d| d.name)
            .to_string();
        lock(&self.progress)
            .entry(key.to_string())
            .and_modify(|p| {
                if p.action != action {
                    p.action = action.into();
                    p.phase = "waiting".into();
                }
            })
            .or_insert_with(|| ProductProgress {
                key: key.into(),
                name,
                action: action.into(),
                phase: "waiting".into(),
                ..ProductProgress::default()
            });
    }

    fn with_progress(&self, key: &str, f: impl FnOnce(&mut ProductProgress)) {
        let name = machine::product_def(key)
            .map_or(key, |d| d.name)
            .to_string();
        let mut m = lock(&self.progress);
        let p = m.entry(key.to_string()).or_insert_with(|| ProductProgress {
            key: key.into(),
            name,
            action: "install".into(),
            ..ProductProgress::default()
        });
        f(p);
    }

    /// An install begins (another try: the download carries on from what it kept).
    pub(crate) fn progress_begin(&self, key: &str) {
        self.with_progress(key, |p| {
            p.phase = "downloading".into();
            p.attempt += 1;
            p.message = None;
            p.details = None;
        });
    }

    pub(crate) fn progress_from(&self, key: &str, from: &str) {
        self.with_progress(key, |p| p.from = Some(from.into()));
    }

    pub(crate) fn progress_done(&self, key: &str, phase: &str, message: &str) {
        self.with_progress(key, |p| {
            p.phase = phase.into();
            p.percent = 100;
            p.message = Some(message.into());
            p.details = None;
        });
    }

    /// A failed install or removal: its plain words and details.
    pub(crate) fn progress_fail(&self, key: &str, error: &str) {
        let source = self.run_source();
        self.with_progress(key, |p| {
            let (text, details) = if p.action == "remove" {
                (
                    format!("{} couldn't be removed. Try again; if it fails again, copy the details for support.", p.name),
                    error.to_string(),
                )
            } else {
                machine::plain_install_error(&p.name, error, p.received, p.total, source)
            };
            p.phase = "failed".into();
            p.message = Some(text);
            p.details = Some(format!("{details} · attempt {}", p.attempt.max(1)));
        });
    }

    /// The plain words and details of `key`'s failure.
    pub(crate) fn progress_failure(&self, key: &str) -> Option<(String, String)> {
        let m = lock(&self.progress);
        let p = m.get(key)?;
        if p.phase != "failed" {
            return None;
        }
        Some((p.message.clone()?, p.details.clone()?))
    }

    /// An app a server's setup went on without ([`crate::roles`]): tried again later.
    pub(crate) fn progress_later(&self, key: &str) {
        self.with_progress(key, |p| p.phase = "later".into());
    }

    /// An app a person has installed now: it waits its turn, unless it is being fetched already.
    pub(crate) fn progress_waits(&self, key: &str) {
        self.with_progress(key, |p| {
            if !matches!(p.phase.as_str(), "downloading" | "installing") {
                p.phase = "waiting".into();
                p.message = None;
                p.details = None;
            }
        });
    }

    /// The run was cancelled: what was under way shows as stopped (carried on later).
    pub(crate) fn progress_stopped(&self) {
        for p in lock(&self.progress).values_mut() {
            if matches!(
                p.phase.as_str(),
                "downloading" | "installing" | "failed" | "removing"
            ) {
                p.phase = "stopped".into();
                let pct = p
                    .total
                    .filter(|t| *t > 0)
                    .map(|t| p.received.min(t) * 100 / t);
                p.message = Some(match pct {
                    Some(n) => {
                        format!("Stopped at {n}%. It carries on from {n}%, not from the start.")
                    }
                    None => "Stopped. It carries on from where it stopped.".into(),
                });
            }
        }
    }

    /// A download of `product` received `received` of `total` bytes (the channel's and
    /// GitHub's downloads report here); whether it goes on (`false`: cancelled). Only the role
    /// run's own downloads show in its progress and stop with Cancel: an update outside it (the
    /// Launcher's own, a product's) is neither shown there nor stopped (R11 B3-2, B3-3).
    pub(crate) fn download_progress(
        &self,
        product: &str,
        received: u64,
        total: Option<u64>,
    ) -> bool {
        let Some(def) = machine::PRODUCTS
            .iter()
            .find(|d| d.product == product && !d.product.is_empty())
        else {
            return true;
        };
        if !self.run_installing(def.key) {
            return true;
        }
        if let Some(p) = lock(&self.progress).get_mut(def.key) {
            p.received = received;
            p.total = total;
            let done = total.is_some_and(|t| received >= t);
            p.phase = if done { "installing" } else { "downloading" }.into();
            p.percent = machine::download_percent(received, total);
        }
        // Cancelled, or a new choice (planned again: R11 B4-2).
        !self.run_cancelled() && !self.rechosen.load(Ordering::SeqCst)
    }

    // ---- the steps --------------------------------------------------------------------

    /// Whether Vesper Mosaic Display is installed (dpkg's word, or its Windows installer's
    /// program; a stale record is forgotten).
    pub(crate) async fn mosaic_installed_now(&self) -> bool {
        self.mosaic_installed().await
    }

    /// A product uninstalled (`key`): apt remove (its data folder is kept: no purge), or its
    /// silent uninstaller on Windows; forgotten by the Launcher.
    pub(crate) async fn remove_product(&self, key: &str) -> Result<Option<String>, String> {
        let def = machine::product_def(key).ok_or_else(|| format!("{key:?} isn't a product"))?;
        let product = def.product;
        let mosaic = product == crate::mosaic_display::PRODUCT_ID;
        let here = if mosaic {
            self.mosaic_installed_now().await
        } else {
            self.product_installed(product)
        };
        if !here {
            self.progress_done(key, "removed", "Not on this PC");
            return Ok(Some(format!("-{} isn't installed here", def.name)));
        }
        self.with_progress(key, |p| {
            p.action = "remove".into();
            p.phase = "removing".into();
            p.attempt += 1;
        });
        let kind = self
            .product(product)
            .map(|p| p.install)
            .unwrap_or(crate::config::InstallKind::Deb { units: Vec::new() });
        let dpkg = self.config().dpkg.clone();
        let uninstaller = self.config().system.uninstallers.get(product).cloned();
        let product2 = product.to_string();
        let r = tokio::task::spawn_blocking(move || -> Result<(), String> {
            // An NSIS uninstaller, deleted once it has run (it can't delete itself in place).
            let mut nsis = None;
            let mut cmd = match &kind {
                crate::config::InstallKind::Deb { .. } => {
                    let mut c = std::process::Command::new(&dpkg.apt);
                    c.args(["remove", "-y", "-q", &product2])
                        .envs(crate::install::APT_ENV)
                        .env_remove("LANGUAGE");
                    c
                }
                crate::config::InstallKind::Nsis { .. } => {
                    let u = uninstaller
                        .ok_or_else(|| format!("no uninstaller is known for {product2}"))?;
                    if !u.is_file() {
                        return Err(format!("its uninstaller {} is missing", u.display()));
                    }
                    // In place, so this waits for it and gets its real exit code (R11 B5-2).
                    let c = crate::uninstall::command(&u);
                    nsis = Some(u);
                    c
                }
                // A folder install: nothing of the system's to remove.
                crate::config::InstallKind::Dir { .. } => return Ok(()),
            };
            let deadline = Instant::now() + Duration::from_secs(dpkg.lock_timeout_secs);
            if matches!(kind, crate::config::InstallKind::Deb { .. })
                && !crate::install::wait_dpkg_idle(&dpkg, deadline)
            {
                return Err(format!(
                    "another install (dpkg or apt) was still running after {} s",
                    dpkg.lock_timeout_secs
                ));
            }
            let out = cmd
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| format!("the uninstaller didn't start: {e}"))?;
            if out.status.success() {
                if let Some(u) = &nsis {
                    crate::uninstall::finish(u);
                }
                Ok(())
            } else {
                Err(format!(
                    "the uninstaller failed ({}): {}",
                    out.status,
                    crate::install::apt_failure(
                        &String::from_utf8_lossy(&out.stdout),
                        &String::from_utf8_lossy(&out.stderr)
                    )
                ))
            }
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        if let Err(e) = r {
            self.progress_fail(key, &e);
            return Err(e);
        }
        if self.product(product).is_ok() {
            self.hold(product, true);
        }
        self.set_installed(product, |i| {
            i.version = None;
            i.previous = None;
            i.in_progress = None;
            // Removed: an update waiting for it to close has nothing to update any more.
            i.waiting = None;
        });
        self.forget_added(product);
        if mosaic {
            self.set_mosaic(false);
        }
        if key == "server" {
            let mut f = lock(&self.roles_file);
            f.library = None;
            f.server_site = None;
        }
        self.progress_done(key, "removed", "Removed");
        Ok(Some(format!("{} removed", def.name)))
    }

    /// A product added with "Add app" (the `install` action: the Launcher's "More apps…",
    /// Oriel's "Add app to <machine>…") on a PC whose role was chosen here: ticked in the
    /// choice, so the roles pass keeps it instead of removing what the role doesn't tick (the
    /// mirror of [`Launcher::uninstall_product`]'s untick). Nothing without a chosen role, or
    /// for a product that isn't one of the role's products.
    pub fn tick_added(&self, product: &str) {
        let Some(def) = machine::PRODUCTS
            .iter()
            .find(|d| !d.product.is_empty() && d.product == product)
        else {
            return;
        };
        let Some(mut c) = self.machine_choice() else {
            return;
        };
        if c.products.get(def.key) == Some(&true) {
            return;
        }
        c.products.insert(def.key.to_string(), true);
        match self.save_choice(c, None, None, false) {
            Ok(()) => tracing::info!("{}: added, so ticked in this PC's products", def.name),
            Err(e) => tracing::warn!(
                "{}: added, but not ticked in this PC's products: {e}",
                def.name
            ),
        }
    }

    /// Uninstalls `product` and stops managing it (`POST /launcher/v1/products/{p}/uninstall`,
    /// the site's server passing on an admin's action for its own machine). With a role chosen
    /// here, the product is unticked and the choice acted on (so it isn't installed again;
    /// the server's library is backed up first, as when the role changes); otherwise it is
    /// removed at once. It runs after the answer: the run's progress shows how it goes.
    pub async fn uninstall_product(self: &Arc<Self>, product: &str) -> Result<(), LauncherError> {
        let Some(def) = machine::PRODUCTS
            .iter()
            .find(|d| !d.product.is_empty() && d.product == product)
        else {
            return Err(if self.product(product).is_ok() {
                LauncherError::Invalid(format!(
                    "{product} isn't uninstalled through the Launcher: uninstall it from the system"
                ))
            } else {
                LauncherError::UnknownProduct(product.to_string())
            });
        };
        let here = if product == crate::mosaic_display::PRODUCT_ID {
            self.mosaic_installed_now().await
        } else {
            self.product_installed(product)
        };
        if !here {
            return Err(LauncherError::Invalid(format!(
                "{} isn't installed on this PC",
                def.name
            )));
        }
        let key = def.key;
        if let Some(mut c) = self.machine_choice() {
            c.products.insert(key.to_string(), false);
            if key == "server" {
                c.products.insert("codex".into(), false);
            }
            self.save_choice(c, None, None, false)?;
            let l = self.clone();
            tokio::spawn(async move { l.act_on_roles().await });
        } else {
            let l = self.clone();
            tokio::spawn(async move {
                if key == "server"
                    && let Err(e) = l.backup_server().await
                {
                    tracing::warn!("uninstalling the Vesper server: no backup ({e}); not removed");
                    return;
                }
                match l.remove_product(key).await {
                    Ok(m) => tracing::info!("uninstalled {key}: {}", m.unwrap_or_default()),
                    Err(e) => tracing::warn!("uninstalling {key}: {e}"),
                }
            });
        }
        tracing::info!("{} is being uninstalled", def.name);
        Ok(())
    }

    /// The server's library and settings copied into the Launcher's `backups/` before it goes
    /// (its data folder stays too: removing the server keeps it).
    pub(crate) async fn backup_server(&self) -> Result<Option<String>, String> {
        let data = self.config().system.server_data_dir.clone();
        if !data.is_dir() {
            return Ok(Some(format!("-no server data in {}", data.display())));
        }
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
        let backups = self.config().state_dir.join("backups");
        let (to, n) = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&backups)
                .map_err(|e| format!("can't create {}: {e}", backups.display()))?;
            let free = free_space(&backups);
            backup_into(&data, &backups, &format!("vesper-server-{stamp}"), free)
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(Some(format!(
            "its library and settings ({} MB) are in {}; its media stay in its data folder",
            n.div_ceil(1 << 20),
            to.display()
        )))
    }

    /// The library's setting for the server here, recorded (the server keeps the library
    /// while it runs its own site, and uses the site's when it joins one).
    pub(crate) fn set_library(&self) -> Result<Option<String>, String> {
        let lib = self
            .machine_want()
            .and_then(|w| w.library)
            .ok_or("no server is wanted on this PC")?;
        let mut f = lock(&self.roles_file);
        f.library = Some(lib);
        let f2 = f.clone();
        drop(f);
        if let Err(e) = crate::setup::write(&self.config().state_dir.join("roles.json"), &f2, false)
        {
            tracing::error!("can't save roles.json: {e}");
        }
        Ok(Some(
            match lib {
                Library::Here => "the site's library is kept on this PC (Codex)",
                Library::None => {
                    "the library is to be on another server of this site: until Codex is set up on one, songs and media can't be saved"
                }
                Library::Site => "this server uses the site's library",
                Library::Copy => {
                    "this server uses the site's library; keeping a copy here comes with a later server release"
                }
            }
            .into(),
        ))
    }

    /// The server on this PC (its local API, from its health check's address).
    pub(crate) fn local_server(&self) -> Result<String, String> {
        let p = self
            .product(protocol::PRODUCT_ID)
            .map_err(|_| "the Vesper server isn't installed on this PC".to_string())?;
        let base = p
            .health_url
            .split("/api/")
            .next()
            .filter(|b| b.starts_with("http://"))
            .unwrap_or("http://127.0.0.1:5555");
        Ok(base.trim_end_matches('/').to_string())
    }

    /// The server here joins the chosen site (`POST /api/v1/site/join` on this PC, trusted as
    /// the server machine), then waits for the site's answer (an admin's approval).
    pub(crate) async fn server_join_site(self: &Arc<Self>) -> Result<Option<String>, String> {
        let site = lock(self.setup_file()).site.clone();
        let host = site
            .server
            .as_deref()
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .ok_or("choose the site to join")?
            .to_string();
        let base = self.local_server()?;
        let code = lock(&self.site_code).take();
        let wait = Duration::from_secs(self.config().system.site_join_wait_secs);
        self.with_progress("site", |p| {
            p.name = "The site".into();
            p.action = "join".into();
            p.phase = "joining".into();
            p.attempt += 1;
            p.message = Some(format!("Joining {host}"));
        });
        let l = self.clone();
        let host2 = host.clone();
        let r = tokio::task::spawn_blocking(move || {
            l.server_join_blocking(&base, &host2, code.as_deref(), wait)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        match &r {
            Ok(_) => {
                let mut f = lock(&self.roles_file);
                f.server_site = Some(host.clone());
                drop(f);
                self.progress_done("site", "done", &format!("Joined {host}"));
            }
            Err(e) => self.with_progress("site", |p| {
                p.phase = "failed".into();
                p.message = Some(e.clone());
            }),
        }
        r.map(|_| Some(format!("joined {host}")))
    }

    fn server_join_blocking(
        &self,
        base: &str,
        host: &str,
        code: Option<&str>,
        wait: Duration,
    ) -> Result<(), String> {
        let local = vesper_client::Client::new(base);
        let membership =
            || -> Option<protocol::SiteMembership> { local.get("/site/membership").ok() };
        use protocol::MembershipState as M;
        let enrolled_here = |m: &protocol::SiteMembership| {
            m.state == M::Enrolled && m.server.as_deref().is_none_or(|s| s.starts_with(host))
        };
        if membership().is_some_and(|m| enrolled_here(&m)) {
            return Ok(());
        }
        let mut body = serde_json::json!({"server": host});
        if let Some(c) = code {
            body["code"] = c.replace(' ', "").into();
        }
        match local.act("POST", "/site/join", Some(&body)) {
            Ok(()) => {}
            Err(e @ vesper_client::ClientError::Unreachable(_)) => {
                return Err(format!(
                    "the Vesper server on this PC doesn't answer: {}",
                    e.message()
                ));
            }
            Err(e) => {
                return Err(format!(
                    "the server here couldn't join {host}: {}",
                    e.message()
                ));
            }
        }
        let until = Instant::now() + wait;
        loop {
            if let Some(m) = membership() {
                match m.state {
                    M::Enrolled => return Ok(()),
                    M::WaitingForApproval | M::WaitingForWindow | M::CodeAccepted | M::Starting => {
                        let code = m.code.clone();
                        self.with_progress("site", |p| {
                            p.phase = "waitingForApproval".into();
                            p.message = Some(match &code {
                                Some(c) => format!(
                                    "Waiting for approval in Vesper Site Manager (the code there is {c})"
                                ),
                                None => "Waiting for approval in Vesper Site Manager".into(),
                            });
                        });
                    }
                    M::CodeNeeded => {
                        return Err(format!(
                            "{host} asks for a code: type the 6-digit code shown in Vesper Site Manager, then try again"
                        ));
                    }
                    M::WrongCode => {
                        return Err(
                            "that code isn't right: type the code shown in Vesper Site Manager now"
                                .into(),
                        );
                    }
                    M::CodeExpired => {
                        return Err(
                            "the code ran out: make a new one in Vesper Site Manager".into()
                        );
                    }
                    M::Denied => return Err(format!("{host} turned this server down")),
                    M::NoSite => return Err(format!("no Vesper site answers at {host}")),
                    M::Removed => return Err(format!("{host} removed this server from its site")),
                    M::Error => {
                        return Err(format!(
                            "joining {host} failed: {}",
                            m.error.unwrap_or_default()
                        ));
                    }
                    M::None => {}
                }
            }
            if Instant::now() >= until {
                return Err(format!(
                    "{host} hasn't answered after {} min: approve this server in Vesper Site Manager there; it is tried again",
                    wait.as_secs() / 60
                ));
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// Keeps `name` as the site's name in `setup.json` (what the screens show).
    fn keep_site_name(&self, name: &str) {
        let mut s = lock(self.setup_file());
        if s.site.name.as_deref() == Some(name) {
            return;
        }
        let mut next = s.clone();
        next.site.name = Some(name.to_string());
        match crate::setup::write(
            &crate::setup::setup_path(&self.config().state_dir),
            &next,
            false,
        ) {
            Ok(()) => *s = next,
            Err(e) => tracing::warn!("can't save setup.json: {e}"),
        }
    }

    /// The Launcher joins the site of the server on this PC: with that server's pairing code
    /// (`GET /api/v1/site/pairing-code`, answered to this PC only), so nobody types one; at a
    /// server of another site the code is the site's for it and approved at once.
    pub(crate) async fn own_join(self: &Arc<Self>) -> Result<Option<String>, String> {
        if self.site().is_some() {
            return Ok(Some("-this PC is in the site already".into()));
        }
        let base = self.local_server()?;
        let base2 = base.clone();
        let code = tokio::task::spawn_blocking(move || -> Result<String, String> {
            let until = Instant::now() + Duration::from_secs(60);
            let local = vesper_client::Client::new(&base2);
            loop {
                // Only its code is needed here (read leniently).
                match local.get::<serde_json::Value>("/site/pairing-code") {
                    Ok(v) => {
                        return v["code"]
                            .as_str()
                            .map(str::to_string)
                            .ok_or_else(|| "the server here answered no pairing code".into());
                    }
                    // Starting, or its site hasn't given it a code yet.
                    _ if Instant::now() < until => std::thread::sleep(Duration::from_millis(500)),
                    Err(e @ vesper_client::ClientError::Unreachable(_)) => {
                        return Err(format!("the server here doesn't answer: {}", e.message()));
                    }
                    Err(e) => return Err(format!("the server here gave no pairing code ({e})")),
                }
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        // A new site: the name typed in the setup (the server takes it once, while its site
        // was never named; otherwise the site keeps its own, which is shown from then on).
        let site = lock(self.setup_file()).site.clone();
        if site.mode == crate::machine::SiteMode::New
            && let Some(name) = site.name.filter(|n| !n.trim().is_empty())
        {
            let base3 = base.clone();
            let named = tokio::task::spawn_blocking(move || name_site(&base3, name.trim())).await;
            match named {
                Ok(Ok(n)) => self.keep_site_name(&n),
                Ok(Err(e)) => tracing::warn!("naming the new site: {e}"),
                Err(e) => tracing::warn!("naming the new site: {e}"),
            }
        }
        match self.join(&base, Some(code), None).await {
            Ok(crate::setup::JoinState::Joined { server_name, .. }) => {
                Ok(Some(format!("joined through {server_name}")))
            }
            Ok(crate::setup::JoinState::Waiting { .. }) => Ok(Some(
                "asked to join: waiting for approval in Vesper Site Manager".into(),
            )),
            Ok(crate::setup::JoinState::NotJoined { problem }) => {
                Err(problem.unwrap_or_else(|| "the server here didn't take this PC".into()))
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Names the site of the server at `base` (on this PC: `PUT /api/v1/site/name`, keyless, which
/// the server allows its own machine once, while the site was never named). Refused (`403`:
/// named already): the site's name as it is (`GET /api/v1/site`). The name the site has.
pub fn name_site(base: &str, name: &str) -> Result<String, String> {
    let local = vesper_client::Client::new(base);
    match local.name_site(name) {
        Ok(n) => Ok(n.name),
        Err(e @ vesper_client::ClientError::Unreachable(_)) => {
            Err(format!("the server here doesn't answer: {}", e.message()))
        }
        Err(vesper_client::ClientError::Api { status: 403, .. }) => {
            let v: serde_json::Value = local
                .get("/site")
                .map_err(|e| format!("the site's name can't be read ({e})"))?;
            v["name"]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| "the site's name can't be read".to_string())
        }
        Err(vesper_client::ClientError::Unexpected(_)) => Ok(name.to_string()),
        Err(e) => Err(format!("the server here didn't take the name ({e})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher(root: &Path) -> Arc<Launcher> {
        let cfg: crate::config::Config = serde_json::from_value(serde_json::json!({
            "stateDir": root.join("state"),
            "keyDir": null,
            "products": [],
            "github": {"enabled": false},
        }))
        .unwrap();
        Launcher::open(cfg).unwrap()
    }

    #[test]
    fn a_restore_waits_for_googles_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let l = launcher(dir.path());
        assert!(l.machine_run().google.is_none());
        assert!(l.google_pasted("http://127.0.0.1:53682/?code=x").is_err());
        let ask = |l: &Launcher, problem: Option<&str>| loop {
            match l.google_ask() {
                Some(a) if !a.busy && a.problem.as_deref() == problem => break a,
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        let page = |path: &str, body: serde_json::Value| match path {
            "/drive/start" => Ok(serde_json::json!({"url": "https://accounts.google.com/x"})),
            _ if body["url"] == "bad" => Err("Google said no".to_string()),
            _ => Ok(body),
        };
        let asks = l.clone();
        let h = std::thread::spawn(move || {
            // Not signed in, then the wrong account, then the right one.
            let looks = std::cell::Cell::new(0);
            let look = || {
                looks.set(looks.get() + 1);
                match looks.get() {
                    1 => Err("sign in first".to_string()),
                    2 => Err("no backup there".to_string()),
                    _ => Ok("Booth"),
                }
            };
            asks.google_until(&page, &look, &|| looks.get() == 1)
        });
        assert_eq!(ask(&l, None).url, "https://accounts.google.com/x");
        l.google_pasted("bad").unwrap();
        ask(&l, Some("Google said no"));
        l.google_pasted(" http://127.0.0.1:53682/?code=x ").unwrap();
        ask(&l, Some("no backup there"));
        l.google_pasted("http://127.0.0.1:53682/?code=y").unwrap();
        assert!(l.google_pasted("twice").is_err());
        assert_eq!(h.join().unwrap().unwrap(), "Booth");
        // A sign-in that can't begin ends the step instead of asking forever.
        let no = |_: &str, _| Err::<serde_json::Value, _>("no rclone".to_string());
        let empty = || Err::<(), _>("no".to_string());
        let r = l.google_until(&no, &empty, &|| true);
        assert_eq!(r.unwrap_err(), "no rclone");
        // Cancelled while it waits: it ends.
        l.cancel_run(true);
        let r = l.google_until(&page, &empty, &|| true);
        assert!(r.unwrap_err().contains("stopped"));
    }

    /// Another choice made while the storage is still being read: what is found for the old one
    /// isn't brought back.
    #[test]
    fn a_choice_changed_during_the_search_restores_nothing() {
        use std::io::{BufRead, Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let l = launcher(dir.path());
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let (seen, chooser) = (asked.clone(), l.clone());
        std::thread::spawn(move || {
            for s in server.incoming() {
                let mut r = std::io::BufReader::new(s.unwrap());
                let (mut first, mut long) = (String::new(), 0);
                r.read_line(&mut first).unwrap();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        long = n.trim().parse().unwrap();
                    }
                }
                r.read_exact(&mut vec![0; long]).unwrap();
                let what = first.split(" HTTP").next().unwrap().to_string();
                let body = match what.as_str() {
                    "GET /api/v1/site" => r#"{"running":true}"#,
                    "POST /api/v1/server/cloud-restore/look" => {
                        chooser.rechosen.store(true, Ordering::SeqCst);
                        r#"{"servers":[{"folder":"f","name":"Booth","newest":9,"backup":true,"site":true,"mediaFiles":0,"mediaBytes":0}]}"#
                    }
                    _ => "{}",
                };
                seen.lock().unwrap().push(what);
                let n = body.len();
                let _ = write!(
                    r.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        let want: crate::restore::CloudChoice = serde_json::from_value(serde_json::json!({
            "place": {"remote": {"kind": "folder", "path": "/backups"}}, "passphrase": "a passphrase",
        }))
        .unwrap();
        let r = crate::restore::cloud_take_place(&l, &base, &want);
        assert_eq!(r.unwrap_err(), "The restore was stopped.");
        let asked = asked.lock().unwrap();
        assert!(asked.iter().any(|a| a.ends_with("/look")), "{asked:?}");
        assert!(
            !asked
                .iter()
                .any(|a| a == "POST /api/v1/server/cloud-restore"),
            "{asked:?}"
        );
    }

    /// A tree of files under `root` (`(path, bytes)`).
    fn files(root: &Path, list: &[(&str, &str)]) {
        for (p, t) in list {
            std::fs::create_dir_all(root.join(p).parent().unwrap()).unwrap();
            std::fs::write(root.join(p), t).unwrap();
        }
    }

    /// The backup leaves out the server's update packages and keeps only the newest backups
    /// (R11 B3-4).
    #[test]
    fn a_backup_leaves_out_update_packages_and_keeps_the_newest() {
        let dir = tempfile::tempdir().unwrap();
        let (data, backups) = (dir.path().join("data"), dir.path().join("backups"));
        files(
            &data,
            &[
                ("machine/server.json", "{}"),
                ("updates/packages/vesper_1.0.0_amd64.deb", "a big package"),
                ("updates/github.json", "{}"),
            ],
        );
        for old in ["20261101T000000Z", "20261102T000000Z", "20261103T000000Z"] {
            files(&backups, &[(&format!("vesper-server-{old}/x"), "x")]);
        }
        let (to, n) = backup_into(&data, &backups, "vesper-server-20261129T000000Z", None).unwrap();
        assert_eq!(n, 2);
        assert!(to.join("machine/server.json").is_file());
        assert!(!to.join("updates").exists());
        let mut kept: Vec<String> = std::fs::read_dir(&backups)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        kept.sort();
        assert_eq!(
            kept,
            [
                "vesper-server-20261102T000000Z",
                "vesper-server-20261103T000000Z",
                "vesper-server-20261129T000000Z"
            ]
        );
    }

    /// Without room on the disk nothing is copied; a copy that fails partway is removed
    /// (R11 B3-4).
    #[test]
    fn a_backup_without_room_or_that_fails_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (data, backups) = (dir.path().join("data"), dir.path().join("backups"));
        files(&data, &[("machine/server.json", "{}"), ("show.json", "{}")]);
        std::fs::create_dir_all(&backups).unwrap();
        let e = backup_into(&data, &backups, "vesper-server-1", Some(1 << 20)).unwrap_err();
        assert!(e.contains("isn't room"), "{e}");
        assert!(!backups.join("vesper-server-1").exists());
        assert!(backup_into(&data, &backups, "vesper-server-2", Some(1 << 40)).is_ok());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // SAFETY: geteuid has no preconditions.
            if unsafe { libc::geteuid() } != 0 {
                let locked = data.join("show.json");
                std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
                let e = backup_into(&data, &backups, "vesper-server-3", None).unwrap_err();
                assert!(e.contains("failed"), "{e}");
                assert!(!backups.join("vesper-server-3").exists());
                std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
            }
        }
    }

    /// Cancel with no run under way stops nothing later: not the Launcher's own update, not a
    /// product's update (R11 B3-2).
    #[test]
    fn a_cancel_with_no_run_under_way_stops_no_later_download() {
        let dir = tempfile::tempdir().unwrap();
        let l = launcher(dir.path());
        l.progress_plan("server", "install");
        l.cancel_machine_run();
        assert!(l.download_progress("vesper-launcher", 1, Some(10)));
        assert!(l.download_progress(protocol::PRODUCT_ID, 1, Some(10)));
        assert!(!l.run_cancelled());

        // A run's own download stops with Cancel.
        l.run_applying.store(true, Ordering::SeqCst);
        l.progress_begin("server");
        assert!(l.download_progress(protocol::PRODUCT_ID, 2, Some(10)));
        l.cancel_machine_run();
        assert!(!l.download_progress(protocol::PRODUCT_ID, 3, Some(10)));
        // Not the Launcher's own, even then.
        assert!(l.download_progress("vesper-launcher", 1, Some(10)));
    }

    /// An update after a run finished leaves the run's progress alone, and is fetched as any
    /// update (not only from the packages given for the run) (R11 B3-3).
    #[test]
    fn an_update_after_a_run_is_fetched_as_any_update() {
        let dir = tempfile::tempdir().unwrap();
        let l = launcher(dir.path());
        lock(l.setup_file()).source = Source::File;
        l.progress_plan("server", "install");
        l.progress_done("server", "done", "Installed");
        for n in [5, 10] {
            assert!(l.download_progress(protocol::PRODUCT_ID, n, Some(10)));
        }
        let p = lock(&l.progress).get("server").cloned().unwrap();
        assert_eq!(p.phase, "done");
        assert_eq!(l.source_for(protocol::PRODUCT_ID), Source::Auto);

        // While the run installs it: as the person chose, with its progress shown.
        l.run_applying.store(true, Ordering::SeqCst);
        l.progress_begin("server");
        assert_eq!(l.source_for(protocol::PRODUCT_ID), Source::File);
        assert!(l.download_progress(protocol::PRODUCT_ID, 10, Some(10)));
        assert_eq!(lock(&l.progress)["server"].phase, "installing");
        // An entry the run left in that phase counts only while that run is under way.
        l.run_applying.store(false, Ordering::SeqCst);
        assert_eq!(l.source_for(protocol::PRODUCT_ID), Source::Auto);
    }
}

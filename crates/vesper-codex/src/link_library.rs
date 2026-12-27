//! The Codex's media library over the site's link (IDN Beta63, "the media library over the
//! machine link"): for machines that reach their site by the link alone (off site), the same
//! IDN library as on the site's network, reached through the site's Site Manager.
//!
//! - **One library per site over the link** (IDN's design): the setting on the site's server
//!   ([`load`], `codex/link-library.json`, `GET`/`PUT /api/v1/codex/link-library`) says whose
//!   Codex's library it is, by the Codex's server ID. Default ([`effective`]): this server's
//!   own when its library is open, else the one box showing its own Codex when there is
//!   exactly one.
//! - **The site's server** ([`apply`]) hands its Site Manager a hook
//!   (`vesper_site::Site::set_link_hook`, run at every start of the link: IDN forgets both at a
//!   restart): its own library served in-process (`SiteManager::serve_library`), or the
//!   library's streams relayed to the chosen box's machine (`serve_library_on(Some(machine))`,
//!   the box's Node on the link, found by its tags). A relay target offline: the machines'
//!   library streams fail (IDN: no fallback).
//! - **A box showing its own Codex** serves its library on its own Node's link
//!   ([`super::Server::serve_library_on_link`]) every [`apply`] (a Node started again forgets
//!   it); the site's server points there only when it is the chosen one.
//! - **Show boxes** ([`super::mirror`]) look for the library on the site's network first and
//!   take the link only when it isn't found there (every byte over the link goes through the
//!   Site Manager). The site's [`super::link::Hello::link_library`] says whose library the link
//!   carries; a box showing another Codex keeps to the site's network and says so.

use crate::Shared;
use crate::site_codexes::{self, ShownCodex};
use idn_library::server::LibraryServer;
use idn_site_manager::link::server::SiteManager;
use protocol::{ApiError, ErrorCode, LinkLibrary, LinkLibraryChoice};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use vesper_site::remote::{LINK_BOX_TAG, LinkHook};

/// The name of the Codex's hook on the site's link.
pub const HOOK: &str = "vesper.codex.library";
/// `codex/<FILE>` on the site's server.
pub const FILE: &str = "link-library.json";

/// `codex/link-library.json`: whose library the site offers over its link (none: the
/// default).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex: Option<ShownCodex>,
}

/// Whose library the site's link carries.
#[derive(Clone)]
pub enum Served {
    /// This server's own (open).
    Own(Arc<LibraryServer>),
    /// A box showing its own Codex (by its fingerprint in the site).
    Box(ShownCodex),
}

impl Served {
    /// The server ID of the Codex it is.
    pub fn server_id(&self, sh: &Shared) -> String {
        match self {
            Served::Own(_) => sh.auth().identity().id.to_string(),
            Served::Box(c) => c.server_id.clone(),
        }
    }
}

/// This server keeps its own site (it isn't a machine of another server's): its link, when
/// its Site Manager runs, carries the site's library.
fn own_site(sh: &Shared) -> bool {
    !sh.site().has_member()
}

fn path(sh: &Shared) -> std::path::PathBuf {
    sh.codex().layout.codex().join(FILE)
}

/// The setting (none: the default).
pub fn load(sh: &Shared) -> Setting {
    std::fs::read(path(sh))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The boxes showing their own Codex the site's server heard from: (fingerprint, Codex).
fn own_codex_boxes(sh: &Shared) -> Vec<(ShownCodex, bool)> {
    sh.codex_link()
        .seen_boxes()
        .into_iter()
        .filter_map(|(fp, b)| {
            let own = b
                .own
                .filter(|o| b.shows.as_deref() == Some(o.server_id.as_str()))?;
            let online = b.at.elapsed() < super::link::MIRROR_TTL;
            Some((
                ShownCodex {
                    server_id: own.server_id,
                    fingerprint: fp,
                    name: if own.name.is_empty() {
                        b.name
                    } else {
                        own.name
                    },
                },
                online,
            ))
        })
        .collect()
}

/// Whose library the site's link carries now (on the site's server; `None`: none), and why
/// not as set.
pub fn effective(sh: &Shared) -> (Option<Served>, Option<String>) {
    if !own_site(sh) {
        return (None, None);
    }
    let own_id = sh.auth().identity().id.to_string();
    let own = sh.library().server().map(Served::Own);
    match load(sh).codex {
        Some(c) if c.server_id == own_id => match own {
            Some(o) => (Some(o), None),
            None => (
                None,
                Some("this server's media library isn't open".to_string()),
            ),
        },
        Some(c) => {
            let away = !own_codex_boxes(sh)
                .iter()
                .any(|(b, online)| b.server_id == c.server_id && *online);
            let problem = away.then(|| {
                format!(
                    "{} isn't heard from now: machines off site can't reach its media library",
                    if c.name.is_empty() {
                        "Its box"
                    } else {
                        c.name.as_str()
                    }
                )
            });
            (Some(Served::Box(c)), problem)
        }
        None => {
            if own.is_some() {
                return (own, None);
            }
            let boxes = own_codex_boxes(sh);
            match boxes.as_slice() {
                [(b, _)] => (Some(Served::Box(b.clone())), None),
                _ => (
                    None,
                    Some("no media library is offered over the site's link".to_string()),
                ),
            }
        }
    }
}

/// The server ID of the Codex whose library the site's link carries (on the site's server;
/// `None` elsewhere, or none): told to the boxes in [`super::link::Hello::link_library`].
pub fn served_server_id(sh: &Shared) -> Option<String> {
    effective(sh).0.map(|s| s.server_id(sh))
}

/// `GET /codex/link-library` (the site's server).
pub fn get(sh: &Shared) -> Result<LinkLibrary, ApiError> {
    if !site_codexes::is_site_server(sh) {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the site's media library over the link is set on the site's server",
        ));
    }
    let identity = sh.auth().identity();
    let mut choices = vec![LinkLibraryChoice {
        server_id: identity.id.to_string(),
        name: identity.name,
        this_server: true,
        online: true,
    }];
    for (b, online) in own_codex_boxes(sh) {
        if !choices.iter().any(|c| c.server_id == b.server_id) {
            choices.push(LinkLibraryChoice {
                server_id: b.server_id,
                name: b.name,
                this_server: false,
                online,
            });
        }
    }
    let setting = load(sh).codex;
    if let Some(c) = &setting
        && !choices.iter().any(|x| x.server_id == c.server_id)
    {
        // (Set, its box away now.)
        choices.push(LinkLibraryChoice {
            server_id: c.server_id.clone(),
            name: c.name.clone(),
            this_server: false,
            online: false,
        });
    }
    let (served, mut problem) = effective(sh);
    if served.is_some() && sh.site().handle().is_some_and(|h| h.link().is_none()) {
        problem = Some("the site's link isn't running".to_string());
    }
    Ok(LinkLibrary {
        server_id: setting.map(|c| c.server_id),
        served: served.map(|s| s.server_id(sh)),
        choices,
        problem,
    })
}

/// `PUT /codex/link-library` (an admin, on the site's server): sets whose library it is
/// (`None`: the default) and applies it at once.
pub fn set(sh: &Shared, server_id: Option<&str>) -> Result<(), ApiError> {
    if !site_codexes::is_site_server(sh) {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the site's media library over the link is set on the site's server",
        ));
    }
    let own = sh.auth().identity();
    let codex = match server_id.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(id) if id == own.id.to_string() => Some(ShownCodex {
            server_id: id.to_string(),
            fingerprint: String::new(),
            name: own.name.clone(),
        }),
        Some(id) => Some(
            own_codex_boxes(sh)
                .into_iter()
                .map(|(b, _)| b)
                .find(|b| b.server_id == id)
                .or_else(|| load(sh).codex.filter(|c| c.server_id == id))
                .ok_or_else(|| {
                    ApiError::invalid(
                        "serverId",
                        format!(
                            "{id} is neither this server nor a box of the site showing its own Codex"
                        ),
                    )
                })?,
        ),
    };
    let b = serde_json::to_vec_pretty(&Setting { codex })
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?;
    crate::store::write_atomic(&path(sh), &b)
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("{e:#}")))?;
    *crate::lock(&sh.library().link_served) = None;
    apply(sh);
    Ok(())
}

/// The link machine of the box `fp` (its Node, on the site's link): one enrolled on the box's
/// word ([`LINK_BOX_TAG`]) or for it ([`protocol::LINK_MACHINE_TAG`]), or with its very
/// fingerprint; a connected one first. `None`: not on the link (yet).
pub fn machine_of_box(link: &SiteManager, fp: &str) -> Option<String> {
    let machines = link.machines().ok()?;
    machines
        .iter()
        .filter(|m| !m.revoked && !m.left)
        .filter(|m| {
            m.fingerprint == fp
                || m.tags.get(LINK_BOX_TAG).is_some_and(|t| t == fp)
                || m.tags
                    .get(protocol::LINK_MACHINE_TAG)
                    .is_some_and(|t| t == fp)
        })
        .max_by_key(|m| {
            (
                m.online.is_some(),
                m.tags.get(LINK_BOX_TAG).is_some_and(|t| t == fp),
            )
        })
        .map(|m| m.fingerprint.clone())
}

/// The site's link carries `served` from now on (the hook: also at every start of it).
fn hook_for(served: Option<Served>) -> LinkHook {
    match served {
        Some(Served::Own(lib)) => {
            // (Weak: the library ends with the Codex's last handle and is no longer served.)
            let lib = Arc::downgrade(&lib);
            Arc::new(move |link: &SiteManager| {
                if let Err(e) = link.serve_library_on(None) {
                    tracing::warn!("the site's media library over the link: {e}");
                }
                if let Some(l) = lib.upgrade() {
                    match link.serve_library(&l) {
                        Ok(()) => tracing::info!(
                            "the Codex's media library is offered over the site's link"
                        ),
                        Err(e) => tracing::warn!(
                            "the Codex's media library isn't offered over the site's link: {e}"
                        ),
                    }
                }
            })
        }
        Some(Served::Box(c)) => Arc::new(move |link: &SiteManager| {
            // (Not on the link yet: by its fingerprint, which IDN takes too; the next apply
            // finds its machine.)
            let machine = machine_of_box(link, &c.fingerprint).unwrap_or(c.fingerprint.clone());
            match link.serve_library_on(Some(&machine)) {
                Ok(()) => tracing::info!(
                    codex = %c.server_id,
                    %machine,
                    "the site's media library over the link is the one of a box showing its own Codex"
                ),
                Err(e) => tracing::warn!(%machine, "the site's media library over the link: {e}"),
            }
        }),
        None => Arc::new(|link: &SiteManager| {
            let _ = link.serve_library_on(None);
        }),
    }
}

/// Brings the library over the link in line (now, and every minute from the server): on the
/// site's server, its link's hook when whose library it is (or the box's link machine)
/// changed; on a box showing its own Codex, its library served on its Node's link. Blocking.
pub fn apply(sh: &Shared) {
    if own_site(sh) {
        let (served, _) = effective(sh);
        let machine = match &served {
            Some(Served::Box(c)) => sh
                .site()
                .handle()
                .and_then(|h| h.link().and_then(|l| machine_of_box(l, &c.fingerprint))),
            _ => None,
        };
        let key = match &served {
            Some(Served::Own(lib)) => format!("own:{:p}", Arc::as_ptr(lib)),
            Some(Served::Box(c)) => format!(
                "box:{}:{}",
                c.server_id,
                machine.as_deref().unwrap_or(&c.fingerprint)
            ),
            None => "none".to_string(),
        };
        {
            let mut last = crate::lock(&sh.library().link_served);
            if last.as_deref() == Some(key.as_str()) {
                return;
            }
            *last = Some(key);
        }
        sh.site().set_link_hook(HOOK, Some(hook_for(served)));
        return;
    }
    if site_codexes::serves_own(sh)
        && let Some(lib) = sh.library().server()
        && let Err(e) = sh.serve_library_on_link(&lib)
    {
        tracing::debug!("the Codex's media library isn't offered on this machine's link: {e}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_library_service_is_idns() {
        assert_eq!(
            protocol::LINK_LIBRARY_SERVICE,
            idn_library::stream::SERVICE,
            "the site's services name IDN's library service"
        );
    }
}

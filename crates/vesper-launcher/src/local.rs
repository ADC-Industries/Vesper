//! What a person at this PC may do from the Launcher: start updates here (the site's "Local
//! control of updates"), and open the apps installed here ("Open").
//!
//! - **Local control of updates.** The site's server says with the answer to every report
//!   whether a person at a PC may start updates from its Launcher
//!   (`LauncherActions.localControl`, Vesper Site Manager ▸ Updates; on by default). The Launcher
//!   keeps the last word in `site-updates.json` with the server that said it, so a restart
//!   while the server is out of reach doesn't turn it back on. Off: the window's Update,
//!   Update everything and Go back are hidden, the "Install updates" setting does nothing, and
//!   `POST /launcher/v1/actions` refuses an update or a rollback (`403 managedBySite`) unless the
//!   site's server on this PC passes on an admin's action from Vesper Site Manager
//!   ([`crate::api::SITE_ACTION_HEADER`]). Updates queued in Vesper Site Manager ▸ Updates come with
//!   the report's answer and always run. A PC in no site is always under local control.
//! - **Open.** The service runs as root or SYSTEM and can't open a window in the person's
//!   session; the tray app, which runs in it, does: the window's and the flyout's "Open"
//!   navigate to `/tray/do/launch?p=<product>`, the tray app starts the program the overview
//!   names ([`crate::config::SystemConfig::programs`], `Overview.programs`: only an installed
//!   app whose program is there) and says how it went (`POST
//!   /launcher/v1/products/{product}/opened`, `Overview.opened`). Each app is single-instance:
//!   started again, the running one comes to the front.

use crate::launcher::{Launcher, LauncherError, lock};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The sentence a PC shows (and its API answers) when the site manages its updates.
pub const MANAGED_BY_SITE: &str = "Updates on this PC are managed by the site: an admin starts them in Vesper Site Manager ▸ Updates.";

/// `site-updates.json`: the site's "Local control of updates" as its server last said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteUpdates {
    /// The site's server that said it (another server's word doesn't count).
    #[serde(default)]
    pub server: Option<String>,
    /// A person at this PC may start updates.
    #[serde(default = "yes")]
    pub local_control: bool,
}

fn yes() -> bool {
    true
}

impl Default for SiteUpdates {
    fn default() -> Self {
        SiteUpdates {
            server: None,
            local_control: true,
        }
    }
}

/// The state folder's `site-updates.json`.
pub fn path(state: &Path) -> PathBuf {
    state.join("site-updates.json")
}

/// Whether a person at the PC may start updates: always without a site (`server`: the
/// site's server the Launcher reports to now), else as that server last said.
pub fn local_control(kept: &SiteUpdates, server: Option<&str>) -> bool {
    match server {
        None => true,
        Some(s) => kept.server.as_deref() != Some(s) || kept.local_control,
    }
}

/// How the last "Open" of an app went (`Overview.opened`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    /// When (RFC 3339).
    pub at: String,
    /// Why it didn't open, in plain words (`None`: it started).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Launcher {
    /// Notes the site's "Local control of updates" as the answer to a report to `server` said
    /// (kept when it doesn't say).
    pub fn note_local_control(&self, server: &str, said: Option<bool>) {
        let Some(on) = said else { return };
        let next = SiteUpdates {
            server: Some(server.to_string()),
            local_control: on,
        };
        let mut kept = lock(&self.site_updates);
        if *kept == next {
            return;
        }
        if kept.local_control != on || kept.server.is_none() {
            tracing::info!(
                "the site's server says updates on this PC are {}",
                if on {
                    "started here or from Vesper Site Manager"
                } else {
                    "started from Vesper Site Manager only"
                }
            );
        }
        if let Err(e) = crate::setup::write(&path(&self.config().state_dir), &next, false) {
            tracing::error!("can't keep the site's update setting: {e}");
        }
        *kept = next;
    }

    /// Whether a person at this PC may start updates here ([`local_control`]).
    pub fn local_updates(&self) -> bool {
        let server = self.channel().map(|c| c.url);
        local_control(&lock(&self.site_updates), server.as_deref())
    }

    /// Refuses an update a person at this PC starts when the site manages its updates.
    pub fn local_update_allowed(&self) -> Result<(), LauncherError> {
        if self.local_updates() {
            Ok(())
        } else {
            Err(LauncherError::ManagedBySite(MANAGED_BY_SITE.into()))
        }
    }

    /// The program of each installed app with a window, by product (`Overview.programs`):
    /// managed here, a version installed, and its program there.
    pub fn programs(&self) -> BTreeMap<String, String> {
        let programs = &self.config().system.programs;
        self.products()
            .into_iter()
            .filter(|p| !p.is_self && p.is_app())
            .filter(|p| self.installed(&p.product).version.is_some())
            .filter_map(|p| {
                let exe = programs.get(&p.product)?;
                exe.is_file()
                    .then(|| (p.product.clone(), exe.display().to_string()))
            })
            .collect()
    }

    /// Notes how the tray app's "Open" of `product` went (`problem`: why it didn't).
    pub fn note_opened(&self, product: &str, problem: Option<String>) -> Result<(), LauncherError> {
        let p = self.product(product)?;
        match &problem {
            Some(why) => tracing::warn!("{}: didn't open: {why}", p.name),
            None => tracing::info!("{}: opened from the Launcher", p.name),
        }
        // Opened again after its update: done.
        lock(&self.reopen).remove(product);
        lock(&self.opened).insert(
            product.to_string(),
            Opened {
                at: crate::launcher::now(),
                problem,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pc_in_no_site_or_another_site_keeps_local_control() {
        let off = SiteUpdates {
            server: Some("http://192.0.2.10:5555".into()),
            local_control: false,
        };
        assert!(local_control(&off, None), "no site: always local");
        assert!(!local_control(&off, Some("http://192.0.2.10:5555")));
        assert!(
            local_control(&off, Some("http://192.0.2.11:5555")),
            "another site's server didn't say yet"
        );
        assert!(local_control(
            &SiteUpdates::default(),
            Some("http://192.0.2.10:5555")
        ));
        // An empty or older file: on.
        let s: SiteUpdates = serde_json::from_str("{}").unwrap();
        assert_eq!(s, SiteUpdates::default());
    }
}

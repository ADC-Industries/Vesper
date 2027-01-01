//! First-run setup (the wizard: choose roles, join the site, wait for approval, done) and the
//! machine's **Launcher key**.
//!
//! Joining pairs the Launcher with the site's server (`POST /api/v1/pair` with
//! `launcher: <machineId>`, through `vesper-client`): with the server's pairing code the key
//! comes back at once; without one the pairing waits for an admin's approval in Vesper Site Manager
//! (PCs), and the Launcher asks for the answer every two seconds. The key it gets is its
//! machine's own (audience `app:vesper-launcher`, bound to the machine ID at the site's server):
//! it reports only as this machine and picks up only this machine's actions; it controls
//! nothing else. Unless this PC is a display box (`appKeys: false`), the pairing also brings the
//! PC's **app keys**, one per app (Oriel, Site Manager, Transept, Cantor: `protocol::PcApp`), which the Launcher
//! holds in `site.json` and hands over to each app on this PC
//! (`GET /launcher/v1/app-key/{app}`, [`crate::api`]).
//!
//! State folder:
//!
//! | File | What |
//! |---|---|
//! | `setup.json` | what this PC does (`role`, `products` ticked or unticked, `site`, `source`: [`crate::machine`]), the roles of earlier Launchers (`roles`), the wizard finished, the name for this PC (`machineName`) |
//! | `settings.json` | [`crate::settings`] |
//! | `site.json` | [`SiteKeys`]: the site's server and site, this PC's row and role, this machine's Launcher key and the PC's app keys held for its apps (readable by the Launcher's account only) |

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `site.json`: the site this machine joined, with its keys.
pub use vesper_client::SiteKeys;
/// The state files: JSON, written atomically (`secret`: readable by the Launcher's account
/// only).
pub use vesper_client::keys::{read_json as read, write_json as write};

/// The roles the wizard offers (`id`, name, available now).
pub const ROLES: &[(&str, &str, bool)] = &[
    ("presentation", "Presentation server", true),
    ("display", "Display box (Mosaic)", true),
    ("mixer", "Audio mixer (Cantor | Live)", false),
    ("switcher", "Video switcher", false),
    ("intercom", "Intercom station", false),
];

/// How long a request to the site's server may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// `setup.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupFile {
    /// The services' roles (`presentation`, `display`): chosen in an earlier Launcher's wizard,
    /// or with `PUT /launcher/v1/setup`, or made from [`SetupFile::role`] (`None`: the
    /// configuration file's, not acted on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<String>>,
    /// The wizard was finished (or skipped).
    #[serde(default)]
    pub done: bool,
    /// What this PC does, chosen with `PUT /launcher/v1/machine` ([`crate::machine::ROLES`]):
    /// the Launcher installs and removes products for it. `None`: chosen in an earlier
    /// Launcher (or not at all): only the services follow `roles`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Products ticked or unticked against the role's defaults.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub products: std::collections::BTreeMap<String, bool>,
    /// The apps ([`crate::machine::APPS`]) the choice wanted when a person made it. An app a
    /// server's role ticks since then (a newer Launcher's default) isn't here: it is installed
    /// by itself only when updates are ([`Launcher::app_by_itself_due`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    /// The site (servers) and the library.
    #[serde(default)]
    pub site: crate::machine::SiteChoice,
    /// Where products are installed from.
    #[serde(default)]
    pub source: crate::machine::Source,
    /// The name for this PC, typed in the setup or This PC (`None`: the configuration file's,
    /// else the host name): the site sees this machine by it (its report, its join request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_name: Option<String>,
}

/// Where joining stands (`GET /launcher/v1/setup`'s `join`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum JoinState {
    /// Not in a site.
    NotJoined {
        /// Why the last try ended, for people (a wrong code, refused, ended unanswered).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    /// Waiting for an admin's approval at the site's server.
    Waiting {
        /// The site's server.
        server: String,
        /// Its name.
        server_name: String,
        /// The pairing's secret id there.
        #[serde(skip)]
        pairing_id: String,
        /// Seconds until it ends unanswered (as of the last answer).
        expires_in_seconds: u64,
        /// The check code the site's server made for this request (6 digits): shown while it
        /// waits, as Vesper Site Manager ▸ Devices shows it with the request. `None` from a
        /// server before 0.3.0, which makes none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check_code: Option<String>,
        /// The site's server as it named itself, kept for `site.json` once approved.
        #[serde(skip)]
        identity: ServerAt,
        /// This PC joins off site with an off-site join token ([`crate::offsite`]): asking to
        /// join (`asking`), or admitted and fetching its keys over the site's link (`server`
        /// is then the Launcher's local proxy, which reaches the pairing routes only).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        off_site: bool,
        /// Off site, asking to join: the site has this PC's request and it is not on the site
        /// at all until someone there approves it (Vesper Site Manager › Devices). No check code:
        /// the request is marked with the token's name.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        asking: bool,
        /// Something for people about this request (the pairing code typed wasn't right, so it
        /// waits for an approval instead; the site's server can't be asked just now).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// In the site, with this machine's Launcher key.
    Joined {
        /// The site's server.
        server: String,
        /// Its name.
        server_name: String,
        /// The site's name (the server's while it isn't known).
        site_name: String,
        /// The key's ID.
        key_id: String,
        /// Since when.
        joined_at: String,
        /// This PC's role in the site, as paired (absent: not told).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<protocol::PcRole>,
        /// The apps whose PC keys the Launcher holds (none for a display box).
        #[serde(default)]
        app_keys: Vec<protocol::PcApp>,
    },
}

/// The site's server being joined, as it answered `GET /api/v1/server`, and the site's name
/// as known then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerAt {
    /// Its id.
    pub server_id: String,
    /// The site's id.
    pub site_id: String,
    /// The site's name (the site search's, or the new site's; empty: the server's name).
    pub site_name: String,
}

/// What `POST /launcher/v1/setup/join` takes.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinRequest {
    /// The site's server: `host`, `host:port` or `http://host:port`.
    pub server: String,
    /// The pairing code it shows (none: wait for an admin's approval).
    #[serde(default)]
    pub code: Option<String>,
    /// The site's name as the site search listed it (`GET /launcher/v1/sites`' `site`): kept
    /// with the site's keys for the apps' hand-over.
    #[serde(default)]
    pub site_name: Option<String>,
}

/// What `POST /launcher/v1/setup/join` takes: a join ([`JoinRequest`]), or, for a display box,
/// `{"onTv": true}`: it finishes joining on the TV (the box shows a code there to approve), so
/// the Launcher doesn't join it.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum JoinBody {
    /// Finish on the TV.
    OnTv(OnTv),
    /// Join now.
    Join(JoinRequest),
}

/// `{"onTv": true}`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnTv {
    /// `true`: finish on the TV; `false`: the Launcher joins it after all.
    pub on_tv: bool,
}

/// The site's server's address as a URL: `http://`, port 5555 unless given.
pub fn server_url(s: &str) -> Result<String, String> {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err("type the site's server's name or address".into());
    }
    if s.starts_with("https://") {
        return Err("the site's server answers on http:// on the church's network".into());
    }
    let rest = s.strip_prefix("http://").unwrap_or(s);
    if rest.contains('/') || rest.contains(char::is_whitespace) || rest.contains('@') {
        return Err(format!("{s:?} isn't a server's name or address"));
    }
    // `[v6]:port`, `[v6]`, `host:port`, `host`, a bare IPv6 address.
    let has_port = if rest.starts_with('[') {
        rest.contains("]:")
    } else {
        rest.matches(':').count() == 1
    };
    let host = if !rest.starts_with('[') && rest.matches(':').count() > 1 {
        format!("[{rest}]")
    } else {
        rest.to_string()
    };
    Ok(if has_port {
        format!("http://{host}")
    } else {
        format!("http://{host}:5555")
    })
}

/// The state folder's `setup.json`.
pub fn setup_path(state: &Path) -> PathBuf {
    state.join("setup.json")
}

/// The state folder's `site.json`.
pub fn site_path(state: &Path) -> PathBuf {
    state.join("site.json")
}

/// Asks the site's server at `url` what it is (a Vesper server answers `GET /api/v1/server`).
pub fn server_identity(url: &str) -> Result<vesper_client::ServerIdentity, String> {
    let c = vesper_client::Client::new(url).with_timeout(TIMEOUT);
    match c.server() {
        Ok(s) if !s.name.is_empty() => Ok(s),
        Ok(_)
        | Err(vesper_client::ClientError::Api { .. } | vesper_client::ClientError::Unexpected(_)) => {
            Err(format!("{url} isn't a Vesper server"))
        }
        Err(e) => Err(format!(
            "no Vesper server answers at {url}: {}",
            e.message()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses_become_urls() {
        assert_eq!(server_url("192.0.2.10").unwrap(), "http://192.0.2.10:5555");
        assert_eq!(
            server_url(" http://192.0.2.10:8080/ ").unwrap(),
            "http://192.0.2.10:8080"
        );
        assert_eq!(server_url("main.local").unwrap(), "http://main.local:5555");
        assert_eq!(
            server_url("2001:db8::1").unwrap(),
            "http://[2001:db8::1]:5555"
        );
        assert_eq!(
            server_url("[2001:db8::1]:80").unwrap(),
            "http://[2001:db8::1]:80"
        );
        assert!(server_url("").is_err());
        assert!(server_url("https://x").is_err());
        assert!(server_url("x/y").is_err());
    }
}

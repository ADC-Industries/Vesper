//! Setting this PC up from a backup (`site.mode: "restore"`): a church's lost server comes back
//! on this one.
//!
//! The backup is the Vesper server's own encrypted one (`vesper-codex-….vcodex`, made each night
//! on the site's server: Oriel ▸ Site; it holds the site, songs, playlists, themes and the
//! server's settings, never media).
//!
//! 1. **Checked first** (`POST /launcher/v1/restore?file=NAME`, the file as the body, its
//!    passphrase base64 in `X-Vesper-Passphrase`): opened here, before anything is installed, so
//!    a wrong file or passphrase is said while the person can still look for the right one. The
//!    file is kept in the state folder (`restore/`), still encrypted; the passphrase in memory
//!    only.
//! 2. **Restored** by the install's `restore` step, once the server runs and before this
//!    Launcher joins its site (it would join the site about to be replaced): handed to the
//!    server here (`POST /codex/export/imports/{id}/take-place`), which is then restarted. The
//!    file goes once the server answers as the lost one.
//!
//! **From the cloud copies** instead of a file (`POST /launcher/v1/restore/cloud`, a recovery file
//! or the storage's sign-in, with the passphrases): a recovery file is opened here first; the
//! copies themselves are reached by the server, once it is installed
//! (`/api/v1/server/cloud-restore`), which also brings the media back while it is used.
//!
//! A Launcher restarted between the two has lost the passphrase: the step says so and the file
//! is chosen again.

use crate::launcher::{Launcher, LauncherError, lock};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The header with the passphrase (base64 of its UTF-8).
pub const PASSPHRASE_HEADER: &str = "x-vesper-passphrase";
/// The IDN backup kind of the server's backup.
const KIND: &str = "vesper-codex";
const MANIFEST: &str = "export.json";
/// How long the server here may take to come up, before and after the restore.
const SERVER_UP: Duration = Duration::from_secs(120);
/// How long taking the lost server's place may take (a large library on a slow disk).
const TAKE_PLACE: Duration = Duration::from_secs(600);
/// How long the server may take to list what a storage holds.
const LOOK: Duration = Duration::from_secs(120);

/// What the chosen backup holds (`POST /launcher/v1/restore`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreFile {
    /// The file's name.
    pub file: String,
    /// The lost server's name.
    pub server_name: String,
    /// The lost server's ID.
    pub server_id: String,
    /// When it was made (RFC 3339 UTC).
    pub created_at: String,
    /// Its collections' names.
    pub collections: Vec<String>,
}

/// The backup chosen, waiting for the install's `restore` step.
pub(crate) enum Chosen {
    /// A backup file, kept in the state folder.
    File {
        info: RestoreFile,
        passphrase: String,
    },
    /// The site's cloud copies.
    Cloud(Box<CloudChoice>),
}

/// `POST /launcher/v1/restore/cloud`: where the copies are, and the nightly backups' passphrase.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudChoice {
    /// Where.
    pub place: protocol::CloudRestorePlace,
    /// The nightly backups' passphrase.
    pub passphrase: Passphrase,
    /// The site's own backups' one, where it is another.
    #[serde(default)]
    pub site_passphrase: Option<Passphrase>,
}

/// A passphrase, never printed.
#[derive(Clone, Default, serde::Deserialize)]
#[serde(transparent)]
pub struct Passphrase(String);

impl std::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("…")
    }
}

/// What a cloud choice names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreCloud {
    /// The storage locations in the recovery file, by name (empty: a place typed in).
    pub locations: Vec<String>,
}

/// The names of the storage locations in the recovery file `data` (base64).
fn recovery_locations(data: &str, passphrase: &str) -> Result<Vec<String>, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| "This isn't a recovery file.".to_string())?;
    let all = idn_storage::recovery::open(&bytes, passphrase).map_err(|e| {
        tracing::info!("the recovery file chosen doesn't open: {e}");
        "The recovery file didn't open. Check its passphrase, and that the whole file was copied."
            .to_string()
    })?;
    if all.is_empty() {
        return Err("This recovery file holds no storage.".into());
    }
    Ok(all.into_iter().map(|l| l.name).collect())
}

/// The server to bring back of those whose copies are there: the newest that ran the site, else
/// the newest with a backup.
fn lost_server(found: &[protocol::CloudRestoreServer]) -> Option<&protocol::CloudRestoreServer> {
    let with = |site: bool| {
        found
            .iter()
            .filter(|s| s.backup && (s.site || !site))
            .max_by_key(|s| s.newest)
    };
    with(true).or_else(|| with(false))
}

/// The server at `base` brings the lost one back from the cloud copies, up to its restart. The
/// lost server's ID and name, and what didn't come back.
fn cloud_take_place(base: &str, want: &CloudChoice) -> Result<protocol::CloudRestore, String> {
    use protocol::CloudRestoreStep as At;
    wait_for(
        base,
        "/site",
        "The Vesper server here didn't start in time.",
        |v| v["running"] == true,
    )?;
    let post = |path: &str, body: Value| -> Result<Value, String> {
        let r = crate::http::request(
            "POST",
            &format!("{base}/api/v1/server/cloud-restore{path}"),
            &[("Content-Type", "application/json")],
            Some(body.to_string().as_bytes()),
            LOOK,
        )
        .map_err(|e| format!("The server here stopped answering: {e}"))?;
        let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
        if r.status == 200 {
            return Ok(v);
        }
        Err(v["error"]["message"]
            .as_str()
            .unwrap_or("no reason given")
            .to_string())
    };
    let client = vesper_client::Client::new(base);
    let how = || client.get::<protocol::CloudRestore>("/server/cloud-restore");
    // (Tried again with the restart still due: nothing to fetch.)
    if !how().is_ok_and(|s| s.step == At::Restart) {
        let found: protocol::CloudRestoreFound = serde_json::from_value(
            post("/look", json!({"place": want.place}))
                .map_err(|e| format!("The storage couldn't be read. {e}"))?,
        )
        .map_err(|e| e.to_string())?;
        let lost = lost_server(&found.servers).ok_or(
            "The storage holds no backup of a Vesper server. Check that it is the right one, and the folder in it.",
        )?;
        tracing::info!(server = %lost.name, "bringing the lost server back from its cloud copy");
        post(
            "",
            json!({
                "place": want.place, "from": lost.folder, "passphrase": want.passphrase.0,
                "sitePassphrase": want.site_passphrase.as_ref().map(|p| &p.0),
            }),
        )?;
    }
    let until = Instant::now() + TAKE_PLACE;
    loop {
        match how() {
            Ok(s) if s.step == At::Restart => return Ok(s),
            Ok(s) if s.step == At::Failed => {
                return Err(format!(
                    "The server couldn't be brought back. {}",
                    s.problem.unwrap_or_default()
                ));
            }
            Err(e) if Instant::now() >= until => {
                return Err(format!(
                    "The server here stopped answering during the restore: {e}"
                ));
            }
            _ if Instant::now() >= until => {
                return Err(
                    "The restore takes too long. Try again: it goes on from what is here.".into(),
                );
            }
            _ => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

/// What `data` holds with `passphrase`: a scheduled backup of the site's server, or why not, in
/// plain words.
pub fn check(name: &str, data: &[u8], passphrase: &str) -> Result<RestoreFile, String> {
    let (sealed, files) = idn_open_protocol::backup::open(data, passphrase).map_err(|e| {
        tracing::info!("the backup chosen doesn't open: {e}");
        "The backup didn't open. Check the passphrase, and that the whole file was copied."
            .to_string()
    })?;
    let manifest: Value = files
        .iter()
        .find(|(n, _)| n == MANIFEST)
        .and_then(|(_, b)| serde_json::from_slice(b).ok())
        .filter(|_| sealed.kind == KIND)
        .ok_or(
            "This isn't a backup of a Vesper server. Choose the newest vesper-codex-….vcodex file.",
        )?;
    if manifest["site"] != true {
        return Err("This backup holds songs but not the site, so a new server can't be set up from it. Choose one of the nightly backups, or start a new site and import this file in Oriel.".into());
    }
    let text = |k: &str| manifest[k].as_str().unwrap_or_default().to_string();
    Ok(RestoreFile {
        file: name.to_string(),
        server_name: text("serverName"),
        server_id: text("serverId"),
        created_at: text("createdAt"),
        collections: manifest["collections"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Asks the server at `base` until `ok` takes its answer to `path`.
fn wait_for(base: &str, path: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Result<(), String> {
    let client = vesper_client::Client::new(base);
    let until = Instant::now() + SERVER_UP;
    loop {
        if client.get::<Value>(path).is_ok_and(|v| ok(&v)) {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(what.to_string());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Hands `file` to the server at `base`, which takes the lost server's place. What it says.
fn take_place(base: &str, file: &std::path::Path, passphrase: &str) -> Result<Value, String> {
    // Its Site Manager runs: the site in the file is handed to it.
    wait_for(
        base,
        "/site",
        "The Vesper server here didn't start in time.",
        |v| v["running"] == true,
    )?;
    let up: Value = vesper_client::Client::new(base)
        .upload("/codex/export/imports", file, &mut |_, _| true)
        .map_err(|e| format!("The server here didn't take the backup: {e}"))?;
    let id = up["id"].as_str().unwrap_or_default();
    let body = json!({"passphrase": passphrase}).to_string();
    let r = crate::http::request(
        "POST",
        &format!("{base}/api/v1/codex/export/imports/{id}/take-place"),
        &[("Content-Type", "application/json")],
        Some(body.as_bytes()),
        TAKE_PLACE,
    )
    .map_err(|e| format!("The server here stopped answering during the restore: {e}"))?;
    let v: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    if r.status == 200 {
        return Ok(v);
    }
    Err(format!(
        "The backup couldn't be restored: {}",
        v["error"]["message"].as_str().unwrap_or("no reason given")
    ))
}

impl Launcher {
    fn restore_dir(&self) -> PathBuf {
        self.config().state_dir.join("restore")
    }

    fn restore_path(&self) -> PathBuf {
        self.restore_dir().join("backup.vcodex")
    }

    /// Checks the backup `data` and keeps it for the install's `restore` step. Blocking.
    pub fn choose_restore(
        &self,
        name: &str,
        data: &[u8],
        passphrase: String,
    ) -> Result<RestoreFile, LauncherError> {
        let info = check(name, data, &passphrase).map_err(LauncherError::Invalid)?;
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(self.restore_dir())?;
            let part = self.restore_dir().join("backup.part");
            std::fs::write(&part, data)?;
            std::fs::rename(part, self.restore_path())
        };
        write().map_err(|e| LauncherError::Io(e.to_string()))?;
        *lock(&self.restore) = Some(Chosen::File {
            info: info.clone(),
            passphrase,
        });
        Ok(info)
    }

    /// Keeps the cloud copies `want` names for the install's `restore` step, in memory only; a
    /// recovery file is opened first. Blocking.
    pub fn choose_cloud(&self, mut want: CloudChoice) -> Result<RestoreCloud, LauncherError> {
        let no = |m: &str| LauncherError::Invalid(m.to_string());
        let place = &want.place;
        let locations = match &place.recovery {
            Some(data) => {
                let pass = place.recovery_passphrase.as_deref().unwrap_or_default();
                if pass.is_empty() {
                    return Err(no("Type the recovery file's passphrase."));
                }
                let names = recovery_locations(data, pass).map_err(LauncherError::Invalid)?;
                // (Most churches typed one passphrase for both.)
                if want.passphrase.0.is_empty() {
                    want.passphrase = Passphrase(pass.to_string());
                }
                names
            }
            None if place.remote.is_none() => {
                return Err(no("Choose the recovery file, or say where the copies are."));
            }
            None if want.passphrase.0.is_empty() => {
                return Err(no("Type the backups' passphrase."));
            }
            None => Vec::new(),
        };
        *lock(&self.restore) = Some(Chosen::Cloud(Box::new(want)));
        Ok(RestoreCloud { locations })
    }

    /// The `restore` step: see the module docs.
    pub(crate) async fn restore_server(self: &Arc<Self>) -> Result<Option<String>, String> {
        enum Go {
            File(RestoreFile, String),
            Cloud(Box<CloudChoice>),
        }
        let go = match lock(&self.restore).as_ref() {
            Some(Chosen::File { info, passphrase }) => Go::File(info.clone(), passphrase.clone()),
            Some(Chosen::Cloud(c)) => Go::Cloud(c.clone()),
            None => {
                return Err(
                    "Choose the backup again and type its passphrase. It isn't kept when the Launcher restarts."
                        .into(),
                );
            }
        };
        let base = self.local_server()?;
        let (file, b) = (self.restore_path(), base.clone());
        // The lost server's ID (`None`: this server keeps its own) and what to say.
        let (id, said) = tokio::task::spawn_blocking(move || match go {
            Go::File(info, passphrase) => {
                // A step tried again after the restore itself went through: only the rest is left.
                let here = vesper_client::Client::new(&b).get::<Value>("/server");
                let done = if here.is_ok_and(|v| v["id"] == info.server_id.as_str()) {
                    Value::Null
                } else {
                    take_place(&b, &file, &passphrase)?
                };
                let said = match done["problem"].as_str() {
                    None => format!("{} is back", info.server_name),
                    Some(p) => format!("{} is back, except {p}", info.server_name),
                };
                Ok::<_, String>(((done["settings"] != false).then_some(info.server_id), said))
            }
            Go::Cloud(want) => {
                let how = vesper_client::Client::new(&b)
                    .get::<protocol::CloudRestore>("/server/cloud-restore")
                    .ok()
                    .filter(|s| {
                        matches!(
                            s.step,
                            protocol::CloudRestoreStep::Media | protocol::CloudRestoreStep::Done
                        )
                    });
                let s = match how {
                    Some(s) => s,
                    None => cloud_take_place(&b, &want)?,
                };
                let name = s.server_name.unwrap_or_else(|| "The server".into());
                let said = match s.left.first() {
                    None => format!("{name} is back, and its media is on its way"),
                    Some(p) => {
                        format!("{name} is back, except {p}. Its media is on its way")
                    }
                };
                // (Its settings, with its ID, are the part that may not have come.)
                Ok((s.server_id.filter(|_| s.left.is_empty()), said))
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        self.stop_product(protocol::PRODUCT_ID)
            .await
            .map_err(|e| e.to_string())?;
        self.start_product(protocol::PRODUCT_ID)
            .await
            .map_err(|e| e.to_string())?;
        tokio::task::spawn_blocking(move || {
            wait_for(
                &base,
                "/server",
                "The server didn't come back after the restore.",
                |v| id.as_deref().is_none_or(|id| v["id"] == id),
            )
        })
        .await
        .map_err(|e| e.to_string())??;
        *lock(&self.restore) = None;
        match std::fs::remove_dir_all(self.restore_dir()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("the restored backup's copy stays in the state folder: {e}");
            }
            _ => {}
        }
        Ok(Some(said))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: &str, site: bool) -> Vec<u8> {
        let manifest = json!({"serverName": "Booth", "serverId": "id-1", "site": site,
            "createdAt": "2026-12-20T02:00:00Z", "collections": [{"name": "Main"}]});
        let empty = tempfile::tempdir().unwrap();
        let extra = [(MANIFEST.to_string(), manifest.to_string().into_bytes())];
        idn_open_protocol::backup::make_with(empty.path(), kind, &[], &extra, "a passphrase")
            .unwrap()
    }

    #[test]
    fn a_backup_is_checked_before_anything_is_installed() {
        let good = check("b.vcodex", &file(KIND, true), "a passphrase").unwrap();
        assert_eq!(good.server_name, "Booth");
        assert_eq!(good.collections, ["Main"]);
        let why = |r: Result<RestoreFile, String>| r.unwrap_err();
        assert!(why(check("b", &file(KIND, true), "another")).contains("passphrase"));
        assert!(why(check("b", b"not a backup", "x")).contains("didn't open"));
        assert!(why(check("b", &file("other", true), "a passphrase")).contains("isn't a backup"));
        assert!(why(check("b", &file(KIND, false), "a passphrase")).contains("not the site"));
    }

    #[test]
    fn the_server_that_ran_the_site_comes_back() {
        let s = |name: &str, newest, backup, site| protocol::CloudRestoreServer {
            name: name.into(),
            newest,
            backup,
            site,
            ..Default::default()
        };
        let all = [
            s("Hall", 90, true, false),
            s("Booth", 70, true, true),
            s("Older", 60, true, true),
            s("No backup", 99, false, true),
        ];
        assert_eq!(lost_server(&all).unwrap().name, "Booth");
        assert_eq!(lost_server(&all[..1]).unwrap().name, "Hall");
        assert!(lost_server(&all[3..]).is_none());
    }

    #[test]
    fn a_recovery_file_is_opened_before_anything_is_installed() {
        assert!(
            recovery_locations("not base64!", "x")
                .unwrap_err()
                .contains("isn't a recovery file")
        );
        assert!(
            recovery_locations("bm90IG9uZQ==", "x")
                .unwrap_err()
                .contains("didn't open")
        );
        let c: CloudChoice = serde_json::from_value(
            json!({"place": {"recovery": "AAAA", "recoveryPassphrase": "very secret"}, "passphrase": "also secret"}),
        )
        .unwrap();
        assert!(!format!("{c:?}").contains("secret"));
    }
}

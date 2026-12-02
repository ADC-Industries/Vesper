//! The stored site keys: what a Vesper Launcher keeps of the site it joined (`site.json` in
//! its state folder): the site's server, this PC's row, the Launcher's own machine key, and the
//! PC's Oriel key it holds until Oriel takes it ([`SiteKeys::oriel_handoff`]).
//!
//! The file holds bearer keys: it is written readable by its owner only (mode `0600` on Unix).
//! On Windows the folder's rights keep it private: the Launcher's state folder is SYSTEM's and
//! the Administrators' only (its installer sets them).

use crate::Client;
use protocol::{OrielKeyHandoff, PairedKey, PcRole};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A site joined, with its keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteKeys {
    /// The site's server (`http://host:5555`).
    pub server: String,
    /// Its name, as it answered (`ServerInfo.name`).
    #[serde(default)]
    pub server_name: String,
    /// Its id (`ServerInfo.id`).
    #[serde(default)]
    pub server_id: String,
    /// The site's id (`ServerInfo.siteId`).
    #[serde(default)]
    pub site_id: String,
    /// The site's name as it was known when joining (the site search's, the name given to a
    /// new site, else the server's name).
    #[serde(default)]
    pub site_name: String,
    /// This PC's row in the site (`PairResponse.pcId`; a Launcher's is its machine id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pc_id: Option<String>,
    /// The PC's role, as paired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<PcRole>,
    /// The client's own key (a Launcher's machine key).
    pub token: String,
    /// The key's id in the site (an admin revokes it by this in Site ▸ API keys).
    pub key_id: String,
    /// When it joined (RFC 3339).
    pub joined_at: String,
    /// The PC's Oriel key, held for Oriel (`PairResponse.oriel`; none for a display box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oriel: Option<PairedKey>,
}

impl SiteKeys {
    /// Reads the file (`None` when there is none).
    pub fn read(path: &Path) -> anyhow::Result<Option<Self>> {
        read_json(path)
    }

    /// Writes the file, readable by its owner only.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        write_json(path, self, true)
    }

    /// A client of the site's server with the client's own key.
    pub fn client(&self) -> Client {
        Client::new(&self.server).with_key(&self.token)
    }

    /// The held Oriel key as Oriel takes it (`None`: none held). `machine_id`: this PC's row
    /// when the pairing didn't name one.
    pub fn oriel_handoff(&self, machine_id: &str) -> Option<OrielKeyHandoff> {
        let key = self.oriel.clone()?;
        Some(OrielKeyHandoff {
            site_id: self.site_id.clone(),
            site_name: if self.site_name.is_empty() {
                self.server_name.clone()
            } else {
                self.site_name.clone()
            },
            server_id: self.server_id.clone(),
            base_url: self.server.clone(),
            pc_id: self.pc_id.clone().unwrap_or_else(|| machine_id.to_string()),
            key,
        })
    }
}

/// Reads a JSON file (`None` when there is none).
pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> anyhow::Result<Option<T>> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b).map_err(|e| {
            anyhow::anyhow!("{} isn't valid: {e}", path.display())
        })?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Writes a JSON file atomically (a new file renamed over the old one); `secret`: readable by
/// its owner only (Unix; on Windows the folder's rights apply).
pub fn write_json<T: Serialize + ?Sized>(path: &Path, v: &T, secret: bool) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        if secret {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = secret;
        let mut f = o.open(&tmp)?;
        std::io::Write::write_all(&mut f, &serde_json::to_vec_pretty(v)?)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> SiteKeys {
        SiteKeys {
            server: "http://192.0.2.10:5555".into(),
            server_name: "Main Server".into(),
            server_id: "srv-1".into(),
            site_id: "0123456789abcdef".into(),
            site_name: "Example Church".into(),
            pc_id: Some("m-1".into()),
            role: Some(PcRole::Admin),
            token: "idn1.launcher".into(),
            key_id: "k-launcher".into(),
            joined_at: "2026-12-01T10:00:00Z".into(),
            oriel: Some(PairedKey {
                token: "idn1.oriel".into(),
                key_id: "k-oriel".into(),
            }),
        }
    }

    #[test]
    fn the_key_file_round_trips_and_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("site.json");
        assert_eq!(SiteKeys::read(&path).unwrap(), None);
        let k = keys();
        k.write(&path).unwrap();
        assert_eq!(SiteKeys::read(&path).unwrap(), Some(k.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["oriel"]["keyId"], "k-oriel");
        assert_eq!(v["pcId"], "m-1");
        assert_eq!(v["role"], "admin");
        // A display box holds no Oriel key: nothing is written for it.
        let mut d = k.clone();
        d.oriel = None;
        d.write(&path).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(v.get("oriel").is_none(), "{v}");
        // A damaged file says which.
        std::fs::write(&path, b"{").unwrap();
        let e = SiteKeys::read(&path).unwrap_err().to_string();
        assert!(e.contains("site.json isn't valid"), "{e}");
    }

    #[test]
    fn the_oriel_key_is_handed_over_with_its_site() {
        let k = keys();
        let h = k.oriel_handoff("ignored").unwrap();
        assert_eq!(
            serde_json::to_value(&h).unwrap(),
            serde_json::json!({
                "siteId": "0123456789abcdef",
                "siteName": "Example Church",
                "serverId": "srv-1",
                "baseUrl": "http://192.0.2.10:5555",
                "pcId": "m-1",
                "key": {"token": "idn1.oriel", "keyId": "k-oriel"},
            })
        );
        // No row named: the machine's; no site name known: the server's.
        let mut k2 = k.clone();
        k2.pc_id = None;
        k2.site_name.clear();
        let h = k2.oriel_handoff("m-9").unwrap();
        assert_eq!(
            (h.pc_id.as_str(), h.site_name.as_str()),
            ("m-9", "Main Server")
        );
        k2.oriel = None;
        assert!(k2.oriel_handoff("m-9").is_none());
        assert_eq!(k.client().auth_headers()[0].1, "Bearer idn1.launcher");
    }
}

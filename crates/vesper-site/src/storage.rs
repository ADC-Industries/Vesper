//! Storage locations (`/api/v1/site/storage`, admins only): a thin typed layer over IDN's Site
//! Manager's `storage.…` commands. Each place files are kept in is set up once, under a name;
//! the cloud backup ([`super::cloud`]) names one by its id.
//!
//! - **Changes** are typed commands run as the person asking (IDN checks their role and audits
//!   them as theirs). **The list** is read from [`idn_storage::Storage::at`] the Site Manager's
//!   folder, which is the same one it works with: a read leaves no line in the audit.
//! - **Sign-ins never come back out.** Answers are built field by field from IDN's public form,
//!   which has none and shows an S3 access key only by its last characters.

use super::cloud::{bad, run_cloud, some_text, some_time, text_of};
use super::*;
use idn_site_manager::typed::{Passphrase, Secret, SignIn};
use protocol::{
    SiteStorage, StorageAdd, StorageChange, StorageChanged, StorageDriveFinish, StorageDriveStart,
    StorageDriveUrl, StorageHold, StorageHoldMode, StorageHoldSet, StorageKind, StorageLocation,
    StorageRecovery, StorageRecoveryFile, StorageRemote, StorageRemoteSet, StorageState,
};

/// Whether `s` is a speed rclone takes as a cap: digits, an optional fraction, an optional
/// `K`/`M`/`G` (bytes a second); "" no cap.
fn limit_ok(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let num = s.trim_end_matches(['K', 'M', 'G', 'k', 'm', 'g']);
    if s.len() - num.len() > 1 || num.is_empty() {
        return false;
    }
    let mut parts = num.splitn(2, '.');
    let whole = parts.next().unwrap_or_default();
    let frac = parts.next();
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn checked_limit(s: &str) -> Result<String, ApiError> {
    let s = s.trim();
    if !limit_ok(s) {
        return Err(bad(format!(
            "the speed cap {s:?} isn't a speed (e.g. 625K or 5M)"
        )));
    }
    Ok(s.to_string())
}

fn checked_name(s: &str) -> Result<String, ApiError> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > protocol::STORAGE_NAME_MAX {
        return Err(bad(format!(
            "a storage location needs a name of at most {} characters",
            protocol::STORAGE_NAME_MAX
        )));
    }
    Ok(s.to_string())
}

/// A remote as IDN takes it, checked. `change`: a location's own, changed: a sign-in left empty
/// is left out, which keeps the one set (IDN asks for it again where it must).
pub(super) fn remote_of(r: &StorageRemoteSet, change: bool) -> Result<Value, ApiError> {
    let t = |s: &str| s.trim().to_string();
    let need = |v: &str, what: &str| {
        if v.trim().is_empty() {
            Err(bad(what))
        } else {
            Ok(())
        }
    };
    let remote = match r.kind {
        StorageKind::Folder => {
            need(&r.path, "a folder needs its full path")?;
            idn_rclone::Remote::Folder {
                path: t(&r.path),
                mount: None,
                // Never made: a folder that isn't there is a disk taken out or a share not
                // mounted, and copies made then would land on the wrong disk.
                create: false,
            }
        }
        StorageKind::S3 => {
            need(&r.bucket, "S3 storage needs its bucket")?;
            if r.access_key.trim().is_empty() != r.secret_key.trim().is_empty()
                || (!change && r.secret_key.trim().is_empty())
            {
                return Err(bad("S3 storage needs its access key and its secret key"));
            }
            idn_rclone::Remote::S3 {
                provider: match r.provider.trim() {
                    "" => "Other".to_string(),
                    p => p.to_string(),
                },
                endpoint: t(&r.endpoint),
                region: t(&r.region),
                access_key: t(&r.access_key),
                secret_key: t(&r.secret_key),
                bucket: t(&r.bucket),
                path: t(&r.path),
                path_style: None,
                ca: None,
            }
        }
        StorageKind::Smb => {
            need(
                &r.host,
                "a network share needs its server's name or address",
            )?;
            need(&r.share, "a network share needs the share's name")?;
            idn_rclone::Remote::Smb {
                host: t(&r.host),
                port: 0,
                user: match r.user.trim() {
                    "" => "guest".to_string(),
                    u => u.to_string(),
                },
                // As typed: a password may begin or end with a space.
                pass: r.password.clone(),
                domain: t(&r.domain),
                share: t(&r.share),
                path: t(&r.path),
            }
        }
        StorageKind::Rclone => {
            need(
                &r.connection,
                "an rclone remote needs its connection string",
            )?;
            idn_rclone::Remote::Rclone {
                fs: t(&r.connection),
            }
        }
        StorageKind::Drive => {
            return Err(bad(
                "Google Drive is set by signing in (drive/start, then drive/finish)",
            ));
        }
    };
    let mut v = remote.to_json();
    if change && let Some(m) = v.as_object_mut() {
        for k in ["access_key", "secret_key", "pass"] {
            if m.get(k).and_then(Value::as_str) == Some("") {
                m.remove(k);
            }
        }
    }
    Ok(v)
}

/// A key as it may be shown: IDN's masked form as is (`…1a2b`), anything longer cut to its
/// last 4 characters the same way.
fn masked(k: &str) -> String {
    if k.starts_with('…') && k.chars().count() <= 5 {
        return k.to_string();
    }
    let n = k.chars().count();
    if n < 8 {
        return String::new();
    }
    format!("…{}", k.chars().skip(n - 4).collect::<String>())
}

/// A location's `remote` as IDN shows it, field by field: never a sign-in, an rclone connection
/// string never (it may hold one).
fn remote_from_idn(v: &Value, sign_in_set: bool) -> StorageRemote {
    let mut r = StorageRemote {
        sign_in_set,
        ..Default::default()
    };
    match v["kind"].as_str().unwrap_or_default() {
        "drive" => {
            r.kind = StorageKind::Drive;
            r.path = some_text(&v["folder"]);
        }
        "s3" => {
            r.kind = StorageKind::S3;
            r.path = some_text(&v["path"]);
            r.provider = some_text(&v["provider"]);
            r.endpoint = some_text(&v["endpoint"]);
            r.region = some_text(&v["region"]);
            r.bucket = some_text(&v["bucket"]);
            r.access_key = some_text(&v["access_key"]).map(|k| masked(&k));
        }
        "smb" => {
            r.kind = StorageKind::Smb;
            r.path = some_text(&v["path"]);
            r.host = some_text(&v["host"]);
            r.share = some_text(&v["share"]);
            r.user = some_text(&v["user"]);
            r.domain = some_text(&v["domain"]);
        }
        "folder" => {
            r.kind = StorageKind::Folder;
            r.path = some_text(&v["path"]);
        }
        _ => r.kind = StorageKind::Rclone,
    }
    r
}

fn location_from_idn(l: &Value) -> StorageLocation {
    let h = &l["health"];
    StorageLocation {
        id: text_of(&l["id"]),
        name: text_of(&l["name"]),
        remote: remote_from_idn(&l["remote"], l["has_sign_in"].as_bool().unwrap_or(false)),
        limit: text_of(&l["limit"]),
        state: match h["state"].as_str().unwrap_or_default() {
            "ok" => StorageState::Ok,
            "failing" => StorageState::Failing,
            "not_mounted" => StorageState::NotMounted,
            "not_there" => StorageState::NotThere,
            "refused" => StorageState::Refused,
            _ => StorageState::NeverUsed,
        },
        error: some_text(&h["error"]),
        last_ok: some_time(&h["last_ok"]),
        next_retry: some_time(&h["next_retry"]),
        free: h["space"]["free"].as_u64(),
        used_by: h["used_by"]
            .as_array()
            .map(|a| a.iter().filter_map(some_text).collect())
            .unwrap_or_default(),
    }
}

/// [`idn_storage::Storage::list_json`] as Vesper's answer.
fn storage_from_idn(v: &Value) -> SiteStorage {
    let mut locations: Vec<StorageLocation> = v["locations"]
        .as_array()
        .map(|a| a.iter().map(location_from_idn).collect())
        .unwrap_or_default();
    locations.sort_by_key(|l| l.name.to_lowercase());
    let live = &v["live"];
    SiteStorage {
        locations,
        hold: StorageHold {
            mode: match live["mode"].as_str().unwrap_or_default() {
                "pause" => StorageHoldMode::Paused,
                "slow" => StorageHoldMode::Slow,
                _ => StorageHoldMode::Normal,
            },
            limit: some_text(&live["limit"]),
            lifts_at: some_time(&live["lifts_at"]),
            auto: false,
        },
        auto_pause: true,
    }
}

/// Some text given, or `None` when absent or empty.
fn given(v: &Option<String>) -> Option<String> {
    v.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

impl Site {
    pub(super) fn storage_now(&self) -> SiteStorage {
        storage_from_idn(&idn_storage::Storage::at(&self.idn_dir).list_json())
    }

    /// The machine's storage locations, for what keeps files there itself (the media library in
    /// the cloud). The same ones the Site Manager keeps.
    pub fn storages(&self) -> Arc<idn_storage::Storage> {
        idn_storage::Storage::at(&self.idn_dir)
    }

    /// The locations as they stand, for the server itself (`None`: this server doesn't run the
    /// site's Site Manager). Never for an answer as it is: its texts are the admins'.
    pub fn storage_stand(&self) -> Option<SiteStorage> {
        self.cloud_handle().ok()?;
        Some(self.storage_now())
    }

    /// The list as clients see it: with what this server does by itself.
    pub(super) fn storage_told(&self) -> SiteStorage {
        let mut st = self.storage_now();
        st.hold.auto = lock(&self.auto_hold).is(&st.hold);
        st.auto_pause = !lock(&self.state).stored.auto_pause_off;
        st
    }

    /// The list after a change of the location the Site Manager's answer names (else `id`).
    fn storage_changed(&self, answer: &Value, id: &str) -> StorageChanged {
        StorageChanged {
            id: some_text(&answer["id"]).unwrap_or_else(|| id.to_string()),
            storage: self.storage_told(),
        }
    }

    /// A change of the storage as an admin: `what` audited with `detail` (never a sign-in),
    /// `run` given who asks; the clients told when it is done.
    pub(super) fn storage_change<T>(
        &self,
        actor: &Actor,
        what: &str,
        detail: Value,
        run: impl FnOnce(&host::Handle, &str) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let r = self
            .require(actor, Role::Admin)
            .and_then(|who| run(&*self.cloud_handle()?, &who));
        self.audit(
            actor,
            what,
            &detail,
            r.as_ref().err().map(|e| e.message.as_str()),
        );
        if r.is_ok() {
            self.changed([SitePart::Storage]);
        }
        r
    }

    /// `GET /api/v1/site/storage` (admins).
    pub fn storage(&self, actor: &Actor) -> Result<SiteStorage, ApiError> {
        self.require(actor, Role::Admin)?;
        self.cloud_handle()?;
        Ok(self.storage_told())
    }

    /// `POST /api/v1/site/storage/locations` (admins).
    pub fn storage_add(&self, actor: &Actor, want: StorageAdd) -> Result<StorageChanged, ApiError> {
        let detail = json!({"name": want.name, "kind": want.remote.kind, "limit": want.limit});
        self.storage_change(actor, "storageAdd", detail, |h, who| {
            let cmd = SiteCommand::StorageLocationAdd {
                name: checked_name(&want.name)?,
                remote: SignIn(remote_of(&want.remote, false)?),
                // A folder is this server's; anything else every machine's.
                scope: None,
                machine: None,
                limit: Some(checked_limit(&want.limit)?),
                id: None,
            };
            let v = run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_changed(&v, ""))
        })
    }

    /// `PUT /api/v1/site/storage/locations/{id}` (admins).
    pub fn storage_put(
        &self,
        actor: &Actor,
        id: &str,
        want: StorageChange,
    ) -> Result<StorageChanged, ApiError> {
        let detail = json!({"id": id, "name": want.name, "kind": want.remote.as_ref().map(|r| r.kind),
                            "limit": want.limit, "moved": want.moved});
        self.storage_change(actor, "storageChange", detail, |h, who| {
            let cmd = SiteCommand::StorageLocationChange {
                id: id.to_string(),
                name: want.name.as_deref().map(checked_name).transpose()?,
                remote: match &want.remote {
                    Some(r) => Some(SignIn(remote_of(r, true)?)),
                    None => None,
                },
                scope: None,
                machine: None,
                limit: want.limit.as_deref().map(checked_limit).transpose()?,
                force: None,
                moved: want.moved.then_some(true),
            };
            let v = run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_changed(&v, id))
        })
    }

    /// `DELETE /api/v1/site/storage/locations/{id}` (admins): taken off the list, nothing in it
    /// touched. Refused while something uses it.
    pub fn storage_remove(&self, actor: &Actor, id: &str) -> Result<SiteStorage, ApiError> {
        self.storage_change(actor, "storageRemove", json!({"id": id}), |h, who| {
            let cmd = SiteCommand::StorageLocationRemove {
                id: id.to_string(),
                force: None,
            };
            run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_told())
        })
    }

    /// `POST /api/v1/site/storage/locations/{id}/test` (admins): a small file written, read back
    /// and removed; the list once done, how it went in the location's state.
    pub fn storage_test(&self, actor: &Actor, id: &str) -> Result<SiteStorage, ApiError> {
        self.storage_change(actor, "storageTest", json!({"id": id}), |h, who| {
            let cmd = SiteCommand::StorageLocationTest {
                id: id.to_string(),
                machine: None,
            };
            run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_now())
        })
    }

    /// `POST /api/v1/site/storage/drive/start` (admins): Google's page for a Drive sign-in.
    pub fn storage_drive_start(
        &self,
        actor: &Actor,
        req: StorageDriveStart,
    ) -> Result<StorageDriveUrl, ApiError> {
        let client_id = given(&req.client_id);
        let detail = json!({"ownClient": client_id.is_some()});
        self.storage_change(actor, "storageDriveStart", detail, |h, who| {
            let cmd = SiteCommand::StorageDriveStart {
                client_id,
                client_secret: given(&req.client_secret).map(Secret),
            };
            let v = run_cloud(h, who, actor, &cmd)?;
            let url = some_text(&v["url"]).ok_or_else(|| {
                api_err(
                    ErrorCode::Unavailable,
                    "the Site Manager gave no Google page",
                )
            })?;
            Ok(StorageDriveUrl { url })
        })
    }

    /// `POST /api/v1/site/storage/drive/finish` (admins): the address the browser ended on.
    pub fn storage_drive_finish(
        &self,
        actor: &Actor,
        req: StorageDriveFinish,
    ) -> Result<StorageChanged, ApiError> {
        let id = given(&req.id);
        let detail = json!({"id": id, "name": req.name});
        self.storage_change(actor, "storageDriveFinish", detail, |h, who| {
            let url = req.url.trim();
            if url.is_empty() {
                return Err(bad("paste the address your browser ended on"));
            }
            let name = match &id {
                Some(_) => None,
                None => Some(checked_name(req.name.as_deref().unwrap_or_default())?),
            };
            let cmd = SiteCommand::StorageDriveFinish {
                url: Secret(url.to_string()),
                id: id.clone(),
                name,
                folder: None,
                shared_drive: None,
                client_id: given(&req.client_id),
                client_secret: given(&req.client_secret).map(Secret),
                limit: req.limit.as_deref().map(checked_limit).transpose()?,
                moved: None,
            };
            let v = run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_changed(&v, id.as_deref().unwrap_or_default()))
        })
    }

    /// `PUT /api/v1/site/storage/hold` (admins): transfers of the whole site held, slowed or let
    /// go again.
    pub fn storage_hold(
        &self,
        actor: &Actor,
        want: StorageHoldSet,
    ) -> Result<SiteStorage, ApiError> {
        let detail =
            json!({"mode": want.mode, "limit": want.limit, "liftAfterS": want.lift_after_s});
        self.storage_change(actor, "storageHold", detail, |h, who| {
            let (least, most) = protocol::STORAGE_HOLD_S;
            if want.lift_after_s.is_some_and(|s| s < least || s > most) {
                return Err(bad("transfers are held for a minute to 7 days"));
            }
            let limit = match want.mode {
                StorageHoldMode::Slow => {
                    let l = checked_limit(want.limit.as_deref().unwrap_or_default())?;
                    if l.is_empty() {
                        return Err(bad("slower needs a speed (e.g. 625K)"));
                    }
                    Some(l)
                }
                _ => None,
            };
            let on = want.mode != StorageHoldMode::Normal;
            let cmd = SiteCommand::StorageLive {
                mode: match want.mode {
                    StorageHoldMode::Normal => "resume",
                    StorageHoldMode::Paused => "pause",
                    StorageHoldMode::Slow => "slow",
                }
                .into(),
                limit,
                lift_after_s: want.lift_after_s.filter(|_| on),
                machine: None,
            };
            run_cloud(h, who, actor, &cmd)?;
            Ok(self.storage_now())
        })
    }

    /// `POST /api/v1/site/storage/recovery` (admins): the recovery file.
    pub fn storage_recovery(
        &self,
        actor: &Actor,
        req: StorageRecovery,
    ) -> Result<StorageRecoveryFile, ApiError> {
        self.storage_change(actor, "storageRecovery", json!({}), |h, who| {
            if req.passphrase.chars().count() < protocol::BACKUP_PASSPHRASE_MIN {
                return Err(bad(format!(
                    "the passphrase needs at least {} characters",
                    protocol::BACKUP_PASSPHRASE_MIN
                )));
            }
            let cmd = SiteCommand::StorageRecoveryExport {
                passphrase: Passphrase(req.passphrase),
            };
            let v = run_cloud(h, who, actor, &cmd)?;
            match (some_text(&v["name"]), some_text(&v["data"])) {
                (Some(name), Some(data)) => Ok(StorageRecoveryFile { name, data }),
                _ => Err(api_err(
                    ErrorCode::Unavailable,
                    "the Site Manager gave no recovery file",
                )),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_caps() {
        for ok in ["", "5M", "625K", "1.5M", "100", "2G", "10k"] {
            assert!(limit_ok(ok), "{ok}");
        }
        for no in ["M", "5MM", "5 M", "-5M", "1.M", ".5M", "5T", "five"] {
            assert!(!limit_ok(no), "{no}");
        }
    }

    fn s3(access_key: &str, secret_key: &str) -> StorageRemoteSet {
        StorageRemoteSet {
            kind: StorageKind::S3,
            bucket: " church-backup ".into(),
            access_key: access_key.into(),
            secret_key: secret_key.into(),
            ..Default::default()
        }
    }

    #[test]
    fn remotes_go_to_idn_whole_with_their_sign_in() {
        let v = remote_of(&s3("AKIAEXAMPLE0001", "s3cr3t-example"), false).unwrap();
        assert_eq!(v["kind"], "s3", "{v}");
        assert_eq!(v["bucket"], "church-backup", "{v}");
        assert_eq!(v["provider"], "Other", "{v}");
        assert_eq!(v["secret_key"], "s3cr3t-example", "{v}");
        assert!(remote_of(&s3("AKIAEXAMPLE0001", ""), false).is_err());
        assert!(remote_of(&s3("AKIAEXAMPLE0001", ""), true).is_err());
        assert!(remote_of(&s3("", ""), false).is_err(), "a new one needs it");
        let smb = remote_of(
            &StorageRemoteSet {
                kind: StorageKind::Smb,
                host: "nas.example.invalid".into(),
                share: "media".into(),
                ..Default::default()
            },
            false,
        )
        .unwrap();
        assert_eq!((&smb["user"], &smb["pass"]), (&json!("guest"), &json!("")));
        let folder = remote_of(
            &StorageRemoteSet {
                path: "/mnt/backup".into(),
                ..Default::default()
            },
            false,
        )
        .unwrap();
        assert_ne!(folder["create"], true, "never made: {folder}");
        for kind in [
            StorageKind::Drive,
            StorageKind::Folder,
            StorageKind::Smb,
            StorageKind::Rclone,
        ] {
            let r = StorageRemoteSet {
                kind,
                ..Default::default()
            };
            assert!(remote_of(&r, false).is_err(), "{kind:?}");
        }
    }

    #[test]
    fn a_sign_in_left_empty_stays() {
        let v = remote_of(&s3("", ""), true).unwrap();
        assert!(v.get("access_key").is_none(), "{v}");
        assert!(v.get("secret_key").is_none(), "{v}");
        assert_eq!(v["bucket"], "church-backup");
    }

    #[test]
    fn answers_never_carry_a_sign_in() {
        // Even should IDN's list ever carry one, only the named fields are taken.
        let out = storage_from_idn(&json!({
            "locations": [
                {"id": "loc-2", "name": "Offsite", "scope": "site", "limit": "5M", "has_sign_in": true,
                 "remote": {"kind": "s3", "bucket": "b", "access_key": "AKIAEXAMPLE0001",
                            "secret_key": "s3cr3t-example", "provider": "Wasabi"},
                 "health": {"state": "refused", "error": "the key was refused", "last_ok": 5,
                            "next_retry": null, "space": {"free": 9}, "used_by": ["cloud copy"]}},
                {"id": "loc-1", "name": "NAS", "scope": "site", "limit": "", "has_sign_in": true,
                 "remote": {"kind": "smb", "host": "nas", "share": "media", "user": "backup",
                            "pass": "hunter2", "path": "", "domain": ""},
                 "health": {"state": "never_used", "space": null, "used_by": []}},
                {"id": "loc-3", "name": "Other", "has_sign_in": true,
                 "remote": {"kind": "rclone", "fs": ":sftp,pass=hunter2:x"}},
            ],
            "worst": "refused",
            "live": {"mode": "pause", "since": 1, "lifts_at": 99},
        }));
        let text = serde_json::to_string(&out).unwrap();
        for secret in ["s3cr3t", "AKIAEXAMPLE", "hunter2"] {
            assert!(!text.contains(secret), "{text}");
        }
        assert_eq!(out.locations[0].name, "NAS", "by name");
        assert_eq!(out.locations[0].state, StorageState::NeverUsed);
        let s3 = &out.locations[1];
        assert_eq!(s3.remote.access_key.as_deref(), Some("…0001"));
        assert!(s3.remote.sign_in_set);
        assert_eq!(s3.state, StorageState::Refused);
        assert_eq!((s3.last_ok, s3.free), (Some(5), Some(9)));
        assert_eq!(s3.used_by, ["cloud copy"]);
        assert_eq!(out.hold.mode, StorageHoldMode::Paused);
        assert_eq!(out.hold.lifts_at, Some(99));
        assert_eq!(
            storage_from_idn(&json!({"locations": [], "live": null})).hold,
            StorageHold::default()
        );
        assert_eq!(masked("…1a2b"), "…1a2b");
        assert_eq!(masked("short"), "");
    }
}

//! Storage locations (`/api/v1/site/storage`, admins only): the places outside the server where
//! files are kept (Google Drive, S3-compatible storage, a network share, a folder, any rclone
//! remote), each set up once, under a name, and named by whatever keeps files there (the cloud
//! backup: [`CloudBackupSettings::location`](crate::CloudBackupSettings::location)). IDN's Site
//! Manager keeps them (its `storage.…` commands).
//!
//! Sign-ins go in, never come back out: an answer says whether one is set
//! ([`StorageRemote::sign_in_set`]) and shows an S3 access key only by its last characters.
//! Google Drive is signed in in two steps ([`StorageDriveStart`], then [`StorageDriveFinish`]
//! with the address the browser ended on).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The longest name of a storage location, in characters.
pub const STORAGE_NAME_MAX: usize = 80;
/// The shortest passphrase of a recovery file or of the site's scheduled backups.
pub const BACKUP_PASSPHRASE_MIN: usize = 8;
/// The shortest and the longest time transfers may be held for, in seconds.
pub const STORAGE_HOLD_S: (u64, u64) = (60, 604_800);

/// Which kind of place a storage location is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StorageKind {
    /// Google Drive (signed in with [`StorageDriveStart`] / [`StorageDriveFinish`]).
    Drive,
    /// An S3-compatible store (AWS, Backblaze B2, Wasabi, MinIO…).
    S3,
    /// A share of a NAS or a Windows PC (SMB), reached without mounting it.
    Smb,
    /// A folder on the server, or a share mounted on it. Only the server uses it.
    #[default]
    Folder,
    /// Any rclone remote, as an rclone connection string (`:sftp,host=…:path`).
    Rclone,
}

/// Where a location is, as answers show it: never its sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageRemote {
    /// Which kind it is.
    pub kind: StorageKind,
    /// The folder: a folder's full path, else the folder in the bucket, share or Drive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    /// S3: rclone's name for the provider (`AWS`, `Wasabi`, `Minio`, `Other`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provider: Option<String>,
    /// S3: its address (absent: the provider's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub endpoint: Option<String>,
    /// S3: its region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub region: Option<String>,
    /// S3: the bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bucket: Option<String>,
    /// S3: the access key, masked (`…1a2b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub access_key: Option<String>,
    /// SMB: the server's name or address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub host: Option<String>,
    /// SMB: the share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub share: Option<String>,
    /// SMB: the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub user: Option<String>,
    /// SMB: the user's domain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub domain: Option<String>,
    /// A sign-in is set.
    #[serde(default)]
    pub sign_in_set: bool,
}

/// How a location does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StorageState {
    /// Nothing has used it yet, or not since its sign-in was changed.
    #[default]
    NeverUsed,
    /// It works.
    Ok,
    /// It can't be reached, or fails otherwise.
    Failing,
    /// Its share isn't mounted.
    NotMounted,
    /// Its folder, bucket or share isn't there.
    NotThere,
    /// It refuses the sign-in, or the sign-in can't be read on this server.
    Refused,
}

/// A storage location.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageLocation {
    /// Its id, by which what uses it names it.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Where it is (never its sign-in).
    pub remote: StorageRemote,
    /// The most each machine sends there a second, as rclone writes it (`625K`, `5M`); "" no
    /// cap.
    pub limit: String,
    /// How it does on this server. (A machine that can't use it says so on its copies:
    /// [`CloudJob::location_failed`](crate::CloudJob::location_failed).)
    pub state: StorageState,
    /// Why it fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// When it last worked (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_ok: Option<u64>,
    /// When it is tried again (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_retry: Option<u64>,
    /// Bytes free there, where the place tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub free: Option<u64>,
    /// What uses it on this server, in IDN's words.
    #[serde(default)]
    pub used_by: Vec<String>,
}

/// Whether files move to and from storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum StorageHoldMode {
    /// As each location's own speed cap says.
    #[default]
    Normal,
    /// Nothing moves (a service is on).
    Paused,
    /// Each location at [`StorageHold::limit`] at most.
    Slow,
}

/// Transfers held or slowed for the whole site, for a service. It lifts by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageHold {
    /// Whether files move.
    pub mode: StorageHoldMode,
    /// `slow`: the most a second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<String>,
    /// When it lifts by itself (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub lifts_at: Option<u64>,
    /// Paused by the server itself because a service is on; it lets go after the service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub auto: bool,
}

/// `PUT /api/v1/site/storage/auto-pause` (admins) → [`SiteStorage`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageAutoPause {
    /// Transfers are paused by themselves during a service.
    pub on: bool,
}

/// `GET /api/v1/site/storage` (admins), and the answer to every change.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteStorage {
    /// The locations, by name.
    #[serde(default)]
    pub locations: Vec<StorageLocation>,
    /// Transfers held or slowed now.
    #[serde(default)]
    pub hold: StorageHold,
    /// Transfers are paused by themselves while a service is on the site's server: it
    /// streams or records, or something was put live in the last hour.
    #[serde(default)]
    pub auto_pause: bool,
}

/// Where a location is, with its sign-in. Google Drive isn't set here: its sign-in is
/// [`StorageDriveStart`] / [`StorageDriveFinish`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageRemoteSet {
    /// `folder`, `s3`, `smb` or `rclone`.
    pub kind: StorageKind,
    /// `folder`: its full path; `s3`, `smb`: a folder in it ("" its top).
    #[serde(default)]
    pub path: String,
    /// `s3`: rclone's provider name (empty: `Other`).
    #[serde(default)]
    pub provider: String,
    /// `s3`: its address (empty: the provider's own).
    #[serde(default)]
    pub endpoint: String,
    /// `s3`: its region.
    #[serde(default)]
    pub region: String,
    /// `s3`: the bucket.
    #[serde(default)]
    pub bucket: String,
    /// `s3`: the access key.
    #[serde(default)]
    pub access_key: String,
    /// `s3`: the secret key (never shown again).
    #[serde(default)]
    pub secret_key: String,
    /// `smb`: the server's name or address.
    #[serde(default)]
    pub host: String,
    /// `smb`: the share.
    #[serde(default)]
    pub share: String,
    /// `smb`: the user (empty: `guest`).
    #[serde(default)]
    pub user: String,
    /// `smb`: the password (never shown again).
    #[serde(default)]
    pub password: String,
    /// `smb`: the user's domain (empty: the server's default).
    #[serde(default)]
    pub domain: String,
    /// `rclone`: the connection string (it may hold a sign-in: never shown again).
    #[serde(default)]
    pub connection: String,
}

/// Its kind only: the rest may be a sign-in.
impl std::fmt::Debug for StorageRemoteSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "StorageRemoteSet({:?}, …)", self.kind)
    }
}

/// `POST /api/v1/site/storage/locations` (admins): a new location → [`StorageChanged`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageAdd {
    /// Its name: at most [`STORAGE_NAME_MAX`] characters, no two alike.
    pub name: String,
    /// Where it is.
    pub remote: StorageRemoteSet,
    /// As [`StorageLocation::limit`].
    #[serde(default)]
    pub limit: String,
}

/// `PUT /api/v1/site/storage/locations/{id}` (admins): what is given changes →
/// [`StorageChanged`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageChange {
    /// Its new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Where it is; absent: as set, sign-in and all. A sign-in left empty stays as set, unless
    /// the kind, an S3 address or an SMB server changes: it is needed again then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<StorageRemoteSet>,
    /// As [`StorageLocation::limit`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<String>,
    /// `remote` names another place while something uses this one: the files were moved there,
    /// or may be left behind. Without it such a change is refused.
    #[serde(default)]
    pub moved: bool,
}

/// The answer to a location added, changed or signed in to: the list, and which one it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageChanged {
    /// The location's id.
    pub id: String,
    /// The list.
    pub storage: SiteStorage,
}

/// `POST /api/v1/site/storage/drive/start` (admins): a Google Drive sign-in begins. A church's
/// own Google client (better limits) may be given; absent: rclone's.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageDriveStart {
    /// The church's own Google client's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_id: Option<String>,
    /// Its secret (never shown again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_secret: Option<String>,
}

/// The answer to [`StorageDriveStart`]: Google's page, to open in the person's browser. A
/// sign-in not finished in 15 minutes is let go of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageDriveUrl {
    /// Google's consent page.
    pub url: String,
}

/// `POST /api/v1/site/storage/drive/finish` (admins): the address the browser ended on after
/// agreeing (`http://127.0.0.1:53682/?state=…&code=…`, a page that doesn't open), pasted back →
/// [`StorageChanged`]: a new location `name`, or the one with `id` signed in to again.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageDriveFinish {
    /// The address pasted back.
    pub url: String,
    /// A new location's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// The location signed in to again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    /// A new location's [`StorageLocation::limit`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<String>,
    /// The church's own Google client, as given to [`StorageDriveStart`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_id: Option<String>,
    /// Its secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_secret: Option<String>,
}

/// `PUT /api/v1/site/storage/hold` (admins) → [`SiteStorage`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageHoldSet {
    /// `paused`, `slow` or back to `normal`.
    pub mode: StorageHoldMode,
    /// `slow`: the most a second (`625K`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub limit: Option<String>,
    /// Seconds until it lifts by itself ([`STORAGE_HOLD_S`]); absent: 6 hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub lift_after_s: Option<u64>,
}

/// `POST /api/v1/site/storage/recovery` (admins): every location with its sign-in in one file,
/// encrypted, for a new server that takes this one's place → [`StorageRecoveryFile`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageRecovery {
    /// At least [`BACKUP_PASSPHRASE_MIN`] characters. Kept nowhere.
    pub passphrase: String,
}

/// The recovery file, to save away from the server.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StorageRecoveryFile {
    /// Its file name.
    pub name: String,
    /// Its bytes, base64.
    pub data: String,
}

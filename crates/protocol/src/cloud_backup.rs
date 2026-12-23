//! Cloud backup (`/api/v1/site/cloud-backup`, admins only): the site's backups, the media
//! library and recordings copied each night to Google Drive, an S3-compatible store, a plain
//! folder (a share on site) or any rclone remote. IDN's Site Manager does it (its commands
//! `cloud_backup`, `cloud_backup_now`, `cloud_backup_verify`, `cloud_drive_start`,
//! `cloud_drive_finish` and its status's `cloud`), through the rclone shipped beside the server; each machine copies what it
//! holds into a folder of its own, `<folder>/<job>/<machine>/current`, and files deleted or
//! replaced go to `…/removed/<date>/<time>` for [`CloudBackupSettings::keep_days`].
//!
//! Sign-ins go in, never come back out: an answer says whether one is set
//! ([`CloudRemote::sign_in_set`]) and shows an S3 access key only by its last characters, as
//! IDN masks it. Google Drive is signed in in two steps ([`CloudDriveStart`], then
//! [`CloudDriveFinish`] with the address the browser ended on).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The most days removed files may be kept in the remote.
pub const CLOUD_KEEP_DAYS_MAX: u32 = 3650;
/// The most days a copy may go unfinished before it is called late.
pub const CLOUD_OVERDUE_DAYS_MAX: u32 = 365;
/// Days after which a copy that hasn't finished is called late, unless set otherwise.
pub const CLOUD_OVERDUE_DAYS_DEFAULT: u32 = 2;

/// Where copies go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CloudRemoteKind {
    /// Nothing set yet.
    #[default]
    None,
    /// Google Drive (signed in with [`CloudDriveStart`] / [`CloudDriveFinish`]).
    Drive,
    /// An S3-compatible store (AWS, Backblaze B2, Wasabi, MinIO…).
    S3,
    /// A folder on the server or a share mounted on it.
    Folder,
    /// Any rclone remote, as an rclone connection string (`:sftp,host=…:path`).
    Rclone,
}

/// The remote as answers show it: never its sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudRemote {
    /// Which kind it is (`none`: nothing set yet).
    pub kind: CloudRemoteKind,
    /// A folder remote's path; an S3 remote's folder in the bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    /// S3: rclone's name for the provider (`AWS`, `Wasabi`, `Minio`, `Other`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provider: Option<String>,
    /// S3: its address (empty: the provider's own).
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
    /// S3: the access key, masked (`…1a2b`: its last characters, as IDN shows it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub access_key: Option<String>,
    /// A sign-in is set (S3's secret key, Google Drive's sign-in, an rclone connection string).
    #[serde(default)]
    pub sign_in_set: bool,
}

/// The settings, as answers give them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupSettings {
    /// Copies are made (each night in the hours, and on "Back up now").
    pub on: bool,
    /// Where copies go.
    pub remote: CloudRemote,
    /// The folder in the remote everything goes under ("" its top).
    pub folder: String,
    /// Local hours it may run (the server's time): from (0–23) to (0–23, not included); the
    /// same: all day.
    pub from_hour: u8,
    /// The hour it must stop by (0–23, not included).
    pub to_hour: u8,
    /// The most it may send a second, as rclone writes it (`625K`, `5M`); "" no cap.
    pub limit: String,
    /// Days files deleted or replaced here are kept in the remote's `removed` folder.
    pub keep_days: u32,
    /// Days a copy may go unfinished before it is called late ([`CloudJob::overdue`]); 0: never.
    pub overdue_days: u32,
    /// What is copied: the site's scheduled backups…
    pub site: bool,
    /// …the media library (each machine's, and the one this server serves)…
    pub library: bool,
    /// …and recordings (Transept's, Cantor's, Voice's)…
    pub recordings: bool,
    /// …and the daily copies the machines' programs keep of their settings (the sound
    /// desk's, the switcher's, the display service's). Off by default: they may hold
    /// sign-ins such as a stream's key.
    #[serde(default)]
    pub program_settings: bool,
    /// A run is held back (it fails, sends nothing, moves nothing away) when more than this
    /// share (0–100) of a copy's files are gone here at once, or all of them: a disk that
    /// isn't mounted looks like that. IDN's default: 50.
    #[serde(default)]
    pub hold_back_percent: u32,
}

/// A new remote with its sign-in (`PUT`'s `remote`). Google Drive isn't set here: its
/// sign-in is [`CloudDriveStart`] / [`CloudDriveFinish`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudRemoteSet {
    /// `folder`, `s3` or `rclone`.
    pub kind: CloudRemoteKind,
    /// `folder`: its full path; `s3`: a folder in the bucket ("" its top).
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
    /// `rclone`: the connection string (it may hold a sign-in: never shown again).
    #[serde(default)]
    pub connection: String,
}

/// `PUT /api/v1/site/cloud-backup` (admins): the whole setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupPut {
    /// Copies are made.
    pub on: bool,
    /// A new remote with its sign-in; absent: the one set stays, sign-in and all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<CloudRemoteSet>,
    /// As [`CloudBackupSettings::folder`].
    #[serde(default)]
    pub folder: String,
    /// As [`CloudBackupSettings::from_hour`].
    #[serde(default)]
    pub from_hour: u8,
    /// As [`CloudBackupSettings::to_hour`].
    #[serde(default)]
    pub to_hour: u8,
    /// As [`CloudBackupSettings::limit`].
    #[serde(default)]
    pub limit: String,
    /// As [`CloudBackupSettings::keep_days`].
    #[serde(default)]
    pub keep_days: u32,
    /// As [`CloudBackupSettings::overdue_days`] (0–[`CLOUD_OVERDUE_DAYS_MAX`]); absent: the
    /// one set stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub overdue_days: Option<u32>,
    /// As [`CloudBackupSettings::site`].
    #[serde(default)]
    pub site: bool,
    /// As [`CloudBackupSettings::library`].
    #[serde(default)]
    pub library: bool,
    /// As [`CloudBackupSettings::recordings`].
    #[serde(default)]
    pub recordings: bool,
    /// As [`CloudBackupSettings::program_settings`].
    #[serde(default)]
    pub program_settings: bool,
    /// As [`CloudBackupSettings::hold_back_percent`] (0–100); absent: the one set stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hold_back_percent: Option<u32>,
}

/// What a machine holds that a plan copies (`None` in [`CloudMachine::holds`]: not known yet).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudHolds {
    /// Files in its media library.
    pub library: bool,
    /// Recordings.
    pub recordings: bool,
    /// Daily copies of its programs' settings.
    #[serde(default)]
    pub settings: bool,
    /// A media library that syncs bins between campuses through the remote.
    pub sync: bool,
}

/// How one folder's copy is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudJob {
    /// `site`, `library`, `recordings` (or IDN's own name for it, e.g. `recordings-voice`).
    pub name: String,
    /// Where its copy is in the remote, from the remote's top.
    #[serde(default)]
    pub folder: String,
    /// A copy of it runs now.
    pub running: bool,
    /// The last whole copy (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_ok: Option<u64>,
    /// Why the last one failed or stopped. It stays after a later good copy:
    /// [`failing`](Self::failing) says whether it still fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_error: Option<String>,
    /// Its copies fail now: the last run failed and none has finished since.
    #[serde(default)]
    pub failing: bool,
    /// When that failure was (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub failed_at: Option<u64>,
    /// It is late: no copy has finished for [`CloudBackupSettings::overdue_days`].
    #[serde(default)]
    pub overdue: bool,
    /// The copy running now, or the last: bytes sent…
    #[serde(default)]
    pub bytes: u64,
    /// …and files.
    #[serde(default)]
    pub files: u64,
    /// When it is tried again after failing (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub retry_at: Option<u64>,
    /// What the last run cut off by the end of its hours leaves to be done about (a file too
    /// large for the hours at the speed cap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub warning: Option<String>,
    /// Why nothing is copied (the site job with no site backups yet: `nothing to copy: …`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
}

/// One machine's part.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudMachine {
    /// Its fingerprint ("" for this server, the site's Site Manager).
    pub fingerprint: String,
    /// Its name in the site.
    pub name: String,
    /// This server (the site's Site Manager's own copy).
    pub here: bool,
    /// Online now (an offline machine's state is its last answer).
    pub online: bool,
    /// Its folder's name under each job's (`Stage PC (3fa9c1)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<String>,
    /// What it holds that the plan copies; absent: not known yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub holds: Option<CloudHolds>,
    /// Its copies, one per job.
    #[serde(default)]
    pub jobs: Vec<CloudJob>,
    /// Its backup program isn't there or won't start: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// The plan it keeps can't be used: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan_error: Option<String>,
}

/// The backup program (rclone) on this server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudProgram {
    /// rclone is where IDN runs it, the exact version IDN ships.
    pub installed: bool,
    /// Why not (missing, another version), or why it won't start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// A copy runs now, here or on a machine.
    pub running: bool,
}

/// `GET /api/v1/site/cloud-backup` (admins), and the answer to its changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackup {
    /// The setting (never a sign-in).
    pub settings: CloudBackupSettings,
    /// The backup program here.
    pub program: CloudProgram,
    /// The sign-in can't be opened on this server (a site backup restored onto another
    /// machine): why. Set the remote again; meanwhile "Back up now" and every change but
    /// turning the backup off are refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub sign_in_error: Option<String>,
    /// The last "Back up now" (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub now_at: Option<u64>,
    /// This server first, then each machine of the site that is sent the plan or asked.
    #[serde(default)]
    pub machines: Vec<CloudMachine>,
    /// The check that reads the copies back ([`CloudVerifyStart`]).
    #[serde(default)]
    pub verify: CloudVerify,
}

/// `POST /api/v1/site/cloud-backup/verify` (admins): read the copies in the remote back
/// without restoring them, to know they can be restored. Every copy, or only one job's
/// and/or one machine's. It answers at once; [`CloudBackup::verify`] follows it. Every byte is
/// read, at the plan's speed cap: on a large library it takes as long as a download.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerifyStart {
    /// Only this job's copies (`site`, `library`, `recordings`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub job: Option<String>,
    /// Only this machine's copies: its fingerprint, or its folder's name in the remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub machine: Option<String>,
}

/// The read-back check: the one running, and the last one's report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerify {
    /// The check running now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub running: Option<CloudVerifyRunning>,
    /// The last finished check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<CloudVerifyReport>,
}

/// A read-back check under way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerifyRunning {
    /// When it started (Unix seconds).
    pub started: u64,
    /// Copies checked so far…
    pub done: u64,
    /// …of this many.
    pub of: u64,
    /// The copy it reads now (its folder in the remote).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub copy: Option<String>,
}

/// What a finished read-back check found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerifyReport {
    /// Every copy is whole.
    pub ok: bool,
    /// When it started (Unix seconds).
    pub started: u64,
    /// How long it took.
    pub took_ms: u64,
    /// It was stopped before the end.
    #[serde(default)]
    pub stopped: bool,
    /// Why it couldn't run at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Copies checked…
    pub copies: u64,
    /// …and how many aren't whole.
    pub failed: u64,
    /// Files read back.
    pub checked: u64,
    /// Bytes read back.
    pub bytes: u64,
    /// Files the library's index lists that the copy lacks.
    pub missing: u64,
    /// Files whose size or content differs.
    pub mismatched: u64,
    /// Files that can't be read back.
    pub unreadable: u64,
    /// Each copy.
    #[serde(default)]
    pub results: Vec<CloudVerifyResult>,
}

/// One copy in a read-back report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerifyResult {
    /// The job (`site`, `library`…).
    pub job: String,
    /// The machine's folder's name in the remote.
    pub machine: String,
    /// The copy's folder, from the remote's top.
    pub folder: String,
    /// The copy is whole.
    pub ok: bool,
    /// Files read back.
    pub checked: u64,
    /// As the report's, for this copy.
    pub missing: u64,
    /// As the report's, for this copy.
    pub mismatched: u64,
    /// As the report's, for this copy.
    pub unreadable: u64,
    /// The files concerned (at most 50 of each, as IDN lists them).
    #[serde(default)]
    pub missing_paths: Vec<String>,
    /// Files that differ.
    #[serde(default)]
    pub mismatched_paths: Vec<String>,
    /// Files that can't be read.
    #[serde(default)]
    pub unreadable_paths: Vec<String>,
    /// Why this copy couldn't be checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// `POST /api/v1/site/cloud-backup/drive/start` (admins): a Google Drive sign-in begins.
/// A church's own Google client (better limits) may be given; empty: rclone's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveStart {
    /// The church's own Google client's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_id: Option<String>,
    /// Its secret (never shown again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_secret: Option<String>,
}

/// The answer to [`CloudDriveStart`]: Google's page, to open in the person's browser. A
/// sign-in not finished in 15 minutes is let go of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveUrl {
    /// Google's consent page.
    pub url: String,
}

/// `POST /api/v1/site/cloud-backup/drive/finish` (admins): the address the browser ended on
/// after agreeing (`http://127.0.0.1:53682/?state=…&code=…`, a page that doesn't open),
/// pasted back. Google Drive becomes where copies go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudDriveFinish {
    /// The address pasted back.
    pub url: String,
    /// The church's own Google client, as given to [`CloudDriveStart`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_id: Option<String>,
    /// Its secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub client_secret: Option<String>,
}

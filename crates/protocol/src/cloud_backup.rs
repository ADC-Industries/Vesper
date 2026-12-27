//! Cloud backup (`/api/v1/site/cloud-backup`, admins only): the site's backups, the media
//! library and recordings copied each night to a storage location (`crate::storage`: Google
//! Drive, S3, a network share, a folder…). IDN's Site Manager does it (its commands
//! `cloud_backup`, `cloud_backup_now`, `cloud_backup_verify`, `backup_schedule`, `backup_now`
//! and its status's `cloud`), through the rclone shipped beside the server; each machine copies
//! what it holds into a folder of its own, `<folder>/<job>/<machine>/current`, and files deleted
//! or replaced go to `…/removed/<date>/<time>` for [`CloudBackupSettings::keep_days`].
//!
//! The site's own backups (its settings, machines and keys, encrypted) are made on a schedule
//! ([`SiteBackups`]); without them the cloud copy can't bring a lost server back.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The most days removed files may be kept in the location.
pub const CLOUD_KEEP_DAYS_MAX: u32 = 3650;
/// The most days a copy may go unfinished before it is called late.
pub const CLOUD_OVERDUE_DAYS_MAX: u32 = 365;
/// Days after which a copy that hasn't finished is called late, unless set otherwise.
pub const CLOUD_OVERDUE_DAYS_DEFAULT: u32 = 2;

/// The settings, as answers give them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupSettings {
    /// Copies are made (each night in the hours, and on "Back up now").
    pub on: bool,
    /// The storage location copies go to ([`StorageLocation::id`](crate::StorageLocation::id));
    /// "" none yet.
    pub location: String,
    /// The folder in the location everything goes under ("" its top).
    pub folder: String,
    /// Local hours it may run (the server's time): from (0–23) to (0–23, not included); the
    /// same: all day.
    pub from_hour: u8,
    /// The hour it must stop by (0–23, not included).
    pub to_hour: u8,
    /// Days files deleted or replaced here are kept in the location's `removed` folder.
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

/// `PUT /api/v1/site/cloud-backup` (admins): the whole setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudBackupPut {
    /// Copies are made.
    pub on: bool,
    /// As [`CloudBackupSettings::location`].
    #[serde(default)]
    pub location: String,
    /// As [`CloudBackupSettings::folder`].
    #[serde(default)]
    pub folder: String,
    /// As [`CloudBackupSettings::from_hour`].
    #[serde(default)]
    pub from_hour: u8,
    /// As [`CloudBackupSettings::to_hour`].
    #[serde(default)]
    pub to_hour: u8,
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
    /// A media library that syncs bins between campuses through the location.
    pub sync: bool,
}

/// How one folder's copy is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudJob {
    /// `site`, `library`, `recordings` (or IDN's own name for it, e.g. `recordings-voice`).
    pub name: String,
    /// Where its copy is in the location, from the location's top.
    #[serde(default)]
    pub folder: String,
    /// A copy of it runs now.
    pub running: bool,
    /// Held back while a restore brings its files.
    #[serde(default)]
    pub held: bool,
    /// Its last run failed because the storage location couldn't be used: the location's own
    /// state ([`StorageLocation`](crate::StorageLocation)) says why.
    #[serde(default)]
    pub location_failed: bool,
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
    /// The setting's location is reached through it. A folder and S3 storage aren't: copies
    /// there run without it.
    #[serde(default)]
    pub needed: bool,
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
    /// The location set can't be used (removed, or its sign-in can't be read here): why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub location_error: Option<String>,
    /// The site's scheduled backups, which the `site` copy sends on.
    #[serde(default)]
    pub site_backups: SiteBackups,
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

/// `POST /api/v1/site/cloud-backup/verify` (admins): read the copies in the location back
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
    /// Only this machine's copies: its fingerprint, or its folder's name in the location.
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
    /// The copy it reads now (its folder in the location).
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
    /// Files that have no copy: the location takes their name for another file's (they differ
    /// only in upper and lower case).
    #[serde(default)]
    pub not_copied: u64,
    /// Each copy.
    #[serde(default)]
    pub results: Vec<CloudVerifyResult>,
}

/// A file with no copy ([`CloudVerifyResult::not_copied_files`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudNotCopied {
    /// The file.
    pub path: String,
    /// The other file, or why, as IDN says it.
    pub reason: String,
}

/// One copy in a read-back report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudVerifyResult {
    /// The job (`site`, `library`…).
    pub job: String,
    /// The machine's folder's name in the location.
    pub machine: String,
    /// The copy's folder, from the location's top.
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
    /// As the report's, for this copy.
    #[serde(default)]
    pub not_copied: u64,
    /// The files concerned (at most 50 of each, as IDN lists them).
    #[serde(default)]
    pub missing_paths: Vec<String>,
    /// Files that differ.
    #[serde(default)]
    pub mismatched_paths: Vec<String>,
    /// Files that can't be read.
    #[serde(default)]
    pub unreadable_paths: Vec<String>,
    /// Files with no copy, each with the file whose name is taken for the same.
    #[serde(default)]
    pub not_copied_files: Vec<CloudNotCopied>,
    /// Why this copy couldn't be checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

/// The site's scheduled backups: its settings, machines and keys in one encrypted file, which a
/// new server needs to take a lost one's place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteBackups {
    /// They are made.
    pub on: bool,
    /// Hours between two.
    pub every_hours: u32,
    /// How many are kept.
    pub keep: u32,
    /// A passphrase is set (never shown; a restore needs it).
    pub passphrase_set: bool,
    /// The last one made (Unix seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_at: Option<u64>,
    /// Why the last one couldn't be made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_error: Option<String>,
}

/// `PUT /api/v1/site/cloud-backup/site-backups` (admins) → [`CloudBackup`].
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteBackupsPut {
    /// They are made; needs a passphrase, given now or set before.
    pub on: bool,
    /// As [`SiteBackups::every_hours`].
    pub every_hours: u32,
    /// As [`SiteBackups::keep`].
    pub keep: u32,
    /// A new passphrase (at least [`BACKUP_PASSPHRASE_MIN`](crate::BACKUP_PASSPHRASE_MIN)
    /// characters); absent: the one set stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub passphrase: Option<String>,
}

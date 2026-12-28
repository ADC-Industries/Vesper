//! A lost server brought back from the site's cloud copies onto a new one
//! (`/api/v1/server/cloud-restore`, admins; on a new site no other machine has joined).
//!
//! Look at what a place holds ([`CloudRestoreLook`] → [`CloudRestoreFound`]), then start
//! ([`CloudRestoreStart`]): its nightly backup is fetched, its site and library are put in
//! place, and the server waits to be restarted ([`CloudRestoreStep::Restart`]). Started again,
//! it is the lost server, and its media comes back while it is used
//! ([`CloudRestoreStep::Media`]).

use crate::StorageRemoteSet;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where the copies are: a recovery file with its passphrase
/// ([`StorageRecoveryFile`](crate::StorageRecoveryFile)), a place typed in, or the Google Drive
/// signed in to on this server ([`CloudRestoreDriveFinish`]).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudRestorePlace {
    /// The recovery file's `data` (base64).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recovery: Option<String>,
    /// Its passphrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recovery_passphrase: Option<String>,
    /// Which of the recovery file's locations, by name (not needed for its only one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub location: Option<String>,
    /// Without a recovery file: the place and its sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub remote: Option<StorageRemoteSet>,
    /// Without a recovery file: the Google Drive signed in to with [`CloudRestoreDriveFinish`].
    /// Refused (`field: "drive"`) while there is none: a sign-in is asked for again after a
    /// restart of the server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub drive: bool,
    /// The copies' folder there (absent: `IDN`, as the cloud backup sets it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<String>,
}

/// What kind of place only: the rest may be a sign-in.
impl std::fmt::Debug for CloudRestorePlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "CloudRestorePlace(recovery: {}, {:?}, drive: {}, …)",
            self.recovery.is_some(),
            self.remote,
            self.drive
        )
    }
}

/// `POST /api/v1/server/cloud-restore/drive/finish`: the address the browser ended on after the
/// person agreed on Google's page (`POST …/drive/start` → [`StorageDriveUrl`](crate::StorageDriveUrl)).
/// The sign-in is kept on the server, for [`CloudRestorePlace::drive`]; it is never told.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudRestoreDriveFinish {
    /// The address pasted back.
    pub url: String,
}

impl std::fmt::Debug for CloudRestoreDriveFinish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CloudRestoreDriveFinish(…)")
    }
}

/// `POST /api/v1/server/cloud-restore/look`: what is there → [`CloudRestoreFound`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudRestoreLook {
    /// Where.
    pub place: CloudRestorePlace,
}

/// The servers whose copies a place holds, the newest copy first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudRestoreFound {
    /// The servers.
    pub servers: Vec<CloudRestoreServer>,
}

/// A server whose copies are there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudRestoreServer {
    /// Its folder there: what [`CloudRestoreStart::from`] takes.
    pub folder: String,
    /// Its name.
    pub name: String,
    /// When its newest copy was made (Unix seconds).
    pub newest: u64,
    /// Its nightly backup is there (songs, playlists, themes, settings): without it the server
    /// can't be brought back.
    pub backup: bool,
    /// The site's own backup is there: with it the storage sign-ins come back too.
    pub site: bool,
    /// Files in the media library's copy.
    pub media_files: u64,
    /// Their size.
    pub media_bytes: u64,
}

/// `POST /api/v1/server/cloud-restore`: bring a lost server back → [`CloudRestore`] at once.
/// Asked again after it failed, it goes on from what is there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudRestoreStart {
    /// Where the copies are.
    pub place: CloudRestorePlace,
    /// The lost server's folder ([`CloudRestoreServer::folder`]).
    pub from: String,
    /// The passphrase of its nightly backups.
    pub passphrase: String,
    /// The passphrase of the site's own backups, where it is another one. Without it
    /// the recovery file's and [`passphrase`](Self::passphrase) are tried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_passphrase: Option<String>,
}

impl std::fmt::Debug for CloudRestoreStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CloudRestoreStart({:?}, {:?}, …)", self.place, self.from)
    }
}

/// How far a restore from the cloud is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CloudRestoreStep {
    /// None was asked for, or the last one was finished.
    #[default]
    None,
    /// The nightly backup is being fetched.
    Backup,
    /// The site is being fetched and staged.
    Site,
    /// The songs, playlists and settings are put in place.
    Library,
    /// All of that is in place: restart the server.
    Restart,
    /// The server is back; its media is coming.
    Media,
    /// Everything is back.
    Done,
    /// It stopped before the restart ([`CloudRestore::problem`]): start it again.
    Failed,
}

/// `GET /api/v1/server/cloud-restore`: how the restore does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudRestore {
    /// How far.
    pub step: CloudRestoreStep,
    /// The lost server's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_name: Option<String>,
    /// The lost server's ID, which this one has after the restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server_id: Option<String>,
    /// When its nightly backup was made (RFC 3339): what changed after isn't in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub created_at: Option<String>,
    /// Media: items here already, of [`CloudRestore::items`].
    pub items_here: u64,
    /// Media: items there are.
    pub items: u64,
    /// Media: bytes still to come.
    pub bytes_owed: u64,
    /// What stopped it, or what it waits for (it tries again by itself while the media comes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub problem: Option<String>,
    /// What didn't come back, once done.
    #[serde(default)]
    pub left: Vec<String>,
}

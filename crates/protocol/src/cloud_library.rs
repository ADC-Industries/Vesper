//! The media library in the cloud (`/api/v1/site/cloud-library`, admins only): one switch, off
//! by default, for a church whose server has a small disk. The library is kept in one of the
//! site's [storage locations](crate::storage), and the server keeps only what is needed soon:
//! playlists of the next 14 days, those marked "Keep downloaded" or used in the last 14 days,
//! all media bins, and what is live or open.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The least and the most disk space to keep free that may be asked for, in GB.
pub const CLOUD_LIBRARY_FREE_GB: (u32, u32) = (5, 100_000);

/// `PUT /api/v1/site/cloud-library`: the whole setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudLibraryPut {
    /// Keep the library in the cloud. Off: everything comes back first (refused when it
    /// doesn't fit), and the copies in the cloud stay until they are deleted.
    pub on: bool,
    /// The storage location's id. It can't change while files are there.
    pub location: String,
    /// The disk space to keep free on the server, in GB ([`CLOUD_LIBRARY_FREE_GB`]).
    pub keep_free_gb: u32,
    /// The sound desk's recordings too.
    #[serde(default)]
    pub recordings: bool,
}

/// Where the cloud library is between off and on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CloudLibraryState {
    /// Off: nothing in the cloud.
    #[default]
    Off,
    /// On.
    On,
    /// Turned off, and files are still coming back.
    BringingBack,
    /// Turned off and everything is here; the copies in the cloud are still there.
    CopiesLeft,
    /// The copies in the cloud are being deleted.
    Deleting,
}

/// Some files and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudLibraryFiles {
    /// How many.
    pub items: u32,
    /// Their bytes.
    pub bytes: u64,
}

/// What is on its way in one direction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudLibraryMoving {
    /// Files waiting for their turn.
    pub waiting: u32,
    /// The name of the file on its way now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// Its bytes moved so far.
    pub done: u64,
    /// Its bytes.
    pub total: u64,
}

/// `GET /api/v1/site/cloud-library`: the setting and how it does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudLibrary {
    /// Where it is between off and on.
    pub state: CloudLibraryState,
    /// The storage location's id ("": none chosen).
    pub location: String,
    /// The disk space to keep free, in GB.
    pub keep_free_gb: u32,
    /// Recordings too.
    pub recordings: bool,
    /// Files only on the server.
    pub here: CloudLibraryFiles,
    /// Files on the server and in the cloud.
    pub both: CloudLibraryFiles,
    /// Files only in the cloud.
    pub cloud: CloudLibraryFiles,
    /// On their way to the cloud.
    pub up: CloudLibraryMoving,
    /// On their way back.
    pub down: CloudLibraryMoving,
    /// Nothing is sent now: a service, a recording or a stream is on.
    pub paused: bool,
    /// Free on the library's disk, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub free: Option<u64>,
    /// What is wrong, in plain sentences.
    pub problems: Vec<String>,
    /// This server was restored from another one's backup, and leaves that one's files in the
    /// cloud alone until an administrator says it takes its place
    /// (`POST /api/v1/site/cloud-library/take-over`).
    pub take_over: bool,
}

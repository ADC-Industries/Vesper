//! The "Check Ready" check of a playlist (`POST /api/v1/playlists/{id}/ready-check`): what
//! would go wrong with it in a service, each finding one plain sentence for a volunteer.

use model::{PlaylistId, PlaylistItemId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The answer of `POST /api/v1/playlists/{id}/ready-check`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReadyCheck {
    /// The playlist.
    pub playlist: PlaylistId,
    /// Its name.
    pub name: String,
    /// When it was checked (RFC 3339 UTC).
    pub checked_at: String,
    /// Problems first, then warnings, then what is fine (one line per area that has nothing to
    /// say; an area not used here isn't listed).
    pub findings: Vec<ReadyFinding>,
}

/// One finding of a [`ReadyCheck`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReadyFinding {
    /// What it is about.
    pub area: ReadyArea,
    /// How much it matters.
    pub severity: ReadySeverity,
    /// One sentence, for people.
    pub text: String,
    /// The playlist's item it is about (the first, when it is about several).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub item: Option<PlaylistItemId>,
    /// Where it is put right, when that isn't the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub place: Option<ReadyPlace>,
}

/// How much a finding matters, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReadySeverity {
    /// Something won't show or play.
    Problem,
    /// Worth a look before the service.
    Warning,
    /// Fine.
    Ok,
}

/// What a finding is about, in the order they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReadyArea {
    /// The playlist's items themselves.
    Items,
    /// The media they use.
    Media,
    /// The fonts they use.
    Fonts,
    /// The video inputs and network sources they use.
    Inputs,
    /// This server's screens and their outputs.
    Outputs,
    /// The site's display boxes.
    Displays,
    /// The server's disk.
    Storage,
    /// Nightly backups and cloud copies.
    Backups,
}

/// Where a finding is put right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReadyPlace {
    /// The screens and their outputs.
    Screens,
    /// The video inputs.
    VideoInputs,
    /// The site's display boxes.
    Displays,
    /// The Codex's storage.
    Storage,
    /// The nightly backups.
    Backups,
    /// The site's backups and cloud copies.
    CloudBackup,
}

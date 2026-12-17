//! Preview copies of the Codex's media library (`GET`, `PUT /api/v1/codex/previews`,
//! `GET /api/v1/codex/library/{id}/preview`): a small copy of each video (H.264 + AAC in MP4,
//! at most `height` lines, about `kbps`), made by IDN's media library on the box that hosts the
//! Codex, so Oriel and the site's other machines can look at a video without its original.
//! Outputs always play the original; a copy is only for looking.
//!
//! - **The setting** ([`UpdatePreviewCopies`], the site's admins): "Make preview copies", the
//!   library's own (IDN's `previews.on`, default on). Off: no new copies are made.
//! - **The maker** ([`PreviewCopies::maker`]): working, off, or waiting for a program it needs
//!   (`error` names it: FFmpeg's `ffmpeg` or `ffprobe`, looked for in IDN's programs folder,
//!   else on the `PATH`, again every 20 s).
//! - **A copy**: `GET`/`HEAD /codex/library/{id}/preview` (any paired client; the token may ride
//!   in the query for a `<video>`), `video/mp4` with byte ranges (`206`, at most 8 MiB an
//!   answer); `404` while the item has none (not a video, small enough to be its own preview,
//!   not made yet). On a show box the copy is fetched from the Codex's library on first ask.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What the box hosting the Codex does about preview copies now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PreviewMaker {
    /// Copies are made (one at a time, at the lowest priority).
    Working,
    /// The setting is off: no new copies are made.
    #[default]
    Off,
    /// The setting is on but a program it needs is missing (`error` names it); nothing is
    /// made until it is there.
    Waiting,
}

/// `GET /api/v1/codex/previews` (and `MediaLibraryStatus.previews` on the box hosting the
/// Codex): the preview copies' setting, the maker's state and the space the copies take.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCopies {
    /// "Make preview copies" (the library's setting; IDN's default: on).
    pub on: bool,
    /// Most lines of a copy (the library's setting; IDN's default 540).
    pub height: u32,
    /// A copy's picture bit rate, kbit/s (the library's setting; IDN's default 1500).
    pub kbps: u32,
    /// The maker on this box.
    pub maker: PreviewMaker,
    /// Why the maker waits, in IDN's words (the program missing, named).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
    /// Copies on this box's disk.
    pub copies: u32,
    /// Their bytes.
    pub bytes: u64,
}

/// `PUT /api/v1/codex/previews` (the site's admins): turns making preview copies on or off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePreviewCopies {
    /// Make preview copies.
    pub on: bool,
}

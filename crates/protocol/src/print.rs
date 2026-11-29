//! Exports and printouts: a presentation's slides as a PDF or as images
//! (`GET /api/v1/presentations/{id}/export`), and a playlist's order of service
//! (`GET /api/v1/playlists/{id}/order-of-service`, as JSON or `.pdf`). Oriel's File ▸ Export
//! and File ▸ Print… use them; printing itself happens in the client (the OS print dialog).

use model::PlaylistId;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Smallest width of an exported slide, px.
pub const MIN_EXPORT_WIDTH: u32 = 320;
/// Largest width of an exported slide, px (4K).
pub const MAX_EXPORT_WIDTH: u32 = 3840;
/// Width of an exported slide when the request does not say, px.
pub const DEFAULT_EXPORT_WIDTH: u32 = 1920;

/// What `GET /api/v1/presentations/{id}/export` makes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SlideExportFormat {
    /// One PDF, a page per slide (`application/pdf`).
    #[default]
    Pdf,
    /// A zip of PNG files, one per slide (`application/zip`).
    Png,
    /// A zip of JPEG files, one per slide (`application/zip`).
    Jpeg,
}

/// The query of `GET /api/v1/presentations/{id}/export`: `?format=png&w=1920`. Every enabled
/// slide in document order, drawn over its background picture as on the audience screens (a
/// video background is left out, as in thumbnails), at `w` px wide and the canvas's aspect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SlideExportQuery {
    /// The file kind (default PDF).
    #[serde(default)]
    pub format: SlideExportFormat,
    /// Width of each slide, px ([`MIN_EXPORT_WIDTH`]–[`MAX_EXPORT_WIDTH`], default
    /// [`DEFAULT_EXPORT_WIDTH`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub w: Option<u32>,
}

/// The query of `GET /api/v1/playlists/{id}/order-of-service` (and `….pdf`): what goes in
/// besides the items' titles (`?lyrics=true&ccli=true&notes=true`; all off by default).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OrderOfServiceQuery {
    /// Each presentation's words, section by section.
    #[serde(default)]
    pub lyrics: bool,
    /// Each song's copyright line (Settings ▸ CCLI's layout) and the church's licence number.
    #[serde(default)]
    pub ccli: bool,
    /// The presentations' notes and their slides' notes.
    #[serde(default)]
    pub notes: bool,
    /// The PDF's paper (the JSON answer ignores it).
    #[serde(default)]
    pub paper: Paper,
}

/// A printout's paper size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Paper {
    /// US Letter (8.5 × 11 in).
    #[default]
    Letter,
    /// A4 (210 × 297 mm).
    A4,
}

/// A playlist as a printable order of service: its enabled items in order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OrderOfService {
    /// The playlist.
    pub playlist: PlaylistId,
    /// Its name.
    pub title: String,
    /// The items (disabled items are left out).
    pub items: Vec<OrderOfServiceItem>,
    /// `CCLI Licence # …` when the CCLI lines were asked for and the licence number is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub license: Option<String>,
}

/// What an order-of-service item is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OrderOfServiceKind {
    /// A section header ("Worship"): printed as a heading, not numbered.
    Header,
    /// A presentation (a song, a reading, a sermon's slides).
    #[default]
    Presentation,
    /// A video, picture or sound.
    Media,
    /// A live video input.
    VideoInput,
    /// A placeholder ("Special song TBD").
    Placeholder,
    /// Anything else (an imported item kind this build doesn't model).
    Other,
}

/// One item of an order of service.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OrderOfServiceItem {
    /// What it is.
    pub kind: OrderOfServiceKind,
    /// Its name as the playlist shows it.
    pub title: String,
    /// A song's copyright line (lines joined with `\n`), when asked for and the presentation has
    /// song metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ccli: Option<String>,
    /// Its words, section by section, when asked for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<_>", optional)]
    pub lyrics: Vec<LyricsSection>,
    /// Its notes (the presentation's, then its slides'), when asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notes: Option<String>,
}

/// A section of a presentation's words.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LyricsSection {
    /// The section's name ("Verse 1"); empty for an unnamed one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[ts(as = "Option<String>", optional)]
    pub name: String,
    /// Its slides' text, one line per line (slides separated by an empty line).
    pub text: String,
}

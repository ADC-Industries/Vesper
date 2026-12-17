//! Vesper packages (`/api/v1/codex/packages`, `/api/v1/codex/package-imports`): a whole
//! collection (a **Codex export file**, `.vespercollection`, documents and media) or one
//! playlist with what it uses (a **playlist package**, `.vesperplaylist`), in one file to move
//! to another Codex. The format is in the protocol README ("Vesper packages"): a zip of
//! `vesper-package.json` ([`PackageManifest`]), `documents/<kind>/<id>.json` and
//! `media/<sha256>/<name>`, every entry listed with its SHA-256 and checked on import.

use model::{CollectionId, DocumentKind};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// [`PackageManifest::format`].
pub const PACKAGE_FORMAT: &str = "vesper-package";
/// The newest [`PackageManifest::version`] this server writes and reads.
pub const PACKAGE_VERSION: u32 = 1;

/// What a package holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PackageKind {
    /// A whole collection (Export ▸ Back Up Codex…, Import ▸ Codex Export File…).
    Collection,
    /// A playlist with its presentations, their libraries and themes, and the media they use
    /// (File ▸ Package Playlist…).
    Playlist,
    /// Presentations and playlists picked one by one, with what they reach (Open from).
    Selection,
}

/// A document in a package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageDocument {
    /// Kind.
    pub kind: DocumentKind,
    /// ID.
    pub id: String,
    /// Name (when it has one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Entry in the zip (`documents/<kind>/<id>.json`).
    pub path: String,
    /// SHA-256 of the entry (lowercase hex).
    pub sha256: String,
    /// Bytes.
    pub size: u64,
}

/// A media file in a package (one per distinct file: assets with the same bytes share it).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageMedia {
    /// File name.
    pub name: String,
    /// Entry in the zip (`media/<sha256>/<name>`).
    pub path: String,
    /// SHA-256 of the file (lowercase hex).
    pub sha256: String,
    /// Bytes.
    pub size: u64,
    /// The media assets whose file it is.
    pub assets: Vec<String>,
    /// The file isn't in the package: the Codex it was made for has these bytes already
    /// (`CreatePackage::omit_media`, Send to). The import takes the file from its media
    /// library by SHA-256, and its preview fails when the library doesn't have it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub omitted: bool,
}

/// A media asset whose file wasn't on the exporting box (its document is in the package; the
/// importing Codex shows it missing until it is relinked).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageMissing {
    /// The asset.
    pub asset: String,
    /// Its name.
    pub name: String,
    /// Why its file isn't in the package.
    pub reason: String,
}

/// The collection a package came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageSource {
    /// Collection ID.
    pub id: CollectionId,
    /// Name.
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    /// The server that made the package (its name).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub server: String,
    /// Its version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub server_version: String,
}

/// `vesper-package.json`: what a package holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageManifest {
    /// Always `vesper-package`.
    pub format: String,
    /// Format version ([`PACKAGE_VERSION`]); a newer one is refused.
    pub version: u32,
    /// What it holds.
    pub kind: PackageKind,
    /// When it was made (RFC 3339 UTC).
    pub created_at: String,
    /// Where it came from.
    pub source: PackageSource,
    /// The playlist (a playlist package).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub playlist: Option<String>,
    /// The playlist's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub playlist_name: Option<String>,
    /// The documents.
    pub documents: Vec<PackageDocument>,
    /// The media files.
    pub media: Vec<PackageMedia>,
    /// Media assets without their file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<PackageMissing>,
    /// Another program's library the package was made from (Import ▸ ProPresenter Library…):
    /// the import records, per document, where it came from and its content at import, so a
    /// later import of the same library tells "changed there" from "edited here".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<PackageOrigin>,
}

/// The program a package's documents were converted from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ImportProgram {
    /// A ProPresenter 7 library (its data folder).
    ProPresenter,
}

impl ImportProgram {
    /// The program's name in words (and the name suffix of a document kept beside one of the
    /// same name: "Song (ProPresenter)").
    pub fn label(self) -> &'static str {
        match self {
            ImportProgram::ProPresenter => "ProPresenter",
        }
    }
}

/// [`PackageManifest::origin`]: the program and the library a package was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageOrigin {
    /// The program.
    pub program: ImportProgram,
    /// The library's identity (stable across imports of the same library on one computer).
    pub library: String,
    /// The library's name in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// `POST /api/v1/codex/packages`: make a package. `playlist` set: a playlist package (of the
/// collection that holds it: `collection`, else this box's active collection); else the whole
/// collection (admins).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreatePackage {
    /// The collection (default: this box's active collection).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// The playlist to package (a playlist, not a folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub playlist: Option<String>,
    /// Presentations and playlists to package, each with what it reaches (Open from; not
    /// with `playlist`). The package is a `selection`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PackageItemRef>,
    /// SHA-256s (lowercase hex) of media files to leave out: the Codex the package goes to has
    /// them already ([`MediaHave`]). They are listed in the manifest as `omitted`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omit_media: Vec<String>,
    /// Only list what it would hold: the answer's `manifest` (every media file listed with
    /// its SHA-256 and size, none copied), no file (`id` empty, `size` 0). Send to lists a
    /// playlist's media first, to ask the target which ones it has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub list_only: bool,
}

/// A picked document of [`CreatePackage::items`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageItemRef {
    /// `presentation`, `playlistNode` (a playlist, not a folder), `transeptScene` (with the
    /// titles and scenes it shows) or `transeptTitle`.
    pub kind: DocumentKind,
    /// Its ID.
    pub id: String,
}

/// `201` to [`CreatePackage`]: the package, ready to download from
/// `GET /api/v1/codex/packages/{id}/file` (kept an hour).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    /// The package's ID (for the download).
    pub id: String,
    /// A file name for it (`….vespercollection` or `….vesperplaylist`).
    pub file_name: String,
    /// Bytes.
    pub size: u64,
    /// What it holds.
    pub manifest: PackageManifest,
}

/// How a document of an uploaded package compares with the collection it would go into (the
/// collision model, the same for every import: packages, Send to and the importers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PackageItemClass {
    /// Neither its ID nor (for a presentation, playlist, library or theme) its name is in the
    /// collection: added.
    New,
    /// In the collection with its ID and the same content: left alone.
    Identical,
    /// In the collection with its ID and other content: [`CollisionChoice`] (default
    /// `keepExisting`).
    Conflict,
    /// Not in the collection by its ID, but a document of the same kind and name is (a
    /// presentation, playlist, library or theme; [`PackagePreviewItem::existing`]):
    /// [`CollisionChoice`] (default `keepBoth`; a library `keepExisting`: its presentations go
    /// into the collection's library of that name).
    SameName,
    /// A re-import ([`PackageManifest::origin`]): changed in the other program since the last
    /// import, untouched here: replaced (the version here goes to its history).
    Updated,
    /// A re-import: edited here since the last import, unchanged in the other program: the
    /// version here is kept.
    EditedHere,
    /// A re-import: deleted here since the last import: not brought back unless chosen
    /// ([`CollisionChoice::Replace`] restores it; default `keepExisting`).
    DeletedHere,
}

/// What an import does with a `conflict` or `sameName` document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CollisionChoice {
    /// The package's document replaces the collection's (a presentation's or playlist's
    /// current version stays in its history). `sameName`: it takes the collection's
    /// document's ID, and the package's references follow.
    Replace,
    /// The collection's document stays as it is (Skip). `sameName`: the package's references
    /// point at the collection's document.
    KeepExisting,
    /// Both stay: the package's document is added with a name suffix (" (imported)"), and a
    /// `conflict` with a new ID that the package's references follow.
    KeepBoth,
}

/// The collection's document a `sameName` item matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageExisting {
    /// Its ID.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// One document of a [`PackagePreview`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackagePreviewItem {
    /// Kind.
    pub kind: DocumentKind,
    /// ID.
    pub id: String,
    /// Name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Against the collection the preview compared with (`new` without one).
    pub class: PackageItemClass,
    /// `sameName`: the collection's document of that name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub existing: Option<PackageExisting>,
    /// `conflict`, `sameName`: what an apply does without a decision for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_choice: Option<CollisionChoice>,
}

/// `POST /api/v1/codex/package-imports` (the file as the body; admins) and
/// `GET …/package-imports/{id}?collection=`: the uploaded package, checked (every entry's
/// SHA-256), and what an import would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackagePreview {
    /// The upload's ID (for the apply; kept an hour).
    pub id: String,
    /// Its manifest.
    pub manifest: PackageManifest,
    /// Media bytes in it (not counting omitted files).
    pub media_bytes: u64,
    /// A collection of this Codex with the package's source collection's ID (the same
    /// collection, exported here or on a Codex it came from).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub same_collection: Option<CollectionId>,
    /// The collection compared with (`?collection=`, else `sameCollection`, else none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub compared_with: Option<CollectionId>,
    /// The documents shown to people (presentations, playlists, libraries, themes, media,
    /// bins, groups and show documents), each compared.
    pub items: Vec<PackagePreviewItem>,
}

/// `POST /api/v1/codex/package-imports/{id}/apply` (admins).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ApplyPackage {
    /// Into this collection (`None`: a new collection).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub collection: Option<CollectionId>,
    /// The new collection's name (default: the source's, or the playlist's; " (imported)"
    /// added when it is taken).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub name: Option<String>,
    /// A choice per `conflict` or `sameName` document (a decision for another one is
    /// ignored; one for a document the package lacks is refused, `400` with `field`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<PackageDecision>,
    /// Every `conflict` without a decision (default: `keepExisting`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub conflicts: Option<CollisionChoice>,
    /// Every `sameName` document without a decision (default: `keepBoth`, a library
    /// `keepExisting`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub same_name: Option<CollisionChoice>,
}

/// One choice of an [`ApplyPackage`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageDecision {
    /// The document's kind.
    pub kind: DocumentKind,
    /// Its ID in the package.
    pub id: String,
    /// What to do.
    pub choice: CollisionChoice,
}

/// A document an import left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageSkipped {
    /// Kind.
    pub kind: DocumentKind,
    /// ID.
    pub id: String,
    /// Name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Why.
    pub reason: String,
}

/// The answer to [`ApplyPackage`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageImported {
    /// The collection imported into.
    pub collection: CollectionId,
    /// Whether it was made for the import.
    pub created: bool,
    /// Documents added (not counting `keptBoth`).
    pub added: u32,
    /// Documents replaced.
    pub replaced: u32,
    /// Documents the collection had already with the same content.
    pub same: u32,
    /// Conflicts and same-name documents whose collection's own document was kept
    /// (`keepExisting`).
    pub kept: u32,
    /// Documents added beside the collection's own (`keepBoth`).
    pub kept_both: u32,
    /// Media files taken into the media library (or found there with the same bytes).
    pub media: u32,
    /// Re-imports: documents changed in the other program and replaced here (counted apart
    /// from `replaced`).
    #[serde(default)]
    pub updated: u32,
    /// Re-imports: documents edited here and unchanged in the other program, kept as they are
    /// (counted apart from `kept`).
    #[serde(default)]
    pub kept_here: u32,
    /// Re-imports: documents deleted here since the last import and left deleted.
    #[serde(default)]
    pub not_restored: u32,
    /// Documents left out, and why.
    pub skipped: Vec<PackageSkipped>,
    /// Documents added or replaced with some of their actions changed: a new or changed
    /// action that fails the server's checks is tidied rather than leaving the document out (a
    /// delay out of 0–3600 s clamped; a TCP or UDP address that can't be read as `host:port`
    /// cleared, the action kept; an action to the server's own machine, an HTTP one whose
    /// address can't be read one way, or a capture action of an operation this version
    /// doesn't know left out), and what was changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tidied: Vec<PackageSkipped>,
    /// A library of the same name the presentations went into instead of the package's
    /// (a `sameName` library kept).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged_libraries: Vec<String>,
}

/// Who may make a whole collection's package (Export ▸ Back Up Codex…, Codex Export File…) and
/// who may import packages (`GET`, `PUT /api/v1/codex/package-settings`; reading: any paired
/// client; changing: the site's admin). Each is the least site role: `operator` (operators and
/// admins; the default) or `admin`. A site viewer may do neither; a playlist's package stays
/// any paired client's. The encrypted Codex export (`.vcodex`) is the admin's whatever these
/// say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PackageSettings {
    /// Least role that may make a collection's package (back up a collection).
    pub backup: crate::SiteRole,
    /// Least role that may import a package (upload, preview, drop and apply it).
    pub import: crate::SiteRole,
}

impl Default for PackageSettings {
    fn default() -> Self {
        PackageSettings {
            backup: crate::SiteRole::Operator,
            import: crate::SiteRole::Operator,
        }
    }
}

/// `PUT /api/v1/codex/package-settings` (admins): omitted fields are kept; `viewer` is refused
/// (`400` with `field`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePackageSettings {
    /// Least role that may back up a collection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub backup: Option<crate::SiteRole>,
    /// Least role that may import a package.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub import: Option<crate::SiteRole>,
}

/// `POST /api/v1/codex/media/have` (the package-import role): which of these media files the
/// Codex's media library has (by SHA-256), so a package sent here can leave them out
/// ([`CreatePackage::omit_media`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaHave {
    /// SHA-256s (lowercase hex; at most 100 000).
    pub sha256s: Vec<String>,
}

/// `GET /api/v1/codex/import-sources?collection=` (any paired client): the other programs'
/// libraries imported into a collection (Import ▸ ProPresenter Library… unticks the
/// configuration after the first import into it).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportSources {
    /// The collection.
    pub collection: CollectionId,
    /// Each library imported into it.
    pub sources: Vec<ImportSourceSummary>,
}

/// One library of an [`ImportSources`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ImportSourceSummary {
    /// The program.
    pub program: ImportProgram,
    /// The library's identity ([`PackageOrigin::library`]).
    pub library: String,
    /// Its name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Documents recorded from it.
    pub documents: u32,
    /// The last import (RFC 3339 UTC).
    pub last_import: String,
}

/// The answer to [`MediaHave`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MediaHad {
    /// The ones the library has.
    pub have: Vec<String>,
}

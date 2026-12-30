//! Vesper packages: a whole collection with its media (a **Codex export file**,
//! `.vespercollection`) or one playlist with what it uses (a **playlist package**,
//! `.vesperplaylist`), in one file to move to another Codex (another box, another church).
//! Wire types in `protocol::package`; the format in the protocol README ("Vesper packages").
//!
//! **Format** (version 1): a zip (entries stored, not compressed: media are compressed
//! already) of
//!
//! ```text
//! vesper-package.json                 PackageManifest: format "vesper-package", version, kind,
//!                                     source collection, every document and media file with
//!                                     its entry, SHA-256 and size; assets without their file
//! documents/<kind>/<id>.json          each document as the Codex stores it
//! media/<sha256>/<name>               each media file once (assets with the same bytes share it)
//! ```
//!
//! **What goes in.** A collection: its libraries, presentations, playlists, themes, media
//! assets, bins, global groups, timers, messages, props, stage layouts, clear groups and macros
//! (not media roots: they are per box; their files are in the package as the assets' files).
//! A playlist: the playlist (at the top level) and every document its items reach, followed
//! through the IDs they hold (presentations, their libraries and themes, global groups, media
//! assets, timers, messages, props, stage layouts, clear groups, macros). Media: each asset's file on the Codex box,
//! whatever its location (library, old store, a media root, a theme folder).
//!
//! **Who.** A collection's package and an import need the least site role in
//! [`PackageSettings`] (`<data>/codex/package-settings.json`, operators by default; changed by
//! the site's admin); a playlist's package any paired client.
//!
//! **Import**: the file is uploaded (`<data>/codex-packages/in/<id>.zip`, kept an
//! hour), checked (format, version, every entry's SHA-256, no document of a newer schema) and
//! previewed against a collection; then applied into a new collection or an existing one.
//! Every document is classified and resolved by the collision model ([`crate::collision`]:
//! `new`, `identical`, `conflict`, `sameName`, with the user's per-item and bulk choices).
//! Media files go into the media library (deduplicated by SHA-256 there) and the assets point
//! at them. Made packages wait in `<data>/codex-packages/out/` for their download, an hour.
//!
//! **From another program** (Import ▸ ProPresenter Library…): Oriel converts the library on
//! the operator's computer and makes the package there ([`vesper_package`], the format); its
//! manifest names the program and the library (`origin`). Its import records, per document,
//! where it came from and its content at import, so the next import of that library tells
//! what changed there from what was edited here ([`crate::collision`], "Re-imports"); a
//! document kept beside one of the same name gets " (ProPresenter)" after its name.
//!
//! **Omitted media** (Send to): a package made for a Codex that has some of its media files
//! already ([`media_have`]) leaves them out (`CreatePackage::omit_media`; listed `omitted` in
//! the manifest). Importing it takes those files from the media library by SHA-256; its
//! preview (and apply) fails when the library lacks one.

use crate::Shared;
use crate::data::CollectionContent;
use crate::host::Show;
use model::{AssetLocation, ChangeBy, CollectionId, DocumentKind, PlaylistId};
use protocol::{
    ApiError, ApplyPackage, CreatePackage, ErrorCode, MediaHad, MediaHave, PACKAGE_FORMAT,
    PACKAGE_VERSION, PackageExisting, PackageImported, PackageInfo, PackageKind, PackageManifest,
    PackageMedia, PackagePreview, PackagePreviewItem, PackageSettings, PackageSource, SiteRole,
    UpdatePackageSettings,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use vesper_core::change::ConfigError;

pub use vesper_package::{
    AllMedia, COLLECTION_EXTENSION, KINDS, MANIFEST, Omit, PLAYLIST_EXTENSION, entry_name, hex,
    safe_file_name,
};
/// How long a made package or an uploaded one waits.
pub const EXPIRY: Duration = Duration::from_secs(3600);
/// Largest manifest or document entry read.
const MAX_JSON: u64 = 64 << 20;
/// Most documents a package may list.
const MAX_DOCUMENTS: usize = 200_000;
/// Most bytes of documents a package may hold in all (they are read and parsed in memory).
const MAX_DOCUMENT_BYTES: u64 = 512 << 20;

fn api(code: ErrorCode, msg: impl Into<String>) -> ApiError {
    ApiError::new(code, msg)
}

fn io(e: impl std::fmt::Display) -> ApiError {
    api(ErrorCode::Internal, format!("package: {e}"))
}

fn join_err(e: tokio::task::JoinError) -> ApiError {
    api(ErrorCode::Internal, e.to_string())
}

/// `<data>/codex-packages/`.
pub fn dir(data: &Path) -> PathBuf {
    data.join("codex-packages")
}

/// `<data>/codex/package-settings.json`: who may back up a collection and import packages.
pub fn settings_path(codex_dir: &Path) -> PathBuf {
    codex_dir.join("package-settings.json")
}

/// The settings stored (defaults when missing or unreadable).
pub fn load_settings(path: &Path) -> PackageSettings {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes the settings.
pub fn save_settings(path: &Path, s: &PackageSettings) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
    vesper_core::fs::write_atomic(path, &bytes)
}

/// `current` with `u` applied, checked (`400` with `field`: a role is `operator` or `admin`).
pub fn updated_settings(
    current: &PackageSettings,
    u: &UpdatePackageSettings,
) -> Result<PackageSettings, ApiError> {
    let s = PackageSettings {
        backup: u.backup.unwrap_or(current.backup),
        import: u.import.unwrap_or(current.import),
    };
    for (field, role) in [("backup", s.backup), ("import", s.import)] {
        if role == SiteRole::Viewer {
            return Err(ApiError::invalid(
                field,
                format!("{field} is operator or admin"),
            ));
        }
    }
    Ok(s)
}

fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

/// Packages are the Codex box's.
fn host(sh: &Shared) -> Result<(), ApiError> {
    if sh.codex_is_host() {
        Ok(())
    } else {
        Err(api(
            ErrorCode::Conflict,
            "packages are made and imported on the box that holds the site's Codex",
        ))
    }
}

/// Removes made and uploaded packages older than [`EXPIRY`].
fn drop_expired(root: &Path) {
    let now = SystemTime::now();
    for sub in ["in", "out", "staging"] {
        for e in std::fs::read_dir(root.join(sub))
            .into_iter()
            .flatten()
            .flatten()
        {
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > EXPIRY);
            if old {
                let p = e.path();
                let _ = if p.is_dir() {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
            }
        }
    }
}

fn id_of(v: &Value) -> Option<uuid::Uuid> {
    v.get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
}

/// Every UUID-shaped string in `v`.
pub(crate) fn uuids(v: &Value, out: &mut HashSet<uuid::Uuid>) {
    match v {
        Value::String(s) if s.len() == 36 => {
            if let Ok(u) = s.parse() {
                out.insert(u);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| uuids(x, out)),
        Value::Object(o) => o.values().for_each(|x| uuids(x, out)),
        _ => {}
    }
}

fn to_value<T: serde::Serialize>(d: &T) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// Every document of the collection a package holds, by kind in [`KINDS`] order (playlists
/// parents first).
fn all_documents(c: &CollectionContent) -> BTreeMap<usize, Vec<Value>> {
    let mut out: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    let pos = |k: DocumentKind| KINDS.iter().position(|x| *x == k).unwrap_or(0);
    let mut put = |k: DocumentKind, v: Value| out.entry(pos(k)).or_default().push(v);
    for d in c.assets.values() {
        put(DocumentKind::MediaAsset, to_value(d));
    }
    for d in c.global_groups.iter() {
        put(DocumentKind::GlobalGroup, to_value(d));
    }
    for d in c.themes.values() {
        put(DocumentKind::Theme, to_value(d));
    }
    for d in c.libraries.values() {
        put(DocumentKind::Library, to_value(d));
    }
    for d in c.media_bins.iter() {
        put(DocumentKind::MediaBin, to_value(d));
    }
    for d in c.presentations.iter() {
        put(DocumentKind::Presentation, to_value(&**d));
    }
    // Playlists: parents first (by depth).
    let depth = |mut p: Option<PlaylistId>| {
        let mut n = 0;
        while let Some(id) = p {
            n += 1;
            if n > 64 {
                break;
            }
            p = c.playlists.get(&id).and_then(|x| x.parent);
        }
        n
    };
    let mut nodes: Vec<_> = c.playlists.values().collect();
    nodes.sort_by_key(|n| (depth(n.parent), n.sort_key.clone()));
    for d in nodes {
        put(DocumentKind::PlaylistNode, to_value(d));
    }
    for d in c.timers.iter() {
        put(DocumentKind::Timer, to_value(d));
    }
    for d in c.messages.iter() {
        put(DocumentKind::Message, to_value(d));
    }
    for d in c.props.iter() {
        put(DocumentKind::Prop, to_value(d));
    }
    for d in c.stage_layouts.iter() {
        put(DocumentKind::StageLayout, to_value(d));
    }
    for d in c.clear_groups.iter() {
        put(DocumentKind::ClearGroup, to_value(d));
    }
    for d in c.macros.iter() {
        put(DocumentKind::Macro, to_value(d));
    }
    for d in c.transept_titles.iter() {
        put(DocumentKind::TranseptTitle, to_value(d));
    }
    for d in c.transept_scenes.iter() {
        put(DocumentKind::TranseptScene, to_value(d));
    }
    out
}

/// What a package holds: the whole collection, a playlist, or picked presentations,
/// playlists and Transept scenes and titles ([`CreatePackage::items`]), each with what it
/// reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The whole collection.
    All,
    /// A playlist (not a folder).
    Playlist(PlaylistId),
    /// Presentations and playlists picked one by one.
    Items(Vec<(DocumentKind, uuid::Uuid)>),
}

/// The documents of a package: the whole collection, or the picked documents and what they
/// reach.
pub fn select(c: &CollectionContent, pick: &Pick) -> Result<Vec<(DocumentKind, Value)>, ApiError> {
    let all = all_documents(c);
    let playlist_root = |pl: PlaylistId, field: &str| -> Result<Value, ApiError> {
        let node = c
            .playlists
            .get(&pl)
            .ok_or_else(|| api(ErrorCode::NotFound, format!("playlist {} not found", pl.0)))?;
        if !matches!(node.kind, model::PlaylistNodeKind::Playlist { .. }) {
            return Err(ApiError::invalid(
                field,
                "that is a playlist folder: package a playlist",
            ));
        }
        let mut root = node.clone();
        root.parent = None;
        // (Its date goes along; which servers keep it is for the ones it comes to.)
        root.keep = model::KeepDownloaded::Off;
        Ok(to_value(&root))
    };
    let (roots, picked): (Vec<Value>, Vec<Value>) =
        match pick {
            Pick::All => {
                return Ok(all
                    .into_iter()
                    .flat_map(|(k, vs)| vs.into_iter().map(move |v| (KINDS[k], v)))
                    .collect());
            }
            Pick::Playlist(pl) => (vec![playlist_root(*pl, "playlist")?], Vec::new()),
            Pick::Items(items) => {
                if items.is_empty() {
                    return Err(ApiError::invalid("items", "pick at least one item"));
                }
                let mut roots = Vec::new();
                let mut picked = Vec::new();
                for (kind, id) in items {
                    match kind {
                        DocumentKind::PlaylistNode => {
                            let v = playlist_root(PlaylistId(*id), "items")?;
                            if !roots.contains(&v) {
                                roots.push(v);
                            }
                        }
                        DocumentKind::Presentation => {
                            let p = c.presentations.iter().find(|p| p.id.0 == *id).ok_or_else(
                                || api(ErrorCode::NotFound, format!("presentation {id} not found")),
                            )?;
                            let v = to_value(&**p);
                            if !picked.contains(&v) {
                                picked.push(v);
                            }
                        }
                        // Transept's scenes and titles (a scene reaches the titles and scenes
                        // its layers show).
                        DocumentKind::TranseptScene | DocumentKind::TranseptTitle => {
                            let v = if *kind == DocumentKind::TranseptScene {
                                c.transept_scenes
                                    .iter()
                                    .find(|d| model::Document::id(*d) == *id)
                                    .map(to_value)
                            } else {
                                c.transept_titles
                                    .iter()
                                    .find(|d| model::Document::id(*d) == *id)
                                    .map(to_value)
                            }
                            .ok_or_else(|| {
                                api(
                                    ErrorCode::NotFound,
                                    format!("Transept document {id} not found"),
                                )
                            })?;
                            if !picked.contains(&v) {
                                picked.push(v);
                            }
                        }
                        _ => {
                            return Err(ApiError::invalid(
                                "items",
                                "pick presentations, playlists and Transept scenes and titles",
                            ));
                        }
                    }
                }
                (roots, picked)
            }
        };
    // Everything the roots reach, followed through the IDs the documents hold (never another
    // playlist node).
    let by_id: HashMap<uuid::Uuid, (usize, &Value)> = all
        .iter()
        .filter(|(k, _)| KINDS[**k] != DocumentKind::PlaylistNode)
        .flat_map(|(k, vs)| vs.iter().filter_map(move |v| Some((id_of(v)?, (*k, v)))))
        .collect();
    let mut taken: HashSet<uuid::Uuid> = picked.iter().filter_map(id_of).collect();
    let mut queue: Vec<Value> = roots.iter().chain(picked.iter()).cloned().collect();
    while let Some(v) = queue.pop() {
        let mut found = HashSet::new();
        uuids(&v, &mut found);
        for u in found {
            if let Some((_, d)) = by_id.get(&u)
                && taken.insert(u)
            {
                queue.push((*d).clone());
            }
        }
    }
    let mut out = Vec::new();
    let mut roots_out = false;
    for (k, vs) in all {
        if KINDS[k] == DocumentKind::PlaylistNode {
            out.extend(
                roots
                    .iter()
                    .map(|r| (DocumentKind::PlaylistNode, r.clone())),
            );
            roots_out = true;
            continue;
        }
        for v in vs {
            if id_of(&v).is_some_and(|id| taken.contains(&id)) {
                out.push((KINDS[k], v));
            }
        }
    }
    if !roots_out {
        out.extend(roots.into_iter().map(|r| (DocumentKind::PlaylistNode, r)));
    }
    Ok(out)
}

/// `GET /codex/collections/{id}/items`: the presentations (with their library's name),
/// playlists (with their folder path) and Transept scenes and titles Open from can pick.
pub fn items(sh: &Shared, collection: CollectionId) -> Result<protocol::CollectionItems, ApiError> {
    host(sh)?;
    let c = sh.collection_content(collection).ok_or_else(|| {
        api(
            ErrorCode::NotFound,
            format!("collection {collection} is not in the Codex"),
        )
    })?;
    let mut library_of: HashMap<uuid::Uuid, String> = HashMap::new();
    for l in c.libraries.values() {
        let v = to_value(l);
        let mut ids = HashSet::new();
        uuids(&v, &mut ids);
        for id in ids {
            library_of.entry(id).or_insert_with(|| l.name.clone());
        }
    }
    let mut presentations: Vec<protocol::CollectionItem> = c
        .presentations
        .iter()
        .map(|p| protocol::CollectionItem {
            id: p.id.0.to_string(),
            name: p.name.clone(),
            place: library_of.get(&p.id.0).cloned().unwrap_or_default(),
        })
        .collect();
    presentations.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    let path_of = |mut p: Option<PlaylistId>| {
        let mut names = Vec::new();
        while let Some(id) = p {
            let Some(n) = c.playlists.get(&id) else { break };
            names.push(n.name.clone());
            if names.len() > 64 {
                break;
            }
            p = n.parent;
        }
        names.reverse();
        names.join(" / ")
    };
    let mut playlists: Vec<protocol::CollectionItem> = c
        .playlists
        .values()
        .filter(|n| matches!(n.kind, model::PlaylistNodeKind::Playlist { .. }))
        .map(|n| protocol::CollectionItem {
            id: n.id.0.to_string(),
            name: n.name.clone(),
            place: path_of(n.parent),
        })
        .collect();
    playlists.sort_by(|a, b| {
        (a.place.to_lowercase(), a.name.to_lowercase(), &a.id).cmp(&(
            b.place.to_lowercase(),
            b.name.to_lowercase(),
            &b.id,
        ))
    });
    let item = |id: &str, name: &str| protocol::CollectionItem {
        id: id.to_string(),
        name: name.to_string(),
        place: String::new(),
    };
    Ok(protocol::CollectionItems {
        collection,
        presentations,
        playlists,
        transept_scenes: c
            .transept_scenes
            .iter()
            .map(|d| item(&d.id, &d.name))
            .collect(),
        transept_titles: c
            .transept_titles
            .iter()
            .map(|d| item(&d.id, &d.name))
            .collect(),
    })
}

/// Each media asset's file on the Codex box (whatever its location: library, old store, a
/// media root, a theme folder).
struct CodexMedia<'a>(&'a CollectionContent);

impl vesper_package::MediaSource for CodexMedia<'_> {
    fn file(&self, aid: uuid::Uuid, _: &Value) -> Result<vesper_package::MediaFile, String> {
        let c = self.0;
        let asset = c.assets.get(&model::MediaAssetId(aid));
        let p = c.asset_path(model::MediaAssetId(aid)).and_then(|p| {
            if p.is_file() {
                Ok(p)
            } else {
                Err("its file isn't on the Codex box".to_string())
            }
        })?;
        // The stored SHA-256 is the file's only when the file is the one at the asset's
        // location (not its prepared copy's original, played when the copy isn't here).
        let known = match asset {
            Some(a) if c.location_path(a, &a.location).ok().as_ref() == Some(&p) => {
                match &a.location {
                    AssetLocation::Library { sha256, .. }
                    | AssetLocation::Managed { sha256, .. }
                        if crate::blobs::is_sha256(sha256) =>
                    {
                        Some(sha256.clone())
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(vesper_package::MediaFile {
            path: p,
            sha256: known,
        })
    }
}

/// Writes a package of `docs` (from `c`) to `out`, leaving out the media files `omit` names
/// (listed `omitted`). Blocking.
pub fn write(
    c: &CollectionContent,
    docs: &[(DocumentKind, Value)],
    manifest: PackageManifest,
    omit: &dyn Omit,
    out: &Path,
) -> anyhow::Result<PackageManifest> {
    vesper_package::write(docs, manifest, &CodexMedia(c), omit, out, &mut |_| true)
}

/// An opened, checked package.
pub struct Opened {
    /// Its manifest.
    pub manifest: PackageManifest,
    /// Its documents, in the manifest's order.
    pub documents: Vec<(DocumentKind, Value)>,
}

fn bad(msg: impl Into<String>) -> ApiError {
    api(ErrorCode::BadRequest, msg)
}

/// A media file's name as a package may give it: one plain file name, as [`write`] makes it
/// (no folder, root, drive, `..` or character a platform refuses).
fn media_name_ok(name: &str) -> bool {
    !name.is_empty() && name == safe_file_name(name)
}

/// The manifest's own checks, before any entry is read: every entry where [`write`] puts it
/// (documents by kind and UUID, media by SHA-256 and a plain file name: nothing an import
/// writes can name a path outside its staging folder), no entry listed twice, and the
/// documents within [`MAX_DOCUMENTS`] and [`MAX_DOCUMENT_BYTES`].
fn check_manifest(m: &PackageManifest) -> Result<(), ApiError> {
    let unexpected = |p: &str| bad(format!("the package lists an unexpected entry {p}"));
    if m.documents.len() > MAX_DOCUMENTS {
        return Err(bad(format!(
            "the package lists {} documents (at most {MAX_DOCUMENTS})",
            m.documents.len()
        )));
    }
    let mut total = 0u64;
    let mut seen = HashSet::new();
    for d in &m.documents {
        if !KINDS.contains(&d.kind) || !valid_id(&d.id) || d.path != entry_name(d.kind, &d.id) {
            return Err(unexpected(&d.path));
        }
        if d.size > MAX_JSON {
            return Err(bad(format!("{} is too large", d.path)));
        }
        if !seen.insert(d.path.as_str()) {
            return Err(bad(format!("the package lists {} twice", d.path)));
        }
        total += d.size;
    }
    if total > MAX_DOCUMENT_BYTES {
        return Err(bad(format!(
            "the package's documents are too large ({} MiB, at most {} MiB)",
            total >> 20,
            MAX_DOCUMENT_BYTES >> 20
        )));
    }
    let mut seen = HashSet::new();
    for x in &m.media {
        if !crate::blobs::is_sha256(&x.sha256)
            || !media_name_ok(&x.name)
            || x.path != format!("media/{}/{}", x.sha256, x.name)
        {
            return Err(unexpected(&x.path));
        }
        if !seen.insert(x.sha256.as_str()) {
            return Err(bad(format!("the package lists {} twice", x.path)));
        }
    }
    Ok(())
}

/// Opens the package at `path` and checks it: the format and version, every listed entry's
/// SHA-256 (media too, when `media`), no document of a newer schema. Blocking.
pub fn open(path: &Path, media: bool) -> Result<Opened, ApiError> {
    let f = std::fs::File::open(path).map_err(io)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f))
        .map_err(|e| bad(format!("the file isn't a Vesper package (not a zip: {e})")))?;
    let manifest: PackageManifest = {
        let entry = zip
            .by_name(MANIFEST)
            .map_err(|_| bad("the file isn't a Vesper package (it has no vesper-package.json)"))?;
        let mut b = Vec::new();
        entry.take(MAX_JSON).read_to_end(&mut b).map_err(io)?;
        let v: Value = serde_json::from_slice(&b)
            .map_err(|e| bad(format!("the package's manifest can't be read: {e}")))?;
        if v.get("format").and_then(Value::as_str) != Some(PACKAGE_FORMAT) {
            return Err(bad("the file isn't a Vesper package"));
        }
        let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version > PACKAGE_VERSION as u64 {
            return Err(api(
                ErrorCode::Conflict,
                format!(
                    "the package was made by a newer Vesper (format version {version}): update this server first"
                ),
            ));
        }
        serde_json::from_value(v)
            .map_err(|e| bad(format!("the package's manifest can't be read: {e}")))?
    };
    check_manifest(&manifest)?;
    let mut documents = Vec::new();
    for d in &manifest.documents {
        let entry = zip
            .by_name(&d.path)
            .map_err(|_| bad(format!("the package lacks {}", d.path)))?;
        if entry.size() != d.size {
            return Err(bad(format!(
                "{} is damaged (its size doesn't match the manifest)",
                d.path
            )));
        }
        let mut b = Vec::new();
        entry
            .take(MAX_JSON)
            .read_to_end(&mut b)
            .map_err(|e| bad(format!("{} is damaged ({e})", d.path)))?;
        if hex(&Sha256::digest(&b)) != d.sha256 {
            return Err(bad(format!(
                "{} is damaged (its SHA-256 doesn't match the manifest)",
                d.path
            )));
        }
        let v: Value = serde_json::from_slice(&b)
            .map_err(|e| bad(format!("{} can't be read: {e}", d.path)))?;
        if id_of(&v).map(|u| u.to_string()).as_deref() != Some(d.id.as_str()) {
            return Err(bad(format!("{} holds another document", d.path)));
        }
        model::ensure_writable(&v).map_err(|e| {
            api(
                ErrorCode::Conflict,
                format!(
                    "“{}” was written by a newer version of Vesper and can't be imported here: {e}",
                    d.name
                ),
            )
        })?;
        documents.push((d.kind, v));
    }
    if media {
        for m in manifest.media.iter().filter(|m| !m.omitted) {
            let mut entry = zip
                .by_name(&m.path)
                .map_err(|_| bad(format!("the package lacks {}", m.path)))?;
            if entry.size() != m.size {
                return Err(bad(format!(
                    "the media file “{}” is damaged (its size doesn't match the manifest)",
                    m.name
                )));
            }
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = entry
                    .read(&mut buf)
                    .map_err(|e| bad(format!("the media file “{}” is damaged ({e})", m.name)))?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            if hex(&h.finalize()) != m.sha256 {
                return Err(bad(format!(
                    "the media file “{}” is damaged (its SHA-256 doesn't match the manifest)",
                    m.name
                )));
            }
        }
    }
    Ok(Opened {
        manifest,
        documents,
    })
}

/// Copies one media entry to `to`, checking its SHA-256. Blocking.
fn extract(zip_path: &Path, m: &PackageMedia, to: &Path) -> Result<(), ApiError> {
    let f = std::fs::File::open(zip_path).map_err(io)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(io)?;
    let mut entry = zip
        .by_name(&m.path)
        .map_err(|_| bad(format!("the package lacks {}", m.path)))?;
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(io)?;
    }
    let mut out = std::fs::File::create(to).map_err(io)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = entry
            .read(&mut buf)
            .map_err(|e| bad(format!("the media file “{}” is damaged ({e})", m.name)))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(io)?;
    }
    out.sync_all().map_err(io)?;
    if hex(&h.finalize()) != m.sha256 {
        return Err(bad(format!(
            "the media file “{}” is damaged (its SHA-256 doesn't match the manifest)",
            m.name
        )));
    }
    Ok(())
}

/// `POST /codex/packages`: makes a package; it waits for its download an hour.
pub async fn create(sh: &Arc<Shared>, req: CreatePackage) -> Result<PackageInfo, ApiError> {
    host(sh)?;
    let collection = req.collection.unwrap_or(sh.codex().active);
    let content = sh.collection_content(collection).ok_or_else(|| {
        api(
            ErrorCode::NotFound,
            format!("collection {collection} is not in the Codex"),
        )
    })?;
    let col = sh
        .codex()
        .collection(collection)
        .map(|c| c.collection.clone())
        .unwrap_or_default();
    let playlist = match &req.playlist {
        Some(p) => Some(PlaylistId(p.parse().map_err(|_| {
            ApiError::invalid("playlist", format!("{p:?} is not a playlist ID"))
        })?)),
        None => None,
    };
    let playlist_name = playlist
        .and_then(|p| content.playlists.get(&p))
        .map(|p| p.name.clone());
    if playlist.is_some() && !req.items.is_empty() {
        return Err(ApiError::invalid(
            "items",
            "a package holds a playlist or picked items, not both",
        ));
    }
    let mut picked = Vec::new();
    for it in &req.items {
        let id = it
            .id
            .parse::<uuid::Uuid>()
            .map_err(|_| ApiError::invalid("items", format!("{:?} is not an ID", it.id)))?;
        picked.push((it.kind, id));
    }
    let pick = match playlist {
        Some(p) => Pick::Playlist(p),
        None if !picked.is_empty() => Pick::Items(picked),
        None => Pick::All,
    };
    let manifest = PackageManifest {
        format: PACKAGE_FORMAT.into(),
        version: PACKAGE_VERSION,
        kind: match pick {
            Pick::Playlist(_) => PackageKind::Playlist,
            Pick::Items(_) => PackageKind::Selection,
            Pick::All => PackageKind::Collection,
        },
        created_at: crate::auth::rfc3339(SystemTime::now(), true),
        source: PackageSource {
            id: collection,
            name: col.name.clone(),
            description: col.description.clone(),
            server: String::new(),
            server_version: sh.version().to_string(),
        },
        playlist: playlist.map(|p| p.0.to_string()),
        playlist_name: playlist_name.clone(),
        documents: Vec::new(),
        media: Vec::new(),
        missing: Vec::new(),
        origin: None,
    };
    let root = dir(&sh.data().root);
    let id = uuid::Uuid::new_v4().to_string();
    let out = root.join("out").join(format!("{id}.zip"));
    let base = safe_file_name(playlist_name.as_deref().unwrap_or(&col.name));
    let file_name = format!(
        "{base} {}.{}",
        chrono::Local::now().format("%Y-%m-%d"),
        if playlist.is_some() {
            PLAYLIST_EXTENSION
        } else {
            COLLECTION_EXTENSION
        }
    );
    let fname = file_name.clone();
    let mut omit = HashSet::new();
    for h in req.omit_media {
        if !crate::blobs::is_sha256(&h) {
            return Err(ApiError::invalid(
                "omitMedia",
                format!("{h:?} is not a SHA-256 (64 lowercase hex digits)"),
            ));
        }
        omit.insert(h);
    }
    let list_only = req.list_only;
    tokio::task::spawn_blocking(move || -> Result<PackageInfo, ApiError> {
        drop_expired(&root);
        let docs = select(&content, &pick)?;
        crate::cloud_library::files_here(&content, &docs, &omit)?;
        if list_only {
            // Every media file left out, the file not kept: the manifest is the answer.
            let out = root.join("out").join(format!("{id}.list"));
            let r = write(&content, &docs, manifest, &AllMedia, &out);
            let _ = std::fs::remove_file(&out);
            let mut manifest = r.map_err(|e| io(format!("listing the package failed: {e:#}")))?;
            manifest.media.iter_mut().for_each(|m| m.omitted = false);
            return Ok(PackageInfo {
                id: String::new(),
                file_name: fname,
                size: 0,
                manifest,
            });
        }
        let manifest = write(&content, &docs, manifest, &omit, &out)
            .map_err(|e| io(format!("writing the package failed: {e:#}")))?;
        let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        let info = PackageInfo {
            id,
            file_name: fname,
            size,
            manifest,
        };
        vesper_core::fs::write_atomic(
            &out.with_extension("json"),
            &serde_json::to_vec(&info).map_err(io)?,
        )
        .map_err(io)?;
        Ok(info)
    })
    .await
    .map_err(join_err)?
    .inspect(|i| {
        tracing::info!(
            package = %i.id,
            documents = i.manifest.documents.len(),
            media = i.manifest.media.len(),
            bytes = i.size,
            "Codex: package made ({file_name})"
        )
    })
}

/// `GET /codex/packages/{id}/file`: the made package's file and its name.
pub fn file(sh: &Shared, id: &str) -> Result<(PathBuf, String), ApiError> {
    host(sh)?;
    let gone = || {
        api(
            ErrorCode::NotFound,
            format!("no package {id} (packages are kept an hour)"),
        )
    };
    if !valid_id(id) {
        return Err(gone());
    }
    let out = dir(&sh.data().root).join("out");
    let info: PackageInfo = std::fs::read(out.join(format!("{id}.json")))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(gone)?;
    let path = out.join(format!("{id}.zip"));
    if !path.is_file() {
        return Err(gone());
    }
    Ok((path, info.file_name))
}

fn upload_path(sh: &Shared, id: &str) -> Result<PathBuf, ApiError> {
    let p = dir(&sh.data().root).join("in").join(format!("{id}.zip"));
    if valid_id(id) && p.is_file() {
        Ok(p)
    } else {
        Err(api(
            ErrorCode::NotFound,
            format!("no uploaded package {id} (uploads are kept an hour, and until applied)"),
        ))
    }
}

/// An upload's file until it was checked: removed when the request ends otherwise (an error,
/// or the client gone and the request dropped).
struct PartialUpload(Option<PathBuf>);

impl Drop for PartialUpload {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// How often an upload checks the free space while it is written.
const SPACE_CHECK_BYTES: u64 = 256 << 20;

/// `POST /codex/package-imports`: stores the uploaded file (streamed to disk), checks it and
/// previews it. The file (`length`, its `Content-Length` when given) must leave the free space
/// the Codex keeps ([`crate::uploads::check_space`]), checked before and while it is written.
pub async fn upload(
    sh: &Arc<Shared>,
    body: axum::body::Body,
    length: Option<u64>,
) -> Result<PackagePreview, ApiError> {
    use futures_util::StreamExt as _;
    use tokio::io::AsyncWriteExt as _;
    host(sh)?;
    let root = dir(&sh.data().root);
    let r2 = root.clone();
    let _ = tokio::task::spawn_blocking(move || drop_expired(&r2)).await;
    let id = uuid::Uuid::new_v4().to_string();
    let path = root.join("in").join(format!("{id}.zip"));
    tokio::fs::create_dir_all(path.parent().expect("a folder"))
        .await
        .map_err(io)?;
    let opts = sh.uploads().options.clone();
    let folder = path.parent().expect("a folder").to_path_buf();
    crate::uploads::check_space(&opts, &folder, length.unwrap_or(0))?;
    let mut f = tokio::fs::File::create(&path).await.map_err(io)?;
    let mut guard = PartialUpload(Some(path.clone()));
    let mut bytes = 0u64;
    let mut checked = 0u64;
    let mut stream = body.into_data_stream();
    let r: Result<(), ApiError> = async {
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| bad(format!("the upload was cut short: {e}")))?;
            bytes += chunk.len() as u64;
            if length.is_some_and(|l| bytes > l) {
                return Err(bad("the upload is longer than its Content-Length"));
            }
            if bytes - checked >= SPACE_CHECK_BYTES {
                checked = bytes;
                crate::uploads::check_space(&opts, &folder, 0)?;
            }
            f.write_all(&chunk).await.map_err(io)?;
        }
        if bytes == 0 {
            return Err(ApiError::invalid("file", "the request has no file"));
        }
        f.flush().await.map_err(io)?;
        f.sync_all().await.map_err(io)?;
        Ok(())
    }
    .await;
    drop(f);
    let r = match r {
        Ok(()) => preview(sh, &id, None).await,
        Err(e) => Err(e),
    };
    if r.is_ok() {
        guard.0 = None;
    }
    r
}

/// The Codex's upkeep: made and uploaded packages older than [`EXPIRY`] go, also when no
/// package is made or uploaded again. Blocking.
pub fn sweep(data_root: &Path) {
    drop_expired(&dir(data_root));
}

/// Each media asset's file's SHA-256 in a package, by asset ID.
fn asset_shas(m: &PackageManifest) -> HashMap<uuid::Uuid, String> {
    m.media
        .iter()
        .flat_map(|f| {
            f.assets
                .iter()
                .filter_map(|a| a.parse().ok())
                .map(|a| (a, f.sha256.clone()))
        })
        .collect()
}

/// The media files a package left out are in this Codex's media library (`409` naming the
/// first one that isn't: the package was made for another Codex, or the file went since).
fn omitted_present(sh: &Shared, media: &[PackageMedia]) -> Result<(), ApiError> {
    let lib = sh.library();
    match media
        .iter()
        .find(|m| m.omitted && lib.by_sha(&m.sha256).is_none())
    {
        Some(m) => Err(api(
            ErrorCode::Conflict,
            format!(
                "the package leaves out the media file “{}” (SHA-256 {}), and this Codex's media library doesn't have it: send it again",
                m.name, m.sha256
            ),
        )),
        None => Ok(()),
    }
}

/// Most SHA-256s one [`media_have`] asks about.
pub const MAX_HAVE: usize = 100_000;

/// `POST /codex/media/have`: which of these files the media library has (by SHA-256).
pub fn media_have(sh: &Shared, req: &MediaHave) -> Result<MediaHad, ApiError> {
    host(sh)?;
    if req.sha256s.len() > MAX_HAVE {
        return Err(ApiError::invalid(
            "sha256s",
            format!("at most {MAX_HAVE} SHA-256s"),
        ));
    }
    if let Some(h) = req.sha256s.iter().find(|h| !crate::blobs::is_sha256(h)) {
        return Err(ApiError::invalid(
            "sha256s",
            format!("{h:?} is not a SHA-256 (64 lowercase hex digits)"),
        ));
    }
    let lib = sh.library();
    let mut seen = HashSet::new();
    let have = req
        .sha256s
        .iter()
        .filter(|h| seen.insert(h.as_str()) && lib.by_sha(h).is_some())
        .cloned()
        .collect();
    Ok(MediaHad { have })
}

/// `GET /codex/import-sources?collection=`: the other programs' libraries imported into the
/// collection (default: this box's active collection).
pub fn import_sources(
    sh: &Shared,
    collection: Option<CollectionId>,
) -> Result<protocol::ImportSources, ApiError> {
    host(sh)?;
    let collection = collection.unwrap_or(sh.codex().active);
    if sh.codex().collection(collection).is_none() {
        return Err(api(
            ErrorCode::NotFound,
            format!("collection {collection} is not in the Codex"),
        ));
    }
    let b = crate::collision::Baselines::load(&sh.codex().layout.collection(collection));
    Ok(protocol::ImportSources {
        collection,
        sources: b.sources(),
    })
}

/// `GET /codex/package-imports/{id}?collection=`: the uploaded package checked (media too)
/// and compared with `collection` (default: the collection with the source's ID, if any).
pub async fn preview(
    sh: &Arc<Shared>,
    id: &str,
    collection: Option<CollectionId>,
) -> Result<PackagePreview, ApiError> {
    host(sh)?;
    let path = upload_path(sh, id)?;
    let opened = tokio::task::spawn_blocking(move || open(&path, true))
        .await
        .map_err(join_err)??;
    let same = sh
        .codex()
        .collection(opened.manifest.source.id)
        .is_some()
        .then_some(opened.manifest.source.id);
    let compared_with = collection.or(same);
    let content = match compared_with {
        Some(c) => Some(sh.collection_content(c).ok_or_else(|| {
            api(
                ErrorCode::NotFound,
                format!("collection {c} is not in the Codex"),
            )
        })?),
        None => None,
    };
    omitted_present(sh, &opened.manifest.media)?;
    let mut opened = opened;
    let mut shas = asset_shas(&opened.manifest);
    let baselines = match (&opened.manifest.origin, compared_with) {
        (Some(_), Some(c)) => Some(crate::collision::Baselines::load(
            &sh.codex().layout.collection(c),
        )),
        _ => None,
    };
    if let Some(b) = &baselines {
        crate::collision::remap_incoming(&mut opened.documents, &mut shas, b);
    }
    let classes = crate::collision::classify_with(
        content.as_deref(),
        &opened.documents,
        &shas,
        baselines.as_ref(),
    );
    let items = classes
        .iter()
        .map(|c| PackagePreviewItem {
            kind: c.kind,
            id: c.id.to_string(),
            name: c.name.clone(),
            class: c.class,
            existing: c.existing.as_ref().map(|(id, name)| PackageExisting {
                id: id.to_string(),
                name: name.clone(),
            }),
            default_choice: c.default_choice(),
        })
        .collect();
    Ok(PackagePreview {
        id: id.to_string(),
        media_bytes: opened
            .manifest
            .media
            .iter()
            .filter(|m| !m.omitted)
            .map(|m| m.size)
            .sum(),
        manifest: opened.manifest,
        same_collection: same,
        compared_with,
        items,
    })
}

/// `DELETE /codex/package-imports/{id}`.
pub fn drop_upload(sh: &Shared, id: &str) -> Result<(), ApiError> {
    host(sh)?;
    let p = upload_path(sh, id)?;
    std::fs::remove_file(p).map_err(io)
}

fn config(e: ApiError) -> ConfigError {
    e.into()
}

/// `POST /codex/package-imports/{id}/apply`: see the module docs. The upload is used up.
pub async fn apply(
    sh: &Arc<Shared>,
    show: &dyn Show,
    id: &str,
    req: ApplyPackage,
    by: ChangeBy,
) -> Result<PackageImported, ConfigError> {
    host(sh).map_err(config)?;
    crate::writer::writable(sh).map_err(config)?;
    let path = upload_path(sh, id).map_err(config)?;
    let p2 = path.clone();
    let mut opened = tokio::task::spawn_blocking(move || open(&p2, true))
        .await
        .map_err(|e| config(join_err(e)))?
        .map_err(config)?;
    // A re-import (a package from another program's library into a collection that took it
    // before): its documents mapped where the earlier imports put them, first.
    let mut shas = asset_shas(&opened.manifest);
    let baselines = match (&opened.manifest.origin, req.collection) {
        (Some(_), Some(c)) => Some(crate::collision::Baselines::load(
            &sh.codex().layout.collection(c),
        )),
        _ => None,
    };
    let remapped = match &baselines {
        Some(b) => crate::collision::remap_incoming(&mut opened.documents, &mut shas, b),
        None => HashMap::new(),
    };
    let reimport = Reimport {
        baselines,
        remapped,
        shas,
    };
    let m = &opened.manifest;
    let decisions = crate::collision::Decisions::from_wire(
        &req.decisions,
        req.conflicts,
        req.same_name,
        &opened.documents,
    )
    .map_err(config)?;
    // What a new collection would fail on later is checked before it is made.
    if !m.media.is_empty() {
        media_ready(sh, &m.media).map_err(config)?;
    }

    // The collection.
    let (collection, created) = match req.collection {
        Some(c) => {
            if sh.collection_content(c).is_none() {
                return Err(config(api(
                    ErrorCode::NotFound,
                    format!("collection {c} is not in the Codex"),
                )));
            }
            (c, false)
        }
        None => {
            let wanted = req
                .name
                .clone()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    m.playlist_name
                        .clone()
                        .filter(|_| m.kind == PackageKind::Playlist)
                })
                .unwrap_or_else(|| m.source.name.clone());
            let wanted = if wanted.trim().is_empty() {
                "Imported".to_string()
            } else {
                wanted
            };
            let taken: HashSet<String> = sh
                .codex()
                .collections
                .iter()
                .map(|c| c.collection.name.to_lowercase())
                .collect();
            let name = if taken.contains(&wanted.to_lowercase()) {
                format!("{wanted} (imported)")
            } else {
                wanted
            };
            let s = sh
                .codex_writer()
                .create_collection(
                    sh,
                    protocol::CreateCollection {
                        name,
                        description: m.source.description.clone(),
                        ..Default::default()
                    },
                )
                .await?;
            (s.collection.id, true)
        }
    };
    let r = apply_into(
        sh,
        show,
        &path,
        opened,
        collection,
        &decisions,
        reimport,
        by.clone(),
    )
    .await;
    match r {
        Ok(mut r) => {
            r.created = created;
            let _ = tokio::fs::remove_file(&path).await;
            Ok(r)
        }
        Err(e) => {
            // A collection made for this import goes again (a retry makes a new one).
            if created {
                let w = sh.codex_writer();
                let gone = match w.delete_collection(sh, collection, None, by).await {
                    Ok(()) => w.purge_collection(sh, collection, None).await.map(|_| ()),
                    Err(e) => Err(e),
                };
                if let Err(g) = gone {
                    tracing::warn!(%collection, "removing the collection of a failed import: {}", g.error.message);
                }
            }
            Err(e)
        }
    }
}

/// The library is open and its disk has room for the package's media it lacks (each file is
/// staged, then taken into the library, then its staged copy removed).
fn media_ready(sh: &Shared, media: &[PackageMedia]) -> Result<(), ApiError> {
    if !sh.library().is_open() {
        return Err(api(
            ErrorCode::Unavailable,
            "this box's media library isn't open: the package's media can't be taken in",
        ));
    }
    // (A file the library has already isn't written again.)
    omitted_present(sh, media)?;
    let lib = sh.library();
    let new: Vec<u64> = media
        .iter()
        .filter(|m| !m.omitted && lib.by_sha(&m.sha256).is_none())
        .map(|m| m.size)
        .collect();
    let total: u64 = new.iter().sum();
    let largest = new.iter().copied().max().unwrap_or(0);
    let root = dir(&sh.data().root);
    std::fs::create_dir_all(&root).map_err(io)?;
    crate::uploads::check_space(&sh.uploads().options, &root, total.saturating_add(largest))
}

/// What an apply knows of earlier imports ([`crate::collision::Baselines`]): the baselines of
/// the collection (a package from another program's library into an existing collection),
/// the IDs mapped (the collection's → the program's), and each asset's file's SHA-256 under
/// its ID as mapped.
struct Reimport {
    baselines: Option<crate::collision::Baselines>,
    remapped: HashMap<uuid::Uuid, uuid::Uuid>,
    shas: HashMap<uuid::Uuid, String>,
}

/// The package's media and documents into `collection`, by the collision model.
#[allow(clippy::too_many_arguments)]
async fn apply_into(
    sh: &Arc<Shared>,
    show: &dyn Show,
    path: &Path,
    opened: Opened,
    collection: CollectionId,
    decisions: &crate::collision::Decisions,
    reimport: Reimport,
    by: ChangeBy,
) -> Result<PackageImported, ConfigError> {
    let m = &opened.manifest;
    let origin = m.origin.clone();
    let col_name = sh
        .codex()
        .collection(collection)
        .map(|c| c.collection.name.clone())
        .unwrap_or_default();

    // The media, into the library (omitted ones: found there by SHA-256).
    let mut located: HashMap<String, (String, String)> = HashMap::new();
    if !m.media.is_empty() {
        media_ready(sh, &m.media).map_err(config)?;
        let staging = dir(&sh.data().root)
            .join("staging")
            .join(uuid::Uuid::new_v4().to_string());
        let folder = crate::library::folder_for(&col_name, collection);
        let (lib, media, zp, st) = (
            sh.library().clone(),
            m.media.clone(),
            path.to_path_buf(),
            staging.clone(),
        );
        let r = tokio::task::spawn_blocking(move || {
            let mut out = HashMap::new();
            for (i, mf) in media.iter().enumerate() {
                if mf.omitted {
                    let (item, _) = lib.by_sha(&mf.sha256).ok_or_else(|| {
                        api(
                            ErrorCode::Conflict,
                            format!("the media library no longer has “{}”", mf.name),
                        )
                    })?;
                    out.insert(mf.sha256.clone(), (item, mf.sha256.clone()));
                    continue;
                }
                // (`open` checked the name; named again here so no manifest can lead out.)
                let to = st.join(i.to_string()).join(safe_file_name(&mf.name));
                extract(&zp, mf, &to)?;
                let (item, sha, _) = lib
                    .import(&to, &folder)
                    .map_err(|e| io(format!("taking “{}” into the media library: {e}", mf.name)))?;
                let _ = std::fs::remove_file(&to);
                out.insert(mf.sha256.clone(), (item, sha));
            }
            Ok::<_, ApiError>(out)
        })
        .await;
        let st = staging.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(st)).await;
        located = r.map_err(|e| config(join_err(e)))?.map_err(config)?;
    }
    let Reimport {
        baselines,
        remapped,
        shas,
    } = reimport;

    // The assets point at their files here (before they are compared: their own location
    // isn't part of the comparison).
    let mut docs = Vec::new();
    for (kind, mut v) in opened.documents {
        if kind == DocumentKind::MediaAsset
            && let Some((item, sha)) = id_of(&v)
                .and_then(|id| shas.get(&id))
                .and_then(|s| located.get(s))
            && let Ok(mut a) = serde_json::from_value::<model::MediaAsset>(v.clone())
        {
            a.location = AssetLocation::Library {
                id: item.clone(),
                sha256: sha.clone(),
            };
            a.prep = None;
            v = to_value(&a);
        }
        docs.push((kind, v));
    }

    // Classified against the collection now, resolved with the user's choices.
    let content = sh
        .collection_content(collection)
        .ok_or_else(|| config(api(ErrorCode::NotFound, "the collection is gone")))?;
    let classes =
        crate::collision::classify_with(Some(&*content), &docs, &shas, baselines.as_ref());
    let incoming = origin.as_ref().map(|_| docs.clone());
    let mut plan = crate::collision::resolve(
        docs,
        &classes,
        decisions,
        Some(&*content),
        &crate::collision::suffix_for(origin.as_ref()),
    );
    let mut r = sh
        .codex_writer()
        .merge(sh, show, collection, std::mem::take(&mut plan.docs), by)
        .await?;
    let skipped: HashSet<(DocumentKind, String)> =
        r.skipped.iter().map(|x| (x.kind, x.id.clone())).collect();
    let updated = plan
        .updated
        .iter()
        .filter(|(k, id)| !skipped.contains(&(*k, id.to_string())))
        .count() as u32;
    r.replaced = r.replaced.saturating_sub(updated);
    r.updated = updated;
    r.kept_here = plan.kept_here;
    r.not_restored = plan.not_restored;
    // A re-import's baselines: what each document is now, here and there.
    if let (Some(origin), Some(incoming), Some(after)) =
        (&origin, &incoming, sh.collection_content(collection))
    {
        let mut b = baselines.unwrap_or_default();
        let refused: HashSet<(DocumentKind, uuid::Uuid)> = r
            .skipped
            .iter()
            .filter_map(|x| Some((x.kind, x.id.parse().ok()?)))
            .collect();
        b.record(origin, incoming, &plan, &remapped, &after, &refused);
        let dir = sh.codex().layout.collection(collection);
        if let Err(e) = tokio::task::spawn_blocking(move || b.save(&dir))
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))
            .and_then(|r| r)
        {
            tracing::warn!(%collection, "recording the import's baselines failed: {e}");
        }
    }
    let kept_both = plan
        .kept_both
        .iter()
        .filter(|(k, id)| !skipped.contains(&(*k, id.to_string())))
        .count() as u32;
    r.added = r.added.saturating_sub(kept_both);
    r.kept_both = kept_both;
    r.same += plan.identical;
    r.kept += plan.kept;
    r.media = located.len() as u32;
    r.merged_libraries = plan.merged_libraries.clone();
    sh.library().marks_due();
    tracing::info!(
        %collection,
        added = r.added,
        replaced = r.replaced,
        same = r.same,
        kept = r.kept,
        kept_both = r.kept_both,
        skipped = r.skipped.len(),
        media = r.media,
        "Codex: package imported"
    );
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("codex-package-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    /// A package file of `manifest` and `entries` (name, bytes), as an attacker could make it.
    fn crafted(dir: &Path, manifest: &Value, entries: &[(&str, &[u8])]) -> PathBuf {
        let p = dir.join(format!("{}.zip", uuid::Uuid::new_v4()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, b) in entries {
            z.start_file(*name, o).unwrap();
            z.write_all(b).unwrap();
        }
        z.start_file(MANIFEST, o).unwrap();
        z.write_all(&serde_json::to_vec(manifest).unwrap()).unwrap();
        z.finish().unwrap();
        p
    }

    fn manifest(documents: Value, media: Value) -> Value {
        json!({
            "format": PACKAGE_FORMAT, "version": PACKAGE_VERSION, "kind": "collection",
            "createdAt": "2026-01-01T00:00:00Z",
            "source": {"id": uuid::Uuid::new_v4(), "name": "Test"},
            "documents": documents, "media": media,
        })
    }

    fn media_entry(sha256: &str, name: &str, path: &str, size: usize) -> Value {
        json!({"name": name, "path": path, "sha256": sha256, "size": size, "assets": []})
    }

    fn refused(p: &Path) -> String {
        match open(p, true) {
            Ok(_) => panic!("{} opened", p.display()),
            Err(e) => e.message,
        }
    }

    #[test]
    fn media_entries_never_name_a_path_outside_the_package() {
        let dir = temp("names");
        let payload = b"synthetic payload".as_slice();
        let s = sha(payload);
        // A good one opens.
        let good = format!("media/{s}/Walk-in.png");
        let p = crafted(
            &dir,
            &manifest(
                json!([]),
                json!([media_entry(&s, "Walk-in.png", &good, payload.len())]),
            ),
            &[(&good, payload)],
        );
        assert_eq!(open(&p, true).unwrap().manifest.media.len(), 1);
        // Names that climb out, are absolute, a drive, or hold a separator.
        for name in [
            "../../../../x.json",
            "..",
            "/srv/x.json",
            "//srv/x.json",
            r"C:\x.json",
            r"..\..\x.json",
            "a/b.png",
            r"a\b.png",
            ".hidden",
            "",
        ] {
            let path = format!("media/{s}/{name}");
            let p = crafted(
                &dir,
                &manifest(
                    json!([]),
                    json!([media_entry(&s, name, &path, payload.len())]),
                ),
                &[(&path, payload)],
            );
            let e = refused(&p);
            assert!(e.contains("unexpected entry"), "{name:?}: {e}");
        }
        // A SHA-256 that isn't 64 lowercase hex digits (a path, uppercase, short).
        for sha256 in ["../../etc", &s.to_uppercase(), &s[..40], "/abs"] {
            let path = format!("media/{sha256}/x.png");
            let p = crafted(
                &dir,
                &manifest(
                    json!([]),
                    json!([media_entry(sha256, "x.png", &path, payload.len())]),
                ),
                &[(&path, payload)],
            );
            assert!(refused(&p).contains("unexpected entry"), "{sha256:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R8 H01-5: a prepared asset whose copy isn't here is packaged with its original's file:
    /// the entry's SHA-256 is that file's, so the package opens (not "damaged").
    #[test]
    fn a_packaged_original_carries_its_own_sha256() {
        let dir = temp("original");
        let (content, media) = (dir.join("collection"), dir.join("blobs"));
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        std::fs::write(media.join("orig.mov"), b"synthetic original").unwrap();
        let a = model::MediaAsset {
            name: "Clip".into(),
            location: AssetLocation::Library {
                id: "copy-item".into(),
                sha256: "c".repeat(64),
            },
            prep: Some(model::MediaPrep {
                original: Some(model::PreparedOriginal {
                    location: AssetLocation::Managed {
                        sha256: "orig".into(),
                        extension: "mov".into(),
                    },
                    probe: None,
                    reasons: Vec::new(),
                    format: String::new(),
                }),
                ..model::MediaPrep::default()
            }),
            ..model::MediaAsset::default()
        };
        crate::store::apply(&content, &[crate::store::DocWrite::put(&a).unwrap()]).unwrap();
        let d = crate::data::ShowData::load_from(
            &dir,
            &content,
            media,
            crate::library::MediaLibrary::detached(),
        )
        .unwrap();
        let m: PackageManifest = serde_json::from_value(manifest(json!([]), json!([]))).unwrap();
        let out = dir.join("out.zip");
        let docs = vec![(DocumentKind::MediaAsset, to_value(&a))];
        let made = write(&d.content, &docs, m, &HashSet::new(), &out).unwrap();
        assert_eq!(made.media[0].sha256, sha(b"synthetic original"));
        assert_eq!(open(&out, true).unwrap().manifest.media.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn documents_listed_twice_or_oversized_are_refused() {
        let dir = temp("docs");
        let id = uuid::Uuid::new_v4().to_string();
        let doc = serde_json::to_vec(&json!({"id": id, "name": "x"})).unwrap();
        let path = entry_name(DocumentKind::Library, &id);
        let entry = |size: usize| {
            json!({"kind": "library", "id": id, "name": "x", "path": path,
                "sha256": sha(&doc), "size": size})
        };
        // Once: fine.
        let p = crafted(
            &dir,
            &manifest(json!([entry(doc.len())]), json!([])),
            &[(&path, &doc)],
        );
        assert_eq!(open(&p, true).unwrap().documents.len(), 1);
        // The same entry listed many times (each would be read and held again).
        let many: Vec<Value> = (0..200).map(|_| entry(doc.len())).collect();
        let p = crafted(&dir, &manifest(json!(many), json!([])), &[(&path, &doc)]);
        assert!(refused(&p).contains("twice"));
        // A size the entry doesn't have, or one beyond the limits.
        let p = crafted(
            &dir,
            &manifest(json!([entry(doc.len() + 1)]), json!([])),
            &[(&path, &doc)],
        );
        assert!(refused(&p).contains("size"));
        let p = crafted(
            &dir,
            &manifest(json!([entry(MAX_JSON as usize + 1)]), json!([])),
            &[(&path, &doc)],
        );
        assert!(refused(&p).contains("too large"));
        // A document ID that isn't a UUID.
        let bad = json!({"kind": "library", "id": "../x", "name": "x",
            "path": "documents/libraries/../x.json", "sha256": sha(&doc), "size": doc.len()});
        let p = crafted(&dir, &manifest(json!([bad]), json!([])), &[]);
        assert!(refused(&p).contains("unexpected entry"));
        // Media listed twice.
        let payload = b"m".as_slice();
        let s = sha(payload);
        let mp = format!("media/{s}/a.png");
        let m = media_entry(&s, "a.png", &mp, 1);
        let p = crafted(&dir, &manifest(json!([]), json!([m, m])), &[(&mp, payload)]);
        assert!(refused(&p).contains("twice"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Send to: a media file the package leaves out (`omitted`) has no entry in the zip and
    /// opens; its listing is still checked (no path out of the package); the writer leaves out
    /// what it is told to, listing it.
    #[test]
    fn omitted_media_need_no_entry_and_are_still_checked() {
        let dir = temp("omitted");
        let s = sha(b"bytes the target has");
        let path = format!("media/{s}/Walk-in.png");
        let mut m = media_entry(&s, "Walk-in.png", &path, 20);
        m["omitted"] = json!(true);
        let p = crafted(&dir, &manifest(json!([]), json!([m])), &[]);
        let o = open(&p, true).unwrap();
        assert!(o.manifest.media[0].omitted);
        // Without `omitted` the missing entry is refused.
        let mut m2 = media_entry(&s, "Walk-in.png", &path, 20);
        m2["omitted"] = json!(false);
        let p = crafted(&dir, &manifest(json!([]), json!([m2])), &[]);
        assert!(refused(&p).contains("lacks"));
        // An omitted entry's name is checked as any.
        let bad = format!("media/{s}/../x.png");
        let mut m3 = media_entry(&s, "../x.png", &bad, 20);
        m3["omitted"] = json!(true);
        let p = crafted(&dir, &manifest(json!([]), json!([m3])), &[]);
        assert!(refused(&p).contains("unexpected entry"));

        // The writer: a library asset whose bytes are omitted is listed, not stored.
        let (content, media) = (dir.join("collection"), dir.join("blobs"));
        std::fs::create_dir_all(&media).unwrap();
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        let bytes = b"synthetic picture bytes";
        let bsha = sha(bytes);
        std::fs::write(media.join(format!("{bsha}.png")), bytes).unwrap();
        let a = model::MediaAsset {
            name: "Picture".into(),
            location: AssetLocation::Managed {
                sha256: bsha.clone(),
                extension: "png".into(),
            },
            ..model::MediaAsset::default()
        };
        crate::store::apply(&content, &[crate::store::DocWrite::put(&a).unwrap()]).unwrap();
        let d = crate::data::ShowData::load_from(
            &dir,
            &content,
            media,
            crate::library::MediaLibrary::detached(),
        )
        .unwrap();
        let docs = vec![(DocumentKind::MediaAsset, to_value(&a))];
        let empty: PackageManifest =
            serde_json::from_value(manifest(json!([]), json!([]))).unwrap();
        let out = dir.join("omit.zip");
        let omit: HashSet<String> = [bsha.clone()].into();
        let made = write(&d.content, &docs, empty.clone(), &omit, &out).unwrap();
        assert_eq!(made.media.len(), 1);
        assert!(made.media[0].omitted);
        assert_eq!(made.media[0].size, bytes.len() as u64);
        let raw = std::fs::read(&out).unwrap();
        assert!(!raw.windows(bytes.len()).any(|w| w == bytes));
        assert!(open(&out, true).unwrap().manifest.media[0].omitted);
        // Nothing omitted: the bytes are in it.
        let out2 = dir.join("all.zip");
        let made = write(&d.content, &docs, empty, &HashSet::new(), &out2).unwrap();
        assert!(!made.media[0].omitted);
        let raw = std::fs::read(&out2).unwrap();
        assert!(raw.windows(bytes.len()).any(|w| w == bytes));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn package_settings_default_to_operators_and_refuse_viewers() {
        let dir = std::env::temp_dir().join(format!("codex-package-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = settings_path(&dir);
        let cur = load_settings(&path);
        assert_eq!(cur.backup, SiteRole::Operator);
        assert_eq!(cur.import, SiteRole::Operator);
        let s = updated_settings(
            &cur,
            &UpdatePackageSettings {
                import: Some(SiteRole::Admin),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((s.backup, s.import), (SiteRole::Operator, SiteRole::Admin));
        save_settings(&path, &s).unwrap();
        assert_eq!(load_settings(&path), s);
        let e = updated_settings(
            &s,
            &UpdatePackageSettings {
                backup: Some(SiteRole::Viewer),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("backup"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

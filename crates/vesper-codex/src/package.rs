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
//! assets, bins, global groups, timers, messages, props and stage layouts (not macros, clear
//! groups or media roots: macros and clear groups can't be written over the API yet, and
//! media roots are per box; their files are in the package as the assets' files). A playlist:
//! the playlist (at the top level) and every document its items reach, followed through the
//! IDs they hold (presentations, their libraries and themes, global groups, media assets,
//! timers, messages, props, stage layouts). Media: each asset's file on the Codex box,
//! whatever its location (library, old store, a media root, a theme folder).
//!
//! **Who.** A collection's package and an import need the least site role in
//! [`PackageSettings`] (`<data>/codex/package-settings.json`, operators by default; changed by
//! the site's admin); a playlist's package any paired client.
//!
//! **Import**: the file is uploaded (`<data>/codex-packages/in/<id>.zip`, kept an
//! hour), checked (format, version, every entry's SHA-256, no document of a newer schema) and
//! previewed against a collection; then applied into a new collection or an existing one.
//! The rules are the Codex's: a document the collection lacks is added with its ID, one it has
//! with the same content is left alone, one with other content is kept unless `replace` (a
//! presentation's or playlist's current version stays in its history). Media files go into
//! the media library (deduplicated by SHA-256 there) and the assets point at them. A library
//! of the package the collection lacks, when the collection has one of the same name, is
//! merged into that one (the presentations go there). Made packages wait in
//! `<data>/codex-packages/out/` for their download, an hour.

use crate::Shared;
use crate::data::CollectionContent;
use crate::host::Show;
use model::{AssetLocation, ChangeBy, CollectionId, DocumentKind, PlaylistId};
use protocol::{
    ApiError, ApplyPackage, CreatePackage, ErrorCode, PACKAGE_FORMAT, PACKAGE_VERSION,
    PackageComparison, PackageDocument, PackageImported, PackageInfo, PackageKind, PackageManifest,
    PackageMedia, PackageMissing, PackagePreview, PackagePreviewItem, PackageSettings,
    PackageSource, SiteRole, UpdatePackageSettings,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use vesper_core::change::ConfigError;

/// A collection's package.
pub const COLLECTION_EXTENSION: &str = "vespercollection";
/// A playlist's package.
pub const PLAYLIST_EXTENSION: &str = "vesperplaylist";
/// The manifest's entry.
pub const MANIFEST: &str = "vesper-package.json";
/// How long a made package or an uploaded one waits.
pub const EXPIRY: Duration = Duration::from_secs(3600);
/// Largest manifest or document entry read.
const MAX_JSON: u64 = 64 << 20;
/// Most documents a package may list.
const MAX_DOCUMENTS: usize = 200_000;
/// Most bytes of documents a package may hold in all (they are read and parsed in memory).
const MAX_DOCUMENT_BYTES: u64 = 512 << 20;

/// The kinds a package holds, in the order an import adds them (what others refer to first).
pub const KINDS: &[DocumentKind] = &[
    DocumentKind::MediaAsset,
    DocumentKind::GlobalGroup,
    DocumentKind::Theme,
    DocumentKind::Library,
    DocumentKind::MediaBin,
    DocumentKind::Presentation,
    DocumentKind::PlaylistNode,
    DocumentKind::Timer,
    DocumentKind::Message,
    DocumentKind::Prop,
    DocumentKind::StageLayout,
];

fn api(code: ErrorCode, msg: impl Into<String>) -> ApiError {
    ApiError::new(code, msg)
}

fn io(e: impl std::fmt::Display) -> ApiError {
    api(ErrorCode::Internal, format!("package: {e}"))
}

fn join_err(e: tokio::task::JoinError) -> ApiError {
    api(ErrorCode::Internal, e.to_string())
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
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

fn name_of(v: &Value) -> String {
    v.get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn id_of(v: &Value) -> Option<uuid::Uuid> {
    v.get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
}

/// Every UUID-shaped string in `v`.
fn uuids(v: &Value, out: &mut HashSet<uuid::Uuid>) {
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
    out
}

/// The documents of a package: the whole collection, or a playlist and what it reaches.
pub fn select(
    c: &CollectionContent,
    playlist: Option<PlaylistId>,
) -> Result<Vec<(DocumentKind, Value)>, ApiError> {
    let all = all_documents(c);
    let Some(pl) = playlist else {
        return Ok(all
            .into_iter()
            .flat_map(|(k, vs)| vs.into_iter().map(move |v| (KINDS[k], v)))
            .collect());
    };
    let node = c
        .playlists
        .get(&pl)
        .ok_or_else(|| api(ErrorCode::NotFound, format!("playlist {} not found", pl.0)))?;
    if !matches!(node.kind, model::PlaylistNodeKind::Playlist { .. }) {
        return Err(ApiError::invalid(
            "playlist",
            "that is a playlist folder: package a playlist",
        ));
    }
    let mut root = node.clone();
    root.parent = None;
    let root = to_value(&root);
    // Everything the playlist reaches, followed through the IDs the documents hold (never
    // another playlist node).
    let by_id: HashMap<uuid::Uuid, (usize, &Value)> = all
        .iter()
        .filter(|(k, _)| KINDS[**k] != DocumentKind::PlaylistNode)
        .flat_map(|(k, vs)| vs.iter().filter_map(move |v| Some((id_of(v)?, (*k, v)))))
        .collect();
    let mut taken: HashSet<uuid::Uuid> = HashSet::new();
    let mut queue = vec![root.clone()];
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
    for (k, vs) in all {
        if KINDS[k] == DocumentKind::PlaylistNode {
            out.push((DocumentKind::PlaylistNode, root.clone()));
            continue;
        }
        for v in vs {
            if id_of(&v).is_some_and(|id| taken.contains(&id)) {
                out.push((KINDS[k], v));
            }
        }
    }
    if !out.iter().any(|(k, _)| *k == DocumentKind::PlaylistNode) {
        out.push((DocumentKind::PlaylistNode, root));
    }
    Ok(out)
}

fn entry_name(kind: DocumentKind, id: &str) -> String {
    format!("documents/{}/{id}.json", crate::data::kind_dir(kind))
}

/// A file name every platform takes, from `name` (no folders).
fn safe_file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\<>:"|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(150)
        .collect();
    let s = s
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' ']);
    if s.is_empty() {
        "file".into()
    } else {
        s.to_string()
    }
}

fn sha_of_file(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Writes a package of `docs` (from `c`) to `out`. Blocking.
pub fn write(
    c: &CollectionContent,
    docs: &[(DocumentKind, Value)],
    mut manifest: PackageManifest,
    out: &Path,
) -> anyhow::Result<PackageManifest> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    let partial = out.with_extension("partial");
    let file = std::fs::File::create(&partial)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    let mut media: BTreeMap<String, PackageMedia> = BTreeMap::new();
    for (kind, v) in docs {
        let id = id_of(v).map(|u| u.to_string()).unwrap_or_default();
        let bytes = serde_json::to_vec_pretty(v)?;
        let path = entry_name(*kind, &id);
        zip.start_file(path.as_str(), opts)?;
        zip.write_all(&bytes)?;
        manifest.documents.push(PackageDocument {
            kind: *kind,
            id: id.clone(),
            name: name_of(v),
            path,
            sha256: hex(&Sha256::digest(&bytes)),
            size: bytes.len() as u64,
        });
        if *kind != DocumentKind::MediaAsset {
            continue;
        }
        let Some(aid) = id_of(v) else { continue };
        let asset = c.assets.get(&model::MediaAssetId(aid));
        let file = c.asset_path(model::MediaAssetId(aid)).and_then(|p| {
            if p.is_file() {
                Ok(p)
            } else {
                Err("its file isn't on the Codex box".to_string())
            }
        });
        let p = match file {
            Ok(p) => p,
            Err(reason) => {
                manifest.missing.push(PackageMissing {
                    asset: id,
                    name: name_of(v),
                    reason,
                });
                continue;
            }
        };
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
        let sha = match known {
            Some(s) => s,
            None => sha_of_file(&p)?,
        };
        if let Some(m) = media.get_mut(&sha) {
            m.assets.push(id);
            continue;
        }
        let name = safe_file_name(&p.file_name().unwrap_or_default().to_string_lossy());
        let path = format!("media/{sha}/{name}");
        zip.start_file(path.as_str(), opts)?;
        let mut f = std::fs::File::open(&p)?;
        let size = std::io::copy(&mut f, &mut zip)?;
        media.insert(
            sha.clone(),
            PackageMedia {
                name,
                path,
                sha256: sha,
                size,
                assets: vec![id],
            },
        );
    }
    manifest.media = media.into_values().collect();
    zip.start_file(MANIFEST, opts)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    let mut w = zip.finish()?;
    w.flush()?;
    w.into_inner()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .sync_all()?;
    std::fs::rename(&partial, out)?;
    Ok(manifest)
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
        for m in &manifest.media {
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
    let manifest = PackageManifest {
        format: PACKAGE_FORMAT.into(),
        version: PACKAGE_VERSION,
        kind: if playlist.is_some() {
            PackageKind::Playlist
        } else {
            PackageKind::Collection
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
    tokio::task::spawn_blocking(move || -> Result<PackageInfo, ApiError> {
        drop_expired(&root);
        let docs = select(&content, playlist)?;
        let manifest = write(&content, &docs, manifest, &out)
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
    let items = opened
        .documents
        .iter()
        .map(|(kind, v)| {
            let id = id_of(v).unwrap_or_default();
            let comparison = match content
                .as_ref()
                .and_then(|c| crate::writer::current_revision(c, *kind, id))
            {
                None => PackageComparison::New,
                Some(cur)
                    if content
                        .as_ref()
                        .map(|c| crate::writer::as_replacement(c, *kind, v))
                        .and_then(|v| crate::writer::doc_revision(*kind, &v))
                        .as_deref()
                        == Some(&cur) =>
                {
                    PackageComparison::Same
                }
                Some(_) => PackageComparison::Differs,
            };
            PackagePreviewItem {
                kind: *kind,
                id: id.to_string(),
                name: name_of(v),
                comparison,
            }
        })
        .collect();
    Ok(PackagePreview {
        id: id.to_string(),
        media_bytes: opened.manifest.media.iter().map(|m| m.size).sum(),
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
    let opened = tokio::task::spawn_blocking(move || open(&p2, true))
        .await
        .map_err(|e| config(join_err(e)))?
        .map_err(config)?;
    let m = &opened.manifest;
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
    let replace = req.replace;
    let r = apply_into(sh, show, &path, opened, collection, replace, by.clone()).await;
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
    let lib = sh.library();
    let new: Vec<u64> = media
        .iter()
        .filter(|m| lib.by_sha(&m.sha256).is_none())
        .map(|m| m.size)
        .collect();
    let total: u64 = new.iter().sum();
    let largest = new.iter().copied().max().unwrap_or(0);
    let root = dir(&sh.data().root);
    std::fs::create_dir_all(&root).map_err(io)?;
    crate::uploads::check_space(&sh.uploads().options, &root, total.saturating_add(largest))
}

/// The package's media and documents into `collection`.
async fn apply_into(
    sh: &Arc<Shared>,
    show: &dyn Show,
    path: &Path,
    opened: Opened,
    collection: CollectionId,
    replace: bool,
    by: ChangeBy,
) -> Result<PackageImported, ConfigError> {
    let m = &opened.manifest;
    let col_name = sh
        .codex()
        .collection(collection)
        .map(|c| c.collection.name.clone())
        .unwrap_or_default();

    // The media, into the library.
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
    let by_asset: HashMap<&str, &str> = m
        .media
        .iter()
        .flat_map(|mf| {
            mf.assets
                .iter()
                .map(move |a| (a.as_str(), mf.sha256.as_str()))
        })
        .collect();

    // The documents, rewritten for this Codex.
    let content = sh
        .collection_content(collection)
        .ok_or_else(|| config(api(ErrorCode::NotFound, "the collection is gone")))?;
    let mut lib_map: HashMap<String, (String, String)> = HashMap::new();
    for (kind, v) in &opened.documents {
        if *kind != DocumentKind::Library {
            continue;
        }
        let Some(lid) = id_of(v) else { continue };
        if content.libraries.contains_key(&model::LibraryId(lid)) {
            continue;
        }
        let name = name_of(v).to_lowercase();
        if let Some(l) = content
            .libraries
            .values()
            .filter(|l| !name.is_empty() && l.name.to_lowercase() == name)
            .min_by_key(|l| l.sort_key.clone())
        {
            lib_map.insert(lid.to_string(), (l.id.0.to_string(), l.name.clone()));
        }
    }
    let mut docs = Vec::new();
    for (kind, mut v) in opened.documents {
        let did = id_of(&v).map(|u| u.to_string()).unwrap_or_default();
        match kind {
            DocumentKind::Library if lib_map.contains_key(&did) => continue,
            DocumentKind::Presentation => {
                let to = v
                    .get("library")
                    .and_then(Value::as_str)
                    .and_then(|l| lib_map.get(l))
                    .map(|(to, _)| to.clone());
                if let Some(to) = to {
                    v["library"] = Value::String(to);
                }
            }
            DocumentKind::MediaAsset => {
                if let Some((item, sha)) = by_asset.get(did.as_str()).and_then(|s| located.get(*s))
                    && let Ok(mut a) = serde_json::from_value::<model::MediaAsset>(v.clone())
                {
                    a.location = AssetLocation::Library {
                        id: item.clone(),
                        sha256: sha.clone(),
                    };
                    a.prep = None;
                    v = to_value(&a);
                }
            }
            _ => {}
        }
        docs.push((kind, v));
    }
    let mut r = sh
        .codex_writer()
        .merge(sh, show, collection, docs, replace, by)
        .await?;
    r.media = located.len() as u32;
    r.merged_libraries = lib_map.into_values().map(|(_, n)| n).collect();
    sh.library().marks_due();
    tracing::info!(
        %collection,
        added = r.added,
        replaced = r.replaced,
        same = r.same,
        kept = r.kept,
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
        let made = write(&d.content, &docs, m, &out).unwrap();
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

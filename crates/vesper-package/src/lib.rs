//! # Vesper package format
//!
//! A Vesper package is one file that moves documents and their media to a Codex: a whole
//! collection (`.vespercollection`), one playlist with what it uses (`.vesperplaylist`), or a
//! library converted from another program (Import ▸ ProPresenter Library…, made on the
//! operator's computer by Oriel). The wire types are in `protocol::package`; the format in the
//! protocol README ("Vesper packages"). This crate is the format only (entry names, the writer,
//! SHA-256 helpers), light enough for Oriel's native side; checking, previewing and applying a
//! package is Vesper Codex's (`vesper_codex::package`, `vesper_codex::collision`).
//!
//! **Format** (version 1): a zip (entries stored, not compressed: media are compressed already)
//! of
//!
//! ```text
//! vesper-package.json                 PackageManifest
//! documents/<kind>/<id>.json          each document (pretty JSON)
//! media/<sha256>/<name>               each media file once (assets with the same bytes share it)
//! ```

#![warn(missing_docs)]

use model::DocumentKind;
use protocol::{PackageDocument, PackageManifest, PackageMedia, PackageMissing};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// A collection's package.
pub const COLLECTION_EXTENSION: &str = "vespercollection";
/// A playlist's package.
pub const PLAYLIST_EXTENSION: &str = "vesperplaylist";
/// The manifest's entry.
pub const MANIFEST: &str = "vesper-package.json";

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
    DocumentKind::ClearGroup,
    DocumentKind::Macro,
    DocumentKind::TranseptTitle,
    DocumentKind::TranseptScene,
];

/// Lowercase hex of `d`.
pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `s` is a SHA-256 as packages write it (64 lowercase hex digits).
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The directory name of a document kind (its camelCase serde name).
pub fn kind_dir(kind: DocumentKind) -> String {
    match serde_json::to_value(kind) {
        Ok(Value::String(s)) => s,
        _ => "unknown".into(),
    }
}

/// A document's entry: `documents/<kind>/<id>.json`.
pub fn entry_name(kind: DocumentKind, id: &str) -> String {
    format!("documents/{}/{id}.json", kind_dir(kind))
}

/// A document's `id`.
pub fn id_of(v: &Value) -> Option<uuid::Uuid> {
    v.get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
}

/// A document's `name` (empty without one).
pub fn name_of(v: &Value) -> String {
    v.get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// A file name every platform takes, from `name` (no folders).
pub fn safe_file_name(name: &str) -> String {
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

/// The SHA-256 of the file at `p`; `progress` hears each block's bytes and stops the reading
/// by answering `false` (an `Interrupted` error).
pub fn sha256_file(p: &Path, progress: &mut dyn FnMut(u64) -> bool) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        if !progress(n as u64) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "cancelled",
            ));
        }
    }
    Ok(hex(&h.finalize()))
}

/// Which media files a package leaves out (by SHA-256).
pub trait Omit {
    /// This one is left out.
    fn omits(&self, sha256: &str) -> bool;
}

impl Omit for HashSet<String> {
    fn omits(&self, sha256: &str) -> bool {
        self.contains(sha256)
    }
}

/// Every media file left out (a listing).
pub struct AllMedia;

impl Omit for AllMedia {
    fn omits(&self, _: &str) -> bool {
        true
    }
}

/// A media asset's file, as a [`MediaSource`] finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaFile {
    /// Where it is.
    pub path: PathBuf,
    /// Its SHA-256 when known already (else it is computed while writing).
    pub sha256: Option<String>,
}

/// Where the writer finds each media asset's file.
pub trait MediaSource {
    /// The file of the media asset `id` (its document `doc`), or why there is none (the asset
    /// is listed `missing` in the manifest, its document still in the package).
    fn file(&self, id: uuid::Uuid, doc: &Value) -> Result<MediaFile, String>;
}

/// Stopped by its progress callback.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Writes a package of `docs` (kind, document) to `out` (through `out.partial`, renamed when
/// complete), its media from `media`, leaving out the files `omit` names (listed `omitted`).
/// `progress` hears the media bytes as they are written (or read, for an unknown SHA-256) and
/// stops the writing by answering `false` (the error is [`Cancelled`]; the partial file is
/// removed). Blocking. The manifest as written.
pub fn write(
    docs: &[(DocumentKind, Value)],
    mut manifest: PackageManifest,
    media: &dyn MediaSource,
    omit: &dyn Omit,
    out: &Path,
    progress: &mut dyn FnMut(u64) -> bool,
) -> anyhow::Result<PackageManifest> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    let partial = out.with_extension("partial");
    let r = write_to(docs, &mut manifest, media, omit, &partial, progress);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    std::fs::rename(&partial, out)?;
    Ok(manifest)
}

fn write_to(
    docs: &[(DocumentKind, Value)],
    manifest: &mut PackageManifest,
    media_source: &dyn MediaSource,
    omit: &dyn Omit,
    partial: &Path,
    progress: &mut dyn FnMut(u64) -> bool,
) -> anyhow::Result<()> {
    let file = std::fs::File::create(partial)?;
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
        let f = match media_source.file(aid, v) {
            Ok(f) => f,
            Err(reason) => {
                manifest.missing.push(PackageMissing {
                    asset: id,
                    name: name_of(v),
                    reason,
                });
                continue;
            }
        };
        let sha = match f.sha256.filter(|s| is_sha256(s)) {
            Some(s) => s,
            None => sha256_file(&f.path, progress).map_err(|e| {
                if e.kind() == std::io::ErrorKind::Interrupted {
                    anyhow::Error::new(Cancelled)
                } else {
                    anyhow::anyhow!("{}: {e}", f.path.display())
                }
            })?,
        };
        if let Some(m) = media.get_mut(&sha) {
            m.assets.push(id);
            continue;
        }
        let name = safe_file_name(&f.path.file_name().unwrap_or_default().to_string_lossy());
        let path = format!("media/{sha}/{name}");
        let omitted = omit.omits(&sha);
        let size = if omitted {
            std::fs::metadata(&f.path)?.len()
        } else {
            zip.start_file(path.as_str(), opts)?;
            let mut src = std::fs::File::open(&f.path)?;
            copy(&mut src, &mut zip, progress)?
        };
        media.insert(
            sha.clone(),
            PackageMedia {
                name,
                path,
                sha256: sha,
                size,
                assets: vec![id],
                omitted,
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
    Ok(())
}

/// Copies `from` into `to`, telling `progress` each block; its bytes.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    progress: &mut dyn FnMut(u64) -> bool,
) -> anyhow::Result<u64> {
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let r = from.read(&mut buf)?;
        if r == 0 {
            return Ok(n);
        }
        to.write_all(&buf[..r])?;
        n += r as u64;
        if !progress(r as u64) {
            return Err(anyhow::Error::new(Cancelled));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{PACKAGE_FORMAT, PACKAGE_VERSION, PackageKind, PackageSource};
    use std::collections::HashMap;

    struct Files(HashMap<uuid::Uuid, PathBuf>);

    impl MediaSource for Files {
        fn file(&self, id: uuid::Uuid, _: &Value) -> Result<MediaFile, String> {
            self.0
                .get(&id)
                .map(|p| MediaFile {
                    path: p.clone(),
                    sha256: None,
                })
                .ok_or_else(|| "not found on this computer".to_string())
        }
    }

    fn manifest() -> PackageManifest {
        PackageManifest {
            format: PACKAGE_FORMAT.into(),
            version: PACKAGE_VERSION,
            kind: PackageKind::Collection,
            created_at: "2026-01-01T00:00:00Z".into(),
            source: PackageSource {
                id: model::CollectionId(uuid::Uuid::from_u128(7)),
                name: "Made-up Library".into(),
                description: None,
                server: String::new(),
                server_version: String::new(),
            },
            playlist: None,
            playlist_name: None,
            documents: Vec::new(),
            media: Vec::new(),
            missing: Vec::new(),
            origin: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("vesper-package-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn names_and_hashes() {
        assert_eq!(safe_file_name("a/b:c?.png"), "a_b_c_.png");
        assert_eq!(safe_file_name(" ..."), "file");
        assert_eq!(
            entry_name(DocumentKind::PlaylistNode, "x"),
            "documents/playlistNode/x.json"
        );
        assert!(is_sha256(&"a".repeat(64)));
        assert!(!is_sha256(&"A".repeat(64)));
        let d = scratch("sha");
        std::fs::write(d.join("f"), b"abc").unwrap();
        let mut seen = 0;
        let s = sha256_file(&d.join("f"), &mut |n| {
            seen += n;
            true
        })
        .unwrap();
        assert_eq!(
            s,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(seen, 3);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn writes_documents_media_once_omitted_and_missing() {
        let d = scratch("write");
        std::fs::write(d.join("Walk-in.png"), b"made-up picture").unwrap();
        std::fs::write(d.join("Copy.png"), b"made-up picture").unwrap();
        std::fs::write(d.join("Had.png"), b"the target has it").unwrap();
        let (a, b, c, gone) = (
            uuid::Uuid::from_u128(1),
            uuid::Uuid::from_u128(2),
            uuid::Uuid::from_u128(3),
            uuid::Uuid::from_u128(4),
        );
        let files = Files(HashMap::from([
            (a, d.join("Walk-in.png")),
            (b, d.join("Copy.png")),
            (c, d.join("Had.png")),
        ]));
        let asset = |id: uuid::Uuid, name: &str| {
            (
                DocumentKind::MediaAsset,
                serde_json::json!({"id": id, "name": name}),
            )
        };
        let docs = vec![
            asset(a, "Walk-in"),
            asset(b, "Copy"),
            asset(c, "Had"),
            asset(gone, "Gone"),
            (
                DocumentKind::Library,
                serde_json::json!({"id": uuid::Uuid::from_u128(9), "name": "Songs"}),
            ),
        ];
        let had = sha256_file(&d.join("Had.png"), &mut |_| true).unwrap();
        let omit: HashSet<String> = [had.clone()].into();
        let out = d.join("out.vespercollection");
        let mut bytes = 0;
        let m = write(&docs, manifest(), &files, &omit, &out, &mut |n| {
            bytes += n;
            true
        })
        .unwrap();
        assert!(out.is_file() && !out.with_extension("partial").exists());
        assert_eq!(m.documents.len(), 5);
        assert_eq!(m.media.len(), 2, "the same bytes once");
        let shared = m.media.iter().find(|x| !x.omitted).unwrap();
        assert_eq!(shared.assets, [a.to_string(), b.to_string()]);
        let o = m.media.iter().find(|x| x.omitted).unwrap();
        assert_eq!(o.sha256, had);
        assert_eq!(m.missing.len(), 1);
        assert_eq!(m.missing[0].asset, gone.to_string());
        assert!(bytes > 0);
        // The zip: the manifest, the documents, one media entry (the omitted one isn't in it).
        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        assert!(z.by_name(MANIFEST).is_ok());
        assert!(z.by_name(&shared.path).is_ok());
        assert!(z.by_name(&o.path).is_err());
        assert!(
            z.by_name(&entry_name(
                DocumentKind::Library,
                &uuid::Uuid::from_u128(9).to_string()
            ))
            .is_ok()
        );

        // Cancelled: no file left.
        let out2 = d.join("cancelled.vespercollection");
        let e = write(
            &docs,
            manifest(),
            &files,
            &HashSet::new(),
            &out2,
            &mut |_| false,
        )
        .unwrap_err();
        assert!(e.downcast_ref::<Cancelled>().is_some(), "{e:#}");
        assert!(!out2.exists() && !out2.with_extension("partial").exists());
        let _ = std::fs::remove_dir_all(d);
    }
}

//! Import ▸ ProPresenter Library…: Oriel reads the ProPresenter library on this computer (its
//! data folder, `Documents/ProPresenter` by default), converts it with `pro-import`, lets the
//! operator pick what to take, and sends that to a Codex as a Vesper package (the format:
//! `vesper-package`), with the media files the chosen items use, read where ProPresenter keeps
//! them. The Codex previews and applies it with its collision model (the webview asks each
//! conflict, as for any package); the package's manifest names its origin, so the Codex records
//! where each document came from and a later import tells "changed in ProPresenter" from
//! "edited in Vesper".
//!
//! Commands: [`pp_default_folder`], [`pp_pick_folder`], [`pp_scan`] (convert; the bundle is
//! kept for the send), [`pp_send`] (package: media hashed, the target asked which files it
//! has (`POST /codex/media/have`), the package written to a temporary file without those, then
//! uploaded (`POST /codex/package-imports`): the preview), [`pp_cancel`], [`pp_save_report`].
//! Progress goes to the webview through a channel (`PpProgress`). Nothing is written into the
//! ProPresenter folder.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use model::DocumentKind;
use pro_import::pick::{self, PickSection};
use pro_import::{ImportBundle, ImportReport};
use protocol::{
    ImportProgram, PackageKind, PackageManifest, PackageOrigin, PackagePreview, PackageSource,
    PACKAGE_FORMAT, PACKAGE_VERSION,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

/// How long a request to the Codex may wait for its answer (an upload's answer comes after
/// the Codex has checked every byte of it).
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(900);

/// The library read last, kept for the send.
struct Scan {
    id: String,
    root: PathBuf,
    identity: String,
    name: String,
    bundle: Arc<ImportBundle>,
}

/// The import's state: the scan, and Cancel.
#[derive(Default)]
pub struct PpImport {
    scan: Mutex<Option<Arc<Scan>>>,
    cancel: Arc<AtomicBool>,
}

/// A library read ([`pp_scan`]).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PpScan {
    /// The scan (for the send).
    scan: String,
    /// The folder read.
    folder: String,
    /// A name for a new collection (the only library's, else the folder's).
    name: String,
    /// The library's identity (stable on this computer).
    identity: String,
    /// What it holds, by section.
    sections: Vec<PickSection>,
    /// The conversion's report.
    report: ImportReport,
}

/// Where to send ([`pp_send`]).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PpTarget {
    /// The Codex box's address (`http://host:port`).
    base_url: String,
    /// Oriel's key for it.
    token: Option<String>,
    /// This window's site session there (`X-Vesper-Session`), if any.
    session: Option<String>,
}

/// One step's progress.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PpProgress {
    /// `hash` (reading the media files), `have` (asking the Codex which it has), `write` (the
    /// package), `upload`.
    phase: &'static str,
    done: u64,
    total: u64,
}

/// A media asset without its file in the package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PpMissing {
    name: String,
    reason: String,
}

/// What [`pp_send`] did: the Codex's preview of the package.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PpSent {
    preview: PackagePreview,
    /// Media files left out (the Codex has them).
    omitted: u32,
    /// Media assets whose file isn't on this computer.
    missing: Vec<PpMissing>,
}

/// `Documents/ProPresenter` (or `~/Documents/ProPresenter`) when it is there.
#[tauri::command]
pub fn pp_default_folder(app: tauri::AppHandle) -> Option<String> {
    let dir = app.path().document_dir().ok()?.join("ProPresenter");
    dir.is_dir().then(|| dir.to_string_lossy().into_owned())
}

/// The system's folder picker (starting at `start`): the folder chosen, or `None`.
#[tauri::command]
pub async fn pp_pick_folder(app: tauri::AppHandle, start: Option<String>) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut d = app.dialog().file().set_title("ProPresenter's data folder");
        if let Some(s) = start.filter(|s| Path::new(s).is_dir()) {
            d = d.set_directory(s);
        }
        d.blocking_pick_folder()
            .and_then(|f| f.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

/// The library's identity: a UUID from its folder's full path (the same library on this
/// computer gets the same one).
pub fn identity(root: &Path) -> String {
    let full = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let key = format!("propresenter:{}", full.to_string_lossy().to_lowercase());
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, key.as_bytes()).to_string()
}

/// Reads the library at `folder` (blocking).
fn scan(folder: &str) -> Result<Scan, String> {
    let root = PathBuf::from(folder);
    if !root.is_dir() {
        return Err(format!("{folder} isn't a folder"));
    }
    let has_library = ["Libraries", "Playlists", "Themes", "Configuration"]
        .iter()
        .any(|d| root.join(d).is_dir());
    if !has_library {
        return Err(format!(
            "{folder} doesn't look like ProPresenter's data folder (it has no Libraries, Playlists, Themes or Configuration folder)"
        ));
    }
    let bundle = pro_import::import_backup(&root);
    Ok(Scan {
        id: uuid::Uuid::new_v4().to_string(),
        identity: identity(&root),
        name: pick::library_name(&bundle, &root),
        root,
        bundle: Arc::new(bundle),
    })
}

/// Converts the ProPresenter library at `folder` (never writing into it) and lists what it
/// holds.
#[tauri::command]
pub async fn pp_scan(state: tauri::State<'_, PpImport>, folder: String) -> Result<PpScan, String> {
    let s = tauri::async_runtime::spawn_blocking(move || scan(&folder))
        .await
        .map_err(|e| e.to_string())??;
    let s = Arc::new(s);
    if let Ok(mut g) = state.scan.lock() {
        *g = Some(s.clone());
    }
    Ok(PpScan {
        scan: s.id.clone(),
        folder: s.root.to_string_lossy().into_owned(),
        name: s.name.clone(),
        identity: s.identity.clone(),
        sections: pick::catalog(&s.bundle),
        report: s.bundle.report.clone(),
    })
}

/// "2026-12-01T20:15:00Z".
pub fn rfc3339(t: SystemTime) -> String {
    let secs = t
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The package's manifest (no documents yet) for a library.
fn manifest(identity: &str, name: &str) -> PackageManifest {
    let id = identity
        .parse()
        .map(model::CollectionId)
        .unwrap_or_else(|_| model::CollectionId(uuid::Uuid::nil()));
    PackageManifest {
        format: PACKAGE_FORMAT.into(),
        version: PACKAGE_VERSION,
        kind: PackageKind::Collection,
        created_at: rfc3339(SystemTime::now()),
        source: PackageSource {
            id,
            name: name.to_string(),
            description: None,
            server: String::new(),
            server_version: String::new(),
        },
        playlist: None,
        playlist_name: None,
        documents: Vec::new(),
        media: Vec::new(),
        missing: Vec::new(),
        origin: Some(PackageOrigin {
            program: ImportProgram::ProPresenter,
            library: identity.to_string(),
            name: name.to_string(),
        }),
    }
}

/// The media files on this computer, by asset ID, with their SHA-256 once read.
struct LocalMedia {
    files: HashMap<uuid::Uuid, Result<(PathBuf, Option<String>), String>>,
}

impl vesper_package::MediaSource for LocalMedia {
    fn file(&self, id: uuid::Uuid, _: &Value) -> Result<vesper_package::MediaFile, String> {
        match self.files.get(&id) {
            Some(Ok((path, sha256))) => Ok(vesper_package::MediaFile {
                path: path.clone(),
                sha256: sha256.clone(),
            }),
            Some(Err(why)) => Err(why.clone()),
            None => Err("not found on this computer".into()),
        }
    }
}

/// The chosen documents' media files: where each is, and its SHA-256 (`hash` hears the bytes
/// read and stops it with `false`). Blocking.
fn media_files(
    bundle: &ImportBundle,
    docs: &[(DocumentKind, Value)],
    hash: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<LocalMedia, String> {
    let assets: HashMap<uuid::Uuid, &model::MediaAsset> =
        bundle.media_assets.iter().map(|a| (a.id.0, a)).collect();
    let mut files = HashMap::new();
    let mut found = Vec::new();
    for (k, v) in docs {
        if *k != DocumentKind::MediaAsset {
            continue;
        }
        let Some(id) = vesper_package::id_of(v) else {
            continue;
        };
        let Some(a) = assets.get(&id) else { continue };
        match pick::local_file(bundle, a) {
            Ok(p) => found.push((id, p)),
            Err(why) => {
                files.insert(id, Err(why));
            }
        }
    }
    let total: u64 = found
        .iter()
        .filter_map(|(_, p)| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let mut done = 0u64;
    for (id, p) in found {
        let r = vesper_package::sha256_file(&p, &mut |n| {
            done += n;
            hash(done, total)
        });
        match r {
            Ok(sha) => {
                files.insert(id, Ok((p, Some(sha))));
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return Err("cancelled".into()),
            Err(e) => {
                files.insert(id, Err(format!("can't be read: {e}")));
            }
        }
    }
    Ok(LocalMedia { files })
}

/// Writes the package of the picked documents (and what they use) to `out`, leaving out the
/// media files `omit` names; the manifest written. Blocking.
fn write_package(
    scan: &Scan,
    docs: &[(DocumentKind, Value)],
    media: &LocalMedia,
    omit: &HashSet<String>,
    out: &Path,
    progress: &mut dyn FnMut(u64) -> bool,
) -> Result<PackageManifest, String> {
    vesper_package::write(
        docs,
        manifest(&scan.identity, &scan.name),
        media,
        omit,
        out,
        progress,
    )
    .map_err(|e| {
        if e.downcast_ref::<vesper_package::Cancelled>().is_some() {
            "cancelled".to_string()
        } else {
            format!("writing the package failed: {e:#}")
        }
    })
}

/// A temporary file, removed when dropped.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("partial"));
    }
}

/// The whole send (blocking): see the module docs.
fn send(
    scan: &Scan,
    picked: &HashSet<uuid::Uuid>,
    target: &PpTarget,
    cancel: &AtomicBool,
    progress: &dyn Fn(PpProgress),
) -> Result<PpSent, String> {
    let go = || !cancel.load(Ordering::Relaxed);
    let docs = pick::closure(&scan.bundle, picked);
    if docs.is_empty() {
        return Err("Nothing is chosen.".into());
    }
    let media = media_files(&scan.bundle, &docs, &mut |done, total| {
        progress(PpProgress {
            phase: "hash",
            done,
            total,
        });
        go()
    })?;
    if !go() {
        return Err("cancelled".into());
    }
    let mut client =
        vesper_client::Client::new(&target.base_url).with_session(target.session.clone());
    if let Some(t) = target.token.clone().filter(|t| !t.is_empty()) {
        client = client.with_key(t);
    }
    let shas: Vec<String> = media
        .files
        .values()
        .filter_map(|f| f.as_ref().ok().and_then(|(_, s)| s.clone()))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    progress(PpProgress {
        phase: "have",
        done: 0,
        total: shas.len() as u64,
    });
    let omit: HashSet<String> = if shas.is_empty() {
        HashSet::new()
    } else {
        client
            .media_have(shas)
            .map_err(|e| e.message().to_string())?
            .have
            .into_iter()
            .collect()
    };
    let out = TempFile(std::env::temp_dir().join(format!(
        "vesper-oriel-import-{}.{}",
        uuid::Uuid::new_v4(),
        vesper_package::COLLECTION_EXTENSION
    )));
    let total: u64 = media
        .files
        .values()
        .filter_map(|f| f.as_ref().ok())
        .filter(|(_, s)| !s.as_ref().is_some_and(|s| omit.contains(s)))
        .filter_map(|(p, _)| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let mut done = 0u64;
    let m = write_package(scan, &docs, &media, &omit, &out.0, &mut |n| {
        done += n;
        progress(PpProgress {
            phase: "write",
            done,
            total,
        });
        go()
    })?;
    let omitted = m.media.iter().filter(|x| x.omitted).count() as u32;
    let missing = m
        .missing
        .iter()
        .map(|x| PpMissing {
            name: x.name.clone(),
            reason: x.reason.clone(),
        })
        .collect();
    let preview = client
        .clone()
        .with_timeout(UPLOAD_TIMEOUT)
        .upload_package(&out.0, &mut |done, total| {
            progress(PpProgress {
                phase: "upload",
                done,
                total,
            });
            go()
        })
        .map_err(|e| {
            if !go() {
                "cancelled".to_string()
            } else {
                e.message().to_string()
            }
        })?;
    Ok(PpSent {
        preview,
        omitted,
        missing,
    })
}

/// Packages the picked documents (IDs; with what they use) of scan `scan` and uploads the
/// package to `target`'s Codex: its preview. Errors are words for people (`cancelled` when
/// [`pp_cancel`] stopped it).
#[tauri::command]
pub async fn pp_send(
    state: tauri::State<'_, PpImport>,
    scan: String,
    picked: Vec<String>,
    target: PpTarget,
    on_progress: tauri::ipc::Channel<PpProgress>,
) -> Result<PpSent, String> {
    let s = state
        .scan
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .filter(|s| s.id == scan)
        .ok_or("The ProPresenter library isn't read any more: choose it again.")?;
    let picked: HashSet<uuid::Uuid> = picked.iter().filter_map(|p| p.parse().ok()).collect();
    let cancel = state.cancel.clone();
    cancel.store(false, Ordering::Relaxed);
    tauri::async_runtime::spawn_blocking(move || {
        send(&s, &picked, &target, &cancel, &|p| {
            let _ = on_progress.send(p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Stops a [`pp_send`] under way.
#[tauri::command]
pub fn pp_cancel(state: tauri::State<'_, PpImport>) {
    state.cancel.store(true, Ordering::Relaxed);
}

/// Save report…: the system's save dialog, then `text` written there; the path, or `None`
/// when the dialog was closed.
#[tauri::command]
pub async fn pp_save_report(
    app: tauri::AppHandle,
    text: String,
    name: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(p) = app
            .dialog()
            .file()
            .set_title("Save the import report")
            .set_file_name(&name)
            .add_filter("Text", &["txt", "md"])
            .blocking_save_file()
            .and_then(|f| f.into_path().ok())
        else {
            return Ok(None);
        };
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Some(p.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_identities() {
        assert_eq!(rfc3339(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_156_100);
        assert_eq!(rfc3339(t), "2026-12-01T20:15:00Z");
        let dir = std::env::temp_dir();
        assert_eq!(identity(&dir), identity(&dir));
        assert!(identity(&dir).parse::<uuid::Uuid>().is_ok());
        assert_ne!(identity(&dir), identity(&dir.join("elsewhere")));
        // The picker's order is the package's.
        assert_eq!(pick::PACKAGE_KINDS, vesper_package::KINDS);
    }

    #[test]
    fn a_package_holds_the_picked_documents_and_their_media() {
        let dir = std::env::temp_dir().join(format!("oriel-ppimport-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Media")).unwrap();
        std::fs::write(dir.join("Media/walk-in.png"), b"made-up picture").unwrap();
        let root = model::MediaRoot::default();
        let asset = model::MediaAsset {
            name: "Walk-in".into(),
            location: model::AssetLocation::Linked {
                root: root.id,
                path: "Media/walk-in.png".into(),
            },
            ..Default::default()
        };
        let gone = model::MediaAsset {
            name: "Gone".into(),
            location: model::AssetLocation::Linked {
                root: root.id,
                path: "Media/gone.png".into(),
            },
            ..Default::default()
        };
        let mut song = model::Presentation::new("Made-up Song");
        song.category = Some(asset.id.0.to_string());
        song.language = Some(gone.id.0.to_string());
        let bundle = ImportBundle {
            presentations: vec![song.clone()],
            media_assets: vec![asset.clone(), gone.clone()],
            media_roots: vec![root.clone()],
            media_root_bindings: vec![model::MediaRootBinding {
                schema_version: model::SCHEMA_VERSION,
                root: root.id,
                local_path: dir.to_string_lossy().into_owned(),
            }],
            ..Default::default()
        };
        let s = Scan {
            id: "s".into(),
            root: dir.clone(),
            identity: identity(&dir),
            name: "Made-up Library".into(),
            bundle: Arc::new(bundle),
        };
        let docs = pick::closure(&s.bundle, &HashSet::from([song.id.0]));
        assert_eq!(docs.len(), 3);
        let mut read = 0;
        let media = media_files(&s.bundle, &docs, &mut |d, _| {
            read = d;
            true
        })
        .unwrap();
        assert_eq!(read, 15);
        let out = dir.join("p.vespercollection");
        let m = write_package(&s, &docs, &media, &HashSet::new(), &out, &mut |_| true).unwrap();
        assert_eq!(m.media.len(), 1);
        assert_eq!(m.media[0].assets, [asset.id.0.to_string()]);
        assert_eq!(m.missing.len(), 1);
        assert_eq!(m.missing[0].name, "Gone");
        let o = m.origin.as_ref().unwrap();
        assert_eq!(o.program, ImportProgram::ProPresenter);
        assert_eq!(o.library, s.identity);
        assert_eq!(m.source.name, "Made-up Library");
        // The file the Codex has already is left out.
        let have: HashSet<String> = [m.media[0].sha256.clone()].into();
        let m2 = write_package(
            &s,
            &docs,
            &media,
            &have,
            &dir.join("q.vespercollection"),
            &mut |_| true,
        )
        .unwrap();
        assert!(m2.media[0].omitted);
        // Cancelled while hashing.
        assert_eq!(
            media_files(&s.bundle, &docs, &mut |_, _| false)
                .err()
                .as_deref(),
            Some("cancelled")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

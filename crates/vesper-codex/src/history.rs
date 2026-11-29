//! Per-document version history: earlier versions of a collection's presentations and
//! playlists, kept on the Codex box when the writer replaces them ([`super::writer::Writer`]),
//! listed and restored (as a new change) over REST (`/api/v1/codex/history/...`).
//!
//! ```text
//! <data>/codex/history.json                        HistorySettings (keep, maxAgeDays,
//!                                                  minIntervalMinutes)
//! <data>/codex/collections/<id>/history/<kind>/<docId>/<version>.json
//!                                                  Stored: the document as it was, with when
//!                                                  and by whom it was replaced
//! ```
//!
//! A version is the stored file's document before a change, kept at most once per
//! `minIntervalMinutes` (the edits of one sitting make one version; a restore always keeps
//! one), the newest `keep` of them, none older than `maxAgeDays` (pruned at each new version
//! and at the writer's tick). Version IDs are the time they were kept in milliseconds since
//! the epoch, zero-padded (so they sort by name). A deleted document's history stays: the
//! trash restores the document with its ID, and its history is there again. The history is
//! not part of an export, a package or a show box's copy.

use model::{ChangeBy, DocumentKind};
use protocol::{ApiError, DocumentVersion, ErrorCode, HistorySettings, UpdateHistorySettings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The kinds with a history.
pub const KINDS: &[DocumentKind] = &[DocumentKind::Presentation, DocumentKind::PlaylistNode];

/// `<data>/codex/history.json`.
pub fn settings_path(codex_dir: &Path) -> PathBuf {
    codex_dir.join("history.json")
}

/// `<collection>/history/<kind>/<id>/`.
pub fn dir(collection_dir: &Path, kind: DocumentKind, id: uuid::Uuid) -> PathBuf {
    collection_dir
        .join("history")
        .join(crate::data::kind_dir(kind))
        .join(id.to_string())
}

/// One kept version (`<version>.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    /// When it was replaced (RFC 3339 UTC).
    pub saved_at: String,
    /// Who replaced it.
    #[serde(default)]
    pub replaced_by: ChangeBy,
    /// The document as it was stored.
    pub document: Value,
}

/// The settings stored (defaults when missing or unreadable).
pub fn load_settings(path: &Path) -> HistorySettings {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes the settings.
pub fn save_settings(path: &Path, s: &HistorySettings) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
    vesper_core::fs::write_atomic(path, &bytes)
}

/// `current` with `u` applied, checked (`400` with `field`).
pub fn updated(
    current: &HistorySettings,
    u: &UpdateHistorySettings,
) -> Result<HistorySettings, ApiError> {
    let s = HistorySettings {
        keep: u.keep.unwrap_or(current.keep),
        max_age_days: u.max_age_days.unwrap_or(current.max_age_days),
        min_interval_minutes: u
            .min_interval_minutes
            .unwrap_or(current.min_interval_minutes),
    };
    if !(1..=200).contains(&s.keep) {
        return Err(ApiError::invalid("keep", "keep is 1 to 200 versions"));
    }
    if !(1..=3650).contains(&s.max_age_days) {
        return Err(ApiError::invalid(
            "maxAgeDays",
            "maxAgeDays is 1 to 3650 days",
        ));
    }
    if s.min_interval_minutes > 1440 {
        return Err(ApiError::invalid(
            "minIntervalMinutes",
            "minIntervalMinutes is 0 to 1440 minutes",
        ));
    }
    Ok(s)
}

fn millis(t: SystemTime) -> u128 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn version_time(id: &str) -> Option<SystemTime> {
    let ms: u64 = id.split('-').next()?.parse().ok()?;
    Some(SystemTime::UNIX_EPOCH + Duration::from_millis(ms))
}

/// The version IDs in `dir`, oldest first.
fn ids(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_string();
            version_time(&id).map(|_| id)
        })
        .collect();
    out.sort();
    out
}

/// A version ID is one this module made (no path tricks).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// Keeps `old` (the stored file's bytes) as a version of the document in `dir`, unless the
/// newest version is younger than the interval (`force`: always). Returns the version kept.
pub fn keep(
    dir: &Path,
    old: &[u8],
    by: &ChangeBy,
    now: SystemTime,
    settings: &HistorySettings,
    force: bool,
) -> std::io::Result<Option<String>> {
    let Ok(document) = serde_json::from_slice::<Value>(old) else {
        return Ok(None);
    };
    let existing = ids(dir);
    if !force
        && let Some(t) = existing.last().and_then(|id| version_time(id))
        && now
            .duration_since(t)
            .is_ok_and(|age| age < Duration::from_secs(60 * settings.min_interval_minutes as u64))
    {
        return Ok(None);
    }
    let base = format!("{:013}", millis(now));
    let mut id = base.clone();
    let mut n = 1;
    while existing.contains(&id) || dir.join(format!("{id}.json")).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    let stored = Stored {
        saved_at: crate::auth::rfc3339(now, true),
        replaced_by: by.clone(),
        document,
    };
    let bytes = serde_json::to_vec(&stored).map_err(std::io::Error::other)?;
    vesper_core::fs::write_atomic(&dir.join(format!("{id}.json")), &bytes)?;
    prune(dir, settings, now)?;
    Ok(Some(id))
}

/// Drops the versions beyond `keep` (oldest first) and those older than `maxAgeDays`.
pub fn prune(dir: &Path, settings: &HistorySettings, now: SystemTime) -> std::io::Result<()> {
    let all = ids(dir);
    let max_age = Duration::from_secs(86_400 * settings.max_age_days as u64);
    let over = all.len().saturating_sub(settings.keep as usize);
    for (i, id) in all.iter().enumerate() {
        let old = version_time(id)
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > max_age);
        if i < over || old {
            match std::fs::remove_file(dir.join(format!("{id}.json"))) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
    }
    if ids(dir).is_empty() {
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

/// Prunes every document's history in a collection (the writer's tick).
pub fn prune_collection(collection_dir: &Path, settings: &HistorySettings, now: SystemTime) {
    for kind in KINDS {
        let kdir = collection_dir
            .join("history")
            .join(crate::data::kind_dir(*kind));
        for e in std::fs::read_dir(&kdir).into_iter().flatten().flatten() {
            if let Err(err) = prune(&e.path(), settings, now) {
                tracing::warn!("pruning the history in {}: {err}", e.path().display());
            }
        }
    }
}

/// The revision a stored document has (as its kind's writer computes it).
pub fn revision_of(kind: DocumentKind, doc: &Value) -> String {
    use vesper_core::change::revision;
    match kind {
        DocumentKind::Presentation => serde_json::from_value::<model::Presentation>(doc.clone())
            .map(|d| revision(&d))
            .unwrap_or_else(|_| revision(doc)),
        DocumentKind::PlaylistNode => serde_json::from_value::<model::PlaylistNode>(doc.clone())
            .map(|d| revision(&d))
            .unwrap_or_else(|_| revision(doc)),
        _ => revision(doc),
    }
}

fn summary(kind: DocumentKind, id: &str, s: &Stored, size: u64) -> DocumentVersion {
    DocumentVersion {
        id: id.to_string(),
        saved_at: s.saved_at.clone(),
        revision: revision_of(kind, &s.document),
        name: s
            .document
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        size,
        replaced_by: s.replaced_by.clone(),
    }
}

/// The versions in `dir`, newest first.
pub fn list(dir: &Path, kind: DocumentKind) -> Vec<DocumentVersion> {
    let mut out = Vec::new();
    for id in ids(dir).into_iter().rev() {
        let path = dir.join(format!("{id}.json"));
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        match serde_json::from_slice::<Stored>(&bytes) {
            Ok(s) => out.push(summary(kind, &id, &s, s_size(&s))),
            Err(e) => tracing::warn!("history version {} can't be read: {e}", path.display()),
        }
    }
    out
}

fn s_size(s: &Stored) -> u64 {
    serde_json::to_vec(&s.document)
        .map(|b| b.len() as u64)
        .unwrap_or(0)
}

/// One version with its document (`None`: no such version).
pub fn read(
    dir: &Path,
    kind: DocumentKind,
    version: &str,
) -> std::io::Result<Option<(DocumentVersion, Value)>> {
    if !valid_id(version) {
        return Ok(None);
    }
    let bytes = match std::fs::read(dir.join(format!("{version}.json"))) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let s: Stored = serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
    Ok(Some((summary(kind, version, &s, s_size(&s)), s.document)))
}

/// `400` for a kind without a history.
pub fn check_kind(kind: DocumentKind) -> Result<(), ApiError> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::BadRequest,
            "only presentations and playlists have a version history",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(name: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"id": "x", "name": name})).unwrap()
    }

    #[test]
    fn versions_are_kept_once_per_interval_bounded_and_aged_out() {
        let root = std::env::temp_dir().join(format!("codex-history-{}", uuid::Uuid::new_v4()));
        let dir = root.join("h");
        let s = HistorySettings {
            keep: 3,
            max_age_days: 2,
            min_interval_minutes: 10,
        };
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert!(keep(&dir, &doc("a"), &by, t0, &s, false).unwrap().is_some());
        // Within the interval: nothing new, unless forced.
        let t1 = t0 + Duration::from_secs(60);
        assert!(keep(&dir, &doc("b"), &by, t1, &s, false).unwrap().is_none());
        assert!(keep(&dir, &doc("b"), &by, t1, &s, true).unwrap().is_some());
        let names = |d: &Path| -> Vec<String> {
            list(d, DocumentKind::Presentation)
                .into_iter()
                .map(|v| v.name)
                .collect()
        };
        assert_eq!(names(&dir), ["b", "a"]);
        // `keep` bounds the count, oldest out first.
        for (i, n) in ["c", "d"].iter().enumerate() {
            let t = t1 + Duration::from_secs(700 * (i as u64 + 1));
            keep(&dir, &doc(n), &by, t, &s, false).unwrap();
        }
        assert_eq!(names(&dir), ["d", "c", "b"]);
        // Read back one.
        let newest = list(&dir, DocumentKind::Presentation)[0].id.clone();
        let (v, d) = read(&dir, DocumentKind::Presentation, &newest)
            .unwrap()
            .unwrap();
        assert_eq!((v.name.as_str(), d["name"].as_str()), ("d", Some("d")));
        assert!(
            read(&dir, DocumentKind::Presentation, "../x")
                .unwrap()
                .is_none()
        );
        // Three days on, all are older than two days.
        prune(&dir, &s, t1 + Duration::from_secs(3 * 86_400)).unwrap();
        assert!(names(&dir).is_empty());
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn settings_are_checked() {
        let cur = HistorySettings::default();
        assert!(
            updated(
                &cur,
                &UpdateHistorySettings {
                    keep: Some(0),
                    ..Default::default()
                }
            )
            .is_err()
        );
        let s = updated(
            &cur,
            &UpdateHistorySettings {
                min_interval_minutes: Some(0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((s.keep, s.min_interval_minutes), (20, 0));
    }
}

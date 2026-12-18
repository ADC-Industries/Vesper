//! Per-document version history: earlier versions of a collection's presentations and
//! playlists ([`KINDS`]), kept on the Codex box when the writer replaces them
//! ([`super::writer::Writer`]), listed and restored (as a new change) over REST
//! (`/api/v1/codex/history/...`). Themes, macros and libraries (shelves) ([`COPY_KINDS`]) keep
//! their earlier copies the same way, for undo ([`super::writer::StoredCopies`]: an action
//! they stored comes back as it was, after a restart too): the last [`COPIES`]`.keep` of
//! each, every replace counting (one the same as a copy already kept moves that copy up to
//! now); themes' and libraries' copies are listed and restored as versions too
//! ([`RESTORE_KINDS`]: the undo of a choice between campuses), macros' are not.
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
//!
//! A theme's, macro's or library's copies follow [`COPIES`], not the settings: the last 20, a copy at
//! every replace ([`keep_copy`]); when the document replaced is the same as a copy already
//! kept, that copy is kept again as of now instead of a second one (so the undo steps walking
//! back over old copies don't push them out, and a copy counts from the latest replace that
//! stored it, for the last 20 and for the age limit), none older than 90 days. The age limit is what clears the copies of a
//! deleted theme or macro (they stay with its ID, as a presentation's versions do, and nothing
//! else removes them); an undo never reaches that far back.

use model::{ChangeBy, DocumentKind};
use protocol::{ApiError, DocumentVersion, ErrorCode, HistorySettings, UpdateHistorySettings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The kinds with a version history (kept by the settings, listed and restored).
pub const KINDS: &[DocumentKind] = &[DocumentKind::Presentation, DocumentKind::PlaylistNode];

/// The kinds whose earlier copies are kept by [`COPIES`] (for undo); themes' and libraries'
/// are listed and restored too ([`RESTORE_KINDS`]).
pub const COPY_KINDS: &[DocumentKind] = &[
    DocumentKind::Theme,
    DocumentKind::Macro,
    DocumentKind::Library,
];

/// The kinds whose versions (or copies) the history routes list and restore: the content a
/// choice between campuses can replace ([`super::content_choices`]).
pub const RESTORE_KINDS: &[DocumentKind] = &[
    DocumentKind::Presentation,
    DocumentKind::PlaylistNode,
    DocumentKind::Theme,
    DocumentKind::Library,
];

/// How the copies of the [`COPY_KINDS`] are kept: the last 20, every replace (one the same as a
/// copy already kept moves that copy up to now: [`keep_copy`]), none older than 90 days (fixed,
/// whatever the settings).
pub const COPIES: HistorySettings = HistorySettings {
    keep: 20,
    max_age_days: 90,
    min_interval_minutes: 0,
};

/// Whether the writer keeps the copies a change of `kind` replaces (a history or copies).
pub fn kept(kind: DocumentKind) -> bool {
    KINDS.contains(&kind) || COPY_KINDS.contains(&kind)
}

/// How a document of `kind` keeps its copies: `settings` for the [`KINDS`], [`COPIES`] for
/// the [`COPY_KINDS`].
pub fn rules(kind: DocumentKind, settings: &HistorySettings) -> &HistorySettings {
    if COPY_KINDS.contains(&kind) {
        &COPIES
    } else {
        settings
    }
}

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
    /// The revision ([`vesper_core::change::revision`]) of `document` without its last-change
    /// time ([`compared`]), written before it so [`keep_copy`] compares copies without reading
    /// their documents.
    #[serde(default)]
    pub document_hash: String,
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
    let id = store(dir, &existing, document, by, now)?;
    prune(dir, settings, now)?;
    Ok(Some(id))
}

/// Writes `document` into `dir` as a version kept `now` by `by` (a new ID, never one of
/// `existing`'s). Returns its ID.
fn store(
    dir: &Path,
    existing: &[String],
    document: Value,
    by: &ChangeBy,
    now: SystemTime,
) -> std::io::Result<String> {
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
        document_hash: vesper_core::change::revision(&compared(&document)),
        document,
    };
    let bytes = serde_json::to_vec(&stored).map_err(std::io::Error::other)?;
    vesper_core::fs::write_atomic(&dir.join(format!("{id}.json")), &bytes)?;
    Ok(id)
}

/// Keeps `old` (the stored file's bytes) as a copy of a [`COPY_KINDS`] document in `dir` by
/// [`COPIES`]. When a copy already kept holds the same document (when and by whom it was
/// replaced aside), that copy is kept again as of now in its place, so the count stays the
/// same: an undo walking back replaces the document with copies it already has, and those must
/// not push the older copies out; and the copy counts from this replace, for the last 20 and
/// the 90 days, as a new one would. Copies are compared by their `documentHash` first; only one
/// with the same hash is read in full. The document's last-change time (`modifiedAt`) doesn't
/// count: every edit moves it, an undo's too, so an undo's copy would otherwise never be the
/// same as the one it walks back to. Returns the copy kept.
pub fn keep_copy(
    dir: &Path,
    old: &[u8],
    by: &ChangeBy,
    now: SystemTime,
) -> std::io::Result<Option<String>> {
    let Ok(document) = serde_json::from_slice::<Value>(old) else {
        return Ok(None);
    };
    let content = compared(&document);
    let hash = vesper_core::change::revision(&content);
    let same = version_paths(dir)
        .into_iter()
        .find(|p| same_copy(p, &hash, &content));
    let id = store(dir, &ids(dir), document, by, now)?;
    if let Some(p) = same {
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    prune(dir, &COPIES, now)?;
    Ok(Some(id))
}

/// A document as copies are compared: without its last-change time (`modifiedAt`).
fn compared(document: &Value) -> std::borrow::Cow<'_, Value> {
    match document {
        Value::Object(o) if o.contains_key("modifiedAt") => {
            let mut o = o.clone();
            o.remove("modifiedAt");
            std::borrow::Cow::Owned(Value::Object(o))
        }
        _ => std::borrow::Cow::Borrowed(document),
    }
}

/// Whether the copy at `path` holds `content` (a document as [`compared`], its revision
/// `hash`): its stored hash read first (the document skipped, not built), the document compared
/// only when that matches.
fn same_copy(path: &Path, hash: &str, content: &Value) -> bool {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Head {
        #[serde(default)]
        document_hash: String,
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    serde_json::from_slice::<Head>(&bytes).is_ok_and(|h| h.document_hash == hash)
        && serde_json::from_slice::<Stored>(&bytes)
            .is_ok_and(|s| *compared(&s.document) == *content)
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

/// Prunes every document's history (and theme's and macro's copies) in a collection (the
/// writer's tick, and new settings).
pub fn prune_collection(collection_dir: &Path, settings: &HistorySettings, now: SystemTime) {
    for kind in KINDS.iter().chain(COPY_KINDS) {
        let kdir = collection_dir
            .join("history")
            .join(crate::data::kind_dir(*kind));
        for e in std::fs::read_dir(&kdir).into_iter().flatten().flatten() {
            if let Err(err) = prune(&e.path(), rules(*kind, settings), now) {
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

/// When the oldest version kept in `dir` was kept (a document's earliest known time, for the
/// lists' "Date added" of documents without a creation time of their own).
pub fn first_kept(dir: &Path) -> Option<SystemTime> {
    ids(dir).iter().filter_map(|id| version_time(id)).min()
}

/// The kept versions' files in `dir`, newest first (read one by one with [`document_at`]).
pub fn version_paths(dir: &Path) -> Vec<PathBuf> {
    ids(dir)
        .into_iter()
        .rev()
        .map(|id| dir.join(format!("{id}.json")))
        .collect()
}

/// The document of the kept version at `path` (`None`: gone or unreadable).
pub fn document_at(path: &Path) -> Option<Value> {
    let b = std::fs::read(path).ok()?;
    serde_json::from_slice::<Stored>(&b)
        .ok()
        .map(|s| s.document)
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

/// `400` for a kind the history routes don't list or restore.
pub fn check_kind(kind: DocumentKind) -> Result<(), ApiError> {
    if RESTORE_KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::BadRequest,
            "only presentations, playlists, themes and libraries have a version history",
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
    fn theme_and_macro_copies_keep_the_last_20_whatever_the_settings() {
        for kind in COPY_KINDS {
            // Themes' and libraries' copies are listed and restored (a choice's Undo);
            // macros' are for undo only.
            assert_eq!(
                check_kind(*kind).is_ok(),
                RESTORE_KINDS.contains(kind),
                "versions REST for {kind:?}"
            );
            assert!(kept(*kind));
        }
        assert!(check_kind(DocumentKind::Macro).is_err());
        assert!(check_kind(DocumentKind::Theme).is_ok());
        assert!(check_kind(DocumentKind::Library).is_ok());
        assert!(!kept(DocumentKind::Timer));
        let root = std::env::temp_dir().join(format!("codex-copies-{}", uuid::Uuid::new_v4()));
        let col = root.join("collection");
        let id = uuid::Uuid::new_v4();
        let theme = dir(&col, DocumentKind::Theme, id);
        let song = dir(&col, DocumentKind::Presentation, id);
        // Settings that would keep one version per 10 minutes, at most 2: not for copies.
        let s = HistorySettings {
            keep: 2,
            max_age_days: 1,
            min_interval_minutes: 10,
        };
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for i in 0..25u64 {
            let now = t0 + Duration::from_secs(i);
            let r = rules(DocumentKind::Theme, &s);
            let kept = keep(&theme, &doc(&format!("t{i}")), &by, now, r, false).unwrap();
            assert!(kept.is_some(), "every replace counts ({i})");
            keep(
                &song,
                &doc(&format!("p{i}")),
                &by,
                now,
                rules(DocumentKind::Presentation, &s),
                false,
            )
            .unwrap();
        }
        let names = |d: &Path| -> Vec<String> {
            version_paths(d)
                .iter()
                .filter_map(|p| document_at(p))
                .map(|v| v["name"].as_str().unwrap().to_string())
                .collect()
        };
        let want: Vec<String> = (5..25).rev().map(|i| format!("t{i}")).collect();
        assert_eq!(names(&theme), want, "the last 20, newest first");
        assert_eq!(names(&song), ["p0"], "a presentation follows the settings");
        // The tick prunes copies by COPIES too: two days on, the settings' age would clear
        // them all; 91 days on they go.
        prune_collection(&col, &s, t0 + Duration::from_secs(2 * 86_400));
        assert_eq!(names(&theme).len(), 20);
        assert!(names(&song).is_empty());
        prune_collection(&col, &s, t0 + Duration::from_secs(91 * 86_400));
        assert!(names(&theme).is_empty());
        assert!(!theme.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn copy_names(d: &Path) -> Vec<String> {
        version_paths(d)
            .iter()
            .filter_map(|p| document_at(p))
            .map(|v| v["name"].as_str().unwrap().to_string())
            .collect()
    }

    /// Review 7 and 8: a copy the same as one already kept isn't kept twice, so the undo steps
    /// that walk back over earlier edits don't push the oldest copies out; that copy is kept
    /// again as of now instead.
    #[test]
    fn a_copy_the_same_as_one_kept_is_kept_again_as_of_now() {
        let root = std::env::temp_dir().join(format!("codex-copies-{}", uuid::Uuid::new_v4()));
        let theme = dir(&root, DocumentKind::Theme, uuid::Uuid::new_v4());
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let at = |i: u64| t0 + Duration::from_secs(i);
        // 15 edits: t0 … t14 replaced; t15 is current.
        for i in 0..15u64 {
            assert!(
                keep_copy(&theme, &doc(&format!("t{i}")), &by, at(i))
                    .unwrap()
                    .is_some()
            );
        }
        // Undo all the way back: t15 is new, t14 … t1 were kept already and move up.
        for i in (1..=15u64).rev() {
            assert!(
                keep_copy(&theme, &doc(&format!("t{i}")), &by, at(130 - i))
                    .unwrap()
                    .is_some()
            );
        }
        let names = copy_names(&theme);
        assert_eq!(names.len(), 16, "one copy each");
        assert_eq!(names[0], "t1", "the latest replace is the newest copy");
        assert_eq!(
            names.last().map(String::as_str),
            Some("t0"),
            "the oldest copy stays"
        );
        // The same content serialized differently is the same copy.
        let spaced = br#"{ "name" : "t3", "id" : "x" }"#;
        assert!(keep_copy(&theme, spaced, &by, at(200)).unwrap().is_some());
        let names = copy_names(&theme);
        assert_eq!(names.len(), 16);
        assert_eq!(names[0], "t3");
        assert_eq!(names.iter().filter(|n| *n == "t3").count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 8: the review's scenario. A replace that matches the oldest copy (a delete right
    /// after undoing back to the start) keeps that copy as of now, so five later edits don't
    /// push it out and the undo back to it still finds it.
    #[test]
    fn a_matched_copy_counts_from_the_latest_replace() {
        let root = std::env::temp_dir().join(format!("codex-copies-{}", uuid::Uuid::new_v4()));
        let theme = dir(&root, DocumentKind::Theme, uuid::Uuid::new_v4());
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let at = |i: u64| t0 + Duration::from_secs(i);
        // S0 … S14 replaced by 15 edits, then 15 undos back to S0 (S15 … S1 replaced).
        for i in 0..15u64 {
            keep_copy(&theme, &doc(&format!("s{i}")), &by, at(i)).unwrap();
        }
        for i in (1..=15u64).rev() {
            keep_copy(&theme, &doc(&format!("s{i}")), &by, at(130 - i)).unwrap();
        }
        // The delete replaces S0, the same as the oldest copy.
        keep_copy(&theme, &doc("s0"), &by, at(200)).unwrap();
        // Five more edits: 21 replaces' worth of copies, one goes.
        for i in 0..5u64 {
            keep_copy(&theme, &doc(&format!("e{i}")), &by, at(300 + i)).unwrap();
        }
        let names = copy_names(&theme);
        assert_eq!(names.len(), 20);
        assert!(
            names.contains(&"s0".to_string()),
            "S0 is still kept: {names:?}"
        );
        assert!(
            !names.contains(&"s15".to_string()),
            "the oldest replace went"
        );
        // The 90 days count from the latest replace too: S0 replaced again on day 89 stays
        // past day 90 of its first copy, while copies not replaced since go.
        let day = |d: u64| t0 + Duration::from_secs(d * 86_400);
        keep_copy(&theme, &doc("s0"), &by, day(89)).unwrap();
        prune(&theme, &COPIES, day(91)).unwrap();
        assert_eq!(copy_names(&theme), ["s0"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 8: copies are compared by their stored hash, and only a copy whose hash matches
    /// is compared in full (so a copy whose hash matches but whose document doesn't isn't
    /// taken for the same).
    #[test]
    fn copies_are_compared_by_hash_first() {
        let root = std::env::temp_dir().join(format!("codex-copies-{}", uuid::Uuid::new_v4()));
        let theme = dir(&root, DocumentKind::Theme, uuid::Uuid::new_v4());
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let a = keep_copy(&theme, &doc("a"), &by, t0).unwrap().unwrap();
        let path = theme.join(format!("{a}.json"));
        let stored: Stored = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            stored.document_hash,
            vesper_core::change::revision(&stored.document)
        );
        // The hash is written before the document.
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.find("documentHash").unwrap() < text.find("\"document\"").unwrap());
        // A copy with another document under the hash of "b" isn't the same as "b".
        let forged = Stored {
            document_hash: vesper_core::change::revision(
                &serde_json::json!({"id": "x", "name": "b"}),
            ),
            ..stored
        };
        std::fs::write(&path, serde_json::to_vec(&forged).unwrap()).unwrap();
        keep_copy(&theme, &doc("b"), &by, t0 + Duration::from_secs(1)).unwrap();
        assert_eq!(copy_names(&theme), ["b", "a"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Main check #24: the server stamps a theme's `modifiedAt` on every edit, an undo's too; a
    /// copy differing only in that time is still the same copy (kept again as of now, the count
    /// unchanged), so an undo walking back doesn't push the older copies out.
    #[test]
    fn copies_differing_only_in_their_change_time_are_the_same() {
        let root = std::env::temp_dir().join(format!("codex-copies-{}", uuid::Uuid::new_v4()));
        let theme = dir(&root, DocumentKind::Theme, uuid::Uuid::new_v4());
        let by = ChangeBy::default();
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let at = |name: &str, when: &str| {
            serde_json::to_vec(&serde_json::json!({"id": "x", "name": name, "modifiedAt": when}))
                .unwrap()
        };
        keep_copy(&theme, &at("a", "2027-01-15T08:00:00Z"), &by, t0).unwrap();
        keep_copy(
            &theme,
            &at("b", "2027-01-15T08:00:01Z"),
            &by,
            t0 + Duration::from_secs(1),
        )
        .unwrap();
        // "a" again, changed later: the same copy, kept again as of now.
        keep_copy(
            &theme,
            &at("a", "2027-01-15T08:00:02Z"),
            &by,
            t0 + Duration::from_secs(2),
        )
        .unwrap();
        // (Newest first.)
        assert_eq!(copy_names(&theme), ["a", "b"]);
        let newest = version_paths(&theme).remove(0);
        assert_eq!(
            document_at(&newest).unwrap()["modifiedAt"],
            "2027-01-15T08:00:02Z",
            "the copy kept is the newer one"
        );
        // Another name is another copy, whatever the time.
        keep_copy(
            &theme,
            &at("c", "2027-01-15T08:00:02Z"),
            &by,
            t0 + Duration::from_secs(3),
        )
        .unwrap();
        assert_eq!(copy_names(&theme), ["c", "a", "b"]);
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

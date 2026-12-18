//! When a library document was made and last changed, for the lists' "Date added" and "Date
//! changed" sorts (`createdAt` / `modifiedAt` in `PresentationSummary`, `ThemeSummary`,
//! `PlaylistTreeNode`, `CollectionMedia` and props).
//!
//! The document's own times come first (the server stamps them: [`crate::content`],
//! [`crate::showdocs`]). A document from before they were kept has its file's instead:
//! - made: the earliest of its first kept version (the Codex's history, on the Codex box) and
//!   its file's last write;
//! - changed: its file's last write.
//!
//! Only documents without times of their own cost anything: a look at their file's metadata on
//! each list request, and a read of their history folder the first time only. That read is kept
//! in memory per document file and read again only when the file's last write changes (a write
//! by this server or a sync), so a list of N old documents reads N history folders once per
//! server run, not on every load.

use model::DocumentKind;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

/// A document's times (RFC 3339 UTC).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Times {
    /// Made.
    pub created: Option<String>,
    /// Last change.
    pub modified: Option<String>,
}

/// The times of document `id` of `kind` in the collection at `root`: `own_created` and
/// `own_modified` (the document's own) when set, else its files' (see the module docs; the
/// server-wide [`DocTimes`]).
pub fn times(
    root: &Path,
    kind: DocumentKind,
    id: uuid::Uuid,
    own_created: Option<&str>,
    own_modified: Option<&str>,
) -> Times {
    static CACHE: LazyLock<DocTimes> = LazyLock::new(DocTimes::default);
    CACHE.times(root, kind, id, own_created, own_modified)
}

/// What a history folder said, for one document file.
#[derive(Clone, Copy)]
struct Seen {
    /// The file's last write when the folder was read (`None`: no file then).
    written: Option<SystemTime>,
    /// Its oldest kept version then.
    first: Option<SystemTime>,
}

/// The documents' first kept versions, read once per document file and again only when that
/// file's last write changes. Keyed by the document's file path, so collections (and servers in
/// one test process) never share an entry.
#[derive(Default)]
pub struct DocTimes {
    seen: Mutex<HashMap<PathBuf, Seen>>,
    /// History folders read so far (tests).
    history_reads: AtomicUsize,
}

impl DocTimes {
    /// As [`times`], with this cache.
    pub fn times(
        &self,
        root: &Path,
        kind: DocumentKind,
        id: uuid::Uuid,
        own_created: Option<&str>,
        own_modified: Option<&str>,
    ) -> Times {
        if let (Some(c), Some(m)) = (own_created, own_modified) {
            return Times {
                created: Some(c.to_string()),
                modified: Some(m.to_string()),
            };
        }
        let file = root
            .join("portable")
            .join(crate::data::kind_dir(kind))
            .join(format!("{id}.json"));
        let written = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        let modified = own_modified
            .map(str::to_string)
            .or_else(|| written.map(stamp));
        let created = own_created.map(str::to_string).or_else(|| {
            let first =
                self.first_version(file, written, || vesper_codex::history::dir(root, kind, id));
            [first, written].into_iter().flatten().min().map(stamp)
        });
        Times { created, modified }
    }

    /// The oldest kept version of the document in `file`, last written at `written`: the
    /// remembered answer while the file's last write is the same, else its history folder's.
    fn first_version(
        &self,
        file: PathBuf,
        written: Option<SystemTime>,
        dir: impl FnOnce() -> PathBuf,
    ) -> Option<SystemTime> {
        let seen = |m: &HashMap<PathBuf, Seen>| {
            m.get(&file)
                .filter(|s| s.written == written)
                .map(|s| s.first)
        };
        if let Some(first) = seen(&crate::lock(&self.seen)) {
            return first;
        }
        // Read outside the lock: other requests' documents don't wait on this folder.
        self.history_reads.fetch_add(1, Ordering::Relaxed);
        let first = vesper_codex::history::first_kept(&dir());
        crate::lock(&self.seen).insert(file, Seen { written, first });
        first
    }

    /// History folders read so far.
    #[cfg(test)]
    fn history_reads(&self) -> usize {
        self.history_reads.load(Ordering::Relaxed)
    }
}

fn stamp(t: SystemTime) -> String {
    crate::auth::rfc3339(t, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write_doc(root: &Path, kind: DocumentKind, id: uuid::Uuid) -> PathBuf {
        let dir = root.join("portable").join(crate::data::kind_dir(kind));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{id}.json"));
        std::fs::write(&file, "{}").unwrap();
        file
    }

    #[test]
    fn own_times_first_then_the_files() {
        let d = Dir(std::env::temp_dir().join(format!("doc-times-{}", uuid::Uuid::new_v4())));
        let root = &d.0;
        let id = uuid::Uuid::new_v4();
        let file = write_doc(root, DocumentKind::Theme, id);
        let written = stamp(std::fs::metadata(&file).unwrap().modified().unwrap());

        // The document's own.
        let own = times(
            root,
            DocumentKind::Theme,
            id,
            Some("2026-01-02T03:04:05Z"),
            Some("2026-02-03T04:05:06Z"),
        );
        assert_eq!(own.created.as_deref(), Some("2026-01-02T03:04:05Z"));
        assert_eq!(own.modified.as_deref(), Some("2026-02-03T04:05:06Z"));

        // None of its own: the file's last write for both.
        let old = times(root, DocumentKind::Theme, id, None, None);
        assert_eq!(old.created.as_deref(), Some(written.as_str()));
        assert_eq!(old.modified.as_deref(), Some(written.as_str()));

        // A kept version older than the file: made then. Versions are kept when the document is
        // written, so its file's last write moves too (the read history is remembered until
        // then: [`DocTimes`]).
        let hist = vesper_codex::history::dir(root, DocumentKind::Theme, id);
        std::fs::create_dir_all(&hist).unwrap();
        // 2026-03-01T00:00:00Z, and a later one.
        std::fs::write(hist.join("1772323200000.json"), "{}").unwrap();
        std::fs::write(hist.join("1772409600000.json"), "{}").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        let with_history = times(
            root,
            DocumentKind::Theme,
            id,
            None,
            Some("2026-12-01T00:00:00Z"),
        );
        assert_eq!(
            with_history.created.as_deref(),
            Some("2026-03-01T00:00:00Z")
        );
        assert_eq!(
            with_history.modified.as_deref(),
            Some("2026-12-01T00:00:00Z")
        );

        // No file at all (another box's copy not here yet): nothing known.
        let gone = times(root, DocumentKind::Prop, uuid::Uuid::new_v4(), None, None);
        assert_eq!(gone, Times::default());
    }

    #[test]
    fn history_read_once_per_document_until_its_file_changes() {
        let d = Dir(std::env::temp_dir().join(format!("doc-times-{}", uuid::Uuid::new_v4())));
        let root = &d.0;
        let cache = DocTimes::default();
        let kind = DocumentKind::Presentation;
        let ids: Vec<uuid::Uuid> = (0..5).map(|_| uuid::Uuid::new_v4()).collect();
        let files: Vec<PathBuf> = ids.iter().map(|&id| write_doc(root, kind, id)).collect();
        let hist = vesper_codex::history::dir(root, kind, ids[0]);
        std::fs::create_dir_all(&hist).unwrap();
        std::fs::write(hist.join("1772323200000.json"), "{}").unwrap();
        let list = |cache: &DocTimes| -> Vec<Times> {
            ids.iter()
                .map(|&id| cache.times(root, kind, id, None, None))
                .collect()
        };

        // The first listing reads every document's history folder once.
        let first = list(&cache);
        assert_eq!(cache.history_reads(), ids.len());
        assert_eq!(first[0].created.as_deref(), Some("2026-03-01T00:00:00Z"));

        // Listing again, many times, reads none.
        for _ in 0..10 {
            assert_eq!(list(&cache), first);
        }
        assert_eq!(cache.history_reads(), ids.len());

        // Documents with their own times never read one.
        for &id in &ids {
            cache.times(
                root,
                kind,
                id,
                Some("2026-01-01T00:00:00Z"),
                Some("2026-01-02T00:00:00Z"),
            );
        }
        assert_eq!(cache.history_reads(), ids.len());

        // A write to one document (its file's last write moves): that one folder again, once.
        let later = SystemTime::now() + Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&files[1])
            .unwrap()
            .set_modified(later)
            .unwrap();
        let after = list(&cache);
        assert_eq!(cache.history_reads(), ids.len() + 1);
        assert_eq!(after[1].modified.as_deref(), Some(stamp(later).as_str()));
        assert_eq!(after[0], first[0]);
        list(&cache);
        assert_eq!(cache.history_reads(), ids.len() + 1);

        // A document whose file is gone and comes back is read again then, not before.
        let new_id = uuid::Uuid::new_v4();
        assert_eq!(
            cache.times(root, kind, new_id, None, None),
            Times::default()
        );
        assert_eq!(
            cache.times(root, kind, new_id, None, None),
            Times::default()
        );
        assert_eq!(cache.history_reads(), ids.len() + 2);
        write_doc(root, kind, new_id);
        assert!(
            cache
                .times(root, kind, new_id, None, None)
                .created
                .is_some()
        );
        assert_eq!(cache.history_reads(), ids.len() + 3);
    }
}

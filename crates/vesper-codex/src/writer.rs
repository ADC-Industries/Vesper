//! The Codex writer: the one serialized path of every collection write.
//!
//! Each write holds the writer's lock from start to end: **plan** (against the collection's
//! current documents, no side effects: the server's content and show-document plans),
//! **persist** ([`crate::store::apply`], atomic, never over a newer schema), **swap** the new
//! documents in, then **notify** (`documentChanged` with the collection, `codexChanged`). For
//! this box's active collection the swap is the show actor's
//! ([`super::CollectionUpdate`]: the show follows the edit, as content edits always
//! did); for any other collection it is the Codex state's. Collection CRUD and this box's
//! assignment go through the same lock, and so does a reload from disk ([`Writer::reload`]), so
//! nothing changes a collection between a plan and its swap.
//!
//! Every document added, changed or removed is appended to its collection's change log
//! ([`super::log`], with who did it) once it is on disk. A deleted document goes to the trash
//! ([`super::trash`]) before it is deleted; restoring recreates it with its ID, through the
//! same path as any other write.

use super::log::{self, LogState, NewChange};
use super::trash::{self, Trash};
use crate::Shared;
use crate::data::{ChangeEvent, CollectionContent, ContentChange, DocHashes};
use crate::store::{DocWrite, StoreError};
use crate::{CollectionUpdate, Show};
use crate::{LoadedCollection, write_doc};
use model::{
    AssetLocation, ChangeBy, Collection, CollectionId, DocChange, Document, DocumentKind,
    TrashEntry, sort_key_between,
};
use protocol::{
    ApiError, CodexPart, CodexStatus, CollectionChanges, CollectionCounts, CollectionSummary,
    CreateCollection, DeletedCollection, DocumentChange, ErrorCode, ServerMessage, TrashItem,
    TrashPurged, TrashRestored, UpdateCollection,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use vesper_core::change::{ConfigError, check_revision, revision};

/// Longest collection name, characters.
pub const MAX_NAME: usize = 200;
/// Longest collection description, characters.
pub const MAX_DESCRIPTION: usize = 2000;

/// The Codex writer (one per server, [`super::Server::codex_writer`]).
pub struct Writer {
    lock: tokio::sync::Mutex<()>,
    /// Each collection's change log, once used (changed only under `lock`).
    logs: Mutex<HashMap<CollectionId, LogState>>,
    /// The trash's index, oldest first, once read (changed only under `lock`).
    trash: Mutex<Option<Vec<TrashEntry>>>,
    /// Changes on disk that neither reached a collection's change log nor could be noted as
    /// pending (a full disk): appended first at its next append.
    unlogged: Mutex<HashMap<CollectionId, Vec<(NewChange, ChangeBy)>>>,
    /// The version history's settings, once read ([`super::history`]).
    history: Mutex<Option<protocol::HistorySettings>>,
    /// Who may back up a collection and import packages, once read ([`super::package`]).
    packages: Mutex<Option<protocol::PackageSettings>>,
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

/// Media documents to write in one collection ([`Writer::media`]): each replaces the document
/// with its ID, or adds it.
#[derive(Clone, Debug, Default)]
pub struct MediaPlan {
    /// Media assets.
    pub assets: Vec<model::MediaAsset>,
    /// Media bins.
    pub bins: Vec<model::MediaBin>,
}

/// A planned change of one collection's documents.
pub struct Planned {
    /// Files to write / delete, in order.
    pub writes: Vec<DocWrite>,
    /// The change, for the show (the active collection) or the Codex state.
    pub update: CollectionUpdate,
    /// `documentChanged` events once applied.
    pub events: Vec<ChangeEvent>,
    /// Documents it deletes, for the trash (the main one first, then a folder's subtree).
    pub trashed: Option<(DocumentKind, Vec<Value>)>,
    /// The trash entry's ID for `trashed` (`None`: a new one), told in the delete's answer.
    pub trash_id: Option<uuid::Uuid>,
    /// What the delete moved out of the folder or bin, kept with its trash entry.
    pub moved: Option<model::MovedContents>,
    /// A document it creates with a given ID (a restore or an undo): out of the trash.
    pub recreated: Option<uuid::Uuid>,
    /// Keep the replaced versions in the history even within its interval (a restore).
    pub force_history: bool,
}

impl Planned {
    /// A change that trashes and recreates nothing.
    pub fn new(writes: Vec<DocWrite>, update: CollectionUpdate, events: Vec<ChangeEvent>) -> Self {
        Planned {
            writes,
            update,
            events,
            trashed: None,
            trash_id: None,
            moved: None,
            recreated: None,
            force_history: false,
        }
    }
}

fn doc_change(c: DocumentChange) -> DocChange {
    match c {
        DocumentChange::Added => DocChange::Added,
        DocumentChange::Changed => DocChange::Changed,
        DocumentChange::Removed => DocChange::Removed,
    }
}

fn join_err(e: tokio::task::JoinError) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

fn err(code: ErrorCode, msg: impl Into<String>) -> ConfigError {
    ApiError::new(code, msg).into()
}

fn now() -> String {
    crate::auth::rfc3339(std::time::SystemTime::now(), true)
}

fn store_error(e: StoreError) -> ApiError {
    match e {
        StoreError::TooNew(m) => ApiError::new(ErrorCode::Conflict, m),
        StoreError::Io(e) => ApiError::new(ErrorCode::Internal, format!("saving failed: {e:#}")),
    }
}

/// `content` with a change applied (for a collection that isn't active).
fn applied(content: &CollectionContent, update: &CollectionUpdate) -> CollectionContent {
    match update {
        CollectionUpdate::Content(change) => content.with_change(change),
        CollectionUpdate::ShowDocs {
            timers,
            props,
            messages,
            stage_layouts,
        } => content.with_show_docs(
            timers.clone(),
            props.clone(),
            messages.clone(),
            stage_layouts.clone(),
        ),
        CollectionUpdate::Actions {
            macros,
            clear_groups,
        } => content.with_actions(macros.clone(), clear_groups.clone()),
        CollectionUpdate::Transept { scenes, titles } => {
            content.with_transept(scenes.clone(), titles.clone())
        }
        CollectionUpdate::Switch(_) => content.clone(),
        CollectionUpdate::Mirror(c) => (**c).clone(),
    }
}

/// Content writes are taken on this box: it hosts the Codex. A show box forwards its content
/// writes to the site's Codex ([`super::write_through`]); anything else that would write here
/// answers `503 unavailable`; its own Codex, dormant, is read only.
pub fn writable(sh: &Shared) -> Result<(), ApiError> {
    match sh.codex().config.role {
        model::CodexRole::Host => Ok(()),
        model::CodexRole::Client => Err(ApiError::new(
            ErrorCode::Unavailable,
            "this box shows a copy of the site's Codex: this change is made on the site's server (the box that holds the Codex)",
        )),
        model::CodexRole::Dormant => Err(ApiError::new(
            ErrorCode::Unavailable,
            "this box's own Codex is dormant while the site's collection is copied: edit on the site's server",
        )),
        model::CodexRole::Unknown => Err(ApiError::new(
            ErrorCode::Unavailable,
            "this box's Codex role comes from a newer server: edits are refused",
        )),
    }
}

tokio::task_local! {
    /// A show box's forwarded write ([`super::write_through::execute`]): by when the route
    /// must have the writer, or it is refused. The box stops waiting soon after (its validity,
    /// counted from the request's arrival), and a write it gave up on must not be applied
    /// later (only the transit isn't seen: its retry then gets the first answer, by id); a long
    /// job that queued meanwhile (an import, an export) must not slip in ahead and hold the
    /// write past that.
    pub(crate) static WRITER_DEADLINE: tokio::time::Instant;
}

/// A forwarded write didn't get the writer in time.
pub fn busy() -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        "the site's server is busy with a long job (an import or export): nothing was changed, try again in a minute",
    )
}

/// A collection's earlier stored copies of its documents, for a change being planned
/// ([`Writer::change`]): a document's kept history versions ([`super::history`]: a
/// presentation's or playlist's versions, a theme's or macro's last 20 copies, kept for this
/// only) and its trash entries. Read when asked (the server
/// asks only when an action a change stores fails a check, to let one the document stored
/// before come back as it was), one copy at a time: the reader stops at the first copy that
/// holds the action. The files are read with [`tokio::task::block_in_place`] on the
/// multi-threaded runtime, so the runtime's other tasks move on meanwhile.
pub struct StoredCopies<'a> {
    writer: &'a Writer,
    sh: &'a Shared,
    collection: CollectionId,
}

/// Runs `f`, a blocking file read, telling the runtime first (on its multi-threaded flavour;
/// elsewhere, as in a test's current-thread runtime, it just runs).
fn blocking<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(f)
        }
        _ => f(),
    }
}

/// The trash entries (IDs) of document `id` of `kind` in `collection`, newest first: the
/// index is appended to at each delete, so its newest are last.
fn trash_entries_of<'e>(
    index: impl DoubleEndedIterator<Item = &'e TrashEntry>,
    collection: CollectionId,
    kind: DocumentKind,
    id: uuid::Uuid,
) -> Vec<uuid::Uuid> {
    index
        .rev()
        .filter(|e| e.collection == collection && e.kind == kind && e.doc_id == id)
        .map(|e| e.id)
        .collect()
}

impl<'a> StoredCopies<'a> {
    /// The earlier stored copies of document `id` of `kind` (JSON as stored), newest history
    /// version first, then its trash entries; each read when the iterator gets to it.
    pub fn of(&self, kind: DocumentKind, id: uuid::Uuid) -> Box<dyn Iterator<Item = Value> + 'a> {
        let (writer, sh, collection) = (self.writer, self.sh, self.collection);
        let dir = super::history::kept(kind)
            .then(|| super::history::dir(&sh.codex().layout.collection(collection), kind, id));
        let mut versions: Option<std::vec::IntoIter<PathBuf>> = None;
        let history = std::iter::from_fn(move || {
            let dir = dir.as_ref()?;
            let versions = versions
                .get_or_insert_with(|| blocking(|| super::history::version_paths(dir)).into_iter());
            versions.find_map(|p| blocking(|| super::history::document_at(&p)))
        });
        let trash = std::iter::once(()).flat_map(move |()| {
            // The index is read from disk on first use.
            let entries: Vec<uuid::Uuid> = blocking(|| {
                trash_entries_of(
                    writer.trash_index(sh).iter().flatten(),
                    collection,
                    kind,
                    id,
                )
            });
            let trash = writer.trash_dir(sh);
            entries
                .into_iter()
                .filter_map(move |e| blocking(|| trash.get(e).ok()).and_then(|t| t.document))
        });
        Box::new(history.chain(trash))
    }
}

impl Writer {
    /// Holds the writer (no write runs meanwhile): a show box swaps its copy in.
    pub async fn exclusive(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }

    /// Takes the writer for a write: within a forwarded write's [`WRITER_DEADLINE`] (else
    /// [`busy`]), otherwise as long as it takes.
    async fn hold(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, ApiError> {
        match WRITER_DEADLINE.try_with(|d| *d) {
            // Past the deadline the box has stopped waiting: refused even with the writer free
            // (`timeout_at` would still hand out a free lock), after slow work before this (E04-3).
            Ok(d) if tokio::time::Instant::now() >= d => Err(busy()),
            Ok(d) => tokio::time::timeout_at(d, self.lock.lock())
                .await
                .map_err(|_| busy()),
            Err(_) => Ok(self.lock.lock().await),
        }
    }

    /// A collection's change log's newest position (from the writer's state, else its file).
    pub fn head(&self, sh: &Shared, collection: CollectionId) -> u64 {
        if let Some(st) = crate::lock(&self.logs).get(&collection) {
            return st.head;
        }
        log::state(&log::path(&sh.codex().layout.collection(collection)))
            .map(|s| s.head)
            .unwrap_or(0)
    }

    /// A writer.
    pub fn new() -> Writer {
        Writer {
            lock: tokio::sync::Mutex::new(()),
            logs: Mutex::new(HashMap::new()),
            trash: Mutex::new(None),
            unlogged: Mutex::new(HashMap::new()),
            history: Mutex::new(None),
            packages: Mutex::new(None),
        }
    }

    /// `reloadData`: reloads the data folder (the box's documents and every collection) while
    /// holding the writer, and logs what changed on disk in each collection (`by`: `reload`).
    pub async fn reload(&self, sh: &Arc<Shared>, show: &dyn Show) -> Result<u64, ApiError> {
        let _w = self.lock.lock().await;
        self.reload_locked(sh, show).await
    }

    async fn reload_locked(&self, sh: &Arc<Shared>, show: &dyn Show) -> Result<u64, ApiError> {
        let host_before = sh.codex_is_host();
        let hashes = |sh: &Shared| -> HashMap<CollectionId, DocHashes> {
            sh.codex()
                .collections
                .iter()
                .filter_map(|c| {
                    let id = c.collection.id;
                    Some((id, sh.collection_content(id)?.hashes.clone()))
                })
                .collect()
        };
        let before = hashes(sh);
        let revision = show.reload_data().await?;
        sh.library().marks_due();
        if !host_before || !sh.codex_is_host() {
            // (A show box, or the role changed: the changes aren't this Codex's.)
            return Ok(revision);
        }
        let after = hashes(sh);
        let by = ChangeBy {
            client: "reload".into(),
            client_id: None,
            machine: sh.auth().identity().id.to_string(),
        };
        for (id, new) in &after {
            let Some(old) = before.get(id) else { continue };
            let changes: Vec<NewChange> = diff(old, new)
                .into_iter()
                .map(|(kind, doc, change)| NewChange {
                    kind,
                    id: doc,
                    change: doc_change(change),
                    revision: None,
                })
                .collect();
            self.log(sh, *id, changes, &by).await;
        }
        Ok(revision)
    }

    /// A change of this box's active collection's documents (a show box's forwarded request:
    /// of the collection it shows), planned by `plan` against the collection's current
    /// documents under the writer's lock: content edits and timers, messages, props and stage
    /// layouts, planned by the server, which may read documents' earlier stored copies
    /// ([`StoredCopies`]). `client_id` is echoed in `documentChanged`.
    pub async fn change<R>(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        plan: impl FnOnce(
            &Arc<CollectionContent>,
            &StoredCopies<'_>,
        ) -> Result<(Planned, R), ConfigError>,
        client_id: Option<String>,
        by: ChangeBy,
    ) -> Result<R, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let collection = sh.forwarded_collection().unwrap_or(sh.codex().active);
        let content = self.content_of(sh, collection)?;
        let copies = StoredCopies {
            writer: self,
            sh,
            collection,
        };
        let (planned, result) = plan(&content, &copies)?;
        self.commit(sh, show, collection, &content, planned, client_id, &by)
            .await?;
        Ok(result)
    }

    /// Writes media assets and bins of a collection (uploads, probes, relinks). `plan` runs
    /// under the writer's lock against the collection's current documents; documents equal to
    /// the stored ones are left alone. Returns the revisions of the written assets, in order.
    pub async fn media(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        plan: impl FnOnce(&CollectionContent) -> Result<MediaPlan, ConfigError>,
        client_id: Option<String>,
        by: ChangeBy,
    ) -> Result<Vec<String>, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let content = self.content_of(sh, collection)?;
        let p = plan(&content)?;
        let mut writes = Vec::new();
        let mut events = Vec::new();
        let mut change = ContentChange::default();
        let mut revisions = Vec::new();
        let mut library_assets = Vec::new();
        for mut a in p.assets {
            let old = content.assets.get(&a.id);
            // A new library asset, or one relinked to another item: what it leaves unset is
            // seeded from the item's data (`item_data`: the asset's own values win).
            if let model::AssetLocation::Library { id, .. } = &a.location
                && old.is_none_or(|o| o.location != a.location)
            {
                let data = sh.library().file_data(id);
                super::item_data::seed(&mut a, data.as_ref());
            }
            // The schema version it is written with, kept in memory too (its revision stays
            // the same after a reload).
            if let Ok(v) = serde_json::to_value(&a) {
                a.schema_version = model::version_for(&v);
            }
            // Its times, for the media lists' sorting: kept from the stored asset (a plan may
            // leave them out); made when first written, changed when written.
            if let Some(o) = old {
                if a.created_at.is_none() {
                    a.created_at.clone_from(&o.created_at);
                }
                a.modified_at.clone_from(&o.modified_at);
            }
            if old == Some(&a) {
                continue;
            }
            let now = crate::auth::rfc3339(std::time::SystemTime::now(), true);
            if a.created_at.is_none() {
                a.created_at = Some(now.clone());
            }
            a.modified_at = Some(now);
            if matches!(a.location, model::AssetLocation::Library { .. }) {
                library_assets.push(a.clone());
            }
            let rev = revision(&a);
            writes.push(DocWrite::put(&a).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?);
            events.push(ChangeEvent {
                kind: DocumentKind::MediaAsset,
                id: a.id.0,
                change: if old.is_some() {
                    DocumentChange::Changed
                } else {
                    DocumentChange::Added
                },
                revision: Some(rev.clone()),
                ops: None,
            });
            revisions.push(rev);
            change.assets.push((a.id, Some(a)));
        }
        for b in p.bins {
            let old = content.media_bins.iter().find(|x| x.id == b.id);
            if old == Some(&b) {
                continue;
            }
            writes.push(DocWrite::put(&b).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?);
            events.push(ChangeEvent {
                kind: DocumentKind::MediaBin,
                id: b.id.0,
                change: if old.is_some() {
                    DocumentChange::Changed
                } else {
                    DocumentChange::Added
                },
                revision: Some(revision(&b)),
                ops: None,
            });
            change.media_bins.push((b.id, Some(b)));
        }
        let planned = Planned::new(writes, CollectionUpdate::Content(change), events);
        self.commit(sh, show, collection, &content, planned, client_id, &by)
            .await?;
        // The library assets' file settings travel with their files (`item_data`).
        if !library_assets.is_empty() {
            let lib = sh.library().clone();
            let kept = tokio::task::spawn_blocking(move || {
                for a in &library_assets {
                    if let Err(e) = super::item_data::keep_settings(&lib, a) {
                        tracing::warn!(asset = %a.id.0, "Codex: a media file's settings aren't kept with it in the library: {e}");
                    }
                }
            })
            .await;
            if let Err(e) = kept {
                tracing::error!("Codex: keeping media files' settings in the library: {e}");
            }
        }
        Ok(revisions)
    }

    fn content_of(
        &self,
        sh: &Shared,
        collection: CollectionId,
    ) -> Result<Arc<CollectionContent>, ConfigError> {
        sh.collection_content(collection).ok_or_else(|| {
            err(
                ErrorCode::NotFound,
                format!("collection {collection} is not in the Codex"),
            )
        })
    }

    /// Persists a planned change, swaps it in, logs it and notifies. Holds the lock (the
    /// caller's).
    #[allow(clippy::too_many_arguments)]
    async fn commit(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        content: &Arc<CollectionContent>,
        planned: Planned,
        client_id: Option<String>,
        by: &ChangeBy,
    ) -> Result<(), ApiError> {
        if planned.writes.is_empty() {
            return Ok(());
        }
        // Into the trash first: a document is never deleted without its copy there.
        let (trash_id, moved) = (planned.trash_id, planned.moved);
        let entry = planned.trashed.and_then(|(kind, mut docs)| {
            trash::keep_times(&content.root, kind, &mut docs);
            let mut e = trash::entry(collection, kind, docs, by, SystemTime::now())?;
            if let Some(id) = trash_id {
                e.id = id;
            }
            e.moved_count = moved.as_ref().map_or(0, |m| m.count());
            e.moved = moved.filter(|m| m.count() > 0);
            Some(e)
        });
        if let Some(e) = &entry {
            let (t, put) = (self.trash_dir(sh), e.clone());
            tokio::task::spawn_blocking(move || t.put(&put))
                .await
                .map_err(join_err)?
                .map_err(|e| {
                    ApiError::new(
                        ErrorCode::Internal,
                        format!("moving to the trash failed: {e:#}"),
                    )
                })?;
            self.trash_index(sh)
                .get_or_insert_with(Vec::new)
                .push(trash::indexed(e));
        }
        let root = content.root.clone();
        let writes = planned.writes;
        let media_touched = writes.iter().any(|w| w.kind == DocumentKind::MediaAsset);
        let deleted: Vec<PathBuf> = writes
            .iter()
            .filter(|w| w.doc.is_none())
            .map(|w| w.path(&root))
            .collect();
        let changes: Vec<NewChange> = planned
            .events
            .iter()
            .map(|e| NewChange {
                kind: e.kind,
                id: e.id,
                change: doc_change(e.change),
                revision: e.revision.clone(),
            })
            .collect();
        // The changes are noted as pending before the documents are written: a stop before
        // they reach the log leaves them noted, and they are logged at the next start.
        let col_dir = sh.codex().layout.collection(collection);
        let lp = log::path(&col_dir);
        let (note, nb) = (changes.clone(), by.clone());
        let (hist, force) = (self.history_settings(sh), planned.force_history);
        let (stored, noted) = tokio::task::spawn_blocking(move || {
            // The versions (and theme, macro and library copies) these writes replace, into the history
            // (a failure doesn't stop the write).
            let now = SystemTime::now();
            for w in writes.iter().filter(|w| w.doc.is_some()) {
                if !super::history::kept(w.kind) {
                    continue;
                }
                let Ok(old) = std::fs::read(w.path(&root)) else {
                    continue;
                };
                let dir = super::history::dir(&col_dir, w.kind, w.id);
                let kept = if super::history::COPY_KINDS.contains(&w.kind) {
                    super::history::keep_copy(&dir, &old, &nb, now)
                } else {
                    let rules = super::history::rules(w.kind, &hist);
                    super::history::keep(&dir, &old, &nb, now, rules, force)
                };
                if let Err(e) = kept {
                    tracing::warn!(id = %w.id, "keeping the version history failed: {e}");
                }
            }
            let noted = log::note_pending(&lp, &note, &nb)
                .inspect_err(|e| tracing::warn!("noting pending changes: {e}"))
                .ok();
            let r = crate::store::apply_batch(&root, &writes);
            if let (Err((_, false)), Some(len)) = (&r, noted) {
                // Nothing of the batch is on disk.
                log::unnote(&lp, len);
            }
            (r, noted.is_some())
        })
        .await
        .map_err(join_err)?;
        let logged = if noted { Vec::new() } else { changes };
        if let Err((e, partial)) = stored {
            if partial {
                // Part of the batch stayed on disk (undoing it failed too): it is logged, and
                // a document it deleted keeps its copy in the trash.
                self.log(sh, collection, logged, by).await;
            }
            if let Some(t) = &entry
                && !(partial && deleted.iter().any(|p| !p.exists()))
            {
                self.drop_from_trash(sh, &[t.id]).await;
            }
            return Err(store_error(e));
        }
        self.log(sh, collection, logged, by).await;
        if sh.codex().active == collection {
            show.collection(planned.update).await?;
        } else {
            let new = Arc::new(applied(content, &planned.update));
            sh.set_codex(Arc::new(sh.codex().with_content(collection, new)));
        }
        let counts_changed = planned
            .events
            .iter()
            .any(|e| e.change != DocumentChange::Changed);
        for ev in planned.events {
            let _ = sh.events().send(Arc::new(ServerMessage::DocumentChanged {
                kind: ev.kind,
                id: ev.id.to_string(),
                change: ev.change,
                revision: ev.revision,
                client_id: client_id.clone(),
                ops: ev.ops,
                collection: Some(collection),
            }));
        }
        if counts_changed {
            codex_changed(sh, &[CodexPart::Collections], Some(collection));
        }
        let mut trash_changed = entry.is_some();
        if let Some(doc) = planned.recreated {
            // Back by its ID (an undo): no longer in the trash.
            let gone: Vec<uuid::Uuid> = self
                .trash_index(sh)
                .iter()
                .flatten()
                .filter(|e| e.collection == collection && e.doc_id == doc)
                .map(|e| e.id)
                .collect();
            if !gone.is_empty() {
                self.drop_from_trash(sh, &gone).await;
                trash_changed = true;
            }
        }
        if trash_changed {
            codex_changed(sh, &[CodexPart::Status, CodexPart::Trash], Some(collection));
        }
        if trash_changed || media_touched {
            sh.library().marks_due();
        }
        // Any write may change a bin, a bin's media or a collection's name: the bins' sets
        // follow (`bin_sets`).
        sh.library().bins_due();
        Ok(())
    }

    /// A collection's change log changed on disk (an import): read again at the next append.
    pub(crate) fn forget_log(&self, collection: CollectionId) {
        crate::lock(&self.logs).remove(&collection);
    }

    /// Appends to a collection's change log (the writer held) and tells the show boxes: the
    /// changes noted as pending first ([`log::append_with_pending`]), then `changes`. A
    /// failure is logged, not returned (the change is on disk already): the changes are
    /// noted as pending (else kept here) and appended at the next append.
    pub(crate) async fn log(
        &self,
        sh: &Shared,
        collection: CollectionId,
        changes: Vec<NewChange>,
        by: &ChangeBy,
    ) {
        let path = log::path(&sh.codex().layout.collection(collection));
        let held = crate::lock(&self.unlogged)
            .remove(&collection)
            .unwrap_or_default();
        if changes.is_empty() && held.is_empty() && !log::pending_path(&path).exists() {
            return;
        }
        let state = crate::lock(&self.logs).get(&collection).cloned();
        let by = by.clone();
        let r = tokio::task::spawn_blocking(move || {
            // How many of `held` are in the log: only the rest is kept for the next append
            // (E04-1: one already appended must not be appended again).
            let mut done = 0;
            let appended = (|| {
                let mut st = match state {
                    Some(s) => s,
                    None => log::state(&path)?,
                };
                let now = SystemTime::now();
                for (c, b) in &held {
                    log::append(&path, &mut st, std::slice::from_ref(c), b, now)?;
                    done += 1;
                }
                // The pending changes, then `changes` on their own: when the first part fails,
                // `changes` are certainly not in the log yet.
                log::append_with_pending(&path, &mut st, &[], &by, now)?;
                log::append(&path, &mut st, &changes, &by, now)?;
                Ok::<_, std::io::Error>(st)
            })();
            appended.map_err(|e| {
                let mut left: Vec<_> = held.into_iter().skip(done).collect();
                if log::note_pending(&path, &changes, &by).is_err() {
                    left.extend(changes.into_iter().map(|c| (c, by.clone())));
                }
                (e, left)
            })
        })
        .await;
        match r {
            Ok(Ok(st)) => {
                let head = st.head;
                crate::lock(&self.logs).insert(collection, st);
                // The show boxes following it are told.
                sh.codex_link().changed(collection, head);
            }
            Ok(Err((e, left))) => {
                crate::lock(&self.logs).remove(&collection);
                if !left.is_empty() {
                    crate::lock(&self.unlogged)
                        .entry(collection)
                        .or_default()
                        .extend(left);
                }
                tracing::error!(%collection, "appending to the change log failed (appended at the next change): {e}");
            }
            Err(e) => tracing::error!(%collection, "appending to the change log failed: {e}"),
        }
    }

    /// At the start: appends what each collection has noted as pending (a stop between a
    /// write and its log entry; the start's migrations), so the show boxes fetch it.
    pub async fn log_pending(&self, sh: &Arc<Shared>) {
        if !sh.codex_is_host() {
            return;
        }
        let _w = self.lock.lock().await;
        let ids: Vec<CollectionId> = sh
            .codex()
            .collections
            .iter()
            .map(|c| c.collection.id)
            .collect();
        for id in ids {
            self.log(sh, id, Vec::new(), &ChangeBy::default()).await;
        }
    }

    fn trash_dir(&self, sh: &Shared) -> Trash {
        Trash::new(&sh.codex().layout.codex())
    }

    /// The trash's index (read on first use).
    fn trash_index(&self, sh: &Shared) -> std::sync::MutexGuard<'_, Option<Vec<TrashEntry>>> {
        let mut g = crate::lock(&self.trash);
        if g.is_none() {
            *g = Some(self.trash_dir(sh).load());
        }
        g
    }

    /// Takes entries out of the trash for good (index first, then files).
    async fn drop_from_trash(&self, sh: &Shared, ids: &[uuid::Uuid]) {
        let keep: Vec<TrashEntry> = {
            let mut g = self.trash_index(sh);
            let list = g.get_or_insert_with(Vec::new);
            list.retain(|e| !ids.contains(&e.id));
            list.clone()
        };
        let (t, ids) = (self.trash_dir(sh), ids.to_vec());
        match tokio::task::spawn_blocking(move || t.remove(&keep, &ids)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::error!("updating the trash failed: {e:#}"),
            Err(e) => tracing::error!("updating the trash failed: {e}"),
        }
    }

    /// The trash, newest first (entries deleted in the same second: in reverse order of
    /// deletion, which is the index's order).
    pub fn trash_items(&self, sh: &Shared) -> Vec<TrashItem> {
        let codex = sh.codex();
        let g = self.trash_index(sh);
        let mut items: Vec<TrashItem> = g
            .iter()
            .flatten()
            .rev()
            .filter(|e| !codex.is_deleted(e.collection))
            .map(trash::item)
            .collect();
        items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
        items
    }

    /// Every item trash entry with its documents (reads the trash's files).
    async fn trash_entries(&self, sh: &Shared) -> Vec<TrashEntry> {
        let ids: Vec<uuid::Uuid> = self
            .trash_index(sh)
            .iter()
            .flatten()
            .map(|e| e.id)
            .collect();
        let t = self.trash_dir(sh);
        tokio::task::spawn_blocking(move || {
            ids.into_iter().filter_map(|id| t.get(id).ok()).collect()
        })
        .await
        .unwrap_or_default()
    }

    /// `GET /codex/storage`.
    pub async fn storage(&self, sh: &Arc<Shared>) -> Result<protocol::CodexStorage, ApiError> {
        let entries = self.trash_entries(sh).await;
        let s = sh.clone();
        tokio::task::spawn_blocking(move || super::storage::report(&s, &entries))
            .await
            .map_err(join_err)
    }

    /// Entries in the trash (those of collections in the collection trash aside: they come
    /// back with their collection).
    pub fn trash_count(&self, sh: &Shared) -> u32 {
        let codex = sh.codex();
        self.trash_index(sh)
            .iter()
            .flatten()
            .filter(|e| !codex.is_deleted(e.collection))
            .count() as u32
    }

    /// Item trash entries of one collection.
    fn trash_count_of(&self, sh: &Shared, collection: CollectionId) -> u32 {
        self.trash_index(sh)
            .iter()
            .flatten()
            .filter(|e| e.collection == collection)
            .count() as u32
    }

    /// `POST /codex/trash/{id}/restore`: recreates the entry's documents (a folder with its
    /// subtree, parents first) with their IDs in the collection they were deleted from, through
    /// the usual path (validation, log, events), then takes the entry out of the trash. With
    /// `put_back`, what the delete moved out of the folder or bin ([`model::MovedContents`])
    /// goes back in the same change, of it what is still where the delete put it
    /// ([`put_back`]).
    pub async fn restore(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        id: uuid::Uuid,
        put_back_moved: bool,
        client_id: Option<String>,
        by: ChangeBy,
    ) -> Result<TrashRestored, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        if !self.trash_index(sh).iter().flatten().any(|e| e.id == id) {
            return Err(err(
                ErrorCode::NotFound,
                format!("trash entry {id} not found"),
            ));
        }
        let t = self.trash_dir(sh);
        let deleted = {
            let codex = sh.codex();
            self.trash_index(sh)
                .iter()
                .flatten()
                .find(|e| e.id == id)
                .is_some_and(|e| codex.is_deleted(e.collection))
        };
        if deleted {
            return Err(err(
                ErrorCode::Conflict,
                "its collection is in the collection trash: restore the collection first",
            ));
        }
        let entry = tokio::task::spawn_blocking(move || t.get(id))
            .await
            .map_err(join_err)?
            .map_err(|e| {
                err(
                    ErrorCode::Internal,
                    format!("reading the trash entry failed: {e:#}"),
                )
            })?;
        let collection = entry.collection;
        let content = self.content_of(sh, collection).map_err(|_| {
            err(
                ErrorCode::Conflict,
                format!("the collection “{}” was deleted from is gone", entry.name),
            )
        })?;
        let docs: Vec<Value> = entry
            .document
            .iter()
            .cloned()
            .chain(entry.subtree.iter().cloned())
            .collect();
        let ids: Vec<String> = docs
            .iter()
            .filter_map(|d| d.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let mut planned = restore_plan(sh, &content, entry.kind, docs).map_err(|e| {
            let mut e = e;
            if e.error.code == ErrorCode::BadRequest {
                e.error = ApiError::new(
                    ErrorCode::Conflict,
                    format!("“{}” can't be restored: {}", entry.name, e.error.message),
                );
            }
            e
        })?;
        planned.recreated = Some(entry.doc_id);
        let put = match (&entry.moved, put_back_moved) {
            (Some(moved), true) => Some(put_back(&content, moved, &mut planned)?),
            (None, true) => Some(0),
            (_, false) => None,
        };
        self.commit(sh, show, collection, &content, planned, client_id, &by)
            .await?;
        // (`recreated` took the entry out of the trash.)
        if self.trash_index(sh).iter().flatten().any(|e| e.id == id) {
            self.drop_from_trash(sh, &[id]).await;
        }
        Ok(TrashRestored {
            collection,
            kind: entry.kind,
            documents: ids,
            put_back: put,
        })
    }

    /// The version history's settings ([`super::history`]).
    pub fn history_settings(&self, sh: &Shared) -> protocol::HistorySettings {
        crate::lock(&self.history)
            .get_or_insert_with(|| {
                super::history::load_settings(&super::history::settings_path(
                    &sh.codex().layout.codex(),
                ))
            })
            .clone()
    }

    /// `PUT /codex/history/settings` (admins): stored, then the histories pruned to them.
    pub async fn set_history_settings(
        &self,
        sh: &Arc<Shared>,
        update: protocol::UpdateHistorySettings,
    ) -> Result<protocol::HistorySettings, ApiError> {
        let _w = self.lock.lock().await;
        let current = self.history_settings(sh);
        let new = super::history::updated(&current, &update)?;
        let codex = sh.codex();
        let path = super::history::settings_path(&codex.layout.codex());
        let dirs: Vec<PathBuf> = codex
            .collections
            .iter()
            .map(|c| codex.layout.collection(c.collection.id))
            .collect();
        let s = new.clone();
        tokio::task::spawn_blocking(move || {
            super::history::save_settings(&path, &s)?;
            for d in dirs {
                super::history::prune_collection(&d, &s, SystemTime::now());
            }
            Ok::<_, std::io::Error>(())
        })
        .await
        .map_err(join_err)?
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("saving failed: {e}")))?;
        *crate::lock(&self.history) = Some(new.clone());
        Ok(new)
    }

    /// Who may back up a collection and import packages ([`super::package`]).
    pub fn package_settings(&self, sh: &Shared) -> protocol::PackageSettings {
        *crate::lock(&self.packages).get_or_insert_with(|| {
            super::package::load_settings(&super::package::settings_path(
                &sh.codex().layout.codex(),
            ))
        })
    }

    /// `PUT /codex/package-settings` (admins): stored.
    pub async fn set_package_settings(
        &self,
        sh: &Arc<Shared>,
        update: protocol::UpdatePackageSettings,
    ) -> Result<protocol::PackageSettings, ApiError> {
        let _w = self.lock.lock().await;
        let new = super::package::updated_settings(&self.package_settings(sh), &update)?;
        let path = super::package::settings_path(&sh.codex().layout.codex());
        tokio::task::spawn_blocking(move || super::package::save_settings(&path, &new))
            .await
            .map_err(join_err)?
            .map_err(|e| ApiError::new(ErrorCode::Internal, format!("saving failed: {e}")))?;
        *crate::lock(&self.packages) = Some(new);
        Ok(new)
    }

    /// The collection a history route acts on (this box's active one, or the forwarding
    /// box's), and the document's current revision (`None`: not in it now).
    fn history_target(
        &self,
        sh: &Shared,
        kind: DocumentKind,
        id: uuid::Uuid,
    ) -> Result<(CollectionId, Arc<CollectionContent>, Option<String>), ConfigError> {
        super::history::check_kind(kind)?;
        let collection = sh.forwarded_collection().unwrap_or(sh.codex().active);
        let content = self.content_of(sh, collection)?;
        let current = match kind {
            DocumentKind::Presentation => content
                .presentation(model::PresentationId(id))
                .map(revision),
            DocumentKind::Theme => content.themes.get(&model::ThemeId(id)).map(revision),
            DocumentKind::Library => content.libraries.get(&model::LibraryId(id)).map(revision),
            _ => content.playlists.get(&model::PlaylistId(id)).map(revision),
        };
        Ok((collection, content, current))
    }

    /// `GET /codex/history/{kind}/{id}`: a document's earlier versions, newest first.
    pub async fn versions(
        &self,
        sh: &Arc<Shared>,
        kind: DocumentKind,
        id: uuid::Uuid,
    ) -> Result<protocol::DocumentVersions, ConfigError> {
        let (collection, _, current) = self.history_target(sh, kind, id)?;
        let dir = super::history::dir(&sh.codex().layout.collection(collection), kind, id);
        let versions = tokio::task::spawn_blocking(move || super::history::list(&dir, kind))
            .await
            .map_err(join_err)?;
        Ok(protocol::DocumentVersions {
            collection,
            kind,
            id: id.to_string(),
            current,
            versions,
            settings: self.history_settings(sh),
        })
    }

    /// `GET /codex/history/{kind}/{id}/{version}`: one version with its document.
    pub async fn version(
        &self,
        sh: &Arc<Shared>,
        kind: DocumentKind,
        id: uuid::Uuid,
        version: String,
    ) -> Result<protocol::DocumentVersionContent, ConfigError> {
        let (collection, _, _) = self.history_target(sh, kind, id)?;
        let dir = super::history::dir(&sh.codex().layout.collection(collection), kind, id);
        let read = tokio::task::spawn_blocking(move || super::history::read(&dir, kind, &version))
            .await
            .map_err(join_err)?
            .map_err(|e| {
                err(
                    ErrorCode::Internal,
                    format!("reading the version failed: {e}"),
                )
            })?;
        let (version, document) =
            read.ok_or_else(|| err(ErrorCode::NotFound, "no such version"))?;
        Ok(protocol::DocumentVersionContent { version, document })
    }

    /// `POST /codex/history/{kind}/{id}/{version}/restore`: the version becomes the document
    /// again as a new change (validated, logged, `documentChanged`), keeping the version it
    /// replaces first. A presentation keeps its current library and place in it, a playlist
    /// its current folder and place, a theme its current folder and place, a library (shelf)
    /// its place.
    #[allow(clippy::too_many_arguments)]
    pub async fn restore_version(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        kind: DocumentKind,
        id: uuid::Uuid,
        version: String,
        client_id: Option<String>,
        by: ChangeBy,
    ) -> Result<protocol::VersionRestored, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let (collection, content, current) = self.history_target(sh, kind, id)?;
        let Some(current) = current else {
            return Err(err(
                ErrorCode::Conflict,
                "the document is deleted: restore it from the trash first",
            ));
        };
        let col_dir = sh.codex().layout.collection(collection);
        let dir = super::history::dir(&col_dir, kind, id);
        let d = dir.clone();
        let read = tokio::task::spawn_blocking(move || super::history::read(&d, kind, &version))
            .await
            .map_err(join_err)?
            .map_err(|e| {
                err(
                    ErrorCode::Internal,
                    format!("reading the version failed: {e}"),
                )
            })?;
        let (_, document) = read.ok_or_else(|| err(ErrorCode::NotFound, "no such version"))?;
        let (write, change, rev) = match kind {
            DocumentKind::Presentation => {
                let cur = content
                    .presentation(model::PresentationId(id))
                    .ok_or_else(|| err(ErrorCode::NotFound, "no such presentation"))?;
                let mut p: model::Presentation = decode(document)?;
                p.id = cur.id;
                p.library = cur.library;
                p.sort_key = cur.sort_key.clone();
                let rev = revision(&p);
                let write =
                    DocWrite::put(&p).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
                let change = ContentChange {
                    presentations: vec![(p.id, Some(Arc::new(p)))],
                    ..Default::default()
                };
                (write, change, rev)
            }
            DocumentKind::Theme => {
                let cur = content
                    .themes
                    .get(&model::ThemeId(id))
                    .ok_or_else(|| err(ErrorCode::NotFound, "no such theme"))?;
                let mut t: model::Theme = decode(document)?;
                t.id = cur.id;
                t.folder = cur.folder.clone();
                t.sort_key = cur.sort_key.clone();
                let rev = revision(&t);
                let write =
                    DocWrite::put(&t).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
                let change = ContentChange {
                    themes: vec![(t.id, Some(t))],
                    ..Default::default()
                };
                (write, change, rev)
            }
            DocumentKind::Library => {
                let cur = content
                    .libraries
                    .get(&model::LibraryId(id))
                    .ok_or_else(|| err(ErrorCode::NotFound, "no such library"))?;
                let mut l: model::Library = decode(document)?;
                l.id = cur.id;
                l.sort_key = cur.sort_key.clone();
                let rev = revision(&l);
                let write =
                    DocWrite::put(&l).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
                let change = ContentChange {
                    libraries: vec![(l.id, Some(l))],
                    ..Default::default()
                };
                (write, change, rev)
            }
            _ => {
                let cur = content
                    .playlists
                    .get(&model::PlaylistId(id))
                    .ok_or_else(|| err(ErrorCode::NotFound, "no such playlist"))?;
                let mut p: model::PlaylistNode = decode(document)?;
                if std::mem::discriminant(&p.kind) != std::mem::discriminant(&cur.kind) {
                    return Err(err(
                        ErrorCode::Conflict,
                        "that version is a folder and this a playlist, or the other way round",
                    ));
                }
                p.id = cur.id;
                p.parent = cur.parent;
                p.sort_key = cur.sort_key.clone();
                let rev = revision(&p);
                let write =
                    DocWrite::put(&p).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
                let change = ContentChange {
                    playlists: vec![(p.id, Some(p))],
                    ..Default::default()
                };
                (write, change, rev)
            }
        };
        if rev == current {
            return Ok(protocol::VersionRestored {
                collection,
                kind,
                id: id.to_string(),
                revision: rev,
                kept: None,
            });
        }
        let before: Vec<String> = super::history::list(&dir, kind)
            .into_iter()
            .map(|v| v.id)
            .collect();
        let event = ChangeEvent {
            kind,
            id,
            change: DocumentChange::Changed,
            revision: Some(rev.clone()),
            ops: None,
        };
        let mut planned = Planned::new(vec![write], CollectionUpdate::Content(change), vec![event]);
        planned.force_history = true;
        self.commit(sh, show, collection, &content, planned, client_id, &by)
            .await?;
        let kept = super::history::list(&dir, kind)
            .into_iter()
            .map(|v| v.id)
            .find(|v| !before.contains(v));
        Ok(protocol::VersionRestored {
            collection,
            kind,
            id: id.to_string(),
            revision: rev,
            kept,
        })
    }

    /// Writes documents into a collection (a package's import, [`super::package`], after the
    /// collision model chose them, [`super::collision`]), in the order given (parents
    /// first): one it lacks is created with its ID (validated as a trash restore is: one that
    /// can't be is skipped with why), one it has with the same content is left alone, one
    /// with other content is replaced. Content documents go in one write, then timers,
    /// messages, props and stage layouts in a second; each logged and announced as any edit.
    pub async fn merge(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        docs: Vec<(DocumentKind, Value)>,
        by: ChangeBy,
    ) -> Result<protocol::PackageImported, ConfigError> {
        self.merge_with(sh, show, collection, docs, by, false).await
    }

    /// Writes content documents read back from the collection's part sets in the media
    /// library ([`super::content_readback`]): as [`merge`](Self::merge), except that each
    /// document's library (shelf), folder and place are taken as given (the read-back sets
    /// them from the entry's set folder and keeps the local place), and the versions they
    /// replace always go into the history first.
    pub async fn merge_from_sets(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        docs: Vec<(DocumentKind, Value)>,
        by: ChangeBy,
    ) -> Result<protocol::PackageImported, ConfigError> {
        self.merge_with(sh, show, collection, docs, by, true).await
    }

    async fn merge_with(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        docs: Vec<(DocumentKind, Value)>,
        by: ChangeBy,
        from_sets: bool,
    ) -> Result<protocol::PackageImported, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let content = self.content_of(sh, collection)?;
        let mut out = protocol::PackageImported {
            collection,
            ..Default::default()
        };
        let mut cur = (*content).clone();
        let mut change = ContentChange::default();
        let (mut writes, mut events) = (Vec::new(), Vec::new());
        let mut show_docs: Vec<(DocumentKind, Value)> = Vec::new();
        let name_of = |v: &Value| {
            v.get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        for (kind, mut v) in docs {
            if kind == DocumentKind::MediaAsset {
                imported_asset(&mut v);
            }
            // What tidying changed, reported once the document is added or replaced.
            let mut notes = Vec::new();
            let Some(id) = v
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<uuid::Uuid>().ok())
            else {
                continue;
            };
            // A presentation's new or changed actions pass the show's checks (a communication
            // action never to the box itself): one that doesn't is tidied (clamped or left
            // out) and reported, the presentation imported.
            if kind == DocumentKind::Presentation {
                let existing = cur
                    .presentation(model::PresentationId::from(id))
                    .and_then(|p| serde_json::to_value(p).ok());
                match sh.check_show_doc(kind, &mut v, existing.as_ref()) {
                    Ok(n) => notes = n,
                    Err(e) => {
                        out.skipped.push(protocol::PackageSkipped {
                            kind,
                            id: id.to_string(),
                            name: name_of(&v),
                            reason: e.error.message.clone(),
                        });
                        continue;
                    }
                }
            }
            if let Some(n) = name_given(kind, &mut v) {
                notes.push(n);
            }
            let skip = |out: &mut protocol::PackageImported, reason: String| {
                out.skipped.push(protocol::PackageSkipped {
                    kind,
                    id: id.to_string(),
                    name: name_of(&v),
                    reason,
                })
            };
            if matches!(
                kind,
                DocumentKind::Timer
                    | DocumentKind::Message
                    | DocumentKind::Prop
                    | DocumentKind::StageLayout
                    | DocumentKind::ClearGroup
                    | DocumentKind::Macro
                    | DocumentKind::TranseptScene
                    | DocumentKind::TranseptTitle
            ) {
                show_docs.push((kind, v));
                continue;
            }
            let existing = current_revision(&cur, kind, id);
            let Some(existing) = existing else {
                let created = if kind == DocumentKind::MediaAsset {
                    decode::<model::MediaAsset>(v.clone()).and_then(|mut a| {
                        if let Ok(j) = serde_json::to_value(&a) {
                            a.schema_version = model::version_for(&j);
                        }
                        let rev = revision(&a);
                        let w = DocWrite::put(&a)
                            .map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
                        Ok(crate::host::ContentPlanned {
                            change: ContentChange {
                                assets: vec![(a.id, Some(a))],
                                ..Default::default()
                            },
                            writes: vec![w],
                            events: vec![ChangeEvent {
                                kind,
                                id,
                                change: DocumentChange::Added,
                                revision: Some(rev),
                                ops: None,
                            }],
                        })
                    })
                } else {
                    sh.recreate(&cur, kind, v.clone())
                };
                match created {
                    Ok(plan) => {
                        cur = cur.with_change(&plan.change);
                        merge_change(&mut change, plan.change);
                        writes.extend(plan.writes);
                        events.extend(plan.events);
                        out.added += 1;
                        tidied(&mut out, kind, id, &name_of(&v), notes);
                    }
                    Err(e) => skip(&mut out, e.error.message.clone()),
                }
                continue;
            };
            // As a history restore: a playlist node keeps its folder and place, a presentation
            // its library and place; a folder doesn't become a playlist (or back).
            if let Err(why) = kind_kept(&cur, kind, &v) {
                skip(&mut out, why);
                continue;
            }
            let name = name_of(&v);
            let v = if from_sets {
                v.clone()
            } else {
                as_replacement(&cur, kind, &v)
            };
            let replaced = match replacement(kind, v.clone()) {
                Ok(r) => r,
                Err(e) => {
                    skip(&mut out, e.error.message.clone());
                    continue;
                }
            };
            let (rev, w, c) = replaced;
            if rev == existing {
                out.same += 1;
                continue;
            }
            cur = cur.with_change(&c);
            merge_change(&mut change, c);
            writes.push(w);
            events.push(ChangeEvent {
                kind,
                id,
                change: DocumentChange::Changed,
                revision: Some(rev),
                ops: None,
            });
            out.replaced += 1;
            tidied(&mut out, kind, id, &name, notes);
        }
        if !writes.is_empty() {
            let mut planned = Planned::new(writes, CollectionUpdate::Content(change), events);
            planned.force_history = from_sets;
            self.commit(sh, show, collection, &content, planned, None, &by)
                .await?;
        }
        // Clear groups and macros after the documents they name; Transept's scenes after its
        // titles (both in one list).
        let (transept_docs, show_docs): (Vec<_>, Vec<_>) =
            show_docs.into_iter().partition(|(k, _)| {
                matches!(k, DocumentKind::TranseptScene | DocumentKind::TranseptTitle)
            });
        let (show_docs, action_docs): (Vec<_>, Vec<_>) = show_docs
            .into_iter()
            .partition(|(k, _)| !matches!(k, DocumentKind::ClearGroup | DocumentKind::Macro));
        if !transept_docs.is_empty() {
            let content = self.content_of(sh, collection)?;
            let mut scenes = (*content.transept_scenes).clone();
            let mut titles = (*content.transept_titles).clone();
            let (mut writes, mut events) = (Vec::new(), Vec::new());
            for (kind, mut v) in transept_docs {
                let name = name_of(&v);
                let doc_id = v
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if let Err(e) = sh.check_show_doc(kind, &mut v, None) {
                    out.skipped.push(protocol::PackageSkipped {
                        kind,
                        id: doc_id,
                        name,
                        reason: e.error.message.clone(),
                    });
                    continue;
                }
                let r = match kind {
                    DocumentKind::TranseptScene => merge_list(&mut scenes, v),
                    _ => merge_list(&mut titles, v),
                };
                match r {
                    Ok((Merged::Same, _)) => out.same += 1,
                    Ok((m, Some((w, ev)))) => {
                        if m == Merged::Added {
                            out.added += 1;
                        } else {
                            out.replaced += 1;
                        }
                        writes.push(w);
                        events.push(ev);
                    }
                    Ok((_, None)) => {}
                    Err((id, e)) => out.skipped.push(protocol::PackageSkipped {
                        kind,
                        id,
                        name,
                        reason: e,
                    }),
                }
            }
            if !writes.is_empty() {
                let update = CollectionUpdate::Transept {
                    scenes: Some(scenes),
                    titles: Some(titles),
                };
                let planned = Planned::new(writes, update, events);
                self.commit(sh, show, collection, &content, planned, None, &by)
                    .await?;
            }
        }
        for (docs, actions) in [(show_docs, false), (action_docs, true)] {
            if docs.is_empty() {
                continue;
            }
            let content = self.content_of(sh, collection)?;
            let (mut timers, mut props, mut messages, mut layouts) = (
                (*content.timers).clone(),
                (*content.props).clone(),
                (*content.messages).clone(),
                (*content.stage_layouts).clone(),
            );
            let (mut groups, mut macros) =
                ((*content.clear_groups).clone(), (*content.macros).clone());
            let (mut writes, mut events) = (Vec::new(), Vec::new());
            for (kind, mut v) in docs {
                let name = name_of(&v);
                let doc_id = v
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let existing = match kind {
                    DocumentKind::Macro => macros
                        .iter()
                        .find(|m| m.id.0.to_string() == doc_id)
                        .and_then(|m| serde_json::to_value(m).ok()),
                    _ => None,
                };
                let notes = match sh.check_show_doc(kind, &mut v, existing.as_ref()) {
                    Ok(notes) => notes,
                    Err(e) => {
                        out.skipped.push(protocol::PackageSkipped {
                            kind,
                            id: doc_id,
                            name,
                            reason: e.error.message.clone(),
                        });
                        continue;
                    }
                };
                let r = match kind {
                    DocumentKind::Timer => merge_list(&mut timers, v),
                    DocumentKind::Prop => merge_list(&mut props, v),
                    DocumentKind::Message => merge_list(&mut messages, v),
                    DocumentKind::ClearGroup => merge_list(&mut groups, v),
                    DocumentKind::Macro => merge_list(&mut macros, v),
                    _ => merge_list(&mut layouts, v),
                };
                match r {
                    Ok((Merged::Same, _)) => out.same += 1,
                    Ok((m, Some((w, ev)))) => {
                        if m == Merged::Added {
                            out.added += 1;
                        } else {
                            out.replaced += 1;
                        }
                        // Reported once the document goes in (not when skipped or the same).
                        if let Ok(id) = doc_id.parse() {
                            tidied(&mut out, kind, id, &name, notes);
                        }
                        writes.push(w);
                        events.push(ev);
                    }
                    Ok((_, None)) => {}
                    Err((id, e)) => out.skipped.push(protocol::PackageSkipped {
                        kind,
                        id,
                        name,
                        reason: e,
                    }),
                }
            }
            if !writes.is_empty() {
                let update = if actions {
                    CollectionUpdate::Actions {
                        macros: Some(macros),
                        clear_groups: Some(groups),
                    }
                } else {
                    CollectionUpdate::ShowDocs {
                        timers: Some(timers),
                        props: Some(props),
                        messages: Some(messages),
                        stage_layouts: Some(layouts),
                    }
                };
                let planned = Planned::new(writes, update, events);
                self.commit(sh, show, collection, &content, planned, None, &by)
                    .await?;
            }
        }
        Ok(out)
    }

    /// Deletes content document `id` of `kind` (a presentation, playlist or theme) of
    /// `collection` into the trash, as a delete made at another campus for every campus
    /// arrives ([`super::content_readback`]): planned by the server as any delete
    /// ([`super::Server::plan_delete`]), logged and announced. `false`: it isn't there.
    pub async fn delete_from_elsewhere(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        collection: CollectionId,
        kind: DocumentKind,
        id: uuid::Uuid,
        by: ChangeBy,
    ) -> Result<bool, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let content = self.content_of(sh, collection)?;
        let Some((plan, trashed)) = sh.plan_delete(&content, kind, id)? else {
            return Ok(false);
        };
        let mut planned = Planned::new(
            plan.writes,
            CollectionUpdate::Content(plan.change),
            plan.events,
        );
        planned.trashed = Some((kind, trashed));
        self.commit(sh, show, collection, &content, planned, None, &by)
            .await?;
        Ok(true)
    }

    /// `DELETE /codex/trash`: empties the trash for good. Returns how many entries went.
    pub async fn purge(&self, sh: &Arc<Shared>) -> TrashPurged {
        let _w = self.lock.lock().await;
        if let Err(e) = writable(sh) {
            tracing::debug!("{}", e.message);
            return TrashPurged { purged: 0 };
        }
        let codex = sh.codex();
        // Entries of collections in the collection trash stay with them.
        let index: Vec<TrashEntry> = self.trash_index(sh).iter().flatten().cloned().collect();
        let ids: Vec<uuid::Uuid> = index
            .iter()
            .filter(|e| !codex.is_deleted(e.collection))
            .map(|e| e.id)
            .collect();
        let t = self.trash_dir(sh);
        let orphans = tokio::task::spawn_blocking(move || t.orphans(&index))
            .await
            .unwrap_or_default();
        let mut all = ids.clone();
        all.extend(orphans.into_iter().filter(|o| !ids.contains(o)));
        self.drop_from_trash(sh, &all).await;
        sh.library().marks_due();
        if !ids.is_empty() {
            codex_changed(sh, &[CodexPart::Status, CodexPart::Trash], None);
        }
        TrashPurged {
            purged: ids.len() as u32,
        }
    }

    /// The periodic upkeep: expired trash entries (and files no entry names) go, change logs
    /// due for compaction are compacted, thumbnails of media the Codex no longer has go
    /// ([`super::storage::clean_thumbs`]); the media library's marks follow
    /// ([`Writer::refresh_marks`]).
    pub async fn tick(&self, sh: &Arc<Shared>, now: SystemTime) {
        let _w = self.lock.lock().await;
        if !sh.codex_is_host() {
            // (A show box: its own Codex is dormant, kept as it is.)
            return;
        }
        // Packages made or uploaded and left an hour go, whether or not another comes.
        let root = sh.data().root.clone();
        let _ = tokio::task::spawn_blocking(move || super::package::sweep(&root)).await;
        let index: Vec<TrashEntry> = self.trash_index(sh).iter().flatten().cloned().collect();
        let mut gone = trash::expired(&index, now);
        let t = self.trash_dir(sh);
        let idx = index.clone();
        let orphans = tokio::task::spawn_blocking(move || t.orphans(&idx))
            .await
            .unwrap_or_default();
        let expired = gone.len();
        gone.extend(orphans);
        if !gone.is_empty() {
            self.drop_from_trash(sh, &gone).await;
            tracing::info!(expired, removed = gone.len(), "Codex: trash pruned");
        }
        if expired > 0 {
            codex_changed(sh, &[CodexPart::Status, CodexPart::Trash], None);
        }
        let codex = sh.codex();
        for c in &codex.collections {
            let id = c.collection.id;
            let path = log::path(&codex.layout.collection(id));
            let state = crate::lock(&self.logs).get(&id).cloned();
            let r = tokio::task::spawn_blocking(move || {
                let mut st = match state {
                    Some(s) => s,
                    None => log::state(&path)?,
                };
                log::compact_if_due(&path, &mut st, now)?;
                Ok::<_, std::io::Error>(st)
            })
            .await;
            match r {
                Ok(Ok(st)) => {
                    crate::lock(&self.logs).insert(id, st);
                }
                Ok(Err(e)) => {
                    tracing::error!(collection = %id, "compacting the change log failed: {e}")
                }
                Err(e) => {
                    tracing::error!(collection = %id, "compacting the change log failed: {e}")
                }
            }
        }
        let hist = self.history_settings(sh);
        let dirs: Vec<PathBuf> = codex
            .collections
            .iter()
            .map(|c| codex.layout.collection(c.collection.id))
            .collect();
        let _ = tokio::task::spawn_blocking(move || {
            for d in dirs {
                super::history::prune_collection(&d, &hist, now);
            }
        })
        .await;
        let s = sh.clone();
        match tokio::task::spawn_blocking(move || super::storage::clean_thumbs(&s)).await {
            Ok(n) if n > 0 => tracing::info!(thumbs = n, "Codex: thumbnails of gone media removed"),
            Ok(_) => {}
            Err(e) => tracing::error!("removing thumbnails failed: {e}"),
        }
        if expired > 0 {
            sh.library().marks_due();
        }
    }

    /// Marks every media library item a document uses as in use (and nothing else; see
    /// [`super::storage`]), holding the writer so no write changes the references meanwhile.
    pub async fn refresh_marks(&self, sh: &Arc<Shared>) {
        if !sh.library().is_open() {
            return;
        }
        let _w = self.lock.lock().await;
        let entries = self.trash_entries(sh).await;
        let s = sh.clone();
        match tokio::task::spawn_blocking(move || super::storage::refresh_marks(&s, &entries)).await
        {
            Ok(Ok(n)) => tracing::debug!(items = n, "Codex: media in use marked in the library"),
            Ok(Err(e)) => tracing::warn!("marking media in use: {e}"),
            Err(e) => tracing::error!("marking media in use: {e}"),
        }
    }

    /// Deletes media library item `item` into the library's trash, by `by`, unless a document
    /// of the Codex still names it ([`super::storage::references`]: another presentation's
    /// original file, a media asset, a document in a trash): an admin removed a presentation's
    /// original file. Whether it went (`false` too when the library no longer has it). Holds
    /// the writer meanwhile, so no write names it in between.
    pub async fn delete_unused_item(
        &self,
        sh: &Arc<Shared>,
        item: &str,
        by: &str,
    ) -> Result<bool, String> {
        let _w = self.lock.lock().await;
        let entries = self.trash_entries(sh).await;
        let (s, item, by) = (sh.clone(), item.to_string(), by.to_string());
        let r = tokio::task::spawn_blocking(move || {
            if super::storage::references(&s, &entries)
                .all()
                .contains(&item)
                || s.library().catalog_item(&item).is_none()
            {
                return Ok(false);
            }
            s.library().delete_item(&item, &by).map(|()| true)
        })
        .await
        .map_err(|e| e.to_string())?;
        if matches!(r, Ok(true)) {
            sh.library().marks_due();
        }
        r
    }

    /// `POST /codex/collections`: a new, empty collection.
    pub async fn create_collection(
        &self,
        sh: &Arc<Shared>,
        body: CreateCollection,
    ) -> Result<CollectionSummary, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let codex = sh.codex();
        let last = codex
            .collections
            .iter()
            .map(|c| c.collection.sort_key.as_str())
            .filter(|k| !k.is_empty())
            .max();
        let mut c = Collection {
            name: clean_name(&body.name, "name")?,
            description: clean_description(body.description, "description")?,
            color: body.color,
            purpose: body.purpose.unwrap_or_default(),
            sort_key: match body.sort_key {
                Some(k) => clean_sort_key(k, "sortKey")?,
                None => sort_key_between(last, None),
            },
            created_at: now(),
            ..Collection::default()
        };
        c.schema_version = model::SCHEMA_VERSION;
        let layout = codex.layout.clone();
        let (doc, roots, lib) = (
            c.clone(),
            sh.data().content.media_roots.clone(),
            sh.library().clone(),
        );
        let content = tokio::task::spawn_blocking(move || {
            write_doc(&layout.collection_json(doc.id), &doc)?;
            Ok::<_, anyhow::Error>(CollectionContent::load(
                &layout.collection(doc.id),
                layout.media(),
                lib,
                roots,
            ))
        })
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map_err(|e| err(ErrorCode::Internal, format!("saving failed: {e:#}")))?;
        sh.set_codex(Arc::new(codex.with_collection(LoadedCollection {
            collection: c.clone(),
            too_new: false,
            content: Some(Arc::new(content)),
        })));
        tracing::info!(collection = %c.id, name = %c.name, "Codex: collection created");
        codex_changed(sh, &[CodexPart::Status, CodexPart::Collections], Some(c.id));
        Ok(summary_of(sh, c.id).await?)
    }

    /// `PUT /codex/collections/{id}` (`If-Match`).
    pub async fn update_collection(
        &self,
        sh: &Arc<Shared>,
        id: CollectionId,
        body: UpdateCollection,
        if_match: Option<String>,
    ) -> Result<CollectionSummary, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let codex = sh.codex();
        let loaded = existing(&codex, id)?;
        check(sh, &loaded.collection, &if_match, "this collection").await?;
        if loaded.too_new {
            return Err(err(
                ErrorCode::Conflict,
                "this collection was written by a newer server version: it can't be changed here",
            ));
        }
        let cur = &loaded.collection;
        let mut c = cur.clone();
        if let Some(n) = &body.name {
            c.name = clean_name(n, "name")?;
        }
        if let Some(d) = body.description {
            c.description = clean_description(d, "description")?;
        }
        if let Some(col) = body.color {
            c.color = col;
        }
        if let Some(p) = body.purpose {
            c.purpose = p;
        }
        if let Some(k) = body.sort_key {
            c.sort_key = clean_sort_key(k, "sortKey")?;
        }
        if c != *cur {
            c.schema_version = model::SCHEMA_VERSION;
            let (path, doc) = (codex.layout.collection_json(id), c.clone());
            tokio::task::spawn_blocking(move || write_doc(&path, &doc))
                .await
                .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
                .map_err(|e| err(ErrorCode::Internal, format!("saving failed: {e:#}")))?;
            let mut l = loaded.clone();
            l.collection = c;
            // The writer holds every change of the Codex state but a switch, which takes the
            // writer too: the state read above is still current.
            sh.set_codex(Arc::new(sh.codex().with_collection(l)));
            codex_changed(sh, &[CodexPart::Status, CodexPart::Collections], Some(id));
        }
        Ok(summary_of(sh, id).await?)
    }

    /// `DELETE /codex/collections/{id}` (`If-Match`): moves the collection into the
    /// collection trash, intact ([`super::collection_trash`]). Not the collection this box
    /// shows (`409`).
    pub async fn delete_collection(
        &self,
        sh: &Arc<Shared>,
        id: CollectionId,
        if_match: Option<String>,
        by: ChangeBy,
    ) -> Result<(), ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let codex = sh.codex();
        let loaded = existing(&codex, id)?;
        check(sh, &loaded.collection, &if_match, "this collection").await?;
        if codex.active == id {
            return Err(err(
                ErrorCode::Conflict,
                format!(
                    "this box shows the collection “{}”: show another collection on this box first",
                    loaded.collection.name
                ),
            ));
        }
        let (layout, at) = (codex.layout.clone(), now());
        let (b, a) = (by.clone(), at.clone());
        tokio::task::spawn_blocking(move || super::collection_trash::delete(&layout, id, &b, &a))
            .await
            .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| err(ErrorCode::Internal, format!("deleting failed: {e:#}")))?;
        let mut next = sh.codex().without_collection(id);
        next.deleted.insert(
            0,
            super::collection_trash::DeletedState {
                collection: loaded.collection.clone(),
                deletion: model::CollectionDeletion {
                    schema_version: model::SCHEMA_VERSION,
                    deleted_at: at,
                    by,
                },
            },
        );
        sh.set_codex(Arc::new(next));
        crate::lock(&self.logs).remove(&id);
        sh.library().marks_due();
        tracing::info!(collection = %id, "Codex: collection moved to the collection trash");
        codex_changed(
            sh,
            &[
                CodexPart::Status,
                CodexPart::Collections,
                CodexPart::Trash,
                CodexPart::CollectionTrash,
            ],
            Some(id),
        );
        Ok(())
    }

    /// `POST /codex/collection-trash/{id}/restore`: the collection comes back as it was.
    pub async fn restore_collection(
        &self,
        sh: &Arc<Shared>,
        id: CollectionId,
    ) -> Result<CollectionSummary, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let codex = sh.codex();
        if !codex.is_deleted(id) {
            return Err(err(
                ErrorCode::NotFound,
                format!("collection {id} is not in the collection trash"),
            ));
        }
        let (layout, roots, lib) = (
            codex.layout.clone(),
            sh.data().content.media_roots.clone(),
            sh.library().clone(),
        );
        let loaded = tokio::task::spawn_blocking(move || {
            super::collection_trash::restore(&layout, id)?;
            let mut issues = Vec::new();
            let c =
                super::load_collection(&layout, &layout.collection(id), &lib, &roots, &mut issues);
            c.ok_or_else(|| anyhow::anyhow!("its collection.json can't be read"))
        })
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
        .map_err(|e| err(ErrorCode::Conflict, format!("restoring failed: {e:#}")))?;
        let mut next = sh.codex().with_collection(loaded);
        next.deleted.retain(|d| d.collection.id != id);
        sh.set_codex(Arc::new(next));
        sh.library().marks_due();
        // Restored: its sets (kept while it was in the trash) are its own again; purged: they
        // go, here only (`bin_sets`), with the content files its parts held
        // (`content_publish`).
        sh.library().bins_due();
        tracing::info!(collection = %id, "Codex: collection restored");
        codex_changed(
            sh,
            &[
                CodexPart::Status,
                CodexPart::Collections,
                CodexPart::Trash,
                CodexPart::CollectionTrash,
            ],
            Some(id),
        );
        Ok(summary_of(sh, id).await?)
    }

    /// `DELETE /codex/collection-trash/{id}` (`If-Match`): deletes a collection of the
    /// collection trash for good, with its documents, change log and its entries in the item
    /// trash.
    pub async fn purge_collection(
        &self,
        sh: &Arc<Shared>,
        id: CollectionId,
        if_match: Option<String>,
    ) -> Result<u32, ConfigError> {
        let _w = self.hold().await?;
        writable(sh)?;
        let codex = sh.codex();
        let Some(d) = codex.deleted(id) else {
            return Err(err(
                ErrorCode::NotFound,
                format!("collection {id} is not in the collection trash"),
            ));
        };
        let want = if_match.as_deref().filter(|w| *w != "*");
        if want.is_some_and(|w| w != revision(&d.collection)) {
            let current = deleted_of(sh, id)
                .await
                .ok()
                .and_then(|s| serde_json::to_value(s).ok());
            return check_revision(
                Some(&d.collection),
                |_| current.clone().unwrap_or_default(),
                &if_match,
                "this collection",
            )
            .map(|_| 0);
        }
        let items: Vec<uuid::Uuid> = self
            .trash_index(sh)
            .iter()
            .flatten()
            .filter(|e| e.collection == id)
            .map(|e| e.id)
            .collect();
        if !items.is_empty() {
            self.drop_from_trash(sh, &items).await;
        }
        let layout = codex.layout.clone();
        tokio::task::spawn_blocking(move || super::collection_trash::purge(&layout, id))
            .await
            .map_err(|e| err(ErrorCode::Internal, e.to_string()))?
            .map_err(|e| err(ErrorCode::Internal, format!("deleting failed: {e}")))?;
        let mut next = (*sh.codex()).clone();
        next.deleted.retain(|d| d.collection.id != id);
        sh.set_codex(Arc::new(next));
        sh.library().marks_due();
        // Restored: its sets (kept while it was in the trash) are its own again; purged: they
        // go, here only (`bin_sets`), with the content files its parts held
        // (`content_publish`).
        sh.library().bins_due();
        tracing::info!(collection = %id, items = items.len(), "Codex: collection deleted for good");
        codex_changed(
            sh,
            &[CodexPart::Status, CodexPart::CollectionTrash],
            Some(id),
        );
        Ok(items.len() as u32)
    }

    /// `PUT /codex/assignment`: this box shows `id` from now on. `machine/codex.json` records
    /// it; the show actor swaps the content in (the show keeps running, like after a reload);
    /// every document that differs is announced (`documentChanged`).
    ///
    /// While something is live on this box (a slide, media, a prop, a message), the switch needs
    /// `confirm`: without it the answer is `409 liveShow`, naming what is live.
    pub async fn assign(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        id: CollectionId,
        confirm: bool,
    ) -> Result<CodexStatus, ConfigError> {
        let _w = self.hold().await?;
        let codex = sh.codex();
        match codex.config.role {
            model::CodexRole::Host => {}
            model::CodexRole::Client => {
                return self.assign_client(sh, show, id, confirm).await;
            }
            _ => writable(sh)?,
        }
        if codex.collection(id).is_none() {
            return Err(ApiError::invalid(
                "collection",
                format!("collection {id} is not in the Codex"),
            )
            .into());
        }
        if codex.active == id {
            return Ok(status(sh));
        }
        let live = sh.live_items();
        if !live.is_empty() && !confirm {
            return Err(live_show(live).into());
        }
        let was = codex.active;
        let mut config = codex.config.clone();
        config.collection = Some(id);
        config.schema_version = model::SCHEMA_VERSION;
        let path = codex.layout.config_json();
        let (p, c) = (path.clone(), config);
        tokio::task::spawn_blocking(move || {
            crate::store::check_writable(&p).map_err(store_error)?;
            write_doc(&p, &c).map_err(|e| {
                ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the assignment failed: {e:#}"),
                )
            })
        })
        .await
        .map_err(|e| err(ErrorCode::Internal, e.to_string()))??;
        let before = sh.data();
        if let Err(e) = show.collection(CollectionUpdate::Switch(id)).await {
            // Back to what the box shows.
            let (p, c) = (path, codex.config.clone());
            let _ = tokio::task::spawn_blocking(move || write_doc(&p, &c)).await;
            return Err(e.into());
        }
        let after = sh.data();
        tracing::info!(from = %was, to = %id, "Codex: this box shows another collection");
        let changes = diff(&before.content.hashes, &after.content.hashes);
        for (kind, doc, change) in changes {
            let _ = sh.events().send(Arc::new(ServerMessage::DocumentChanged {
                kind,
                id: doc.to_string(),
                change,
                revision: None,
                client_id: None,
                ops: None,
                collection: Some(if change == DocumentChange::Removed {
                    was
                } else {
                    id
                }),
            }));
        }
        codex_changed(sh, &[CodexPart::Status, CodexPart::Collections], None);
        Ok(status(sh))
    }
}

impl Writer {
    /// `PUT /codex/assignment` on a show box: the site's Codex's collection `id` is copied
    /// here, then shown (as after a reload). Holds the writer (the caller's lock).
    async fn assign_client(
        &self,
        sh: &Arc<Shared>,
        show: &dyn Show,
        id: CollectionId,
        confirm: bool,
    ) -> Result<CodexStatus, ConfigError> {
        if sh.codex().active == id {
            return Ok(status(sh));
        }
        let live = sh.live_items();
        if !live.is_empty() && !confirm {
            return Err(live_show(live).into());
        }
        let s = sh.clone();
        tokio::task::spawn_blocking(move || s.mirror().prepare_assignment(&s, id))
            .await
            .map_err(join_err)??;
        let codex = sh.codex();
        let mut config = codex.config.clone();
        config.collection = Some(id);
        config.schema_version = model::SCHEMA_VERSION;
        let path = codex.layout.config_json();
        tokio::task::spawn_blocking(move || {
            crate::store::check_writable(&path).map_err(store_error)?;
            write_doc(&path, &config).map_err(|e| {
                ApiError::new(
                    ErrorCode::Internal,
                    format!("saving the assignment failed: {e:#}"),
                )
            })
        })
        .await
        .map_err(join_err)??;
        tracing::info!(from = %codex.active, to = %id, "Codex: this show box shows another collection of the site's Codex");
        self.reload_locked(sh, show).await?;
        sh.mirror().poke();
        Ok(status(sh))
    }
}

/// The `409 liveShow` refusal of a collection switch, naming what is live (also in `live`).
fn live_show(live: Vec<String>) -> ApiError {
    let mut e = ApiError::new(
        ErrorCode::LiveShow,
        format!(
            "live on this box: {}. Switching collections takes it off the screens: confirm to go ahead",
            live.join(", ")
        ),
    );
    e.live = Some(Box::new(live));
    e
}

/// What differs between two sets of document fingerprints.
pub fn diff(old: &DocHashes, new: &DocHashes) -> Vec<(DocumentKind, uuid::Uuid, DocumentChange)> {
    let mut out = Vec::new();
    for (key, h) in new {
        match old.get(key) {
            None => out.push((key.0, key.1, DocumentChange::Added)),
            Some(o) if o != h => out.push((key.0, key.1, DocumentChange::Changed)),
            _ => {}
        }
    }
    for key in old.keys() {
        if !new.contains_key(key) {
            out.push((key.0, key.1, DocumentChange::Removed));
        }
    }
    out
}

/// Sends `codexChanged`.
pub fn codex_changed(sh: &Shared, parts: &[CodexPart], collection: Option<CollectionId>) {
    let _ = sh.events().send(Arc::new(ServerMessage::CodexChanged {
        parts: parts.to_vec(),
        collection,
    }));
}

fn existing(codex: &super::CodexState, id: CollectionId) -> Result<LoadedCollection, ConfigError> {
    codex
        .collection(id)
        .cloned()
        .ok_or_else(|| err(ErrorCode::NotFound, format!("collection {id} not found")))
}

/// The `If-Match` check of a collection: `409` with the current summary on a mismatch.
async fn check(
    sh: &Arc<Shared>,
    c: &Collection,
    if_match: &Option<String>,
    what: &str,
) -> Result<(), ConfigError> {
    let want = if_match.as_deref().filter(|w| *w != "*");
    if want.is_none_or(|w| w == revision(c)) {
        return Ok(());
    }
    let current = summary_of(sh, c.id)
        .await
        .ok()
        .and_then(|s| serde_json::to_value(s).ok());
    check_revision(
        Some(c),
        |_| current.clone().unwrap_or_default(),
        if_match,
        what,
    )
}

fn clean_name(name: &str, field: &str) -> Result<String, ConfigError> {
    let t = name.trim();
    if t.is_empty() {
        return Err(ApiError::invalid(field, "a name is needed").into());
    }
    if t.chars().count() > MAX_NAME || t.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            field,
            format!("names are at most {MAX_NAME} characters, without control characters"),
        )
        .into());
    }
    Ok(t.to_string())
}

fn clean_description(d: Option<String>, field: &str) -> Result<Option<String>, ConfigError> {
    let Some(d) = d else { return Ok(None) };
    let t = d.trim();
    if t.chars().count() > MAX_DESCRIPTION {
        return Err(ApiError::invalid(
            field,
            format!("a description is at most {MAX_DESCRIPTION} characters"),
        )
        .into());
    }
    Ok((!t.is_empty()).then(|| t.to_string()))
}

fn clean_sort_key(k: String, field: &str) -> Result<String, ConfigError> {
    if k.len() > 64 || !k.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(ApiError::invalid(field, "a sort key is up to 64 letters and digits").into());
    }
    Ok(k)
}

/// Bytes of the files below `dir` (recursively).
fn dir_bytes(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| {
            let p = e.path();
            if p.is_dir() {
                dir_bytes(&p)
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}

/// The name a presentation or playlist gets when it arrives without one.
pub const NO_NAME: &str = "Untitled";

/// A presentation or playlist always has a name (owner, 2026-12-17): creating and renaming
/// refuse a blank one, and a document that arrives whole without one (an import, a package,
/// another Codex) is named [`NO_NAME`]; one longer than [`MAX_NAME`] characters is cut to
/// that. What was changed, in words (`None`: nothing, or another kind of document).
pub fn name_given(kind: DocumentKind, doc: &mut Value) -> Option<String> {
    if !matches!(
        kind,
        DocumentKind::Presentation | DocumentKind::PlaylistNode
    ) {
        return None;
    }
    let obj = doc.as_object_mut()?;
    let name = obj.get("name").and_then(Value::as_str).unwrap_or_default();
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let t = clean.trim();
    if t.is_empty() {
        obj.insert("name".into(), Value::String(NO_NAME.into()));
        return Some(format!("it had no name: named \"{NO_NAME}\""));
    }
    if t.chars().count() > MAX_NAME {
        let cut: String = t.chars().take(MAX_NAME).collect();
        obj.insert("name".into(), Value::String(cut.trim_end().to_string()));
        return Some(format!("its name was cut to {MAX_NAME} characters"));
    }
    None
}

/// A collection's documents, per kind.
pub fn counts(c: &CollectionContent) -> CollectionCounts {
    let n = |x: usize| x as u32;
    CollectionCounts {
        presentations: n(c.presentations.len()),
        libraries: n(c.libraries.len()),
        playlists: n(c.playlists.len()),
        themes: n(c.themes.len()),
        media_assets: n(c.assets.len()),
        media_bins: n(c.media_bins.len()),
        global_groups: n(c.global_groups.len()),
        timers: n(c.timers.len()),
        messages: n(c.messages.len()),
        props: n(c.props.len()),
        macros: n(c.macros.len()),
        clear_groups: n(c.clear_groups.len()),
        stage_layouts: n(c.stage_layouts.len()),
        transept_scenes: n(c.transept_scenes.len()),
        transept_titles: n(c.transept_titles.len()),
    }
}

/// `GET /api/v1/codex`.
pub fn status(sh: &Shared) -> CodexStatus {
    let codex = sh.codex();
    let documents = codex
        .collections
        .iter()
        .filter_map(|c| sh.collection_content(c.collection.id))
        .map(|c| counts(&c).total())
        .sum();
    CodexStatus {
        id: codex.info.id,
        role: codex.config.role,
        collection: codex.active,
        collection_name: codex
            .collection(codex.active)
            .map(|c| c.collection.name.clone())
            .unwrap_or_default(),
        collections: codex.collections.len() as u32,
        documents,
        trash: sh.codex_writer().trash_count(sh),
        deleted_collections: codex.deleted.len() as u32,
        media_library: protocol::MediaLibraryStatus {
            available: sh.library().is_open(),
            problem: sh.library().problem(),
            served: sh.library().is_open() && sh.codex_link().serving(),
            previews: crate::previews::status(sh),
        },
        sync: sh.mirror().status(sh),
        dormant_collection: codex
            .config
            .own_collection
            .filter(|_| codex.config.role == model::CodexRole::Client),
        boxes: boxes(sh),
        follow: if sh.site().has_member() {
            codex.config.follow
        } else {
            model::CodexFollow::Site
        },
    }
}

/// The show boxes following this Codex's collections (G14): empty unless this box hosts it.
pub fn boxes(sh: &Shared) -> Vec<protocol::CodexBoxSync> {
    if !sh.codex_is_host() {
        return Vec::new();
    }
    sh.codex_link()
        .mirror_boxes()
        .into_iter()
        .map(|(fingerprint, b)| {
            let head = sh.codex_writer().head(sh, b.collection);
            protocol::CodexBoxSync {
                fingerprint,
                name: b.name,
                collection: b.collection,
                seq: b.seq,
                behind: b.seq.map(|s| head.saturating_sub(s)),
                last_seen: crate::auth::rfc3339(b.seen, true),
                online: b.at.elapsed() < super::link::MIRROR_TTL,
            }
        })
        .collect()
}

/// The Vespers showing `id` and how many are up to date (G14): the online show boxes
/// following it, and this box when it hosts the Codex and shows it.
pub fn collection_boxes(
    sh: &Shared,
    id: CollectionId,
    all: &[protocol::CodexBoxSync],
) -> protocol::CollectionBoxes {
    let mut out = protocol::CollectionBoxes::default();
    if !sh.codex_is_host() {
        return out;
    }
    if sh.codex().active == id {
        out.showing += 1;
        out.synced += 1;
    }
    for b in all.iter().filter(|b| b.online && b.collection == id) {
        out.showing += 1;
        if b.behind == Some(0) {
            out.synced += 1;
        }
    }
    out
}

/// The Codex's media files a collection's assets use (library items, managed files of the
/// old store), once each.
fn media_files(c: &CollectionContent) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    c.assets
        .values()
        .filter_map(|a| match &a.location {
            AssetLocation::Managed { sha256, extension } => {
                Some(c.media_dir.join(format!("{sha256}.{extension}")))
            }
            AssetLocation::Library { id, .. } => c.library.resolve(id).ok(),
            _ => None,
        })
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

/// A collection's summary (reads sizes from disk: call off the async threads, or through
/// [`summary_of`]).
pub fn summary(sh: &Shared, id: CollectionId) -> Option<CollectionSummary> {
    let codex = sh.codex();
    let loaded = codex.collection(id)?;
    let content = sh.collection_content(id)?;
    let media_bytes = media_files(&content)
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    Some(CollectionSummary {
        revision: revision(&loaded.collection),
        collection: loaded.collection.clone(),
        active: codex.active == id,
        read_only: loaded.too_new,
        counts: counts(&content),
        document_bytes: dir_bytes(&codex.layout.collection(id).join("portable")),
        media_bytes,
        boxes: collection_boxes(sh, id, &boxes(sh)),
    })
}

/// [`summary`] on the blocking pool; `404` for a collection that isn't there.
pub async fn summary_of(sh: &Arc<Shared>, id: CollectionId) -> Result<CollectionSummary, ApiError> {
    let s = sh.clone();
    tokio::task::spawn_blocking(move || summary(&s, id))
        .await
        .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("collection {id} not found")))
}

/// Every collection's summary, in the Codex's order.
pub async fn summaries(sh: &Arc<Shared>) -> Result<Vec<CollectionSummary>, ApiError> {
    let s = sh.clone();
    tokio::task::spawn_blocking(move || {
        let codex = s.codex();
        codex
            .collections
            .iter()
            .filter_map(|c| summary(&s, c.collection.id))
            .collect()
    })
    .await
    .map_err(|e| ApiError::new(ErrorCode::Internal, e.to_string()))
}

/// A deleted collection's listing (loads its documents from disk: call off the async threads).
pub fn deleted_summary(sh: &Shared, id: CollectionId) -> Option<DeletedCollection> {
    let codex = sh.codex();
    let d = codex.deleted(id)?;
    let dir = codex.layout.deleted_collection(id);
    let content = CollectionContent::load(
        &dir,
        codex.layout.media(),
        sh.library().clone(),
        sh.data().content.media_roots.clone(),
    );
    let media_bytes = media_files(&content)
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    Some(DeletedCollection {
        revision: revision(&d.collection),
        collection: d.collection.clone(),
        counts: counts(&content),
        document_bytes: dir_bytes(&dir.join("portable")),
        media_bytes,
        trash_items: sh.codex_writer().trash_count_of(sh, id),
        deleted_at: d.deletion.deleted_at.clone(),
        by: d.deletion.by.clone(),
    })
}

/// [`deleted_summary`] on the blocking pool; `404` when it isn't in the collection trash.
pub async fn deleted_of(sh: &Arc<Shared>, id: CollectionId) -> Result<DeletedCollection, ApiError> {
    let s = sh.clone();
    tokio::task::spawn_blocking(move || deleted_summary(&s, id))
        .await
        .map_err(join_err)?
        .ok_or_else(|| {
            ApiError::new(
                ErrorCode::NotFound,
                format!("collection {id} is not in the collection trash"),
            )
        })
}

/// `GET /codex/collection-trash`: every deleted collection, newest first.
pub async fn deleted_collections(sh: &Arc<Shared>) -> Result<Vec<DeletedCollection>, ApiError> {
    let s = sh.clone();
    tokio::task::spawn_blocking(move || {
        let codex = s.codex();
        codex
            .deleted
            .iter()
            .filter_map(|d| deleted_summary(&s, d.collection.id))
            .collect()
    })
    .await
    .map_err(join_err)
}

/// `GET /codex/collections/{id}/changes?since=`: the collection's changes after `since`.
pub async fn changes(
    sh: &Arc<Shared>,
    collection: CollectionId,
    since: u64,
    limit: usize,
) -> Result<CollectionChanges, ApiError> {
    let codex = sh.codex();
    if codex.collection(collection).is_none() {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            format!("collection {collection} not found"),
        ));
    }
    let path = log::path(&codex.layout.collection(collection));
    tokio::task::spawn_blocking(move || log::since(&path, since, limit))
        .await
        .map_err(join_err)?
        .map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("reading the change log failed: {e}"),
            )
        })
}

/// The current revision of a document in `c` (`None`: it has none, or isn't of a kind a
/// package holds).
pub fn current_revision(
    c: &CollectionContent,
    kind: DocumentKind,
    id: uuid::Uuid,
) -> Option<String> {
    match kind {
        DocumentKind::Library => c.libraries.get(&model::LibraryId(id)).map(revision),
        DocumentKind::Presentation => c.presentation(model::PresentationId(id)).map(revision),
        DocumentKind::PlaylistNode => c.playlists.get(&model::PlaylistId(id)).map(revision),
        DocumentKind::Theme => c.themes.get(&model::ThemeId(id)).map(revision),
        DocumentKind::MediaAsset => c.assets.get(&model::MediaAssetId(id)).map(revision),
        DocumentKind::MediaBin => c.media_bins.iter().find(|b| b.id.0 == id).map(revision),
        DocumentKind::GlobalGroup => c.global_groups.iter().find(|g| g.id.0 == id).map(revision),
        DocumentKind::Timer => c.timers.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::Message => c.messages.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::Prop => c.props.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::StageLayout => c.stage_layouts.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::ClearGroup => c.clear_groups.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::Macro => c.macros.iter().find(|d| d.id.0 == id).map(revision),
        DocumentKind::TranseptScene => c
            .transept_scenes
            .iter()
            .find(|d| d.id() == id)
            .map(revision),
        DocumentKind::TranseptTitle => c
            .transept_titles
            .iter()
            .find(|d| d.id() == id)
            .map(revision),
        _ => None,
    }
}

/// The revision a document of a package has (as its kind's writer computes it).
pub fn doc_revision(kind: DocumentKind, v: &Value) -> Option<String> {
    fn r<T: Document>(v: &Value) -> Option<String> {
        serde_json::from_value::<T>(v.clone())
            .ok()
            .map(|d| revision(&d))
    }
    match kind {
        DocumentKind::Library => r::<model::Library>(v),
        DocumentKind::Presentation => r::<model::Presentation>(v),
        DocumentKind::PlaylistNode => r::<model::PlaylistNode>(v),
        DocumentKind::Theme => r::<model::Theme>(v),
        DocumentKind::MediaAsset => r::<model::MediaAsset>(v),
        DocumentKind::MediaBin => r::<model::MediaBin>(v),
        DocumentKind::GlobalGroup => r::<model::GlobalGroup>(v),
        DocumentKind::Timer => r::<model::Timer>(v),
        DocumentKind::Message => r::<model::Message>(v),
        DocumentKind::Prop => r::<model::Prop>(v),
        DocumentKind::StageLayout => r::<model::StageLayout>(v),
        DocumentKind::ClearGroup => r::<model::ClearGroup>(v),
        DocumentKind::Macro => r::<model::Macro>(v),
        DocumentKind::TranseptScene => r::<protocol::TranseptSceneDoc>(v),
        DocumentKind::TranseptTitle => r::<protocol::TranseptTitleDoc>(v),
        _ => None,
    }
}

fn put_change<T: Document + serde::de::DeserializeOwned>(
    v: Value,
    add: impl FnOnce(T, &mut ContentChange),
) -> Result<(String, DocWrite, ContentChange), ConfigError> {
    let d: T = decode(v)?;
    let rev = revision(&d);
    let w = DocWrite::put(&d).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
    let mut c = ContentChange::default();
    add(d, &mut c);
    Ok((rev, w, c))
}

/// A package's document as it replaces the collection's own one with its ID (`v` itself when
/// `c` has none): a playlist node keeps its current folder and place, a presentation its
/// library and place, as [`Writer::restore_version`] does. (A playlist package holds its
/// playlist at the top level; a collection's folders and libraries are its own.) The
/// preview compares this with the current document.
pub fn as_replacement(c: &CollectionContent, kind: DocumentKind, v: &Value) -> Value {
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<uuid::Uuid>().ok());
    let Some(id) = id else { return v.clone() };
    let out = match kind {
        DocumentKind::PlaylistNode => c.playlists.get(&model::PlaylistId(id)).and_then(|cur| {
            let mut p: model::PlaylistNode = serde_json::from_value(v.clone()).ok()?;
            p.parent = cur.parent;
            p.sort_key = cur.sort_key.clone();
            serde_json::to_value(&p).ok()
        }),
        DocumentKind::Presentation => c.presentation(model::PresentationId(id)).and_then(|cur| {
            let mut p: model::Presentation = serde_json::from_value(v.clone()).ok()?;
            p.library = cur.library;
            p.sort_key = cur.sort_key.clone();
            serde_json::to_value(&p).ok()
        }),
        _ => None,
    };
    out.unwrap_or_else(|| v.clone())
}

/// A replacement may not turn a playlist folder into a playlist or back (a folder's children
/// would be left without one; a playlist's items lost): why, when it would.
fn kind_kept(c: &CollectionContent, kind: DocumentKind, v: &Value) -> Result<(), String> {
    if kind != DocumentKind::PlaylistNode {
        return Ok(());
    }
    let Ok(p) = serde_json::from_value::<model::PlaylistNode>(v.clone()) else {
        return Ok(());
    };
    match c.playlists.get(&p.id) {
        Some(cur) if std::mem::discriminant(&cur.kind) != std::mem::discriminant(&p.kind) => {
            Err("it is a folder here and a playlist in the package, or the other way round".into())
        }
        _ => Ok(()),
    }
}

/// A media asset from elsewhere (a package): a location (or its original's) that would name a
/// file outside where its kind keeps files becomes unresolved (relinked like any missing
/// file) rather than reaching that file ([`crate::data::location_stays_inside`]).
fn imported_asset(v: &mut Value) {
    use crate::data::location_stays_inside as inside;
    let Ok(mut a) = serde_json::from_value::<model::MediaAsset>(v.clone()) else {
        return;
    };
    let mut changed = false;
    if !inside(&a.location) {
        a.location = model::AssetLocation::Unresolved;
        changed = true;
    }
    if let Some(p) = a.prep.as_mut()
        && p.original.as_ref().is_some_and(|o| !inside(&o.location))
    {
        p.original = None;
        changed = true;
    }
    if changed && let Ok(new) = serde_json::to_value(&a) {
        tracing::warn!(asset = %a.id.0, "Codex: an imported asset's location left its folder: unresolved");
        *v = new;
    }
}

/// A content document replacing the one with its ID: its revision, write and change.
fn replacement(
    kind: DocumentKind,
    v: Value,
) -> Result<(String, DocWrite, ContentChange), ConfigError> {
    match kind {
        DocumentKind::Library => {
            put_change(v, |d: model::Library, c| c.libraries.push((d.id, Some(d))))
        }
        DocumentKind::Presentation => put_change(v, |d: model::Presentation, c| {
            c.presentations.push((d.id, Some(Arc::new(d))))
        }),
        DocumentKind::PlaylistNode => put_change(v, |d: model::PlaylistNode, c| {
            c.playlists.push((d.id, Some(d)))
        }),
        DocumentKind::Theme => put_change(v, |d: model::Theme, c| c.themes.push((d.id, Some(d)))),
        DocumentKind::MediaAsset => {
            put_change(v, |d: model::MediaAsset, c| c.assets.push((d.id, Some(d))))
        }
        DocumentKind::MediaBin => put_change(v, |d: model::MediaBin, c| {
            c.media_bins.push((d.id, Some(d)))
        }),
        DocumentKind::GlobalGroup => put_change(v, |d: model::GlobalGroup, c| {
            c.global_groups.push((d.id, Some(d)))
        }),
        other => Err(err(
            ErrorCode::Conflict,
            format!("{other:?} documents aren't imported"),
        )),
    }
}

fn merge_change(into: &mut ContentChange, c: ContentChange) {
    into.presentations.extend(c.presentations);
    into.libraries.extend(c.libraries);
    into.playlists.extend(c.playlists);
    into.assets.extend(c.assets);
    into.themes.extend(c.themes);
    into.media_bins.extend(c.media_bins);
    into.global_groups.extend(c.global_groups);
}

#[derive(Debug, PartialEq, Eq)]
enum Merged {
    Added,
    Replaced,
    Same,
}

/// One show document merged into its list (added, or replacing the one with its ID).
#[allow(clippy::type_complexity)]
fn merge_list<T>(
    list: &mut Vec<T>,
    v: Value,
) -> Result<(Merged, Option<(DocWrite, ChangeEvent)>), (String, String)>
where
    T: Document + Clone + serde::Serialize + serde::de::DeserializeOwned,
{
    let id = v
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let doc: T = decode(v).map_err(|e| (id.clone(), e.error.message.clone()))?;
    let rev = revision(&doc);
    let pos = list.iter().position(|d| d.id() == doc.id());
    let m = match pos {
        Some(i) if revision(&list[i]) == rev => return Ok((Merged::Same, None)),
        Some(_) => Merged::Replaced,
        None => Merged::Added,
    };
    let w = DocWrite::put(&doc).map_err(|e| (id.clone(), format!("{e:#}")))?;
    let ev = ChangeEvent {
        kind: T::KIND,
        id: doc.id(),
        change: if m == Merged::Added {
            DocumentChange::Added
        } else {
            DocumentChange::Changed
        },
        revision: Some(rev),
        ops: None,
    };
    match pos {
        Some(i) => list[i] = doc,
        None => list.push(doc),
    }
    Ok((m, Some((w, ev))))
}

/// A stored document read back as `T` (`409` when it can't be).
pub fn decode<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, ConfigError> {
    serde_json::from_value(v).map_err(|e| {
        err(
            ErrorCode::Conflict,
            format!("the trash entry can't be read: {e}"),
        )
    })
}

/// Re-adds one show document as it was stored (keeping every field, its import data too).
fn restore_show_doc<T>(
    list: &[T],
    v: Value,
    make: impl FnOnce(Vec<T>) -> CollectionUpdate,
) -> Result<Planned, ConfigError>
where
    T: Document + Clone + serde::Serialize + serde::de::DeserializeOwned,
{
    let doc: T = decode(v)?;
    if list.iter().any(|d| d.id() == doc.id()) {
        return Err(err(
            ErrorCode::Conflict,
            format!("{} already exists", doc.id()),
        ));
    }
    let write = DocWrite::put(&doc).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?;
    let event = ChangeEvent {
        kind: T::KIND,
        id: doc.id(),
        change: DocumentChange::Added,
        revision: Some(revision(&doc)),
        ops: None,
    };
    let mut new = list.to_vec();
    new.push(doc);
    Ok(Planned::new(vec![write], make(new), vec![event]))
}

/// Notes a document imported with some of its actions tidied
/// ([`crate::Server::check_show_doc`]).
fn tidied(
    out: &mut protocol::PackageImported,
    kind: DocumentKind,
    id: uuid::Uuid,
    name: &str,
    notes: Vec<String>,
) {
    if notes.is_empty() {
        return;
    }
    out.tidied.push(protocol::PackageSkipped {
        kind,
        id: id.to_string(),
        name: name.to_string(),
        reason: notes.join("; "),
    });
}

/// The plan of a restore: the documents recreated in order (parents first), each validated
/// against the content as the ones before it left it.
/// A trash restore's put-back ([`Writer::restore`]): what the delete moved out of the folder or
/// bin goes back, into `planned` (the restore's change), of it only what is still where the
/// delete put it. A playlist or folder still in the folder it was moved to goes back into the
/// restored folder at its place; items still in the bin they were moved into leave it (the
/// restored bin holds them again). (Bins a bin folder's delete moved up are not in the trash:
/// the delete's answer names them.) Answers how many went back.
fn put_back(
    content: &CollectionContent,
    moved: &model::MovedContents,
    planned: &mut Planned,
) -> Result<u32, ConfigError> {
    let CollectionUpdate::Content(change) = &mut planned.update else {
        return Ok(0);
    };
    let mut n = 0u32;
    for m in &moved.playlists {
        let Some(cur) = content.playlists.get(&m.id) else {
            continue;
        };
        if cur.parent != m.to {
            continue;
        }
        let mut p = cur.clone();
        p.parent = Some(m.from);
        p.sort_key = m.sort_key.clone();
        planned
            .writes
            .push(DocWrite::put(&p).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?);
        planned.events.push(ChangeEvent {
            kind: DocumentKind::PlaylistNode,
            id: p.id.0,
            change: DocumentChange::Changed,
            revision: Some(revision(&p)),
            ops: None,
        });
        change.playlists.push((p.id, Some(p)));
        n += 1;
    }
    // The items out of each bin they went into (one write per bin).
    let mut bins: Vec<model::MediaBin> = Vec::new();
    for m in &moved.items {
        let at = match bins.iter().position(|b| b.id == m.to) {
            Some(i) => i,
            None => match content.media_bins.iter().find(|b| b.id == m.to) {
                Some(b) => {
                    bins.push(b.clone());
                    bins.len() - 1
                }
                None => continue,
            },
        };
        if let model::MediaBinKind::Manual { items } = &mut bins[at].kind {
            let before = items.len();
            items.retain(|i| !m.items.contains(&i.id));
            n += (before - items.len()) as u32;
        }
    }
    for b in bins {
        if content.media_bins.contains(&b) {
            continue;
        }
        planned
            .writes
            .push(DocWrite::put(&b).map_err(|e| err(ErrorCode::Internal, format!("{e:#}")))?);
        planned.events.push(ChangeEvent {
            kind: DocumentKind::MediaBin,
            id: b.id.0,
            change: DocumentChange::Changed,
            revision: Some(revision(&b)),
            ops: None,
        });
        change.media_bins.push((b.id, Some(b)));
    }
    Ok(n)
}

fn restore_plan(
    sh: &Shared,
    content: &CollectionContent,
    kind: DocumentKind,
    docs: Vec<Value>,
) -> Result<Planned, ConfigError> {
    let one = || {
        docs.first()
            .cloned()
            .ok_or_else(|| err(ErrorCode::Conflict, "the trash entry is empty"))
    };
    let show = |timers, props, messages, stage_layouts| CollectionUpdate::ShowDocs {
        timers,
        props,
        messages,
        stage_layouts,
    };
    match kind {
        DocumentKind::Timer => {
            restore_show_doc(&content.timers, one()?, |l| show(Some(l), None, None, None))
        }
        DocumentKind::Prop => {
            restore_show_doc(&content.props, one()?, |l| show(None, Some(l), None, None))
        }
        DocumentKind::Message => restore_show_doc(&content.messages, one()?, |l| {
            show(None, None, Some(l), None)
        }),
        DocumentKind::StageLayout => restore_show_doc(&content.stage_layouts, one()?, |l| {
            show(None, None, None, Some(l))
        }),
        DocumentKind::ClearGroup => restore_show_doc(&content.clear_groups, one()?, |l| {
            CollectionUpdate::Actions {
                macros: None,
                clear_groups: Some(l),
            }
        }),
        DocumentKind::Macro => {
            restore_show_doc(&content.macros, one()?, |l| CollectionUpdate::Actions {
                macros: Some(l),
                clear_groups: None,
            })
        }
        DocumentKind::TranseptScene => restore_show_doc(&content.transept_scenes, one()?, |l| {
            CollectionUpdate::Transept {
                scenes: Some(l),
                titles: None,
            }
        }),
        DocumentKind::TranseptTitle => restore_show_doc(&content.transept_titles, one()?, |l| {
            CollectionUpdate::Transept {
                scenes: None,
                titles: Some(l),
            }
        }),
        DocumentKind::Library
        | DocumentKind::Presentation
        | DocumentKind::PlaylistNode
        | DocumentKind::Theme
        | DocumentKind::MediaBin
        | DocumentKind::GlobalGroup => {
            let mut cur = content.clone();
            let mut change = ContentChange::default();
            let (mut writes, mut events) = (Vec::new(), Vec::new());
            for v in docs {
                let plan = sh.recreate(&cur, kind, v)?;
                cur = cur.with_change(&plan.change);
                change.presentations.extend(plan.change.presentations);
                change.libraries.extend(plan.change.libraries);
                change.playlists.extend(plan.change.playlists);
                change.themes.extend(plan.change.themes);
                change.media_bins.extend(plan.change.media_bins);
                change.global_groups.extend(plan.change.global_groups);
                writes.extend(plan.writes);
                events.extend(plan.events);
            }
            Ok(Planned::new(
                writes,
                CollectionUpdate::Content(change),
                events,
            ))
        }
        other => Err(err(
            ErrorCode::Conflict,
            format!("{other:?} documents can't be restored"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_presentation_or_playlist_without_a_name_gets_one() {
        use serde_json::json;
        for kind in [DocumentKind::Presentation, DocumentKind::PlaylistNode] {
            for blank in [json!({}), json!({"name": ""}), json!({"name": "  \t "})] {
                let mut v = blank;
                assert!(name_given(kind, &mut v).is_some(), "{kind:?}");
                assert_eq!(v["name"], NO_NAME);
            }
            let mut v = json!({"name": "Sunday set"});
            assert_eq!(name_given(kind, &mut v), None);
            assert_eq!(v["name"], "Sunday set");
            let mut v = json!({"name": "x".repeat(MAX_NAME + 40)});
            assert!(name_given(kind, &mut v).is_some());
            assert_eq!(v["name"].as_str().unwrap().chars().count(), MAX_NAME);
        }
        // Other kinds are left as they are.
        let mut v = json!({"name": ""});
        assert_eq!(name_given(DocumentKind::Theme, &mut v), None);
        assert_eq!(v["name"], "");
    }

    /// E04-3: a forwarded write that reaches the writer after its deadline is refused, even
    /// with the writer free; before the deadline it gets it.
    #[tokio::test]
    async fn a_write_past_its_deadline_is_refused_even_with_the_writer_free() {
        let w = Writer::new();
        let late = tokio::time::Instant::now() - std::time::Duration::from_millis(1);
        let r = WRITER_DEADLINE.scope(late, w.hold()).await;
        assert!(r.is_err(), "refused after the deadline");
        let soon = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        assert!(WRITER_DEADLINE.scope(soon, w.hold()).await.is_ok());
        assert!(
            w.hold().await.is_ok(),
            "no deadline: waits as long as it takes"
        );
    }

    /// Review 8: a document's trash entries are read newest first (the index is appended to).
    #[test]
    fn trash_entries_are_read_newest_first() {
        let (collection, other) = (CollectionId::new(), CollectionId::new());
        let doc = uuid::Uuid::new_v4();
        let entry = |c: CollectionId, kind: DocumentKind, d: uuid::Uuid| TrashEntry {
            schema_version: 1,
            id: uuid::Uuid::new_v4(),
            collection: c,
            kind,
            doc_id: d,
            name: String::new(),
            deleted_at: String::new(),
            expires_at: String::new(),
            by: ChangeBy::default(),
            document: None,
            subtree: Vec::new(),
            moved: None,
            moved_count: 0,
            subtree_count: 0,
        };
        let index = [
            entry(collection, DocumentKind::Macro, doc),
            entry(other, DocumentKind::Macro, doc),
            entry(collection, DocumentKind::Macro, doc),
            entry(collection, DocumentKind::Theme, doc),
            entry(collection, DocumentKind::Macro, uuid::Uuid::new_v4()),
            entry(collection, DocumentKind::Macro, doc),
        ];
        let got = trash_entries_of(index.iter(), collection, DocumentKind::Macro, doc);
        assert_eq!(got, [index[5].id, index[2].id, index[0].id]);
    }
}

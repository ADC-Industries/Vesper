//! Reading a collection's part sets back into its documents (the richer-sets plan, stage 3:
//! "Truth" read-back and the campuses' attach; owner 2026-12-17).
//!
//! The documents stay the working copy ([`super::content_publish`]); what reaches a
//! collection's part sets from elsewhere (another campus's change, synced; a change made in
//! the library's own tools) is read back into them by [`read_back`], run by the publish
//! runner after each publish pass:
//!
//! - **What is looked at.** The library's set events since the place last read
//!   ([`Record::seq`], IDN's `set_changes`, [`cs::catch_up`]) of the collections' part sets,
//!   gathered ([`Pending`]): entries added or changed are read by id; a part new here
//!   (`made`), one whose layout (folders) changed, every part after a catch-up `reset` (and
//!   the first time), and a collection's parts after it took another campus's top-level set
//!   ([`super::content_publish::CollectionRecord::reread`]) are listed whole, once. Only a
//!   collection whose own content was published once (converted) is read back: its own
//!   content goes first.
//! - **Applied** (written through the Codex writer as an ordinary change, logged and
//!   announced, the version it replaces kept in the history first:
//!   [`super::writer::Writer::merge_from_sets`]): an entry changed or added elsewhere, its
//!   content file decoded; a `library` entry as the shelf's name and default template; a
//!   playlist folder of a set folder (made elsewhere without Vesper's data: its id a UUID v5
//!   of the set and folder, [`folder_playlist_id`]); a presentation's shelf and a playlist's
//!   folder from the entry's set folder (IDN merges where an entry is per entry). Library
//!   media a document names that this collection has no asset for get one (from the content
//!   file's assets): the item named when its file is here, else an item here with the same
//!   SHA-256 (no second copy: that file is never fetched for it), else the item named, not
//!   here yet (it came in the collection's set of documents' media, or a playlist's in the
//!   playlists' media set, [`super::content_publish`]: fetched by the campuses' rules; the
//!   document opens, its media missing until then). The document's record keeps the items its
//!   file names, so this campus's pass never adds its own copy of those bytes to the set. Order is never read (nor sent): a document keeps its place
//!   here. The record takes the entry's revision and the document's new fingerprint, so the
//!   pass doesn't publish it straight back.
//! - **Held.** Never over an edit here not yet published ([`Record::unpublished`]: the pass
//!   publishes it and finds the change made elsewhere, [`ChoiceWhy::ChangedElsewhere`]), nor
//!   into a document waiting for a choice. An entry IDN kept twice (`conflict_of`) marks its
//!   document [`ChoiceWhy::Conflict`]; a document at both campuses with other content when
//!   their sets met (an attach) [`ChoiceWhy::BothCampuses`]: a person chooses (stage 4). A
//!   content file of a newer format or schema is kept unread ([`DocRecord::held`], said once
//!   in the log), never overwritten or published over; read again at every pass, it is taken
//!   once this server reads it (updated, or its entry changed since; edited here meanwhile:
//!   [`ChoiceWhy::ChangedElsewhere`]). A content file over [`MAX_CONTENT_FILE`] is never read
//!   (a problem). A file not on this box yet, or a document the writer didn't take, is read
//!   at a later pass ([`Record::retry`]); a part that couldn't be listed is listed whole
//!   again (after a reset, the place in the events isn't moved on).
//! - **Removals.** An entry gone from a part does not delete the document here, unless it
//!   went by a delete made at another campus for every campus that this campus accepted
//!   (IDN's `deleted_elsewhere`; accepted unless "Accept deletes made everywhere at other
//!   campuses" is off, [`super::campuses`]): then the document goes into Vesper's trash
//!   ([`super::writer::Writer::delete_from_elsewhere`]), marked first
//!   ([`super::content_publish::DocRecord::gone_elsewhere`]: never published again; the trash
//!   tried again at every pass until done); one live on this box (or a presentation of the
//!   live playlist) is kept until it isn't; a shelf stays. Another entry for the document
//!   still there (the other of two entries, one chosen at another campus; the part's winning
//!   set, a duplicate emptied at another campus) takes the record over instead: nothing goes.
//!   After a catch-up `reset` (events lost) an entry that IDN's `sync_deleted` lists (what
//!   sync deleted here, a delete made elsewhere for every campus; IDN Beta72) is taken the
//!   same way; one IDN's `sync_left` lists (taken out at this campus only: by hand, or
//!   Vesper's own delete "only here") is not; with `sync_deleted` full
//!   ([`cp::SYNC_DELETED_KEPT`] rows), a removal not in it waits for a person
//!   ([`super::content_publish::DocRecord::gone_unknown`]). Any other removal (by hand here)
//!   only drops the record, its entry kept as left
//!   ([`super::content_publish::CollectionRecord::left`]): the pass publishes the document
//!   again in that entry, taken again (IDN's `rejoin`).

use crate::content_file::{ContentFile, ContentFileError, canonical_bytes, sha256_hex};
use crate::content_publish::{
    self as cp, ChoiceWhy, CollectionRecord, DocRecord, FolderRecord, PublishInput, Record,
};
use crate::content_sets::{self as cs, CatchUp, ContentEntry, EntryKind, PART_KIND, Part, Pending};
use crate::library::MediaLibrary;
use crate::{Shared, Show};
use model::{
    AssetLocation, ChangeBy, CollectionId, DocumentKind, Library, MediaAsset, MediaAssetId,
    PlaylistNode, PlaylistNodeKind,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// The most a content entry's file may have to be read (bigger: a problem, never read).
pub const MAX_CONTENT_FILE: u64 = 32 * 1024 * 1024;

/// The entries IDN's `sync_deleted` rows `rows` say sync deleted here by a delete made at
/// another campus for every campus (`"what": "entry"`, `everywhere` not `false`).
pub fn deleted_entries(rows: &[Value]) -> Vec<String> {
    crate::bin_sets::deleted_for_every_campus(rows, "entry")
}

/// The namespace of the ids of playlist folders made elsewhere (a set folder without
/// Vesper's data).
pub const FOLDER_NAMESPACE: uuid::Uuid =
    uuid::Uuid::from_u128(0x6f1c_2a7e_93b4_4d55_8e21_0c9a_5b3d_7e10);

/// The playlist folder id of set folder `folder` of set `set` made without Vesper's data.
pub fn folder_playlist_id(set: &str, folder: &str) -> uuid::Uuid {
    uuid::Uuid::new_v5(&FOLDER_NAMESPACE, format!("{set}/{folder}").as_bytes())
}

/// Vesper's document kind of an entry kind.
pub fn doc_kind(k: EntryKind) -> DocumentKind {
    match k {
        EntryKind::Presentation => DocumentKind::Presentation,
        EntryKind::Library => DocumentKind::Library,
        EntryKind::Playlist => DocumentKind::PlaylistNode,
        EntryKind::Theme => DocumentKind::Theme,
    }
}

/// A document to write.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadDoc {
    pub collection: CollectionId,
    pub kind: DocumentKind,
    pub id: uuid::Uuid,
    /// The document, its shelf or folder and place set.
    pub doc: Value,
    /// Its record once written (its fingerprint then filled in): a content entry's.
    pub record: Option<(String, DocRecord)>,
    /// A set folder's record once written (a shelf's or a playlist folder's).
    pub folder: Option<(String, FolderRecord)>,
    /// The entry read (retried when the write doesn't happen).
    pub entry: Option<(String, String)>,
}

/// A document to put into the trash (deleted at another campus for every campus).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToTrash {
    pub collection: CollectionId,
    pub kind: DocumentKind,
    pub id: uuid::Uuid,
    pub key: String,
}

/// What a read-back found to do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadPlan {
    /// To write, in order (assets, shelves, folders parents first, then the rest).
    pub docs: Vec<ReadDoc>,
    pub trash: Vec<ToTrash>,
    /// Documents found to need a choice now: (collection, key).
    pub needs_choice: Vec<(CollectionId, String)>,
    /// Documents held unread (a newer format): (collection, key).
    pub held: Vec<(CollectionId, String)>,
    /// Records dropped (an entry removed here by hand: the pass publishes it again).
    pub dropped: Vec<(CollectionId, String)>,
    pub problems: Vec<String>,
}

/// Where an entry's set folder puts its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// The part's top: no shelf, no folder.
    Top,
    /// That shelf or playlist folder.
    In(uuid::Uuid),
    /// A folder Vesper can't map: left as it is here.
    Unknown,
}

/// The set events to read: those since the place recorded (`None` the first time: a reset,
/// every part listed). Blocking.
pub fn events(lib: &MediaLibrary, record: &Record) -> Result<CatchUp, String> {
    let since = record.seq.unwrap_or(0);
    let c = cs::catch_up(lib, since, None).map_err(|e| e.to_string())?;
    Ok(match (record.seq, c) {
        (None, CatchUp::Events { seq, .. }) => CatchUp::Reset { seq },
        (_, c) => c,
    })
}

fn sort_order(d: &ReadDoc) -> u8 {
    match d.kind {
        DocumentKind::MediaAsset => 0,
        DocumentKind::Library => 1,
        DocumentKind::PlaylistNode if d.folder.is_some() => 2,
        DocumentKind::Theme => 3,
        DocumentKind::Presentation => 4,
        _ => 5,
    }
}

pub(crate) fn entry_sha(kind: EntryKind, e: &ContentEntry) -> String {
    match kind {
        EntryKind::Library => e
            .data
            .as_ref()
            .map(|d| sha256_hex(&canonical_bytes(d)))
            .unwrap_or_default(),
        _ => e
            .data
            .as_ref()
            .and_then(|d| d.get("sha256"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    }
}

fn entry_doc_id(e: &ContentEntry) -> Option<uuid::Uuid> {
    e.data.as_ref()?.get("id")?.as_str()?.parse().ok()
}

/// The uuid a folder record's key names (`library/<id>`, `playlist/<id>`).
fn key_id(key: &str) -> Option<uuid::Uuid> {
    key.split_once('/')?.1.parse().ok()
}

/// Set folders of the sets asked, read once each.
struct Folders<'a> {
    lib: &'a MediaLibrary,
    read: HashMap<String, BTreeMap<String, idn_library::index::SetFolder>>,
}

impl Folders<'_> {
    fn of(&mut self, set: &str) -> &BTreeMap<String, idn_library::index::SetFolder> {
        if !self.read.contains_key(set) {
            let folders = cs::read_set(self.lib, set, &[PART_KIND])
                .map(|s| s.folders)
                .unwrap_or_default();
            self.read.insert(set.to_string(), folders);
        }
        &self.read[set]
    }

    /// The shelf or playlist folder set folder `folder` of `set` (part `part`) stands for.
    fn target(
        &mut self,
        rec: &CollectionRecord,
        set: &str,
        part: Part,
        folder: Option<&str>,
    ) -> Target {
        let Some(folder) = folder else {
            return Target::Top;
        };
        if let Some(id) = rec
            .folders
            .iter()
            .find(|(_, f)| f.id == folder && f.set == set)
            .and_then(|(k, _)| key_id(k))
        {
            return Target::In(id);
        }
        let Some(f) = self.of(set).get(folder) else {
            return Target::Unknown;
        };
        folder_id(set, part, f).map_or(Target::Unknown, Target::In)
    }
}

/// The shelf (Presentations) or playlist folder (Playlists) set folder `f` of `set` stands
/// for, by its data (a playlist folder without: [`folder_playlist_id`]).
fn folder_id(set: &str, part: Part, f: &idn_library::index::SetFolder) -> Option<uuid::Uuid> {
    let data = |k: &str| {
        f.data
            .as_ref()
            .and_then(|d| d.get(k))
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
    };
    match part {
        Part::Presentations => data("library"),
        Part::Playlists => Some(data("playlist").unwrap_or_else(|| folder_playlist_id(set, &f.id))),
        Part::Themes => None,
    }
}

fn set_member(doc: &mut Value, field: &str, t: Target) {
    let Value::Object(o) = doc else { return };
    match t {
        Target::Top => {
            o.remove(field);
        }
        Target::In(id) => {
            o.insert(field.into(), json!(id.to_string()));
        }
        Target::Unknown => {}
    }
}

/// The local document `id` of `kind` of `c` as stored (`None`: not there).
pub(crate) fn local_doc(
    c: &crate::data::CollectionContent,
    kind: DocumentKind,
    id: uuid::Uuid,
) -> Option<Value> {
    match kind {
        DocumentKind::Presentation => c
            .presentation(model::PresentationId(id))
            .and_then(|p| serde_json::to_value(p).ok()),
        DocumentKind::Library => c
            .libraries
            .get(&model::LibraryId(id))
            .and_then(|l| serde_json::to_value(l).ok()),
        DocumentKind::PlaylistNode => c
            .playlists
            .get(&model::PlaylistId(id))
            .and_then(|p| serde_json::to_value(p).ok()),
        DocumentKind::Theme => c
            .themes
            .get(&model::ThemeId(id))
            .and_then(|t| serde_json::to_value(t).ok()),
        _ => None,
    }
}

/// What to read back now from `catch` (the set events, [`events`]) for `inputs` (every live
/// collection), the record kept up to date (its place, the documents held, waiting for a
/// choice or dropped; those to write recorded by the caller once written). Blocking.
pub fn plan(
    lib: &MediaLibrary,
    inputs: &[PublishInput],
    record: &mut Record,
    catch: CatchUp,
) -> ReadPlan {
    let mut plan = ReadPlan::default();
    let server = lib.server();
    // The parts read back: of the collections whose own content went first.
    let mut part_of: BTreeMap<String, (usize, Part)> = BTreeMap::new();
    for (i, input) in inputs.iter().enumerate() {
        let Some(rec) = record.collections.get(&input.id) else {
            continue;
        };
        if !rec.converted {
            continue;
        }
        for p in Part::ALL {
            let s = rec.parts.of(p);
            if !s.is_empty() {
                part_of.insert(s.to_string(), (i, p));
            }
        }
    }
    let (events, seq, reset) = match catch {
        CatchUp::Events { events, seq } => (events, seq, false),
        CatchUp::Reset { seq } => (Vec::new(), seq, true),
    };
    let mut pending = Pending::default();
    let mut gone_elsewhere: BTreeSet<String> = BTreeSet::new();
    for e in &events {
        if !part_of.contains_key(&e.set) {
            continue;
        }
        if let cs::SetChange::DeletedElsewhere { ids, by } = &e.change {
            if !ids.is_empty() {
                tracing::info!(set = %e.set, by = ?by, "Codex: entries of a collection's content deleted at another campus for every campus");
            }
            gone_elsewhere.extend(ids.iter().cloned());
        }
        pending.take(e);
    }
    // After a reset (the events were lost, or the first time): what sync deleted here, a
    // delete made at another campus for every campus (IDN's `sync_deleted`), is taken as its
    // event would have been. What was taken out here (IDN's `sync_left`: by hand, or Vesper's
    // own delete "only here") is not: a document still here is published again, as after a
    // removal by hand seen in the events. IDN keeps the last [`cp::SYNC_DELETED_KEPT`] rows
    // per synced set: a list that full may have lost older ones, so a collection's removals
    // not in it can't be told from removals by hand (`cut`: they wait for a person).
    let mut cut: BTreeSet<CollectionId> = BTreeSet::new();
    if reset && let Some(srv) = server.as_deref() {
        for input in inputs {
            let Some(rec) = record.collections.get(&input.id) else {
                continue;
            };
            if !rec.converted {
                continue;
            }
            for set in [&rec.top, &rec.parts.playlists] {
                // (Not synced: nothing to say.)
                if !set.is_empty()
                    && let Ok(rows) = srv.sync_deleted(set)
                {
                    if rows.len() >= cp::SYNC_DELETED_KEPT {
                        cut.insert(input.id);
                    }
                    gone_elsewhere.extend(deleted_entries(&rows));
                }
            }
        }
    }
    // Documents deleted at another campus for every campus while in use here: into the trash
    // now (still in use: kept for the next pass), unless edited here since (the pass then
    // publishes them again).
    for input in inputs {
        let Some(rec) = record.collections.get_mut(&input.id) else {
            continue;
        };
        let keys: Vec<String> = rec
            .docs
            .iter()
            .filter(|(_, d)| d.gone_elsewhere)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            let Some((kind, id)) = key_parts(&key) else {
                continue;
            };
            let dk = doc_kind(kind);
            match input.content.hashes.get(&(dk, id)) {
                Some(h) if *h == rec.docs[&key].hash => plan.trash.push(ToTrash {
                    collection: input.id,
                    kind: dk,
                    id,
                    key,
                }),
                Some(_) => {}
                None => {
                    rec.docs.remove(&key);
                }
            }
        }
    }
    // Parts listed whole.
    let whole: BTreeSet<String> = part_of
        .iter()
        .filter(|(s, (i, _))| {
            reset
                || record.collections[&inputs[*i].id].reread
                || pending.reread.contains(*s)
                || pending.layout.contains(*s)
        })
        .map(|(s, _)| s.clone())
        .collect();
    let mut seen: Vec<(String, ContentEntry)> = Vec::new();
    let mut listed: BTreeSet<String> = BTreeSet::new();
    // Collections a listing failed for: listed whole again at the next pass (and after a
    // reset, the place in the events not moved on).
    let mut unlisted: BTreeSet<CollectionId> = BTreeSet::new();
    for s in &whole {
        let (i, p) = part_of[s];
        match cs::list_entries(lib, s, p.kinds(), None) {
            Ok(es) => {
                listed.insert(s.clone());
                seen.extend(es.into_iter().map(|e| (s.clone(), e)));
            }
            Err(e) => {
                plan.problems.push(format!("listing set {s}: {e}"));
                unlisted.insert(inputs[i].id);
            }
        }
    }
    // Entries by id: those told and those to read again, not the echoes of what this Codex
    // wrote (an event's revision not past the record's).
    let index: HashMap<&str, u64> = record
        .collections
        .values()
        .flat_map(|c| c.docs.values().map(|d| (d.entry.as_str(), d.entry_rev)))
        .collect();
    let mut ids: Vec<String> = pending
        .fetch
        .iter()
        .filter(|(id, told)| match (index.get(id.as_str()), told) {
            (Some(had), Some(told)) => told > had,
            _ => true,
        })
        .map(|(id, _)| id.clone())
        .chain(record.retry.keys().cloned())
        // Held documents, read again each pass: readable once this server reads their format
        // (updated), or changed since.
        .chain(record.collections.values().flat_map(|c| {
            c.docs
                .values()
                .filter(|d| d.held.is_some() && !d.entry.is_empty())
                .map(|d| d.entry.clone())
        }))
        .collect();
    ids.sort();
    ids.dedup();
    record.retry.clear();
    if !ids.is_empty() {
        match cs::entries_by_id(lib, &ids) {
            Ok(b) => {
                for e in b.entries {
                    let Some(set) = e.set.clone() else { continue };
                    if part_of.contains_key(&set) && !listed.contains(&set) {
                        seen.push((set, e));
                    }
                }
            }
            Err(e) => {
                plan.problems.push(format!("reading entries: {e}"));
                for id in ids {
                    record.retry.insert(id, String::new());
                }
            }
        }
    }
    let mut folders = Folders {
        lib,
        read: HashMap::new(),
    };
    // Entries listed whole: the record's entries not among them were removed here.
    let mut present: BTreeSet<String> = BTreeSet::new();
    for (set, e) in seen {
        let (i, part) = part_of[&set];
        present.insert(e.id.clone());
        entry(
            lib,
            server.as_deref(),
            &inputs[i],
            record,
            &set,
            part,
            &e,
            &mut folders,
            &mut plan,
        );
    }
    for s in &listed {
        let (i, part) = part_of[s];
        let c = inputs[i].id;
        let gone: Vec<String> = record.collections[&c]
            .docs
            .values()
            .filter(|d| {
                d.set == *s && !d.needs_choice && !d.gone_elsewhere && !present.contains(&d.entry)
            })
            .map(|d| d.entry.clone())
            .collect();
        for entry in gone {
            pending.removed.entry(entry).or_insert_with(|| s.clone());
        }
        if part != Part::Themes {
            set_folders(&inputs[i], record, s, part, &mut folders, &mut plan);
        }
    }
    removals(
        lib,
        inputs,
        record,
        &pending,
        &gone_elsewhere,
        &part_of,
        &cut,
        &mut plan,
    );
    for input in inputs {
        if let Some(r) = record.collections.get_mut(&input.id)
            && r.converted
        {
            r.reread = unlisted.contains(&input.id);
        }
    }
    if !(reset && !unlisted.is_empty()) {
        record.seq = Some(seq);
    }
    for d in &plan.docs {
        if let Some((id, set)) = &d.entry {
            record.retry.insert(id.clone(), set.clone());
        }
    }
    plan.docs.sort_by_key(sort_order);
    plan
}

/// One entry of a part read back (see the module docs).
#[allow(clippy::too_many_arguments)]
fn entry(
    lib: &MediaLibrary,
    server: Option<&idn_library::server::LibraryServer>,
    input: &PublishInput,
    record: &mut Record,
    set: &str,
    part: Part,
    e: &ContentEntry,
    folders: &mut Folders,
    plan: &mut ReadPlan,
) {
    let Some(kind) = e.entry_kind() else { return };
    if kind.part() != part {
        return;
    }
    let Some(id) = entry_doc_id(e) else { return };
    let key = cp::doc_key(kind, id);
    let dk = doc_kind(kind);
    let c = &input.content;
    let local_hash = c.hashes.get(&(dk, id)).copied();
    let sha = entry_sha(kind, e);
    let rec = record.collections.get_mut(&input.id).unwrap();
    // The second of a pair kept twice: a person chooses.
    if let Some(first) = &e.conflict_of {
        let r = rec.docs.entry(key.clone()).or_insert_with(|| DocRecord {
            entry: first.clone(),
            set: set.to_string(),
            hash: local_hash.unwrap_or_default(),
            ..DocRecord::default()
        });
        if !(r.needs_choice && r.other.as_deref() == Some(e.id.as_str())) {
            r.needs_choice = true;
            r.why = Some(ChoiceWhy::Conflict);
            r.other = Some(e.id.clone());
            tracing::info!(collection = %input.id, doc = %key, "Codex: a document's entry was kept twice (changed at two campuses at once): waits for a choice");
            plan.needs_choice.push((input.id, key));
        }
        return;
    }
    let prev = rec.docs.get(&key).cloned();
    // Held (unread: a newer format): read again each pass, and taken once readable (this
    // server updated, or changed since); an edit here meanwhile then waits for a choice.
    let held = prev.as_ref().is_some_and(|r| r.held.is_some());
    let edited_while_held = prev
        .as_ref()
        .is_some_and(|r| held && local_hash.is_some() && local_hash != Some(r.hash));
    match &prev {
        Some(r) if r.needs_choice => return,
        Some(r) if r.held.is_some() && r.entry != e.id => return,
        Some(r) if r.held.is_some() => {}
        Some(r) if r.entry == e.id && e.rev <= r.entry_rev && e.folder == r.folder => return,
        Some(r) if r.entry != e.id => {
            // Another entry for this document (sets that met): a person chooses.
            if r.sha256 != sha {
                let r = rec.docs.get_mut(&key).unwrap();
                r.needs_choice = true;
                r.why = Some(ChoiceWhy::BothCampuses);
                r.other = Some(e.id.clone());
                plan.needs_choice.push((input.id, key));
            }
            return;
        }
        // An edit (or a delete) here not yet published: the pass publishes it and finds this
        // change.
        Some(r) if local_hash != Some(r.hash) => return,
        None if local_hash.is_some() => {
            // At both campuses when their sets met: the same content taken, other content
            // waits for a choice.
            let same = cp::local_sha(input, kind, id).is_some_and(|s| s == sha);
            rec.docs.insert(
                key.clone(),
                DocRecord {
                    entry: e.id.clone(),
                    set: set.to_string(),
                    item: e.item.clone(),
                    entry_rev: e.rev,
                    hash: local_hash.unwrap_or_default(),
                    sha256: sha.clone(),
                    folder: e.folder.clone(),
                    needs_choice: !same,
                    why: (!same).then_some(ChoiceWhy::BothCampuses),
                    ..DocRecord::default()
                },
            );
            if !same {
                tracing::info!(collection = %input.id, doc = %key, "Codex: a document is at both campuses with other content: waits for a choice");
                plan.needs_choice.push((input.id, key));
            }
            return;
        }
        _ => {}
    }
    let new_record = DocRecord {
        entry: e.id.clone(),
        set: set.to_string(),
        item: e.item.clone(),
        entry_rev: e.rev,
        hash: 0,
        sha256: sha.clone(),
        rev: e
            .data
            .as_ref()
            .and_then(|d| d.get("rev"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        folder: e.folder.clone(),
        ..DocRecord::default()
    };
    let target = match kind {
        EntryKind::Presentation | EntryKind::Playlist => {
            folders.target(rec, set, part, e.folder.as_deref())
        }
        _ => Target::Unknown,
    };
    let same_content = !held && prev.as_ref().is_some_and(|r| r.sha256 == sha);
    let moved = prev.as_ref().is_some_and(|r| r.folder != e.folder);
    let read = |doc: Value| ReadDoc {
        collection: input.id,
        kind: dk,
        id,
        doc,
        record: Some((key.clone(), new_record.clone())),
        folder: None,
        entry: Some((e.id.clone(), set.to_string())),
    };
    if same_content && (!moved || target == Target::Unknown || local_hash.is_none()) {
        // Only its revision (or a folder Vesper can't map) moved.
        let r = rec.docs.get_mut(&key).unwrap();
        r.entry_rev = e.rev;
        r.folder = e.folder.clone();
        return;
    }
    let field = match kind {
        EntryKind::Presentation => "library",
        EntryKind::Playlist => "parent",
        _ => "",
    };
    if same_content {
        // Moved to another shelf or folder elsewhere.
        let Some(mut doc) = local_doc(c, dk, id) else {
            return;
        };
        set_member(&mut doc, field, target);
        plan.docs.push(read(doc));
        return;
    }
    // The library items its content file names (its record's media: the items the
    // publishing campus put in the media set, never a copy here beside them).
    let mut file_media: Option<Vec<String>> = None;
    let mut doc = if kind == EntryKind::Library {
        let mut doc = local_doc(c, dk, id).unwrap_or_else(|| {
            serde_json::to_value(Library {
                id: model::LibraryId(id),
                ..Library::default()
            })
            .unwrap_or(Value::Null)
        });
        doc["name"] = json!(e.name);
        match e.data.as_ref().and_then(|d| d.get("defaultTemplate")) {
            Some(t) if !t.is_null() => doc["defaultTemplate"] = t.clone(),
            _ => {
                if let Value::Object(o) = &mut doc {
                    o.remove("defaultTemplate");
                }
            }
        }
        doc
    } else {
        let Some(format) = kind.format() else { return };
        let path = e
            .item
            .as_ref()
            .filter(|_| !e.missing)
            .and_then(|i| server.and_then(|s| s.path_of(i)));
        if let Some(n) = path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .filter(|n| *n > MAX_CONTENT_FILE)
        {
            plan.problems.push(format!(
                "{key}: its content file is {n} bytes, over the {MAX_CONTENT_FILE} a content file may have: not read"
            ));
            return;
        }
        let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else {
            // Its file isn't on this box yet: read at a later pass.
            record.retry.insert(e.id.clone(), set.to_string());
            return;
        };
        let file = match ContentFile::decode_as(&bytes, format) {
            Ok(f) => f,
            Err(err @ ContentFileError::Newer { .. }) => {
                hold(rec, &key, &new_record, err.to_string(), input.id, plan);
                return;
            }
            Err(err) => {
                plan.problems.push(format!("{key}: {err}"));
                return;
            }
        };
        let mut doc = file.document.clone();
        if let Err(err) = model::migrate(dk, &mut doc) {
            if matches!(err, model::MigrationError::TooNew { .. }) {
                hold(rec, &key, &new_record, err.to_string(), input.id, plan);
            } else {
                plan.problems.push(format!("{key}: {err}"));
            }
            return;
        }
        if doc.get("id").and_then(Value::as_str) != Some(id.to_string().as_str()) {
            plan.problems
                .push(format!("{key}: its content file holds another document"));
            return;
        }
        let mut items: Vec<String> = file.assets.values().map(|a| a.item.clone()).collect();
        items.sort();
        items.dedup();
        file_media = Some(items);
        // Library media it names that this collection has no asset for.
        for (aid, a) in &file.assets {
            let Ok(aid) = aid.parse::<uuid::Uuid>() else {
                continue;
            };
            let aid = MediaAssetId(aid);
            if c.assets.contains_key(&aid)
                || plan
                    .docs
                    .iter()
                    .any(|d| d.collection == input.id && d.id == aid.0)
            {
                continue;
            }
            // Its item: the one named when its file is here, else one here with the same
            // SHA-256 (no second copy), else the one named, not here yet (it travels in the
            // collection's set of documents' media, a playlist's in the playlists' media set:
            // listed, fetched by the campuses' rules; the asset missing meanwhile).
            let asset = MediaAsset {
                id: aid,
                name: a.name.clone(),
                kind: serde_json::from_value(json!(a.kind)).unwrap_or_default(),
                location: AssetLocation::Library {
                    id: lib.local_for(&a.item, &a.sha256),
                    sha256: a.sha256.clone(),
                },
                ..MediaAsset::default()
            };
            if let Ok(v) = serde_json::to_value(&asset) {
                plan.docs.push(ReadDoc {
                    collection: input.id,
                    kind: DocumentKind::MediaAsset,
                    id: aid.0,
                    doc: v,
                    record: None,
                    folder: None,
                    entry: None,
                });
            }
        }
        if !field.is_empty() {
            let t = match (target, local_doc(c, dk, id)) {
                // A folder Vesper can't map: where it is here (or nowhere, new).
                (Target::Unknown, Some(l)) => l
                    .get(field)
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse().ok())
                    .map_or(Target::Top, Target::In),
                (Target::Unknown, None) => Target::Top,
                (t, _) => t,
            };
            set_member(&mut doc, field, t);
        }
        doc
    };
    // A playlist names the copies made here of presentations that aren't here themselves
    // ([`super::content_copies`]).
    if kind == EntryKind::Playlist {
        super::content_copies::as_received(c, &mut doc);
    }
    if edited_while_held {
        // Readable now, edited here meanwhile: a person chooses.
        tracing::info!(collection = %input.id, doc = %key, "Codex: a document held unread is readable now and was edited here meanwhile: waits for a choice");
        let r = rec.docs.get_mut(&key).unwrap();
        *r = DocRecord {
            hash: r.hash,
            rev: r.rev.clone(),
            needs_choice: true,
            why: Some(ChoiceWhy::ChangedElsewhere),
            ..new_record
        };
        plan.needs_choice.push((input.id, key));
        return;
    }
    // Its place here (order is never read).
    if let Some(l) = local_doc(c, dk, id)
        && let Some(k) = l.get("sortKey")
        && let Value::Object(o) = &mut doc
    {
        o.insert("sortKey".into(), k.clone());
    }
    let mut d = read(doc);
    if let (Some(m), Some((_, r))) = (file_media, d.record.as_mut()) {
        r.media = Some(m);
    }
    plan.docs.push(d);
}

/// Kept unread (see the module docs): told (and counted) once, read again each pass.
fn hold(
    rec: &mut CollectionRecord,
    key: &str,
    new_record: &DocRecord,
    why: String,
    collection: CollectionId,
    plan: &mut ReadPlan,
) {
    let had = rec.docs.get(key).and_then(|r| r.held.clone());
    if had.is_none() {
        tracing::warn!(collection = %collection, doc = %key, "Codex: a document from another campus can't be read here and is kept unread: {why}");
    }
    let r = rec
        .docs
        .entry(key.to_string())
        .or_insert_with(|| new_record.clone());
    r.held = Some(why);
    r.entry = new_record.entry.clone();
    r.entry_rev = new_record.entry_rev;
    r.sha256 = new_record.sha256.clone();
    if had.is_none() {
        plan.held.push((collection, key.to_string()));
    }
}

/// A part's set folders read back: playlist folders made or changed elsewhere become (or
/// change) playlist folders here; a shelf's folder made elsewhere is recorded for its shelf.
fn set_folders(
    input: &PublishInput,
    record: &mut Record,
    set: &str,
    part: Part,
    folders: &mut Folders,
    plan: &mut ReadPlan,
) {
    let c = &input.content;
    let all = folders.of(set).clone();
    let id_of = |f: &idn_library::index::SetFolder| folder_id(set, part, f);
    // Parents first.
    let depth = |f: &idn_library::index::SetFolder| {
        let mut n = 0usize;
        let mut at = f.parent.clone();
        while let Some(p) = at {
            n += 1;
            if n > all.len() {
                break;
            }
            at = all.get(&p).and_then(|x| x.parent.clone());
        }
        n
    };
    let mut list: Vec<&idn_library::index::SetFolder> = all.values().collect();
    list.sort_by_key(|f| (depth(f), f.id.clone()));
    let rec = record.collections.get_mut(&input.id).unwrap();
    for f in list {
        let Some(id) = id_of(f) else { continue };
        let fr = FolderRecord {
            id: f.id.clone(),
            set: set.to_string(),
            name: f.name.clone(),
            parent: f.parent.clone(),
        };
        if part == Part::Presentations {
            // A shelf's folder: recorded once its shelf is here (or read now).
            let key = cp::library_folder_key(id);
            if rec.folders.contains_key(&key) {
                continue;
            }
            if c.libraries.contains_key(&model::LibraryId(id)) {
                rec.folders.insert(key, fr);
            } else if let Some(d) = plan
                .docs
                .iter_mut()
                .find(|d| d.collection == input.id && d.kind == DocumentKind::Library && d.id == id)
            {
                d.folder = Some((key, fr));
            }
            continue;
        }
        let key = cp::playlist_folder_key(id);
        if rec.folders.get(&key) == Some(&fr) {
            continue;
        }
        let parent = f.parent.as_ref().and_then(|p| all.get(p)).and_then(id_of);
        let local = c.playlists.get(&model::PlaylistId(id));
        if let Some(l) = local {
            if !matches!(l.kind, PlaylistNodeKind::Folder) {
                plan.problems
                    .push(format!("{key}: a set folder for what is a playlist here"));
                continue;
            }
            // Renamed here, not yet published: the pass renames the set folder.
            if let Some(r) = rec.folders.get(&key)
                && cp::entry_name(&l.name, "Folder") != r.name
            {
                continue;
            }
            if l.name == f.name && l.parent.map(|p| p.0) == parent {
                rec.folders.insert(key, fr);
                continue;
            }
        }
        let mut doc = local
            .and_then(|l| serde_json::to_value(l).ok())
            .unwrap_or_else(|| {
                serde_json::to_value(PlaylistNode {
                    id: model::PlaylistId(id),
                    kind: PlaylistNodeKind::Folder,
                    ..PlaylistNode::default()
                })
                .unwrap_or(Value::Null)
            });
        doc["name"] = json!(f.name);
        set_member(&mut doc, "parent", parent.map_or(Target::Top, Target::In));
        plan.docs.push(ReadDoc {
            collection: input.id,
            kind: DocumentKind::PlaylistNode,
            id,
            doc,
            record: None,
            folder: Some((key, fr)),
            entry: None,
        });
    }
}

/// Other entries for a document than one removed ([`removals`]), the sets read once.
struct OtherEntries<'a> {
    lib: &'a MediaLibrary,
    brief: Option<BTreeMap<String, cs::BriefSet>>,
    listed: HashMap<String, Vec<ContentEntry>>,
    parts: HashMap<(CollectionId, Part), Vec<String>>,
}

impl OtherEntries<'_> {
    /// Another entry for document `id` of `kind` (record `d`) than its own, not `skip`ped:
    /// the record's other (two entries for one document, one chosen at another campus), else
    /// one in a set of its part (the one recorded, or another of the collection's sets
    /// marked as that part: the winner of two). With its set.
    fn find(
        &mut self,
        collection: CollectionId,
        rec: &CollectionRecord,
        d: &DocRecord,
        kind: EntryKind,
        id: uuid::Uuid,
        skip: &dyn Fn(&str) -> bool,
    ) -> Option<(String, ContentEntry)> {
        if let Some(o) = d.other.as_ref().filter(|o| **o != d.entry && !skip(o))
            && let Ok(b) = cs::entries_by_id(self.lib, std::slice::from_ref(o))
            && let Some(e) = b.entries.into_iter().find(|e| e.id == *o)
            && let Some(set) = e.set.clone()
        {
            return Some((set, e));
        }
        let part = kind.part();
        let mut sets = vec![rec.parts.of(part).to_string()];
        if !self.parts.contains_key(&(collection, part)) {
            let found = self.part_sets(rec, part);
            self.parts.insert((collection, part), found);
        }
        sets.extend(self.parts[&(collection, part)].iter().cloned());
        sets.retain(|s| !s.is_empty());
        sets.dedup();
        for s in sets {
            if !self.listed.contains_key(&s) {
                let list = cs::list_entries(self.lib, &s, part.kinds(), None).unwrap_or_default();
                self.listed.insert(s.clone(), list);
            }
            let found = self.listed[&s].iter().find(|e| {
                e.id != d.entry
                    && !skip(&e.id)
                    && e.entry_kind() == Some(kind)
                    && entry_doc_id(e) == Some(id)
            });
            if let Some(e) = found {
                return Some((s.clone(), e.clone()));
            }
        }
        None
    }

    /// The collection's other sets marked as part `part`: under its top-level set, and (the
    /// playlists) at the top level with a marker naming it.
    fn part_sets(&mut self, rec: &CollectionRecord, part: Part) -> Vec<String> {
        if self.brief.is_none() {
            self.brief = Some(cs::sets_brief(self.lib).unwrap_or_default());
        }
        let brief = self.brief.as_ref().unwrap();
        let mut out: Vec<String> = brief
            .values()
            .filter(|b| b.is_part() && b.set.id != rec.parts.of(part))
            .filter(|b| match b.set.parent.as_deref() {
                Some(p) => p == rec.top,
                None => part == Part::Playlists,
            })
            .filter(|b| {
                cs::list_raw(self.lib, &b.set.id, &[PART_KIND], None)
                    .unwrap_or_default()
                    .iter()
                    .any(|m| {
                        cs::part_of_marker(m) == Some(part)
                            && (b.set.parent.is_some()
                                || m.data
                                    .as_ref()
                                    .and_then(|x| x.get("top"))
                                    .and_then(Value::as_str)
                                    == Some(rec.top.as_str()))
                    })
            })
            .map(|b| b.set.id.clone())
            .collect();
        // (The lowest id first: the part's set at every campus.)
        out.sort();
        out
    }
}

/// Entries removed from the parts (see the module docs). Another entry for the document
/// still there (the other of two entries, one chosen at another campus; the winner of two
/// sets for one part, the loser emptied at another campus) takes the record over: nothing
/// goes. Else a delete made at another campus for every campus puts the document into the
/// trash (marked first, [`DocRecord::gone_elsewhere`]: a trash that fails, or a stop before
/// it, is tried again at every pass); after a reset whose list of deletes from elsewhere was
/// full (`cut`), a removal not in it waits for a person ([`DocRecord::gone_unknown`]); any
/// other removal (here, by hand) drops the record, the entry kept as left
/// ([`cp::CollectionRecord::left`]): the pass publishes the document again in it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn removals(
    lib: &MediaLibrary,
    inputs: &[PublishInput],
    record: &mut Record,
    pending: &Pending,
    gone_elsewhere: &BTreeSet<String>,
    part_of: &BTreeMap<String, (usize, Part)>,
    cut: &BTreeSet<CollectionId>,
    plan: &mut ReadPlan,
) {
    let mut others = OtherEntries {
        lib,
        brief: None,
        listed: HashMap::new(),
        parts: HashMap::new(),
    };
    let skip = |e: &str| pending.removed.contains_key(e) || gone_elsewhere.contains(e);
    for (entry, set) in &pending.removed {
        let found = inputs.iter().find_map(|input| {
            let rec = record.collections.get(&input.id)?;
            let (k, d) = rec.docs.iter().find(|(_, d)| d.entry == *entry)?;
            (set.is_empty() || part_of.contains_key(set) || d.set == *set)
                .then(|| (input, k.clone(), d.clone()))
        });
        let Some((input, key, d)) = found else {
            continue;
        };
        if d.gone_elsewhere {
            // (Gone at every campus already, waiting for the trash.)
            continue;
        }
        let Some((kind, id)) = key_parts(&key) else {
            continue;
        };
        if let Some((alt_set, alt)) = others.find(
            input.id,
            &record.collections[&input.id],
            &d,
            kind,
            id,
            &skip,
        ) {
            let r = record
                .collections
                .get_mut(&input.id)
                .unwrap()
                .docs
                .get_mut(&key)
                .unwrap();
            let other_content = entry_sha(kind, &alt) != r.sha256;
            r.entry = alt.id.clone();
            r.set = alt_set;
            r.item = alt.item.clone();
            r.entry_rev = alt.rev;
            r.folder = alt.folder.clone();
            r.other = None;
            if !r.needs_choice && other_content {
                r.needs_choice = true;
                r.why = Some(ChoiceWhy::BothCampuses);
                plan.needs_choice.push((input.id, key.clone()));
            }
            tracing::info!(collection = %input.id, doc = %key, entry = %alt.id, "Codex: a document's entry went; its other entry takes it over");
            continue;
        }
        let dk = doc_kind(kind);
        let local_hash = input.content.hashes.get(&(dk, id)).copied();
        let rec = record.collections.get_mut(&input.id).unwrap();
        let elsewhere = gone_elsewhere.contains(entry);
        if elsewhere && local_hash.is_some() {
            if kind == EntryKind::Library {
                tracing::info!(collection = %input.id, doc = %key, "Codex: a shelf deleted at another campus stays here");
                continue;
            }
            if local_hash != Some(d.hash) {
                tracing::info!(collection = %input.id, doc = %key, "Codex: a document deleted at another campus has an edit here: kept, published again");
                rec.docs.remove(&key);
                plan.dropped.push((input.id, key));
                continue;
            }
            tracing::info!(collection = %input.id, doc = %key, "Codex: a document deleted at another campus for every campus goes into the trash (kept while it is in use here)");
            rec.docs.get_mut(&key).unwrap().gone_elsewhere = true;
            plan.trash.push(ToTrash {
                collection: input.id,
                kind: dk,
                id,
                key,
            });
            continue;
        }
        if !elsewhere && local_hash.is_some() && cut.contains(&input.id) {
            let r = rec.docs.get_mut(&key).unwrap();
            if !r.gone_unknown {
                tracing::warn!(collection = %input.id, doc = %key, "Codex: a document's entry went while this server was away, and whether it was deleted at another campus for every campus can't be told (IDN's list of those is full): it waits for a choice");
                plan.needs_choice.push((input.id, key.clone()));
            }
            r.gone_unknown = true;
            r.needs_choice = true;
            r.why = Some(ChoiceWhy::ChangedElsewhere);
            r.other = None;
            continue;
        }
        tracing::info!(collection = %input.id, doc = %key, "Codex: a document's entry was removed from its set here: published again");
        if local_hash.is_some() {
            rec.left.insert(
                key.clone(),
                cp::LeftEntry {
                    entry: d.entry.clone(),
                    set: d.set.clone(),
                    item: d.item.clone(),
                    sha256: d.sha256.clone(),
                    at: cp::now_ms(),
                },
            );
        }
        rec.docs.remove(&key);
        plan.dropped.push((input.id, key));
    }
}

/// A record key's ([`cp::doc_key`]) kind and document id.
pub fn key_parts(key: &str) -> Option<(EntryKind, uuid::Uuid)> {
    key.split_once('/')
        .and_then(|(k, i)| Some((EntryKind::parse(k)?, i.parse::<uuid::Uuid>().ok()?)))
}

/// What a read-back did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadPass {
    pub written: usize,
    pub trashed: usize,
    pub needs_choice: usize,
    pub held: usize,
    pub problems: Vec<String>,
    /// Every document waiting for a choice or held, after it ([`Record::waiting`]).
    pub waiting: BTreeSet<(CollectionId, String)>,
}

/// Whether document `id` of `kind` of `collection` is in use on this box or on a show box of
/// the site that shows the collection and is online ([`super::box_live`]): live, or a
/// presentation of a live playlist.
pub fn in_use(sh: &Shared, collection: CollectionId, kind: DocumentKind, id: uuid::Uuid) -> bool {
    let live = live_anywhere(sh, collection);
    if live.contains(&(kind, id)) {
        return true;
    }
    if kind != DocumentKind::Presentation {
        return false;
    }
    let Some(c) = sh.collection_content(collection) else {
        return false;
    };
    let needle = id.to_string();
    live.iter()
        .filter(|(k, _)| *k == DocumentKind::PlaylistNode)
        .filter_map(|(_, p)| c.playlists.get(&model::PlaylistId(*p)))
        .any(|p| {
            serde_json::to_string(&p.kind)
                .map(|s| s.contains(&needle))
                .unwrap_or(false)
        })
}

/// The documents of `collection` live on this box (when it shows the collection) and on the
/// show boxes online that show it, as each last told ([`super::link::Link::live_on_boxes`]).
pub fn live_anywhere(sh: &Shared, collection: CollectionId) -> Vec<(DocumentKind, uuid::Uuid)> {
    let mut live = if sh.codex().active == collection {
        sh.live_documents()
    } else {
        Vec::new()
    };
    live.extend(sh.codex_link().live_on_boxes(collection));
    live
}

/// Puts document `id` of `kind` of `collection`, deleted at another campus for every campus,
/// into the trash (by `by`) unless it is in use here or on a show box ([`in_use`]).
/// `Ok(true)`: put into the trash; `Ok(false)`: in use, kept (the next pass tries again); `Err`: why the delete
/// failed.
pub async fn trash_gone(
    sh: &Arc<Shared>,
    show: &dyn Show,
    collection: CollectionId,
    kind: DocumentKind,
    id: uuid::Uuid,
    by: ChangeBy,
) -> Result<bool, String> {
    if in_use(sh, collection, kind, id) {
        return Ok(false);
    }
    sh.codex_writer()
        .delete_from_elsewhere(sh, show, collection, kind, id, by)
        .await
        .map(|_| true)
        .map_err(|e| e.error.message)
}

/// The read-back (see the module docs): planned against the library, written through the
/// Codex writer, the record saved. Run on the box that hosts the Codex, after a publish
/// pass.
pub async fn read_back(sh: &Arc<Shared>, show: &dyn Show) -> ReadPass {
    let mut out = ReadPass::default();
    let s = sh.clone();
    let planned = tokio::task::spawn_blocking(move || -> Result<(ReadPlan, Record), String> {
        let lib = s.library().clone();
        let codex = s.codex();
        let dir = codex.layout.codex();
        let mut inputs = Vec::new();
        for c in &codex.collections {
            let id = c.collection.id;
            let Some(content) = s.collection_content(id) else {
                continue;
            };
            inputs.push(PublishInput {
                id,
                top: String::new(),
                library_folder: super::library::folder_for(&c.collection.name, id),
                content,
                playlists: None,
            });
        }
        drop(codex);
        let mut record = Record::load(&dir);
        let catch = events(&lib, &record)?;
        let plan = plan(&lib, &inputs, &mut record, catch);
        if let Err(e) = record.save(&dir) {
            tracing::warn!("Codex: {e}");
        }
        Ok((plan, record))
    })
    .await;
    let (plan, mut record) = match planned {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            out.problems.push(e);
            return out;
        }
        Err(e) => {
            out.problems.push(e.to_string());
            return out;
        }
    };
    out.needs_choice = plan.needs_choice.len();
    out.held = plan.held.len();
    out.problems.extend(plan.problems.iter().cloned());
    let dir = sh.codex().layout.codex();
    let by = ChangeBy {
        client: "media library (sets)".into(),
        client_id: None,
        machine: sh.auth().identity().id.to_string(),
    };
    let mut per: BTreeMap<CollectionId, Vec<ReadDoc>> = BTreeMap::new();
    for d in plan.docs {
        per.entry(d.collection).or_default().push(d);
    }
    for (collection, docs) in per {
        let list: Vec<(DocumentKind, Value)> =
            docs.iter().map(|d| (d.kind, d.doc.clone())).collect();
        let done = sh
            .codex_writer()
            .merge_from_sets(sh, show, collection, list, by.clone())
            .await;
        match done {
            Ok(imported) => {
                let skipped: std::collections::HashSet<(DocumentKind, String)> = imported
                    .skipped
                    .iter()
                    .map(|s| {
                        out.problems.push(format!(
                            "{:?} {} from the sets not written: {}",
                            s.kind, s.id, s.reason
                        ));
                        (s.kind, s.id.clone())
                    })
                    .collect();
                let content = sh.collection_content(collection);
                let rec = record.collections.entry(collection).or_default();
                for d in docs {
                    // (One not written stays to be read again.)
                    if skipped.contains(&(d.kind, d.id.to_string())) {
                        continue;
                    }
                    if let Some((id, _)) = &d.entry {
                        record.retry.remove(id);
                    }
                    out.written += 1;
                    if let Some((key, mut r)) = d.record {
                        r.hash = content
                            .as_ref()
                            .and_then(|c| c.hashes.get(&(d.kind, d.id)).copied())
                            .unwrap_or_default();
                        rec.docs.insert(key, r);
                    }
                    if let Some((key, f)) = d.folder {
                        rec.folders.insert(key, f);
                    }
                }
            }
            Err(e) => out
                .problems
                .push(format!("writing what the sets hold: {}", e.error.message)),
        }
    }
    for t in plan.trash {
        // (Marked gone elsewhere by the plan: tried again at every pass.)
        match trash_gone(sh, show, t.collection, t.kind, t.id, by.clone()).await {
            Ok(false) => {
                tracing::debug!(collection = %t.collection, doc = %t.key, "Codex: a document deleted at another campus is in use: kept until it isn't");
            }
            Ok(true) => {
                out.trashed += 1;
                tracing::info!(collection = %t.collection, doc = %t.key, "Codex: a document deleted at another campus put into the trash");
                if let Some(r) = record.collections.get_mut(&t.collection) {
                    r.docs.remove(&t.key);
                }
            }
            Err(e) => out.problems.push(format!("{}: deleting it: {e}", t.key)),
        }
    }
    copies(sh, show, &mut record, &by, &mut out).await;
    // (The record as read, with what was written: a pass meanwhile doesn't touch it.)
    if let Err(e) = record.save(&dir) {
        tracing::warn!("Codex: {e}");
    }
    out.waiting = record.waiting();
    out
}

/// The copies of other campuses' presentations the collections' playlists name, made and
/// written, and the playlists naming them ([`super::content_copies`]), after the rest was
/// read back.
async fn copies(
    sh: &Arc<Shared>,
    show: &dyn Show,
    record: &mut Record,
    by: &ChangeBy,
    out: &mut ReadPass,
) {
    let s = sh.clone();
    let rec = record.clone();
    let planned = tokio::task::spawn_blocking(move || {
        let lib = s.library().clone();
        let codex = s.codex();
        let inputs: Vec<PublishInput> = codex
            .collections
            .iter()
            .filter_map(|c| {
                let id = c.collection.id;
                Some(PublishInput {
                    id,
                    top: String::new(),
                    library_folder: super::library::folder_for(&c.collection.name, id),
                    content: s.collection_content(id)?,
                    playlists: None,
                })
            })
            .collect();
        drop(codex);
        super::content_copies::plan(&lib, &inputs, &rec)
    })
    .await;
    let plan = match planned {
        Ok(p) => p,
        Err(e) => {
            out.problems.push(e.to_string());
            return;
        }
    };
    out.problems.extend(plan.problems.iter().cloned());
    let mut per: BTreeMap<CollectionId, Vec<ReadDoc>> = BTreeMap::new();
    for d in plan.docs {
        per.entry(d.collection).or_default().push(d);
    }
    for (collection, docs) in per {
        let list: Vec<(DocumentKind, Value)> =
            docs.iter().map(|d| (d.kind, d.doc.clone())).collect();
        match sh
            .codex_writer()
            .merge_from_sets(sh, show, collection, list, by.clone())
            .await
        {
            Ok(imported) => {
                let skipped: Vec<(DocumentKind, String)> = imported
                    .skipped
                    .iter()
                    .map(|s| {
                        out.problems.push(format!(
                            "{:?} {} (a copy from another campus) not written: {}",
                            s.kind, s.id, s.reason
                        ));
                        (s.kind, s.id.clone())
                    })
                    .collect();
                out.written += docs.len() - skipped.len().min(docs.len());
                let rec = record.collections.entry(collection).or_default();
                for (c, original, r) in &plan.made {
                    if *c == collection
                        && !skipped.iter().any(|(k, id)| {
                            *k == DocumentKind::Presentation && *id == r.copy.to_string()
                        })
                    {
                        tracing::info!(collection = %c, original = %original, copy = %r.copy, campus = %r.campus, "Codex: a presentation a playlist from another campus names copied here");
                        rec.copies.insert(*original, r.clone());
                    }
                }
            }
            Err(e) => out
                .problems
                .push(format!("writing the copies: {}", e.error.message)),
        }
    }
}

//! Copies of the presentations a shared playlist names, made at the campus it reaches (owner,
//! 2026-12-19: "The other campus gets its own copy of each presentation when the playlist
//! arrives. It can run the service, but later edits at one campus do not reach the other.";
//! copies piling up over time is accepted).
//!
//! - **Sent.** A campus whose playlists' own set is synced puts into its "Playlist
//!   presentations" set (a child of the playlists' set, marker part `copies`,
//!   [`cs::find_or_make_copies_set`]) an entry for each of its own presentations a playlist of
//!   the collection names, and for each theme those use: kind `presentation` or `theme`,
//!   naming the very content item its entry in the collection's part names (no second file),
//!   data `{"v": 1, "id", "sha256", "from": <campus>}` ([`super::content_publish`]). Their
//!   media go into the playlists' media set. An entry leaves (at every campus) once no
//!   playlist names its presentation. The set is pinned by entry kind, never whole.
//! - **Received.** At the campus the playlist reaches, a playlist item naming a presentation
//!   that isn't here as a live document gets this campus's **own copy** of it ([`plan`]): a
//!   new document id (so it never meets the original, should the whole collection be shared
//!   later), the same name, in a shelf named after the campus it came from ("From North
//!   Campus", [`shelf_name`]); its media named by their items, an item here with the same
//!   SHA-256 used (as for any document read back); its themes the local theme of the same id,
//!   else this campus's copy of that theme (a new id, made once and used by every later copy
//!   naming it). The copy records where it came from in its `import`
//!   (`{"source": "vesperCampus", "originalId", "originalName", "unmapped": {"campus"}}`),
//!   and the collection's record keeps source → copy ([`CopyRecord`]): a source is copied
//!   **once**; a later playlist naming it uses the copy; a changed source never updates it.
//!   The original here (the whole collection shared as well) is used, never copied.
//! - **The playlist here** names the copy ([`rewrite`]); what it sends names the original
//!   ([`as_sent`]), so the playlist the other campus has never changes, and the same bytes
//!   are published back. A playlist read back names the copies already made ([`as_received`]).
//! - **A copy deleted here** is not made again: the record keeps the source, the playlist item
//!   names the original again (missing here). Restoring the copy from the trash brings it
//!   back. A copy is an ordinary document: edited, deleted and published in this campus's own
//!   sets like any other, never sent back as a change of the original.

use crate::content_file::{ContentFile, ContentFileError, ContentFormat};
use crate::content_publish::{CollectionRecord, PublishInput, Record};
use crate::content_readback::{MAX_CONTENT_FILE, ReadDoc};
use crate::content_sets::{self as cs, ContentEntry, EntryKind};
use crate::library::MediaLibrary;
use model::{
    AssetLocation, CollectionId, DocumentKind, ImportSource, Library, MediaAsset, MediaAssetId,
    PlaylistItemKind, PlaylistNode, PlaylistNodeKind, PresentationId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a campus calls itself when its entry doesn't say.
pub const UNKNOWN_CAMPUS: &str = "another campus";

/// A copy made here of another campus's presentation ([`CollectionRecord::copies`], keyed by
/// the original's id).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CopyRecord {
    /// The copy's id here.
    pub copy: uuid::Uuid,
    /// The campus it came from, as that campus calls itself.
    pub campus: String,
    /// The original's content file then (its SHA-256).
    pub sha256: String,
    /// When it was made (Unix ms).
    pub at: u64,
}

/// An entry this Codex put into its collection's copies set ([`CollectionRecord::copies_out`],
/// keyed by its document's record key).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CopyOut {
    pub entry: String,
    pub item: String,
    pub sha256: String,
}

/// The shelf the copies from `campus` go in.
pub fn shelf_name(campus: &str) -> String {
    format!("From {campus}")
}

/// The original a document's `import` says it is a copy of (another campus's).
fn original_of(import: Option<&model::ImportInfo>) -> Option<uuid::Uuid> {
    let i = import?;
    if i.source != ImportSource::VesperCampus {
        return None;
    }
    i.original_id.as_deref()?.parse().ok()
}

/// The collection's copies of other campuses' presentations: original → copy (live ones).
pub fn presentation_copies(c: &crate::data::CollectionContent) -> HashMap<uuid::Uuid, uuid::Uuid> {
    let mut out = HashMap::new();
    for p in c.presentations.iter() {
        if let Some(o) = original_of(p.import.as_ref()) {
            // (Two of one: the lowest id, the same each time.)
            out.entry(o)
                .and_modify(|x: &mut uuid::Uuid| *x = (*x).min(p.id.0))
                .or_insert(p.id.0);
        }
    }
    out
}

/// The collection's copies of other campuses' themes: original → copy.
pub fn theme_copies(c: &crate::data::CollectionContent) -> HashMap<uuid::Uuid, uuid::Uuid> {
    let mut out = HashMap::new();
    for t in c.themes.values() {
        if let Some(o) = original_of(t.import.as_ref()) {
            out.entry(o)
                .and_modify(|x: &mut uuid::Uuid| *x = (*x).min(t.id.0))
                .or_insert(t.id.0);
        }
    }
    out
}

/// Whether presentation `id` is one of the collection's copies of another campus's.
pub fn is_copy(c: &crate::data::CollectionContent, id: uuid::Uuid) -> bool {
    c.presentation(PresentationId(id))
        .is_some_and(|p| original_of(p.import.as_ref()).is_some())
}

/// Each presentation item's presentation id of playlist `n` changed by `f` (`None`: kept).
/// Whether one changed.
pub fn map_items(n: &mut PlaylistNode, f: impl Fn(uuid::Uuid) -> Option<uuid::Uuid>) -> bool {
    let PlaylistNodeKind::Playlist { items, .. } = &mut n.kind else {
        return false;
    };
    let mut changed = false;
    for i in items.iter_mut() {
        if let PlaylistItemKind::Presentation { presentation, .. } = &mut i.kind
            && let Some(to) = f(presentation.id.0)
            && to != presentation.id.0
        {
            presentation.id = PresentationId(to);
            changed = true;
        }
    }
    changed
}

/// The presentations playlist `n` names.
pub fn named(n: &PlaylistNode) -> Vec<uuid::Uuid> {
    match &n.kind {
        PlaylistNodeKind::Playlist { items, .. } => items
            .iter()
            .filter_map(|i| match &i.kind {
                PlaylistItemKind::Presentation { presentation, .. } => Some(presentation.id.0),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Playlist `n` as it is sent (its content file): an item naming a copy here names the
/// original again (unless the original is here too), so the other campuses' playlist never
/// changes.
pub fn as_sent(c: &crate::data::CollectionContent, n: &PlaylistNode) -> PlaylistNode {
    let mut n = n.clone();
    map_items(&mut n, |id| {
        let o = original_of(c.presentation(PresentationId(id))?.import.as_ref())?;
        c.presentation(PresentationId(o)).is_none().then_some(o)
    });
    n
}

/// Playlist document `doc` (as read back) naming the copies made here of the presentations it
/// names that aren't here themselves.
pub fn as_received(c: &crate::data::CollectionContent, doc: &mut Value) {
    let Ok(mut n) = serde_json::from_value::<PlaylistNode>(doc.clone()) else {
        return;
    };
    let copies = presentation_copies(c);
    let changed = map_items(&mut n, |id| {
        if c.presentation(PresentationId(id)).is_some() {
            return None;
        }
        copies.get(&id).copied()
    });
    if changed && let Ok(v) = serde_json::to_value(&n) {
        *doc = v;
    }
}

/// The themes document `doc` names (any `theme`: an id, or a link `{id}`).
pub fn theme_refs(doc: &Value) -> BTreeSet<uuid::Uuid> {
    fn walk(v: &Value, out: &mut BTreeSet<uuid::Uuid>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k == "theme" {
                        let id = x.as_str().or_else(|| x.get("id").and_then(Value::as_str));
                        if let Some(id) = id.and_then(|s| s.parse().ok()) {
                            out.insert(id);
                            continue;
                        }
                    }
                    walk(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(doc, &mut out);
    out
}

/// Every theme `doc` names changed by `map` (an id, or a link's `id`).
pub fn retheme(doc: &mut Value, map: &HashMap<uuid::Uuid, uuid::Uuid>) {
    fn walk(v: &mut Value, map: &HashMap<uuid::Uuid, uuid::Uuid>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m.iter_mut() {
                    if k == "theme" {
                        let to = |s: &str| {
                            s.parse::<uuid::Uuid>()
                                .ok()
                                .and_then(|id| map.get(&id))
                                .map(|t| t.to_string())
                        };
                        if let Some(t) = x.as_str().and_then(to) {
                            *x = json!(t);
                            continue;
                        }
                        if let Some(t) = x.get("id").and_then(Value::as_str).and_then(to) {
                            x["id"] = json!(t);
                            continue;
                        }
                    }
                    walk(x, map);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, map)),
            _ => {}
        }
    }
    walk(doc, map);
}

/// What the copies step found to do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CopyPlan {
    /// To write, in order (shelves, media, themes, presentations, playlists).
    pub docs: Vec<ReadDoc>,
    /// Copies made, once written: (collection, original, record).
    pub made: Vec<(CollectionId, uuid::Uuid, CopyRecord)>,
    pub problems: Vec<String>,
}

fn read_doc(collection: CollectionId, kind: DocumentKind, id: uuid::Uuid, doc: Value) -> ReadDoc {
    ReadDoc {
        collection,
        kind,
        id,
        doc,
        record: None,
        folder: None,
        entry: None,
    }
}

/// The entries of the collection's copies sets (under its playlists' set), by kind and
/// document id: the lowest set's first.
fn copies_entries(
    lib: &MediaLibrary,
    brief: &BTreeMap<String, cs::BriefSet>,
    rec: &CollectionRecord,
) -> Result<HashMap<(EntryKind, uuid::Uuid), ContentEntry>, cs::ContentSetError> {
    let mut out = HashMap::new();
    if rec.parts.playlists.is_empty() {
        return Ok(out);
    }
    let kinds = [EntryKind::Presentation.as_str(), EntryKind::Theme.as_str()];
    for set in cs::marked_children(lib, brief, &rec.parts.playlists, cs::COPIES_MARKER_KEY)? {
        for e in cs::list_raw(lib, &set, &kinds, None)? {
            let (Some(kind), Some(id)) = (
                e.entry_kind(),
                e.data
                    .as_ref()
                    .and_then(|d| d.get("id"))
                    .and_then(Value::as_str)
                    .and_then(|s| s.parse::<uuid::Uuid>().ok()),
            ) else {
                continue;
            };
            out.entry((kind, id)).or_insert(e);
        }
    }
    Ok(out)
}

/// An entry's content file, decoded and brought to this schema (`Ok(None)`: not on this box
/// yet).
fn read_entry(
    lib: &MediaLibrary,
    e: &ContentEntry,
    format: ContentFormat,
    kind: DocumentKind,
    id: uuid::Uuid,
) -> Result<Option<(ContentFile, Value)>, String> {
    let Some(srv) = lib.server() else {
        return Ok(None);
    };
    let Some(path) = e
        .item
        .as_ref()
        .filter(|_| !e.missing)
        .and_then(|i| srv.path_of(i))
    else {
        return Ok(None);
    };
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_CONTENT_FILE) {
        return Err(format!(
            "its content file is over the {MAX_CONTENT_FILE} bytes a content file may have"
        ));
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Ok(None);
    };
    let file =
        ContentFile::decode_as(&bytes, format).map_err(|e: ContentFileError| e.to_string())?;
    let mut doc = file.document.clone();
    model::migrate(kind, &mut doc).map_err(|e| e.to_string())?;
    if doc.get("id").and_then(Value::as_str) != Some(id.to_string().as_str()) {
        return Err("its content file holds another document".into());
    }
    Ok(Some((file, doc)))
}

/// The media assets a copy's content file names that the collection has none for (and the
/// plan hasn't made yet): each named by the item, or one here with the same SHA-256.
fn assets_for(
    lib: &MediaLibrary,
    c: &crate::data::CollectionContent,
    collection: CollectionId,
    file: &ContentFile,
    plan: &mut CopyPlan,
) {
    for (aid, a) in &file.assets {
        let Ok(aid) = aid.parse::<uuid::Uuid>() else {
            continue;
        };
        if c.assets.contains_key(&MediaAssetId(aid))
            || plan
                .docs
                .iter()
                .any(|d| d.collection == collection && d.id == aid)
        {
            continue;
        }
        let asset = MediaAsset {
            id: MediaAssetId(aid),
            name: a.name.clone(),
            kind: serde_json::from_value(json!(a.kind)).unwrap_or_default(),
            location: AssetLocation::Library {
                id: lib.local_for(&a.item, &a.sha256),
                sha256: a.sha256.clone(),
            },
            ..MediaAsset::default()
        };
        if let Ok(v) = serde_json::to_value(&asset) {
            plan.docs
                .push(read_doc(collection, DocumentKind::MediaAsset, aid, v));
        }
    }
}

/// A copy's `import`: where it came from.
fn import_of(original: uuid::Uuid, name: &str, campus: &str) -> Value {
    json!({
        "source": "vesperCampus",
        "originalId": original.to_string(),
        "originalName": name,
        "importedAt": crate::auth::rfc3339(std::time::SystemTime::now(), true),
        "unmapped": {"campus": campus},
    })
}

/// The campus an entry of a copies set came from, as it calls itself.
fn campus_of(e: &ContentEntry) -> String {
    e.data
        .as_ref()
        .and_then(|d| d.get("from"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(UNKNOWN_CAMPUS)
        .to_string()
}

/// Copies to make for one collection, and its playlists to rewrite (see the module docs).
#[allow(clippy::too_many_arguments)]
fn collection(
    lib: &MediaLibrary,
    input: &PublishInput,
    rec: &CollectionRecord,
    entries: &HashMap<(EntryKind, uuid::Uuid), ContentEntry>,
    plan: &mut CopyPlan,
) {
    let c = &input.content;
    let live = |id: uuid::Uuid| c.presentation(PresentationId(id)).is_some();
    let mut copies = presentation_copies(c);
    let mut themes = theme_copies(c);
    // The originals the collection's playlists name that need a copy now.
    let mut wanted: BTreeSet<uuid::Uuid> = BTreeSet::new();
    for n in c.playlists.values() {
        for id in named(n) {
            if live(id) || is_copy(c, id) {
                continue;
            }
            let original = rec
                .copies
                .iter()
                .find(|(_, r)| r.copy == id)
                .map(|(o, _)| *o)
                .unwrap_or(id);
            if live(original)
                || copies.contains_key(&original)
                || rec.copies.contains_key(&original)
            {
                continue;
            }
            if entries.contains_key(&(EntryKind::Presentation, original)) {
                wanted.insert(original);
            }
        }
    }
    // The shelves the copies go in, by campus: one there already of that name, else made.
    let mut shelves: HashMap<String, uuid::Uuid> = HashMap::new();
    for original in wanted {
        let e = &entries[&(EntryKind::Presentation, original)];
        let key = format!("presentation/{original}");
        let (file, mut doc) = match read_entry(
            lib,
            e,
            ContentFormat::Presentation,
            DocumentKind::Presentation,
            original,
        ) {
            Ok(Some(x)) => x,
            // (Not here yet: at a later pass, once fetched.)
            Ok(None) => continue,
            Err(err) => {
                plan.problems.push(format!("a copy of {key}: {err}"));
                continue;
            }
        };
        let campus = campus_of(e);
        let shelf = *shelves.entry(campus.clone()).or_insert_with(|| {
            let name = shelf_name(&campus);
            if let Some(l) = c.libraries.values().find(|l| l.name == name) {
                return l.id.0;
            }
            let l = Library {
                name,
                ..Library::default()
            };
            if let Ok(v) = serde_json::to_value(&l) {
                plan.docs
                    .push(read_doc(input.id, DocumentKind::Library, l.id.0, v));
            }
            l.id.0
        });
        assets_for(lib, c, input.id, &file, plan);
        // Its themes: the local one of that id, else this campus's copy of it (made once).
        let mut retheme_map: HashMap<uuid::Uuid, uuid::Uuid> = HashMap::new();
        for t in theme_refs(&doc) {
            if c.themes.contains_key(&model::ThemeId(t)) {
                continue;
            }
            if let Some(copy) = themes.get(&t) {
                retheme_map.insert(t, *copy);
                continue;
            }
            let Some(te) = entries.get(&(EntryKind::Theme, t)) else {
                continue;
            };
            match read_entry(lib, te, ContentFormat::Theme, DocumentKind::Theme, t) {
                Ok(Some((tfile, mut tdoc))) => {
                    let copy = uuid::Uuid::new_v4();
                    let name = tdoc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    tdoc["id"] = json!(copy.to_string());
                    tdoc["import"] = import_of(t, &name, &campus_of(te));
                    if let Value::Object(o) = &mut tdoc {
                        o.remove("sortKey");
                    }
                    assets_for(lib, c, input.id, &tfile, plan);
                    plan.docs
                        .push(read_doc(input.id, DocumentKind::Theme, copy, tdoc));
                    themes.insert(t, copy);
                    retheme_map.insert(t, copy);
                }
                Ok(None) => {}
                Err(err) => plan.problems.push(format!("a copy of theme/{t}: {err}")),
            }
        }
        let copy = uuid::Uuid::new_v4();
        let name = doc
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        retheme(&mut doc, &retheme_map);
        doc["id"] = json!(copy.to_string());
        doc["library"] = json!(shelf.to_string());
        doc["import"] = import_of(original, &name, &campus);
        if let Value::Object(o) = &mut doc {
            o.remove("sortKey");
            o.remove("originalFile");
            o.remove("lastUsedAt");
        }
        plan.docs
            .push(read_doc(input.id, DocumentKind::Presentation, copy, doc));
        plan.made.push((
            input.id,
            original,
            CopyRecord {
                copy,
                campus,
                sha256: crate::content_readback::entry_sha(EntryKind::Presentation, e),
                at: crate::content_publish::now_ms(),
            },
        ));
        copies.insert(original, copy);
    }
    rewrite(input, rec, &copies, plan);
}

/// The collection's playlists whose items should name another presentation here: a copy made
/// (or one restored), or the original again (the copy deleted, or the original here now).
fn rewrite(
    input: &PublishInput,
    rec: &CollectionRecord,
    copies: &HashMap<uuid::Uuid, uuid::Uuid>,
    plan: &mut CopyPlan,
) {
    let c = &input.content;
    let live = |id: uuid::Uuid| {
        c.presentation(PresentationId(id)).is_some() || copies.values().any(|x| *x == id)
    };
    // A copy's original, by the record (a copy deleted here) or by its own `import`.
    let original = |id: uuid::Uuid| -> Option<uuid::Uuid> {
        rec.copies
            .iter()
            .find(|(_, r)| r.copy == id)
            .map(|(o, _)| *o)
            .or_else(|| copies.iter().find(|(_, x)| **x == id).map(|(o, _)| *o))
    };
    let target = |id: uuid::Uuid| -> Option<uuid::Uuid> {
        let o = original(id).unwrap_or(id);
        if c.presentation(PresentationId(o)).is_some() {
            return Some(o);
        }
        if let Some(copy) = copies.get(&o) {
            return Some(*copy);
        }
        if live(id) {
            return None;
        }
        Some(o)
    };
    for n in c.playlists.values() {
        let mut n = n.clone();
        if map_items(&mut n, target)
            && let Ok(v) = serde_json::to_value(&n)
        {
            plan.docs
                .push(read_doc(input.id, DocumentKind::PlaylistNode, n.id.0, v));
        }
    }
}

/// What to copy now for `inputs` (every live collection; those whose own content went first),
/// as the record `record` says (see the module docs). Blocking.
pub fn plan(lib: &MediaLibrary, inputs: &[PublishInput], record: &Record) -> CopyPlan {
    let mut plan = CopyPlan::default();
    let brief = match cs::sets_brief(lib) {
        Ok(b) => b,
        Err(e) => {
            plan.problems.push(format!("the copies' sets: {e}"));
            return plan;
        }
    };
    for input in inputs {
        let Some(rec) = record.collections.get(&input.id) else {
            continue;
        };
        if !rec.converted {
            continue;
        }
        let entries = match copies_entries(lib, &brief, rec) {
            Ok(e) => e,
            Err(e) => {
                plan.problems.push(format!("the copies' set: {e}"));
                continue;
            }
        };
        collection(lib, input, rec, &entries, &mut plan);
    }
    let order = |d: &ReadDoc| match d.kind {
        DocumentKind::Library => 0,
        DocumentKind::MediaAsset => 1,
        DocumentKind::Theme => 2,
        DocumentKind::Presentation => 3,
        _ => 4,
    };
    plan.docs.sort_by_key(order);
    plan
}

/// The presentations and themes collection `c`'s playlists (as sent) name that its copies
/// set should carry: its own live ones (never a copy of another campus's), by record key
/// ([`crate::content_publish::doc_key`]).
pub fn to_send(c: &crate::data::CollectionContent) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in c.playlists.values() {
        for id in named(&as_sent(c, n)) {
            let Some(p) = c.presentation(PresentationId(id)) else {
                continue;
            };
            if original_of(p.import.as_ref()).is_some() {
                continue;
            }
            out.insert(crate::content_publish::doc_key(EntryKind::Presentation, id));
            let Ok(v) = serde_json::to_value(p) else {
                continue;
            };
            for t in theme_refs(&v) {
                if c.themes
                    .get(&model::ThemeId(t))
                    .is_some_and(|t| original_of(t.import.as_ref()).is_none())
                {
                    out.insert(crate::content_publish::doc_key(EntryKind::Theme, t));
                }
            }
        }
    }
    out
}

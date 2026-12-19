//! Documents waiting for a person's choice, and the choice (the richer-sets plan, stage 4).
//!
//! The publish pass and the read-back ([`super::content_publish`],
//! [`super::content_readback`]) mark a document [`DocRecord::needs_choice`] when its entry was
//! changed elsewhere over an edit here not yet sent ([`ChoiceWhy::ChangedElsewhere`]), kept
//! twice by IDN (changed at two campuses at once, [`ChoiceWhy::Conflict`]), or was at both
//! campuses with other content when their collections were joined
//! ([`ChoiceWhy::BothCampuses`]); a content file of a newer Vesper is held unread
//! ([`DocRecord::held`]). [`list`] says them per collection, with both sides for a dialog;
//! [`choose`] settles one:
//!
//! - **Theirs.** The other version is read in as the read-back reads a change from elsewhere
//!   (the version it replaces kept in the document's history first, so it can be undone: the
//!   choice answers that version, [`protocol::ChoiceReplaced`]; presentations, playlists,
//!   themes and libraries are restored by the history routes).
//! - **Mine.** This campus's version is written over the other entry (IDN's `overwrite`: the
//!   content it replaces stays a version of the library's content item).
//! - **A pair kept twice** is settled with IDN's `set_entry_choose` (`first`: the campus with
//!   the lower id's change; `second`: the change of the campus its `conflict_by` names).
//!   Which of the two is this campus's is never guessed: it is the second when its
//!   `conflict_by` names this campus (`sync_in_place`'s `here`), else told from the record
//!   (the content this campus last published or read); when neither tells, the choice is
//!   refused with a sentence. The version not taken stays a version of the entry (IDN's
//!   `replaced`).
//! - **Two entries for one document** (collections joined): the one that stays is the one
//!   with the lower entry id, the same at both campuses whichever chooses first (both at once
//!   included: the document is never lost); "mine" writes this campus's version into it,
//!   "theirs" keeps the other campus's content in it (moved into it when it is this campus's
//!   own entry). The other entry goes, at every campus (with its content file, unless the
//!   one that stays names it now); a campus whose record named the entry that went goes
//!   over to the one that stays, still waiting for its own choice
//!   ([`super::content_readback`]).
//! - **An entry gone while this server was away** that can't be told a delete for every
//!   campus from a removal by hand ([`DocRecord::gone_unknown`]): "mine" publishes the
//!   document again, "theirs" puts it into the trash.
//!
//! Every choice is announced (`codexChanged {parts: ["choices"]}`), as is any change of what
//! waits (the publish runner).

use crate::content_file::{ContentFile, Listing};
use crate::content_publish::{self as cp, ChoiceWhy, DocRecord, PublishInput, RECORD_LOCK, Record};
use crate::content_readback::{self as cr, doc_kind, entry_sha, key_parts, local_doc};
use crate::content_sets::{self as cs, ContentEntry, EntryKind};
use crate::library::MediaLibrary;
use crate::{Shared, Show};
use model::{CollectionId, DocumentKind};
use protocol::{
    ApiError, ChoiceCampus, ChoiceSide, ChoiceTake, CodexPart, CollectionChoices, CollectionSync,
    ContentChoice, ContentChoiceWhy, ContentChoices, ErrorCode, HeldContent,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use vesper_core::change::ConfigError;

/// The entry kind of a document kind (`None`: not content on the sets).
pub fn entry_kind(k: DocumentKind) -> Option<EntryKind> {
    match k {
        DocumentKind::Presentation => Some(EntryKind::Presentation),
        DocumentKind::PlaylistNode => Some(EntryKind::Playlist),
        DocumentKind::Theme => Some(EntryKind::Theme),
        DocumentKind::Library => Some(EntryKind::Library),
        _ => None,
    }
}

fn why_of(w: Option<ChoiceWhy>) -> ContentChoiceWhy {
    match w {
        Some(ChoiceWhy::Conflict) => ContentChoiceWhy::Conflict,
        Some(ChoiceWhy::BothCampuses) => ContentChoiceWhy::BothCampuses,
        _ => ContentChoiceWhy::ChangedElsewhere,
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// This campus's side: the document here.
fn side_of_doc(kind: EntryKind, doc: &Value) -> ChoiceSide {
    ChoiceSide {
        name: text(&doc["name"]).unwrap_or_default(),
        modified_at: text(&doc["modifiedAt"]),
        count: kind.format().and_then(|f| Listing::of(f, doc).count),
        ..ChoiceSide::default()
    }
}

/// When the other campus made the change entry `e` holds: the time its `conflict_by` gives
/// (the second of a pair kept twice), else the entry's last change.
fn changed_at(e: &ContentEntry) -> Option<u64> {
    e.conflict_by.as_ref().and_then(|c| c.at).or(e.changed)
}

/// The other side: entry `e`, its content file read when it is on this box.
fn side_of_entry(lib: &MediaLibrary, kind: EntryKind, e: &ContentEntry) -> ChoiceSide {
    let mut side = ChoiceSide {
        name: e.name.clone(),
        count: e.content_data().and_then(|d| d.listing.count),
        changed_at: changed_at(e),
        ..ChoiceSide::default()
    };
    let (Some(item), Some(srv)) = (e.item.as_ref().filter(|_| !e.missing), lib.server()) else {
        return side;
    };
    if let Some(i) = srv.item(item).filter(|i| !i.away) {
        side.file_changed_at = Some(i.modified.saturating_mul(1000));
    }
    let file = srv
        .path_of(item)
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= cr::MAX_CONTENT_FILE))
        .and_then(|p| std::fs::read(p).ok())
        .zip(kind.format())
        .and_then(|(b, f)| ContentFile::decode_as(&b, f).ok());
    if let Some(f) = file {
        side.modified_at = text(&f.document["modifiedAt"]);
        if side.count.is_none() {
            side.count = Listing::of(f.format, &f.document).count;
        }
    }
    side
}

/// This campus's id among the campuses at the shared place (`None`: it can't be reached).
fn our_campus(lib: &MediaLibrary) -> Option<String> {
    let v = lib.server()?.sync_in_place().ok()?;
    v["sets"]
        .as_array()?
        .iter()
        .flat_map(|s| s["campuses"].as_array().into_iter().flatten())
        .find(|c| c["here"].as_bool() == Some(true))
        .and_then(|c| text(&c["id"]))
}

/// Whether the second of a pair kept twice holds this campus's version: from the second's
/// `conflict_by` (this campus's id `our`), else from the record (the content this campus
/// published or read last, `rec`, or would publish now, `local_sha`). `None`: neither tells.
fn mine_is_second(
    our: Option<&str>,
    rec: &DocRecord,
    local_sha: Option<&str>,
    kind: EntryKind,
    first: &ContentEntry,
    second: &ContentEntry,
) -> Option<bool> {
    if let (Some(our), Some(by)) = (our, &second.conflict_by) {
        return Some(by.campus == our);
    }
    let mine = |s: &str| !s.is_empty() && (Some(s) == local_sha || s == rec.sha256);
    match (
        mine(&entry_sha(kind, first)),
        mine(&entry_sha(kind, second)),
    ) {
        (true, false) => Some(false),
        (false, true) => Some(true),
        _ => None,
    }
}

/// The entries a choice is between: the other campus's (`theirs`) and, when the document has
/// two entries, this campus's own (`dup`, to go once chosen). A pair kept twice: `None`
/// (settled by IDN's own call).
fn sides<'a>(
    rec: &DocRecord,
    entries: &'a HashMap<String, ContentEntry>,
) -> (Option<&'a ContentEntry>, Option<&'a ContentEntry>) {
    let ours = entries.get(&rec.entry);
    match rec
        .other
        .as_ref()
        .filter(|o| **o != rec.entry)
        .and_then(|o| entries.get(o))
    {
        Some(other) => (Some(other), ours),
        None => (ours, None),
    }
}

fn read_entries(lib: &MediaLibrary, recs: &[&DocRecord]) -> HashMap<String, ContentEntry> {
    let mut ids: Vec<String> = recs
        .iter()
        .flat_map(|r| std::iter::once(r.entry.clone()).chain(r.other.clone()))
        .filter(|i| !i.is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return HashMap::new();
    }
    cs::entries_by_id(lib, &ids)
        .map(|b| b.entries.into_iter().map(|e| (e.id.clone(), e)).collect())
        .unwrap_or_default()
}

/// `GET /codex/content/choices`: per collection with any, the documents waiting for a
/// choice (both sides) and those held. Blocking.
pub fn list(sh: &Shared) -> ContentChoices {
    let lib = sh.library().clone();
    let record = Record::load(&sh.codex().layout.codex());
    let syncs = super::content_deletes::sync_of(sh);
    let mut our: Option<Option<String>> = None;
    let mut out = ContentChoices::default();
    for (collection, rec) in &record.collections {
        let waiting: Vec<(&String, &DocRecord)> = rec
            .docs
            .iter()
            .filter(|(_, d)| d.needs_choice || d.held.is_some())
            .collect();
        if waiting.is_empty() {
            continue;
        }
        let content = sh.collection_content(*collection);
        let entries = read_entries(&lib, &waiting.iter().map(|(_, d)| *d).collect::<Vec<_>>());
        let sync = syncs
            .iter()
            .find(|s| s.collection == *collection)
            .cloned()
            .unwrap_or(CollectionSync {
                collection: *collection,
                ..CollectionSync::default()
            });
        let mut c = CollectionChoices {
            sync,
            ..CollectionChoices::default()
        };
        for (key, d) in waiting {
            let Some((kind, id)) = key_parts(key) else {
                continue;
            };
            let dk = doc_kind(kind);
            let here = content
                .as_ref()
                .and_then(|c| local_doc(c, dk, id))
                .map(|v| side_of_doc(kind, &v));
            if let Some(why) = &d.held {
                c.held.push(HeldContent {
                    kind: dk,
                    id: id.to_string(),
                    name: here
                        .as_ref()
                        .map(|h| h.name.clone())
                        .or_else(|| entries.get(&d.entry).map(|e| e.name.clone()))
                        .unwrap_or_default(),
                    reason: why.clone(),
                });
                continue;
            }
            let (theirs, by) = if d.why == Some(ChoiceWhy::Conflict) {
                let first = entries.get(&d.entry);
                let second = d.other.as_ref().and_then(|o| entries.get(o));
                match (first, second) {
                    (Some(f), Some(s)) => {
                        let our = our.get_or_insert_with(|| our_campus(&lib)).as_deref();
                        let input = content.as_ref().map(|c| PublishInput {
                            id: *collection,
                            top: String::new(),
                            library_folder: String::new(),
                            content: c.clone(),
                            playlists: None,
                        });
                        let local = input.as_ref().and_then(|i| cp::local_sha(i, kind, id));
                        match mine_is_second(our, d, local.as_deref(), kind, f, s) {
                            Some(true) => (Some(f), None),
                            _ => (Some(s), s.conflict_by.clone()),
                        }
                    }
                    (f, s) => (s.or(f), None),
                }
            } else {
                (sides(d, &entries).0, None)
            };
            c.choices.push(ContentChoice {
                kind: dk,
                id: id.to_string(),
                why: why_of(d.why),
                by: by.map(|b| ChoiceCampus {
                    campus: b.campus,
                    name: b.name,
                }),
                mine: here,
                theirs: theirs.map(|e| side_of_entry(&lib, kind, e)),
            });
        }
        out.collections.push(c);
    }
    out
}

fn refused(e: impl std::fmt::Display) -> ConfigError {
    ApiError::new(ErrorCode::Unavailable, format!("the media library: {e}")).into()
}

fn conflict(msg: &str) -> ConfigError {
    ApiError::new(ErrorCode::Conflict, msg).into()
}

/// The record's side of a choice (blocking; under [`RECORD_LOCK`]): the record loaded, IDN's
/// calls made ([`settle_in`]), the record saved. Whether the other version is to be read
/// back.
fn settle(
    sh: &Shared,
    collection: CollectionId,
    kind: EntryKind,
    id: uuid::Uuid,
    take: ChoiceTake,
) -> Result<bool, ConfigError> {
    let lib = sh.library().clone();
    let codex = sh.codex();
    let dir = codex.layout.codex();
    let name = codex
        .collections
        .iter()
        .find(|c| c.collection.id == collection)
        .map(|c| c.collection.name.clone())
        .ok_or_else(|| {
            ConfigError::from(ApiError::new(
                ErrorCode::NotFound,
                format!("collection {collection} not found"),
            ))
        })?;
    drop(codex);
    let input = sh
        .collection_content(collection)
        .map(|content| PublishInput {
            id: collection,
            top: String::new(),
            library_folder: super::library::folder_for(&name, collection),
            content,
            playlists: None,
        });
    let mut record = Record::load(&dir);
    let read = settle_in(
        &lib,
        &mut record,
        collection,
        input.as_ref(),
        kind,
        id,
        take,
        || our_campus(&lib),
    )?;
    record.save(&dir).map_err(refused)?;
    Ok(read)
}

/// A choice made in `record` (see the module docs): document `id` of `kind` of `collection`
/// (`input`: the collection's content here, `None` none), `our` this campus's id at the
/// shared place. Whether the other version is to be read back. Blocking.
#[allow(clippy::too_many_arguments)]
pub fn settle_in(
    lib: &MediaLibrary,
    record: &mut Record,
    collection: CollectionId,
    input: Option<&PublishInput>,
    kind: EntryKind,
    id: uuid::Uuid,
    take: ChoiceTake,
    our: impl FnOnce() -> Option<String>,
) -> Result<bool, ConfigError> {
    let key = cp::doc_key(kind, id);
    let rec = record
        .collections
        .get(&collection)
        .and_then(|c| c.docs.get(&key))
        .filter(|d| d.needs_choice || d.held.is_some())
        .cloned()
        .ok_or_else(|| {
            ConfigError::from(ApiError::new(
                ErrorCode::NotFound,
                "this document doesn't wait for a choice (settled already?)",
            ))
        })?;
    if rec.held.is_some() {
        return Err(conflict(
            "this document comes from a newer Vesper and can't be read here: update this server",
        ));
    }
    let local_hash = input.and_then(|i| i.content.hashes.get(&(doc_kind(kind), id)).copied());
    if take == ChoiceTake::Mine && local_hash.is_none() {
        return Err(conflict(
            "this server has no copy of it: only the other campus's version can be taken",
        ));
    }
    let entries = read_entries(lib, &[&rec]);
    // The entry that stays, the other entry for the document (to go), and the other campus's
    // content to copy into the one that stays (theirs taken, and the one that stays this
    // campus's own).
    let (stays, dup, copy): (
        Option<ContentEntry>,
        Option<ContentEntry>,
        Option<ContentEntry>,
    ) = if rec.why == Some(ChoiceWhy::Conflict) {
        let first = entries.get(&rec.entry);
        let second = rec.other.as_ref().and_then(|o| entries.get(o));
        match (first, second) {
            (Some(f), Some(s)) => {
                let local = input.and_then(|i| cp::local_sha(i, kind, id));
                let mine_second =
                        mine_is_second(our().as_deref(), &rec, local.as_deref(), kind, f, s)
                            .ok_or_else(|| {
                                conflict(
                                    "which of the two versions is this campus's can't be told now (the shared place can't be reached): try again later",
                                )
                            })?;
                let take_first = match take {
                    ChoiceTake::Mine => !mine_second,
                    ChoiceTake::Theirs => mine_second,
                };
                cs::choose_entry(lib, &rec.set, &f.id, take_first).map_err(refused)?;
                let now = cs::entries_by_id(lib, std::slice::from_ref(&f.id))
                    .map_err(refused)?
                    .entries
                    .into_iter()
                    .next()
                    .ok_or_else(|| conflict("the entry went meanwhile: try again"))?;
                if take == ChoiceTake::Mine {
                    // The entry holds this campus's version now.
                    let r = DocRecord {
                        entry: now.id.clone(),
                        set: rec.set.clone(),
                        item: now.item.clone(),
                        entry_rev: now.rev,
                        hash: local_hash.unwrap_or_default(),
                        sha256: entry_sha(kind, &now),
                        rev: rec.rev.clone(),
                        folder: now.folder.clone(),
                        ..DocRecord::default()
                    };
                    let rk = record.collections.get_mut(&collection).unwrap();
                    rk.docs.insert(key, r);
                    return Ok(false);
                }
                (Some(now), None, None)
            }
            // Settled elsewhere meanwhile: the one left holds what was taken.
            (f, s) => (f.or(s).cloned(), None, None),
        }
    } else {
        // Two entries for one document: the one with the lower id stays, the same at both
        // campuses whichever chooses first (or both at once: never both gone); the choice
        // says only what it holds.
        match sides(&rec, &entries) {
            (Some(t), Some(o)) if t.id != o.id => {
                let (stays, goes) = if t.id < o.id { (t, o) } else { (o, t) };
                let copy = (take == ChoiceTake::Theirs && stays.id == o.id).then(|| t.clone());
                (Some(stays.clone()), Some(goes.clone()), copy)
            }
            (t, _) => (t.cloned(), None, None),
        }
    };
    let Some(stays) = stays else {
        let rk = record.collections.get_mut(&collection).unwrap();
        if rec.gone_unknown && local_hash.is_some() {
            // Its entry went while this server was away, how can't be told.
            if take == ChoiceTake::Theirs {
                // Deleted for every campus: into the trash (the read-back's).
                rk.docs.insert(
                    key,
                    DocRecord {
                        hash: local_hash.unwrap_or_default(),
                        needs_choice: false,
                        why: None,
                        gone_unknown: false,
                        gone_elsewhere: true,
                        ..rec.clone()
                    },
                );
                return Ok(true);
            }
            // Kept: published again, in its entry again where the others have it.
            rk.left.insert(
                key.clone(),
                cp::LeftEntry {
                    entry: rec.entry.clone(),
                    set: rec.set.clone(),
                    item: rec.item.clone(),
                    sha256: rec.sha256.clone(),
                    at: cp::now_ms(),
                },
            );
        }
        // Neither entry is there any more: the document as it is here is published again
        // (or, not here, nothing is left to choose).
        rk.docs.remove(&key);
        return Ok(false);
    };
    let stays_set = stays.set.clone().unwrap_or_else(|| rec.set.clone());
    // (The other entry's content file goes with it unless the one that stays names it now.)
    let mut with_items = true;
    if take == ChoiceTake::Mine {
        let input = input.expect("checked: the document is here");
        let r = cp::overwrite(
            lib,
            input,
            kind,
            id,
            local_hash.unwrap_or_default(),
            &stays_set,
            &stays.id,
        )
        .map_err(refused)?;
        let rk = record.collections.get_mut(&collection).unwrap();
        rk.docs.insert(key.clone(), r);
    } else {
        if let Some(t) = &copy {
            // Theirs kept in this campus's own entry: their content moved into it, their file's
            // bytes into its own content item when their file is here, else their content
            // item named by it (then kept when their entry goes).
            let bytes = t
                .item
                .as_ref()
                .filter(|_| !t.missing)
                .and_then(|i| lib.server()?.path_of(i))
                .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= cr::MAX_CONTENT_FILE))
                .and_then(|p| std::fs::read(p).ok());
            let mut fields = json!({
                "name": t.name, "kind": t.kind, "data": t.data,
                "folder": t.folder.clone().unwrap_or_default(), "overwrite": true,
            });
            match (&stays.item, bytes) {
                (Some(own), Some(b)) => {
                    cs::replace_content(lib, own, &b, None, true).map_err(refused)?;
                }
                _ => {
                    fields["item"] = json!(t.item);
                    with_items = t.item.is_none();
                }
            }
            cs::change_fields(lib, &stays_set, &stays.id, None, fields).map_err(refused)?;
        }
        let rk = record.collections.get_mut(&collection).unwrap();
        if local_hash.is_some() {
            // Read back as a change from elsewhere (its revision and content not seen yet).
            rk.docs.insert(
                key.clone(),
                DocRecord {
                    entry: stays.id.clone(),
                    set: stays_set.clone(),
                    hash: local_hash.unwrap_or_default(),
                    rev: rec.rev.clone(),
                    ..DocRecord::default()
                },
            );
        } else {
            // Not here: read back as a new document.
            rk.docs.remove(&key);
        }
        record.retry.insert(stays.id.clone(), stays_set.clone());
    }
    if let Some(d) = dup
        && d.id != stays.id
    {
        // The other entry for the document goes, at every campus (its content file too,
        // unless the one that stays names it now).
        let set = d.set.clone().unwrap_or_else(|| rec.set.clone());
        if let Err(e) = cs::delete_entries(lib, &set, std::slice::from_ref(&d.id), with_items, true)
        {
            tracing::warn!(collection = %collection, doc = %key, "Codex: the second entry for a document chosen between: {e}");
        }
    }
    Ok(take == ChoiceTake::Theirs)
}

/// `POST /codex/documents/{kind}/{id}/choose`: settles document `id` of `kind` of
/// `collection` waiting for a choice (see the module docs), announced.
pub async fn choose(
    sh: &Arc<Shared>,
    show: &dyn Show,
    collection: CollectionId,
    kind: DocumentKind,
    id: uuid::Uuid,
    take: ChoiceTake,
) -> Result<Option<protocol::ChoiceReplaced>, ConfigError> {
    let ek = entry_kind(kind).ok_or_else(|| {
        ConfigError::from(ApiError::new(
            ErrorCode::BadRequest,
            "only presentations, playlists, themes and libraries wait for a choice",
        ))
    })?;
    let _record = RECORD_LOCK.lock().await;
    // The document's history before: the version a choice of theirs keeps is the new one.
    let dir = crate::history::dir(&sh.codex().layout.collection(collection), kind, id);
    let versions = |dir: &std::path::Path| -> Vec<String> {
        crate::history::list(dir, kind)
            .into_iter()
            .map(|v| v.id)
            .collect()
    };
    let before = versions(&dir);
    let s = sh.clone();
    let read = tokio::task::spawn_blocking(move || settle(&*s, collection, ek, id, take))
        .await
        .map_err(|e| ConfigError::from(ApiError::new(ErrorCode::Internal, e.to_string())))??;
    tracing::info!(collection = %collection, kind = ?kind, id = %id, take = ?take, "Codex: a document waiting for a choice settled");
    if read {
        let r = cr::read_back(sh, show).await;
        for p in &r.problems {
            tracing::warn!("Codex: reading the content back: {p}");
        }
    }
    crate::writer::codex_changed(&**sh, &[CodexPart::Choices], Some(collection));
    let replaced = read
        .then(|| {
            versions(&dir)
                .into_iter()
                .filter(|v| !before.contains(v))
                .min()
        })
        .flatten()
        .map(|version| protocol::ChoiceReplaced {
            kind,
            id: id.to_string(),
            version,
        });
    Ok(replaced)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_sets::CampusRef;
    use serde_json::json;

    fn entry(id: &str, sha: &str, by: Option<&str>) -> ContentEntry {
        ContentEntry {
            id: id.into(),
            kind: "presentation".into(),
            data: Some(json!({"sha256": sha})),
            conflict_by: by.map(|c| CampusRef {
                campus: c.into(),
                name: Some("North".into()),
                ..CampusRef::default()
            }),
            ..ContentEntry::default()
        }
    }

    /// Which of a pair is this campus's: the second's `conflict_by` first, else the content
    /// this campus published or would publish; never guessed.
    #[test]
    fn which_of_a_pair_is_mine_is_never_guessed() {
        let rec = DocRecord {
            sha256: "aa".into(),
            ..DocRecord::default()
        };
        let k = EntryKind::Presentation;
        let first = entry("e1", "aa", None);
        let second = entry("e2", "bb", Some("c2"));
        // `conflict_by` names this campus, or another.
        assert_eq!(
            mine_is_second(Some("c2"), &rec, None, k, &first, &second),
            Some(true)
        );
        assert_eq!(
            mine_is_second(Some("c1"), &rec, None, k, &first, &second),
            Some(false)
        );
        // Not known here: the record (this campus published "aa").
        assert_eq!(
            mine_is_second(None, &rec, None, k, &first, &second),
            Some(false)
        );
        assert_eq!(
            mine_is_second(None, &rec, Some("bb"), k, &first, &second),
            None
        );
        let other = DocRecord::default();
        assert_eq!(
            mine_is_second(None, &other, Some("bb"), k, &first, &second),
            Some(true)
        );
        // Neither tells.
        assert_eq!(
            mine_is_second(None, &other, Some("cc"), k, &first, &second),
            None
        );
    }

    /// The other side's time: the one `conflict_by` gives (Beta72's `{campus, name, at}`),
    /// else the entry's `changed`; both read loosely from the library's answer.
    #[test]
    fn the_other_sides_time_is_when_that_campus_changed_it() {
        let second = ContentEntry::from_json(&json!({
            "id": "e2", "kind": "presentation", "rev": 3, "changed": 1_700_000_000_500u64,
            "conflict_of": "e1",
            "conflict_by": {"campus": "c2", "name": "North", "at": 1_700_000_000_000u64, "more": 1},
        }))
        .unwrap();
        assert_eq!(
            second.conflict_by.as_ref().unwrap().at,
            Some(1_700_000_000_000)
        );
        assert_eq!(changed_at(&second), Some(1_700_000_000_000));
        let one = ContentEntry::from_json(
            &json!({"id": "e1", "kind": "presentation", "changed": 1_700_000_000_900u64}),
        )
        .unwrap();
        assert_eq!(changed_at(&one), Some(1_700_000_000_900));
        // An entry not changed since the library said: no time.
        let old = ContentEntry::from_json(&json!({"id": "e3", "changed": null})).unwrap();
        assert_eq!(changed_at(&old), None);
        // A bare campus id in `conflict_by`: no time from it.
        let bare = ContentEntry::from_json(&json!({"id": "e4", "conflict_by": "c2"})).unwrap();
        assert_eq!(bare.conflict_by.unwrap().at, None);
    }

    /// The other campus's entry is the one a choice keeps; this campus's second entry for
    /// the document goes.
    #[test]
    fn two_entries_for_one_document_keep_the_other_campuses() {
        let entries: HashMap<String, ContentEntry> =
            [entry("ours", "aa", None), entry("theirs", "bb", None)]
                .into_iter()
                .map(|e| (e.id.clone(), e))
                .collect();
        let rec = DocRecord {
            entry: "ours".into(),
            other: Some("theirs".into()),
            ..DocRecord::default()
        };
        let (t, d) = sides(&rec, &entries);
        assert_eq!(t.map(|e| e.id.as_str()), Some("theirs"));
        assert_eq!(d.map(|e| e.id.as_str()), Some("ours"));
        // The other gone meanwhile: the one left.
        let rec = DocRecord {
            other: Some("gone".into()),
            ..rec
        };
        let (t, d) = sides(&rec, &entries);
        assert_eq!(t.map(|e| e.id.as_str()), Some("ours"));
        assert!(d.is_none());
        // One entry (changed elsewhere).
        let rec = DocRecord {
            entry: "theirs".into(),
            ..DocRecord::default()
        };
        assert_eq!(
            sides(&rec, &entries).0.map(|e| e.id.as_str()),
            Some("theirs")
        );
        assert_eq!(
            entry_kind(DocumentKind::PlaylistNode),
            Some(EntryKind::Playlist)
        );
        assert_eq!(entry_kind(DocumentKind::Timer), None);
    }
}

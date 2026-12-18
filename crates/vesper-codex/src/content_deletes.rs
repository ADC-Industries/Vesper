//! A delete's scope in a collection synced with other campuses (the owner's decisions,
//! 2026-12-17).
//!
//! - **Scope.** A delete of a presentation, theme, playlist (or playlist folder), shelf, media
//!   bin or bin folder in a collection whose content is synced with another campus
//!   ([`sync_of`]: its top-level set synced, with the other campuses' names) is made "only
//!   here" (the default: the sets' deletes stay local, IDN's `deletes: local`) or
//!   "everywhere" (IDN's `"everywhere": true` on that one delete). Anyone who may delete may
//!   choose; `everywhere` in a collection that isn't synced is refused with a sentence.
//! - **How it travels.** Vesper deletes its document first (into its trash, as ever); the
//!   publish pass ([`super::content_publish`]) and the bins' pass ([`super::bin_sets`]) then
//!   delete the entry, set folder or set. [`scoped`] records the person's choice before the
//!   delete (the keys of what goes, in [`super::content_publish::CollectionRecord::everywhere`]
//!   and [`super::bin_sets::Record::everywhere`]), so the pass that deletes it sends the delete
//!   everywhere; a delete "only here" clears any choice left for those keys, and a delete that
//!   fails takes its choice back.
//! - **Playlists** have their own set and their own switch (stage 6): a playlist's or
//!   playlist folder's delete takes "everywhere" while the playlists' set is synced
//!   ([`CollectionSync::playlists_synced`]), whatever the collection's set is.
//! - **A media item taken out of a bin** (a bin edit's `removeItem`) takes the same scope
//!   (IDN Beta72): "only here" by default (out of the bin's set at this campus only; the
//!   other campuses keep it in theirs), or "everywhere" with the keys
//!   [`bin_sets::item_key`] of the library items it takes out (the bins' pass then sends
//!   `set_items {"how": "remove", "everywhere": true}`); refused when the collection isn't
//!   synced, as a delete is.

use crate::content_publish::{self as cp, RECORD_LOCK};
use crate::{Shared, bin_sets};
use model::CollectionId;
use protocol::{ApiError, CollectionSync, ErrorCode};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use vesper_core::change::ConfigError;

/// The keys of what a delete takes away: content documents and set folders
/// ([`cp::doc_key`], [`cp::library_folder_key`], [`cp::playlist_folder_key`]) and bins, bin
/// folders and items taken out of a bin ([`bin_sets::bin_key`], [`bin_sets::folder_key`],
/// [`bin_sets::item_key`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeleteKeys {
    pub content: Vec<String>,
    pub bins: Vec<String>,
}

/// The other campuses a synced set's entry in IDN's `sync {}` names (this campus left out).
fn campuses_of(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["here"].as_bool() != Some(true))
        .filter_map(|c| match c {
            Value::String(s) => Some(s.clone()),
            o => o["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .or(o["id"].as_str())
                .map(str::to_owned),
        })
        .collect()
}

/// Every collection of this Codex: whether its content is synced with another campus and
/// with which (by name). Blocking.
pub fn sync_of(sh: &Shared) -> Vec<CollectionSync> {
    let codex = sh.codex();
    let bins = bin_sets::Record::load(&codex.layout.codex());
    let playlists = crate::campuses::playlist_sets(&codex.layout.codex());
    let synced: BTreeMap<String, Vec<String>> = sh
        .library()
        .server()
        .map(|srv| {
            srv.sync_status()["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|x| x["mode"].as_str() != Some("off"))
                .filter_map(|x| Some((x["set"].as_str()?.to_string(), campuses_of(&x["campuses"]))))
                .collect()
        })
        .unwrap_or_default();
    codex
        .collections
        .iter()
        .map(|c| {
            let id = c.collection.id;
            let campuses = bins.collections.get(&id).and_then(|s| synced.get(s));
            let lists = playlists.get(&id).and_then(|s| synced.get(s));
            CollectionSync {
                collection: id,
                name: c.collection.name.clone(),
                synced: campuses.is_some(),
                campuses: campuses.cloned().unwrap_or_default(),
                playlists_synced: lists.is_some(),
                playlists_campuses: lists.cloned().unwrap_or_default(),
            }
        })
        .collect()
}

/// The person's choice recorded for `keys` of `collection` (`everywhere`: set, else
/// cleared). Blocking.
fn mark_content(dir: &Path, collection: CollectionId, keys: &[String], everywhere: bool) {
    if keys.is_empty() {
        return;
    }
    let mut record = cp::Record::load(dir);
    let changed = match record.collections.get_mut(&collection) {
        // (Never published: nothing to delete elsewhere.)
        None => false,
        Some(rec) => keys.iter().fold(false, |ch, k| {
            ch | if everywhere {
                rec.everywhere.insert(k.clone())
            } else {
                rec.everywhere.remove(k)
            }
        }),
    };
    if changed && let Err(e) = record.save(dir) {
        tracing::warn!("Codex: {e}");
    }
}

/// As [`mark_content`], in the bins' record. Blocking; the caller holds the Codex writer.
fn mark_bins(dir: &Path, keys: &[String], everywhere: bool) {
    if keys.is_empty() {
        return;
    }
    let mut record = bin_sets::Record::load(dir);
    let changed = keys.iter().fold(false, |ch, k| {
        ch | if everywhere {
            record.everywhere.insert(k.clone())
        } else {
            record.everywhere.remove(k)
        }
    });
    if changed && let Err(e) = record.save(dir) {
        tracing::warn!("Codex: {e}");
    }
}

fn join(e: tokio::task::JoinError) -> ConfigError {
    ApiError::new(ErrorCode::Internal, e.to_string()).into()
}

/// Runs `delete` (Vesper's delete, through the Codex writer) of what `keys` name in
/// `collection` with its scope recorded first (see the module docs): `everywhere` is refused
/// when the collection isn't synced with another campus; a failed delete takes the choice
/// back.
pub async fn scoped<R, F>(
    sh: &Arc<Shared>,
    collection: CollectionId,
    keys: DeleteKeys,
    everywhere: bool,
    delete: F,
) -> Result<R, ConfigError>
where
    F: std::future::Future<Output = Result<R, ConfigError>>,
{
    if everywhere {
        let s = sh.clone();
        let sync = tokio::task::spawn_blocking(move || sync_of(&*s))
            .await
            .map_err(join)?;
        // (Playlists and playlist folders alone: their own set's sync.)
        let lists = keys.bins.is_empty()
            && !keys.content.is_empty()
            && keys.content.iter().all(|k| k.starts_with("playlist/"));
        let ok = sync.iter().any(|c| {
            c.collection == collection && if lists { c.playlists_synced } else { c.synced }
        });
        if !ok {
            return Err(ApiError::invalid(
                "everywhere",
                if lists {
                    "this collection's playlists aren't synced with another campus: deleted here only"
                } else {
                    "this collection isn't synced with another campus: it is deleted here only"
                },
            )
            .into());
        }
    }
    // (No pass changes the records meanwhile: the content's waits for this lock, the bins'
    // for the writer.)
    let _record = RECORD_LOCK.lock().await;
    let dir = sh.codex().layout.codex();
    let mark = |set: bool| {
        let (dir, keys) = (dir.clone(), keys.clone());
        let sh = sh.clone();
        async move {
            let d = dir.clone();
            let content = keys.content.clone();
            tokio::task::spawn_blocking(move || mark_content(&d, collection, &content, set))
                .await
                .map_err(join)?;
            let _w = sh.codex_writer().exclusive().await;
            tokio::task::spawn_blocking(move || mark_bins(&dir, &keys.bins, set))
                .await
                .map_err(join)?;
            Ok::<(), ConfigError>(())
        }
    };
    mark(everywhere).await?;
    let r = delete.await;
    if r.is_err() && everywhere {
        mark(false).await?;
    }
    r
}

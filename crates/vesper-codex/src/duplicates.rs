//! Copies of the same file in the media library, and merging them (IDN's `duplicates` and
//! `merge`, idn-extensions.md §E.12.11.3). Only when a person asks: nothing here runs by
//! itself.
//!
//! - **Listing** ([`list`]): the library's groups of copies (items with the same SHA-256),
//!   media kinds only, with the copy it suggests keeping. The Codex asks it to prefer the
//!   copy Vesper's media use (`prefer_holder` [`HOLDER`]); the suggestion is a hint, the
//!   person may keep another. Each copy says where this Codex uses it (collections, their
//!   manual bins), and the count of files not hashed yet ("still looking at N files").
//! - **Merging** ([`merge`]): keeps one copy and merges the others into it, each all or
//!   nothing (IDN). A merged id answers as the kept item for ever: Vesper's media assets that
//!   name it keep playing without a write (the Codex's map takes the alias at once, and the
//!   library's feed tells it too). A copy held in use by another program than the Codex, or
//!   on a share the library may only read, is refused with the library's reason.

use crate::Shared;
use crate::library::{HOLDER, MediaLibrary};
use model::{AssetLocation, MediaAssetId, MediaBinKind};
use protocol::{
    DuplicateCopy, DuplicateGroup, DuplicateUse, LibraryDuplicates, MergeRefused, MergeReport,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The library's kinds the Codex plays (the duplicates screen lists only these).
pub const MEDIA_KINDS: [&str; 3] = ["video", "picture", "sound"];

/// Why the library's suggested copy, in plain words, from what the copy says of itself.
pub fn suggest_why(copy: Option<&DuplicateCopy>) -> String {
    match copy {
        None => "No copy is suggested: pick the one to keep.".into(),
        Some(c) if c.holders.iter().any(|h| h == HOLDER) || !c.uses.is_empty() => {
            "Vesper's media use this copy.".into()
        }
        Some(c) if !c.holders.is_empty() => format!("In use by {}.", c.holders.join(", ")),
        Some(_) => "The media library's pick (none of the copies is in use).".into(),
    }
}

/// The library's `duplicates` answer as clients get it: `uses` says where this Codex uses
/// each item id (or an id merged into it already). Groups of other kinds are left out.
pub fn annotate(raw: &Value, uses: &HashMap<String, Vec<DuplicateUse>>) -> LibraryDuplicates {
    let groups = raw["groups"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|g| {
            let copies: Vec<DuplicateCopy> = g["items"]
                .as_array()?
                .iter()
                .filter_map(|i| {
                    let id = i["id"].as_str()?.to_string();
                    let kind = i["kind"].as_str().unwrap_or_default().to_string();
                    if !MEDIA_KINDS.contains(&kind.as_str()) {
                        return None;
                    }
                    Some(DuplicateCopy {
                        uses: uses.get(&id).cloned().unwrap_or_default(),
                        path: i["path"].as_str().unwrap_or_default().to_string(),
                        size: i["size"].as_u64().unwrap_or(0),
                        added: i["added"].as_u64().unwrap_or(0),
                        used: i["used"].as_u64().unwrap_or(0),
                        holders: strings(&i["holders"]),
                        writable: i["writable"].as_bool().unwrap_or(true),
                        kind,
                        id,
                    })
                })
                .collect();
            if copies.len() < 2 {
                return None;
            }
            let suggest = g["suggest"]
                .as_str()
                .filter(|s| copies.iter().any(|c| c.id == *s))
                .map(str::to_string);
            let why = suggest_why(
                suggest
                    .as_ref()
                    .and_then(|s| copies.iter().find(|c| c.id == *s)),
            );
            Some(DuplicateGroup {
                sha256: g["sha256"].as_str().unwrap_or_default().to_string(),
                suggest,
                suggest_why: why,
                copies,
            })
        })
        .collect();
    LibraryDuplicates {
        groups,
        unhashed: raw["unhashed"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32,
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Where this Codex's collections use each library item: by the id the library lists it
/// under now ([`MediaLibrary::canonical`] of each asset's id), per collection with its manual
/// bins holding it.
pub fn uses(sh: &Shared) -> HashMap<String, Vec<DuplicateUse>> {
    let lib = sh.library();
    let codex = sh.codex();
    // item → collection → (name, bins)
    let mut found: HashMap<String, BTreeMap<String, (String, BTreeSet<String>)>> = HashMap::new();
    for c in &codex.collections {
        let Some(content) = sh.collection_content(c.collection.id) else {
            continue;
        };
        let mut by_asset: HashMap<MediaAssetId, String> = HashMap::new();
        for (aid, a) in content.assets.iter() {
            if let AssetLocation::Library { id, .. } = &a.location {
                let item = lib.canonical(id);
                by_asset.insert(*aid, item.clone());
                found
                    .entry(item)
                    .or_default()
                    .entry(c.collection.id.to_string())
                    .or_insert_with(|| (c.collection.name.clone(), BTreeSet::new()));
            }
        }
        for b in content.media_bins.iter() {
            let MediaBinKind::Manual { items } = &b.kind else {
                continue;
            };
            for i in items {
                if let Some(item) = by_asset.get(&i.trigger.asset)
                    && let Some(e) = found
                        .get_mut(item)
                        .and_then(|m| m.get_mut(&c.collection.id.to_string()))
                {
                    e.1.insert(b.name.clone());
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(item, per)| {
            let v = per
                .into_iter()
                .map(|(collection, (name, bins))| DuplicateUse {
                    collection,
                    name,
                    bins: bins.into_iter().collect(),
                })
                .collect();
            (item, v)
        })
        .collect()
}

/// `GET /codex/library/duplicates`: the library's copies of the same file (media kinds),
/// with where this Codex uses each. Blocking. `Err` where this box has no library open.
pub fn list(sh: &Shared) -> Result<LibraryDuplicates, String> {
    let srv = sh.library().server().ok_or_else(|| {
        sh.library()
            .problem()
            .unwrap_or_else(|| "the media library isn't open on this box".into())
    })?;
    let kinds: Vec<String> = MEDIA_KINDS.iter().map(|k| k.to_string()).collect();
    let raw = srv.duplicates(Some(HOLDER), Some(kinds.as_slice()));
    Ok(annotate(&raw, &uses(sh)))
}

/// `POST /codex/library/merge`: keeps item `keep` and merges each of `drop` into it, by `by`
/// (a person, for the library's trash). Each id merged whole or refused with why; ids of
/// kinds the Codex doesn't play are refused here. The Codex's map takes each merged id as an
/// alias of the kept item at once. Blocking.
pub fn merge(
    lib: &MediaLibrary,
    keep: &str,
    drop: &[String],
    by: &str,
) -> Result<MergeReport, String> {
    let srv = lib.server().ok_or_else(|| {
        lib.problem()
            .unwrap_or_else(|| "the media library isn't open on this box".into())
    })?;
    let media = |id: &str| {
        srv.item(id)
            .is_some_and(|i| MEDIA_KINDS.contains(&i.kind.as_str()))
    };
    if !media(keep) {
        return Err(format!(
            "the copy to keep ({keep}) is not a media file of the library"
        ));
    }
    let mut report = MergeReport::default();
    let mut send = Vec::new();
    let mut seen = BTreeSet::new();
    for id in drop {
        if !seen.insert(id.clone()) || id == keep {
            continue;
        }
        if media(id) {
            send.push(id.clone());
        } else {
            report.refused.push(MergeRefused {
                id: id.clone(),
                why: "not a media file of the library (any more)".into(),
            });
        }
    }
    if send.is_empty() {
        return Ok(report);
    }
    // As the Codex's own program acting as an operator (IDN: who may delete may merge), holder
    // `vesper-codex`: its own marks never stop a merge, another program's do.
    let who =
        idn_library::server::Caller::local(&json!({"as": {"role": "operator", "user": HOLDER}}));
    let answer = srv.merge(&who, keep, &send, by, Some(HOLDER), false)?;
    let merged = strings(&answer["merged"]);
    for r in answer["refused"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
    {
        if let Some(id) = r["id"].as_str() {
            report.refused.push(MergeRefused {
                id: id.to_string(),
                why: r["why"].as_str().unwrap_or("refused").to_string(),
            });
        }
    }
    for id in &merged {
        lib.note_merged(id, keep);
    }
    if !merged.is_empty() {
        lib.marks_due();
    }
    report.merged = merged;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw() -> Value {
        json!({
            "groups": [
                {"sha256": "aa", "suggest": "i1", "items": [
                    {"id": "i1", "path": "Sunday/a.png", "size": 10, "added": 5, "holders": ["vesper-codex"],
                     "sets": [], "writable": true, "kind": "picture", "used": 0},
                    {"id": "i2", "path": "@nas/a.png", "size": 10, "added": 6, "holders": [],
                     "sets": [], "writable": false, "kind": "picture", "used": 7}
                ]},
                {"sha256": "bb", "suggest": "f1", "items": [
                    {"id": "f1", "path": "a.ttf", "size": 3, "added": 1, "holders": [], "sets": [],
                     "writable": true, "kind": "font", "used": 0},
                    {"id": "f2", "path": "b.ttf", "size": 3, "added": 1, "holders": [], "sets": [],
                     "writable": true, "kind": "font", "used": 0}
                ]},
                {"sha256": "cc", "suggest": "o9", "items": [
                    {"id": "v1", "path": "x.mp4", "size": 3, "added": 1, "holders": ["other"], "sets": [],
                     "writable": true, "kind": "video", "used": 0},
                    {"id": "v2", "path": "y.mp4", "size": 3, "added": 1, "holders": [], "sets": [],
                     "writable": true, "kind": "video", "used": 0}
                ]}
            ],
            "unhashed": 4
        })
    }

    #[test]
    fn media_groups_with_uses_and_the_reason_for_the_suggestion() {
        let mut uses = HashMap::new();
        uses.insert(
            "i1".to_string(),
            vec![DuplicateUse {
                collection: "c".into(),
                name: "Main".into(),
                bins: vec!["Stills".into()],
            }],
        );
        let d = annotate(&raw(), &uses);
        assert_eq!(d.unhashed, 4);
        assert_eq!(d.groups.len(), 2, "fonts left out: {d:?}");
        let g = &d.groups[0];
        assert_eq!(g.suggest.as_deref(), Some("i1"));
        assert_eq!(g.suggest_why, "Vesper's media use this copy.");
        assert_eq!(g.copies[0].uses[0].bins, ["Stills"]);
        assert!(!g.copies[1].writable);
        assert_eq!(g.copies[1].used, 7);
        // A suggestion naming no copy of the group is dropped, not trusted.
        let g = &d.groups[1];
        assert_eq!(g.suggest, None);
        assert_eq!(g.suggest_why, "No copy is suggested: pick the one to keep.");
    }

    #[test]
    fn reasons_in_plain_words() {
        let c = |holders: &[&str]| DuplicateCopy {
            id: "x".into(),
            path: "x".into(),
            kind: "video".into(),
            size: 0,
            added: 0,
            used: 0,
            holders: holders.iter().map(|s| s.to_string()).collect(),
            writable: true,
            uses: vec![],
        };
        assert_eq!(
            suggest_why(Some(&c(&["vesper-codex"]))),
            "Vesper's media use this copy."
        );
        assert_eq!(suggest_why(Some(&c(&["signage"]))), "In use by signage.");
        assert!(suggest_why(Some(&c(&[]))).contains("library's pick"));
    }
}

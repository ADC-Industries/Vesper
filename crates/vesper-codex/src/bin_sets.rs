//! Manual media bins on the media library's sets (owner, 2026-12-14/15).
//!
//! Every manual bin of every collection has a set in the Codex's media library (IDN's sets,
//! owned by holder [`HOLDER`]: only the Codex, or an administrator, changes them): the
//! collection is one top-level set (its name), a bin folder a set under it, a bin a set under
//! its folder (or under the collection's set), its items the library items the bin plays, in
//! the bin's order. Audio bins (the audio browser's) are under a set "Audio" of the
//! collection's set, so a media folder and an audio folder of one name stay apart. Smart
//! (watched-folder) bins stay Vesper documents only.
//!
//! **What a set can't hold** (IDN's sets are ordered lists of item ids, each id once): a bin
//! item's own settings (its trigger: layer, scaling, playback, level; its display name; its
//! enabled switch), the same media twice in a bin, and media that aren't library items (a
//! file under a media root). So the bin document stays where those live and stays the bin's
//! record for the bin API and protocol types Oriel uses (unchanged); the set carries the
//! bin's library items and their order, for the library's own tools, other programs and
//! other campuses. Both ways:
//!
//! - **Bin → set** ([`reconcile`], after every write of the Codex and at its load): the sets
//!   are made, renamed, moved, filled, reordered and deleted to match the bins.
//! - **Set → bin** (read back on `set_changed`): a bin's set changed by someone else (an
//!   administrator in the library's own tools, a synced campus) since the Codex last wrote or
//!   read it: its items added and removed and its order are taken into the bin (an item the
//!   collection has no asset for gets one, its settings seeded from the item's data,
//!   [`super::item_data`]; a new bin item gets default trigger settings), and its name. Where
//!   the bin changed too, both changes are kept (the set's additions and removals applied to
//!   the bin's list). Its place in the tree is the Codex's: a set moved or deleted elsewhere
//!   is put back by the next pass. The set as read is recorded only once the bin took it in
//!   ([`Record::read_back`]): until then (an item whose file isn't hashed yet, a write of the
//!   bin refused) it is read back again at every pass and the bin's set is never written, so
//!   nothing changed elsewhere is lost.
//!
//! **The one-time conversion** is the first pass at the Codex's load on the box that hosts
//! it: every manual bin gets its set. Each step is recorded at once
//! (`<data>/codex/bin-sets.json`: each collection's, folder's and bin's set, and the
//! revision and items the Codex last wrote or read), and a set the record doesn't know
//! (made just before a crash) is found again by its name, place and holder, so a run cut
//! off part way goes on where it stopped and never makes a set twice. `converted` is
//! recorded once a pass has given every bin its set. The bin documents stay on disk as they
//! are.
//!
//! **Limits** (IDN's): at most [`MAX_SETS`] sets, [`MAX_SET_DEPTH`] levels, [`MAX_SET_ITEMS`]
//! items in a set. Bin edits that would go past them are refused with a plain error
//! ([`check_bin`]); a bin past them anyway (an import) is left without its set, said in the
//! log.
//!
//! **Show boxes** read bins as documents through their copy of the collection, as before: the
//! show-box cache (`idn_library::cache::Cache`) offers no sets (an IDN gap).
//! **Sync between Codexes** carries bins as documents, as before; each Codex keeps its own
//! library's sets from its own bins.

use crate::Shared;
use crate::Show;
use crate::library::{HOLDER, LibraryRefusal, MediaLibrary};
use model::{
    AssetLocation, BinBrowser, ChangeBy, CollectionId, MediaAsset, MediaAssetId, MediaBin,
    MediaBinId, MediaBinItem, MediaBinItemId, MediaBinKind, MediaKind, MediaLayer, MediaStatus,
    MediaTrigger,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// At most this many sets in the library (IDN's `MAX_SETS`).
pub const MAX_SETS: usize = idn_library::index::MAX_SETS;
/// Sets at most this many levels deep (IDN's `MAX_SET_DEPTH`).
pub const MAX_SET_DEPTH: usize = idn_library::index::MAX_SET_DEPTH;
/// At most this many items in one set (IDN's `MAX_SET_ITEMS`).
pub const MAX_SET_ITEMS: usize = idn_library::index::MAX_SET_ITEMS;
/// How deep a bin's folders nest in a collection (the content rules', `content.rs`).
pub const MAX_CONTENT_FOLDER_DEPTH: usize = 8;
/// A bin's folder at most this deep: as the content rules allow ([`MAX_CONTENT_FOLDER_DEPTH`])
/// and, with the collection's set, the audio bins' set and the bin's own, within
/// [`MAX_SET_DEPTH`].
pub const MAX_BIN_FOLDER_DEPTH: usize = if MAX_SET_DEPTH - 3 < MAX_CONTENT_FOLDER_DEPTH {
    MAX_SET_DEPTH - 3
} else {
    MAX_CONTENT_FOLDER_DEPTH
};
/// A bin's or bin folder's name as the content rules take it (`content.rs`'s): at most this
/// many characters.
pub const MAX_BIN_NAME: usize = 200;

/// Whether a set's name (made at another campus) is a name a bin or a bin folder can have
/// here as it is: not empty, at most [`MAX_BIN_NAME`] characters, no control characters, no
/// spaces around it (the content rules would change it).
pub fn bin_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= MAX_BIN_NAME
        && !name.chars().any(char::is_control)
}
/// The record's file in `<data>/codex/`.
pub const RECORD_FILE: &str = "bin-sets.json";
/// The name of the set the audio bins of a collection are under.
pub const AUDIO_SET: &str = "Audio";

/// What the Codex records of its bins' sets (`<data>/codex/bin-sets.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    /// A pass gave every manual bin of every collection its set (the one-time conversion is
    /// done).
    pub converted: bool,
    /// Collection → its top-level set.
    pub collections: BTreeMap<CollectionId, String>,
    /// Folder ([`folder_key`]) → its set.
    pub folders: BTreeMap<String, String>,
    /// Bin → its set as the Codex last wrote or read it.
    pub bins: BTreeMap<MediaBinId, BinSet>,
}

/// A bin's set as the Codex last wrote or read it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BinSet {
    /// The set's id.
    pub set: String,
    /// The bin's collection.
    pub collection: Option<CollectionId>,
    /// The set's revision then.
    pub rev: u64,
    /// Its items then.
    pub items: Vec<String>,
    /// Its name then.
    pub name: String,
}

impl Record {
    /// The record in `codex` (`<data>/codex/`); none there or unreadable: a new one (the
    /// sets are found again by name).
    pub fn load(codex: &Path) -> Record {
        std::fs::read(codex.join(RECORD_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes it (atomically).
    pub fn save(&self, codex: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        vesper_core::fs::write_atomic(&codex.join(RECORD_FILE), &bytes)
            .map_err(|e| format!("keeping the bins' sets: {e}"))
    }

    fn known(&self, set: &str) -> bool {
        self.collections.values().any(|s| s == set)
            || self.folders.values().any(|s| s == set)
            || self.bins.values().any(|b| b.set == set)
    }

    /// Read-back `r` taken into its bin (written): the set as it was read is what the Codex
    /// last read of it. Only then: until the bin has it, every pass reads the set back again
    /// and writes nothing to it, so nothing changed elsewhere is lost meanwhile.
    pub fn read_back(&mut self, r: &Readback) {
        if self.bins.get(&r.bin).is_some_and(|b| b.set == r.seen.set) {
            self.bins.insert(r.bin, r.seen.clone());
        }
    }
}

/// The record key of folder `path` of `collection` (audio: the audio bins' folders).
pub fn folder_key(collection: CollectionId, audio: bool, path: &[String]) -> String {
    let mut k = format!("{collection}/{}", if audio { "audio" } else { "media" });
    for p in path {
        k.push('/');
        k.push_str(&p.replace('/', "//"));
    }
    k
}

/// A manual bin as its set should be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedBin {
    /// The bin.
    pub id: MediaBinId,
    /// Its name.
    pub name: String,
    /// Its folder, outermost first.
    pub folder: Vec<String>,
    /// An audio bin (the audio browser's).
    pub audio: bool,
    /// The library items it plays, in its order, each once.
    pub items: Vec<String>,
}

/// A collection and its manual bins as their sets should be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedCollection {
    /// The collection.
    pub id: CollectionId,
    /// Its name.
    pub name: String,
    /// Its manual bins.
    pub bins: Vec<WantedBin>,
    /// It is shared with other campuses ([`super::campuses`]): its top-level set is never
    /// renamed, a set under it the Codex doesn't know (made at another campus) becomes a bin
    /// ([`Adopted`]), a bin's set deleted elsewhere isn't made again, and its top-level set is
    /// waited for while it hasn't arrived.
    pub shared: bool,
}

/// Collection `c`'s manual bins as their sets should be: their library items as the library
/// knows them now (`known`: an id the library answers for, and the id it answers as; a merged
/// copy's id as the item it was merged into), each once.
pub fn wanted_bins(
    bins: &[MediaBin],
    assets: &HashMap<MediaAssetId, MediaAsset>,
    known: impl Fn(&str) -> Option<String>,
) -> Vec<WantedBin> {
    bins.iter()
        .filter_map(|b| {
            let MediaBinKind::Manual { items } = &b.kind else {
                return None;
            };
            let mut seen = BTreeSet::new();
            let items = items
                .iter()
                .filter_map(|i| library_id(assets.get(&i.trigger.asset)?))
                .filter_map(|id| known(&id))
                .filter(|id| seen.insert(id.clone()))
                .collect();
            Some(WantedBin {
                id: b.id,
                name: b.name.clone(),
                folder: b.folder.clone(),
                audio: b.browser == BinBrowser::Audio,
                items,
            })
        })
        .collect()
}

fn library_id(a: &MediaAsset) -> Option<String> {
    match &a.location {
        AssetLocation::Library { id, .. } => Some(id.clone()),
        _ => None,
    }
}

/// A bin as a bin edit would leave it, checked against the library's limits: its folder's
/// depth and its items (a plain error beyond them). `sets_now`: the sets the Codex holds now
/// (`None`: not known); a new bin (`new`) needs room for its set and its folders' sets.
pub fn check_bin(bin: &MediaBin, new: bool, sets_now: Option<usize>) -> Result<(), String> {
    if !matches!(bin.kind, MediaBinKind::Manual { .. }) {
        return Ok(());
    }
    if bin.folder.len() > MAX_BIN_FOLDER_DEPTH {
        return Err(format!(
            "a bin's folders go at most {MAX_BIN_FOLDER_DEPTH} deep"
        ));
    }
    if let MediaBinKind::Manual { items } = &bin.kind
        && items.len() > MAX_SET_ITEMS
    {
        return Err(format!("a bin holds at most {MAX_SET_ITEMS} items"));
    }
    if new && sets_now.is_some_and(|n| n + 1 + bin.folder.len() > MAX_SETS) {
        return Err(format!(
            "the media library holds at most {MAX_SETS} bins and bin folders in all"
        ));
    }
    Ok(())
}

/// The library's sets as the Codex reads them: by id.
fn library_sets(lib: &MediaLibrary) -> Result<BTreeMap<String, idn_library::Set>, String> {
    let v = lib
        .local_request(json!({"op": "sets"}))
        .map_err(|e| e.to_string())?;
    Ok(v["sets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(idn_library::Set::from_json)
                .map(|s| (s.id.clone(), s))
                .collect()
        })
        .unwrap_or_default())
}

fn set_of(v: &Value) -> Result<idn_library::Set, String> {
    idn_library::Set::from_json(v).ok_or_else(|| "the media library's answer can't be read".into())
}

/// A bin's set changed by someone else, to take into the bin ([`apply_readback`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Readback {
    /// The bin's collection.
    pub collection: CollectionId,
    /// The bin.
    pub bin: MediaBinId,
    /// The set's name now, when it was renamed elsewhere.
    pub name: Option<String>,
    /// Items the set gained (in its order) and lost since the Codex last wrote or read it.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// The set's items now, in order.
    pub order: Vec<String>,
    /// The bin's items didn't change since then either: the set's order is taken whole.
    pub take_order: bool,
    /// The set as read now: kept in the record once the bin took it in
    /// ([`Record::read_back`]), never before.
    pub seen: BinSet,
}

/// A set under a shared collection's top-level set that the Codex doesn't know (made at
/// another campus), every item of it in the library: to become a bin of the collection
/// ([`bin_for_adopted`]); recorded once the bin is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adopted {
    /// The collection.
    pub collection: CollectionId,
    /// The set, its revision, name and items.
    pub set: String,
    pub rev: u64,
    pub name: String,
    pub items: Vec<String>,
    /// The bin's folder, outermost first.
    pub folder: Vec<String>,
    /// An audio bin (under the set "Audio" of the collection's set).
    pub audio: bool,
    /// The folders' sets on the way: (record key, set).
    pub folder_sets: Vec<(String, String)>,
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// Sets made, changed and deleted.
    pub made: usize,
    pub changed: usize,
    pub deleted: usize,
    /// Bins whose sets were changed elsewhere: to take into the bins.
    pub readbacks: Vec<Readback>,
    /// Sets of shared collections made at another campus: to become bins.
    pub adopted: Vec<Adopted>,
    /// Bins left without their set this pass, and why (a limit, a refusal).
    pub problems: Vec<String>,
    /// The pass was cut off (`budget` spent) before it was done.
    pub cut: bool,
}

/// The library's sets as a pass sees them, and its writes (as holder [`HOLDER`]).
struct Ops<'a> {
    lib: &'a MediaLibrary,
    sets: BTreeMap<String, idn_library::Set>,
    /// Writes left (`budget`).
    left: usize,
}

/// Why a step didn't happen: the budget spent (the pass stops), or a refusal (that bin goes
/// without its set this pass).
enum Halt {
    Cut,
    Refused(String),
}

impl Ops<'_> {
    fn spend(&mut self) -> Result<(), Halt> {
        if self.left == 0 {
            return Err(Halt::Cut);
        }
        self.left -= 1;
        Ok(())
    }

    fn ask(&mut self, v: Value) -> Result<idn_library::Set, Halt> {
        self.spend()?;
        let s = self
            .lib
            .local_request(v)
            .map_err(|e| Halt::Refused(e.to_string()))
            .and_then(|v| set_of(&v).map_err(Halt::Refused))?;
        self.sets.insert(s.id.clone(), s.clone());
        Ok(s)
    }

    /// A set named `name` under `parent`, made (or found again: made before a crash, not in
    /// `record`).
    fn make(
        &mut self,
        record: &Record,
        name: &str,
        parent: Option<&str>,
    ) -> Result<idn_library::Set, Halt> {
        let name = set_name(name);
        if let Some(found) = self.sets.values().find(|s| {
            s.name == name
                && s.parent.as_deref() == parent
                && s.holder.as_deref() == Some(HOLDER)
                && !record.known(&s.id)
        }) {
            return Ok(found.clone());
        }
        if self.sets.len() >= MAX_SETS {
            return Err(Halt::Refused(format!(
                "the media library holds at most {MAX_SETS} sets: no set for {name:?}"
            )));
        }
        let mut v = json!({"op": "set_make", "name": name, "holder": HOLDER});
        if let Some(p) = parent {
            v["parent"] = json!(p);
        }
        self.ask(v)
    }

    /// Set `s` named `name` under `parent` (`None`: top level), changed if it isn't.
    fn place(
        &mut self,
        s: idn_library::Set,
        name: &str,
        parent: Option<&str>,
    ) -> Result<(idn_library::Set, bool), Halt> {
        let name = set_name(name);
        if s.name == name && s.parent.as_deref() == parent {
            return Ok((s, false));
        }
        let mut v =
            json!({"op": "set_change", "id": s.id, "holder": HOLDER, "rev": s.rev, "name": name});
        if let Some(p) = parent
            && s.parent.as_deref() != Some(p)
        {
            v["parent"] = json!(p);
        }
        Ok((self.ask(v)?, true))
    }

    /// Deletes set `id` (and the sets under it, `with_children`); one already gone is no
    /// error.
    fn delete(&mut self, id: &str, with_children: bool) -> Result<(), String> {
        if !self.sets.contains_key(id) {
            return Ok(());
        }
        let v = json!({"op": "set_delete", "id": id, "with_children": with_children,
                       "holder": HOLDER});
        let r = self.lib.local_request(v).map_err(|e| e.to_string())?;
        for d in r["deleted"].as_array().into_iter().flatten() {
            if let Some(d) = d.as_str() {
                self.sets.remove(d);
            }
        }
        Ok(())
    }
}

/// One pass: the sets made to match `wanted` (every manual bin of every collection), what
/// changed elsewhere found first ([`Readback`]). `record` is kept up to date and saved
/// (`save`) after every step. `budget`: at most this many writes to the library (tests: a run
/// cut off part way). Blocking (IDN writes its index).
pub fn reconcile(
    lib: &MediaLibrary,
    wanted: &[WantedCollection],
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: Option<usize>,
    keep: &BTreeSet<String>,
) -> Result<Pass, String> {
    let mut ops = Ops {
        lib,
        sets: library_sets(lib)?,
        left: budget.unwrap_or(usize::MAX),
    };
    let mut pass = Pass::default();

    // Set → bin first: a bin's set changed since the Codex last wrote or read it.
    for c in wanted {
        for b in &c.bins {
            let Some(r) = record.bins.get(&b.id).cloned() else {
                continue;
            };
            let Some(s) = ops.sets.get(&r.set) else {
                continue;
            };
            if s.rev == r.rev {
                continue;
            }
            let theirs: Vec<String> = s.items.clone();
            let added: Vec<String> = theirs
                .iter()
                .filter(|i| !r.items.contains(i))
                .cloned()
                .collect();
            let removed: Vec<String> = r
                .items
                .iter()
                .filter(|i| !theirs.contains(i))
                .cloned()
                .collect();
            let renamed = (s.name != r.name).then(|| s.name.clone());
            let now = BinSet {
                set: r.set.clone(),
                collection: Some(c.id),
                rev: s.rev,
                items: theirs.clone(),
                name: s.name.clone(),
            };
            if theirs != r.items || renamed.is_some() {
                // Recorded once the bin took it in (`Record::read_back`): until then the set is
                // read back at every pass and never written over.
                pass.readbacks.push(Readback {
                    collection: c.id,
                    bin: b.id,
                    name: renamed,
                    added,
                    removed,
                    order: theirs,
                    take_order: b.items == r.items,
                    seen: now,
                });
            } else {
                // Nothing for the bin (moved elsewhere: put back below).
                record.bins.insert(b.id, now);
                save(record);
            }
        }
    }
    let reading_back: BTreeSet<MediaBinId> = pass.readbacks.iter().map(|r| r.bin).collect();

    let mut wanted_folders: BTreeSet<String> = BTreeSet::new();
    let mut wanted_bins: BTreeSet<MediaBinId> = BTreeSet::new();
    let mut complete = true;
    'collections: for c in wanted {
        for b in &c.bins {
            wanted_bins.insert(b.id);
        }
        // The collection's set.
        let recorded = record
            .collections
            .get(&c.id)
            .and_then(|s| ops.sets.get(s))
            .cloned();
        // A shared collection's set not here yet (taken from another campus): waited for,
        // nothing made or deleted meanwhile.
        if c.shared && recorded.is_none() && record.collections.contains_key(&c.id) {
            let prefix = format!("{}/", c.id);
            wanted_folders.extend(
                record
                    .folders
                    .keys()
                    .filter(|k| k.starts_with(&prefix))
                    .cloned(),
            );
            continue 'collections;
        }
        let step = match recorded {
            // (A shared collection's set keeps the name the campuses gave it.)
            Some(s) if c.shared => Ok(s),
            Some(s) => ops.place(s, &c.name, None).map(|(s, changed)| {
                pass.changed += usize::from(changed);
                s
            }),
            None => ops.make(record, &c.name, None).inspect(|s| {
                pass.made += 1;
                record.collections.insert(c.id, s.id.clone());
                save(record);
            }),
        };
        let top = match step {
            Ok(s) => s,
            Err(Halt::Cut) => {
                pass.cut = true;
                break 'collections;
            }
            Err(Halt::Refused(e)) => {
                pass.problems.push(format!("collection {:?}: {e}", c.name));
                complete = false;
                continue 'collections;
            }
        };
        'bins: for b in &c.bins {
            if b.folder.len() > MAX_BIN_FOLDER_DEPTH {
                pass.problems.push(format!(
                    "bin {:?}: its folders go deeper than the media library's sets",
                    b.name
                ));
                complete = false;
                continue;
            }
            if b.items.len() > MAX_SET_ITEMS {
                pass.problems.push(format!(
                    "bin {:?}: more than {MAX_SET_ITEMS} items, more than a set holds",
                    b.name
                ));
                complete = false;
                continue;
            }
            // Its folder's sets, outermost first.
            let mut chain: Vec<(String, String)> = Vec::new();
            if b.audio {
                chain.push((folder_key(c.id, true, &[]), AUDIO_SET.into()));
            }
            for n in 1..=b.folder.len() {
                chain.push((
                    folder_key(c.id, b.audio, &b.folder[..n]),
                    b.folder[n - 1].clone(),
                ));
            }
            let mut parent = top.id.clone();
            for (key, name) in &chain {
                wanted_folders.insert(key.clone());
                let recorded = record
                    .folders
                    .get(key)
                    .and_then(|s| ops.sets.get(s))
                    .cloned();
                let step = match recorded {
                    Some(s) => ops.place(s, name, Some(&parent)).map(|(s, changed)| {
                        pass.changed += usize::from(changed);
                        s
                    }),
                    None => ops.make(record, name, Some(&parent)).inspect(|s| {
                        pass.made += 1;
                        record.folders.insert(key.clone(), s.id.clone());
                        save(record);
                    }),
                };
                match step {
                    Ok(s) => parent = s.id,
                    Err(Halt::Cut) => {
                        pass.cut = true;
                        break 'collections;
                    }
                    Err(Halt::Refused(e)) => {
                        pass.problems.push(format!("bin folder {name:?}: {e}"));
                        complete = false;
                        continue 'bins;
                    }
                }
            }
            // The bin's own set.
            let recorded = record
                .bins
                .get(&b.id)
                .and_then(|r| ops.sets.get(&r.set))
                .cloned();
            // A shared collection's bin whose set was deleted at another campus: left as it is,
            // its set not made again (that would bring it back there).
            if c.shared && recorded.is_none() && record.bins.contains_key(&b.id) {
                pass.problems.push(format!(
                    "bin {:?} of collection {:?} was deleted at another campus: delete it here too, or keep it unshared",
                    b.name, c.name
                ));
                continue;
            }
            let step = match recorded {
                Some(s) => Ok(s),
                None => ops.make(record, &b.name, Some(&parent)).inspect(|s| {
                    pass.made += 1;
                    record.bins.insert(
                        b.id,
                        BinSet {
                            set: s.id.clone(),
                            collection: Some(c.id),
                            rev: s.rev,
                            items: s.items.clone(),
                            name: s.name.clone(),
                        },
                    );
                    save(record);
                }),
            };
            let mut s = match step {
                Ok(s) => s,
                Err(Halt::Cut) => {
                    pass.cut = true;
                    break 'collections;
                }
                Err(Halt::Refused(e)) => {
                    pass.problems.push(format!("bin {:?}: {e}", b.name));
                    complete = false;
                    continue;
                }
            };
            // A bin being read back is written once it took the read-back in (a later pass),
            // from the bin as it is then.
            if reading_back.contains(&b.id) {
                continue;
            }
            match ops.place(s, &b.name, Some(&parent)) {
                Ok((n, changed)) => {
                    pass.changed += usize::from(changed);
                    s = n;
                }
                Err(Halt::Cut) => {
                    pass.cut = true;
                    break 'collections;
                }
                Err(Halt::Refused(e)) => {
                    pass.problems.push(format!("bin {:?}: {e}", b.name));
                    complete = false;
                    continue;
                }
            }
            if s.items != b.items {
                if ops.spend().is_err() {
                    pass.cut = true;
                    break 'collections;
                }
                let v = json!({"op": "set_items", "id": s.id, "how": "set", "ids": b.items,
                               "holder": HOLDER, "rev": s.rev});
                match lib.local_request(v) {
                    Ok(v) => {
                        s = set_of(&v)?;
                        ops.sets.insert(s.id.clone(), s.clone());
                        pass.changed += 1;
                    }
                    // Changed elsewhere just now: read back at the next pass.
                    Err(LibraryRefusal::ChangedElsewhere(_)) => continue,
                    Err(LibraryRefusal::Refused(e)) => {
                        pass.problems.push(format!("bin {:?}: {e}", b.name));
                        complete = false;
                        continue;
                    }
                }
            }
            let now = BinSet {
                set: s.id.clone(),
                collection: Some(c.id),
                rev: s.rev,
                items: s.items.clone(),
                name: s.name.clone(),
            };
            if record.bins.get(&b.id) != Some(&now) {
                record.bins.insert(b.id, now);
                save(record);
            }
        }
        if c.shared {
            adopt(lib, &ops.sets, record, c, &top, &mut pass);
        }
    }
    if pass.cut {
        return Ok(pass);
    }

    // What is no longer there: its sets go (bins first, then folders innermost first, then
    // collections with what is left under them).
    let gone: Vec<(MediaBinId, String)> = record
        .bins
        .iter()
        .filter(|(b, _)| !wanted_bins.contains(b))
        .map(|(b, r)| (*b, r.set.clone()))
        .collect();
    for (b, set) in gone {
        match ops.delete(&set, false) {
            Ok(()) => {
                pass.deleted += 1;
                record.bins.remove(&b);
                save(record);
            }
            Err(e) => pass.problems.push(format!("deleting a bin's set: {e}")),
        }
    }
    let mut gone: Vec<(String, String)> = record
        .folders
        .iter()
        .filter(|(k, _)| !wanted_folders.contains(*k))
        .map(|(k, s)| (k.clone(), s.clone()))
        .collect();
    gone.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    for (k, set) in gone {
        match ops.delete(&set, false) {
            Ok(()) => {
                pass.deleted += 1;
                record.folders.remove(&k);
                save(record);
            }
            Err(e) => pass
                .problems
                .push(format!("deleting a bin folder's set: {e}")),
        }
    }
    let wanted_collections: BTreeSet<CollectionId> = wanted.iter().map(|c| c.id).collect();
    let gone: Vec<(CollectionId, String)> = record
        .collections
        .iter()
        .filter(|(c, _)| !wanted_collections.contains(c))
        .map(|(c, s)| (*c, s.clone()))
        .collect();
    for (c, set) in gone {
        // A set synced with other campuses stays (its sync is stopped by the campuses'
        // settings; deleting it would delete it there).
        if keep.contains(&set) {
            record.collections.remove(&c);
            save(record);
            continue;
        }
        match ops.delete(&set, true) {
            Ok(()) => {
                pass.deleted += 1;
                record.collections.remove(&c);
                save(record);
            }
            Err(e) => pass
                .problems
                .push(format!("deleting a collection's set: {e}")),
        }
    }
    if complete && !record.converted {
        record.converted = true;
        save(record);
    }
    Ok(pass)
}

/// The sets under shared collection `c`'s top-level set `top` that the Codex doesn't know
/// (made at another campus), as bins to make ([`Adopted`]): a set with sets under it is a bin
/// folder, the set [`AUDIO_SET`] directly under the top the audio bins' folder, any other set
/// a bin, taken once every item it holds is in the library (so no item is lost on the way).
fn adopt(
    lib: &MediaLibrary,
    sets: &BTreeMap<String, idn_library::Set>,
    record: &Record,
    c: &WantedCollection,
    top: &idn_library::Set,
    pass: &mut Pass,
) {
    // (set, its folder names, audio, folder sets on the way), depth first.
    type Step = (String, Vec<String>, bool, Vec<(String, String)>);
    let mut stack: Vec<Step> = top
        .children
        .iter()
        .rev()
        .map(|id| (id.clone(), Vec::new(), false, Vec::new()))
        .collect();
    let mut seen = 0usize;
    while let Some((id, folder, audio, chain)) = stack.pop() {
        seen += 1;
        if seen > MAX_SETS {
            break;
        }
        let Some(s) = sets.get(&id) else { continue };
        let at_top = folder.is_empty() && !audio && chain.is_empty();
        if !s.children.is_empty() || (at_top && s.name == AUDIO_SET) {
            // A folder: its sets next.
            let (f, a, key) = if at_top && s.name == AUDIO_SET {
                (Vec::new(), true, folder_key(c.id, true, &[]))
            } else {
                let mut f = folder.clone();
                f.push(s.name.clone());
                let key = folder_key(c.id, audio, &f);
                (f, audio, key)
            };
            let mut chain = chain.clone();
            chain.push((key, s.id.clone()));
            for child in s.children.iter().rev() {
                stack.push((child.clone(), f.clone(), a, chain.clone()));
            }
            continue;
        }
        if record.known(&s.id) {
            continue;
        }
        if folder.len() > MAX_BIN_FOLDER_DEPTH {
            pass.problems.push(format!(
                "a bin {:?} from another campus is deeper than bins go here",
                s.name
            ));
            continue;
        }
        if let Some(bad) = std::iter::once(&s.name)
            .chain(folder.iter())
            .find(|n| !bin_name_ok(n))
        {
            pass.problems.push(format!(
                "a bin from another campus has a name bins and folders can't have here: {bad:?} (1 to {MAX_BIN_NAME} characters, no control characters, no spaces around it)"
            ));
            continue;
        }
        let server = lib.server();
        let missing = s
            .items
            .iter()
            .filter(|i| server.as_ref().and_then(|srv| srv.item(i)).is_none())
            .count();
        if missing > 0 {
            pass.problems.push(format!(
                "bin {:?} from another campus waits for {missing} of its media to arrive",
                s.name
            ));
            continue;
        }
        pass.adopted.push(Adopted {
            collection: c.id,
            set: s.id.clone(),
            rev: s.rev,
            name: s.name.clone(),
            items: s.items.clone(),
            folder,
            audio,
            folder_sets: chain,
        });
    }
}

/// The bin for an adopted set (a new manual bin of its name, folder and browser, an item per
/// library item in the set's order, each with an asset of the collection: an existing one of
/// that item, else one from `new_asset`), and the new assets; `None` while an item can't be
/// taken in yet ([`NewAsset::NotYet`]: adopted at a later pass).
pub fn bin_for_adopted(
    a: &Adopted,
    assets: &HashMap<MediaAssetId, MediaAsset>,
    canonical: impl Fn(&str) -> String,
    new_asset: impl FnMut(&str) -> NewAsset,
) -> Option<(MediaBin, Vec<MediaAsset>)> {
    let empty = MediaBin {
        name: a.name.clone(),
        folder: a.folder.clone(),
        browser: if a.audio {
            BinBrowser::Audio
        } else {
            BinBrowser::Media
        },
        kind: MediaBinKind::Manual { items: Vec::new() },
        ..MediaBin::default()
    };
    let r = Readback {
        collection: a.collection,
        bin: empty.id,
        name: None,
        added: a.items.clone(),
        removed: Vec::new(),
        order: a.items.clone(),
        take_order: true,
        seen: BinSet {
            set: a.set.clone(),
            collection: Some(a.collection),
            rev: a.rev,
            items: a.items.clone(),
            name: a.name.clone(),
        },
    };
    apply_readback(&empty, &r, assets, canonical, new_asset)
}

/// A name as a set takes it (IDN: at most 200 characters, not empty).
fn set_name(name: &str) -> String {
    let n: String = name
        .trim()
        .chars()
        .take(idn_library::sets::MAX_SET_NAME)
        .collect();
    if n.is_empty() { "Bin".into() } else { n }
}

/// What a set's item the collection has no asset for becomes ([`apply_readback`]'s
/// `new_asset`).
#[derive(Clone, Debug, PartialEq)]
pub enum NewAsset {
    /// A new asset of the collection for it.
    Made(Box<MediaAsset>),
    /// Not yet (its file isn't hashed yet, the library isn't open): the read-back waits for a
    /// later pass, the set left as it is meanwhile.
    NotYet,
    /// Never (not a video, picture or sound; no longer in the library): left out of the bin.
    Never,
}

/// Bin `bin` with a read-back taken in (see the module docs): items removed whose library
/// item the set lost, items added for the items it gained (each with an asset of the
/// collection: an existing one of that item, else a new one from `new_asset`), the library
/// items in the set's order where the bin didn't change meanwhile, its name. The bin and the
/// new assets; `None` while an item it gained can't be taken in yet ([`NewAsset::NotYet`]):
/// nothing of the read-back is taken then, it is tried again at the next pass.
pub fn apply_readback(
    bin: &MediaBin,
    r: &Readback,
    assets: &HashMap<MediaAssetId, MediaAsset>,
    canonical: impl Fn(&str) -> String,
    mut new_asset: impl FnMut(&str) -> NewAsset,
) -> Option<(MediaBin, Vec<MediaAsset>)> {
    let mut b = bin.clone();
    let mut made = Vec::new();
    // (A name bins can't have here is not taken: the bin keeps its own, given to its set at
    // the next pass.)
    if let Some(n) = r.name.as_deref().filter(|n| bin_name_ok(n)) {
        b.name = n.to_string();
    }
    let MediaBinKind::Manual { items } = &mut b.kind else {
        return Some((b, made));
    };
    let lib_of = |i: &MediaBinItem, extra: &[MediaAsset]| -> Option<String> {
        assets
            .get(&i.trigger.asset)
            .or_else(|| extra.iter().find(|a| a.id == i.trigger.asset))
            .and_then(library_id)
            .map(|id| canonical(&id))
    };
    items.retain(|i| lib_of(i, &made).is_none_or(|id| !r.removed.contains(&id)));
    for id in &r.added {
        if items
            .iter()
            .any(|i| lib_of(i, &made).as_deref() == Some(id.as_str()))
        {
            continue;
        }
        let asset = assets
            .values()
            .filter(|a| library_id(a).is_some_and(|l| canonical(&l) == *id))
            .min_by_key(|a| a.id.0)
            .cloned();
        let asset = match asset {
            Some(a) => a,
            None => match new_asset(id) {
                NewAsset::Made(a) => {
                    let a = *a;
                    made.push(a.clone());
                    a
                }
                NewAsset::NotYet => return None,
                NewAsset::Never => continue,
            },
        };
        let layer = if asset.kind == MediaKind::Audio {
            MediaLayer::Audio
        } else {
            MediaLayer::default()
        };
        let item = MediaBinItem {
            id: MediaBinItemId::new(),
            name: None,
            enabled: true,
            trigger: MediaTrigger::new(asset.id, layer),
        };
        // After the item before it in the set's order, else first.
        let upto = r
            .order
            .iter()
            .position(|x| x == id)
            .unwrap_or(r.order.len());
        let before = r.order[..upto].iter().rev().find_map(|x| {
            items
                .iter()
                .position(|i| lib_of(i, &made).as_deref() == Some(x.as_str()))
        });
        let at = before.map(|p| p + 1).unwrap_or(0);
        items.insert(at, item);
    }
    if r.take_order {
        // The library items in the set's order, in the places library items had.
        let slots: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, i)| lib_of(i, &made).is_some())
            .map(|(n, _)| n)
            .collect();
        let mut lib_items: Vec<MediaBinItem> = slots.iter().map(|n| items[*n].clone()).collect();
        lib_items.sort_by_key(|i| {
            let id = lib_of(i, &made).unwrap_or_default();
            r.order.iter().position(|x| *x == id).unwrap_or(usize::MAX)
        });
        for (slot, item) in slots.into_iter().zip(lib_items) {
            items[slot] = item;
        }
    }
    Some((b, made))
}

/// A new asset of the collection for library item `item` (a read-back's item the collection
/// had none for): its kind and name from the item (the caller seeds its settings from the
/// item's data). Not yet while its file isn't hashed; never for a kind a bin doesn't play.
pub fn asset_for_item(item: &idn_library::Item) -> NewAsset {
    let kind = match item.kind.as_str() {
        "video" => MediaKind::Video,
        "picture" => MediaKind::Image,
        "sound" => MediaKind::Audio,
        _ => return NewAsset::Never,
    };
    let Some(sha256) = item.sha256.clone() else {
        return NewAsset::NotYet;
    };
    let mut a = MediaAsset {
        id: MediaAssetId::new(),
        kind,
        name: item.title.clone(),
        location: AssetLocation::Library {
            id: item.id.clone(),
            sha256,
        },
        status: if item.away {
            MediaStatus::Missing
        } else {
            MediaStatus::Online
        },
        ..MediaAsset::default()
    };
    a.schema_version = model::SCHEMA_VERSION;
    NewAsset::Made(Box::new(a))
}

/// At most this many writes to the library in one pass, holding the Codex writer: a pass with
/// more to do (the one-time conversion of many bins) is cut off and goes on at once in the
/// next, the Codex's other writes let in between.
pub const PASS_WRITES: usize = 100;

/// The bins' sets kept on the box that hosts the Codex (see the module docs): a pass at
/// start (the one-time conversion), after writes (`MediaLibrary::bins_due`) and when the
/// library tells a set's change, until `stop`.
pub async fn run(
    sh: Arc<Shared>,
    show: Arc<dyn Show>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    loop {
        let more = sh.library().is_open() && pass(&sh, &*show).await;
        if more {
            // Cut off at its budget: the next pass soon, the writer free meanwhile.
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => continue,
                _ = stop.wait_for(|s| *s) => return,
            }
        }
        tokio::select! {
            _ = sh.library().wait_bins_due() => {}
            _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
        // Gathered for half a second (an edit's writes come together).
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
    }
}

/// One pass over every collection, holding the Codex writer (no write changes the bins
/// meanwhile) for at most [`PASS_WRITES`] writes to the library; read-backs written after,
/// each kept in the record once its bin took it in. Whether the pass was cut off (more to do).
pub async fn pass(sh: &Arc<Shared>, show: &dyn Show) -> bool {
    let (readbacks, adopted, cut) = {
        let _w = sh.codex_writer().exclusive().await;
        let s = sh.clone();
        match tokio::task::spawn_blocking(move || pass_blocking(&s)).await {
            Ok(Ok(p)) => {
                if p.made + p.changed + p.deleted > 0 {
                    tracing::info!(
                        made = p.made,
                        changed = p.changed,
                        deleted = p.deleted,
                        cut = p.cut,
                        "Codex: the bins' sets in the media library brought up to date"
                    );
                }
                for problem in &p.problems {
                    tracing::warn!("Codex: a bin's set in the media library: {problem}");
                }
                (p.readbacks, p.adopted, p.cut)
            }
            Ok(Err(e)) => {
                tracing::warn!("Codex: the bins' sets in the media library: {e}");
                (Vec::new(), Vec::new(), false)
            }
            Err(e) => {
                tracing::error!("Codex: the bins' sets in the media library: {e}");
                (Vec::new(), Vec::new(), false)
            }
        }
    };
    if !adopted.is_empty() {
        take_adopted(sh, show, adopted).await;
    }
    if readbacks.is_empty() {
        return cut;
    }
    let by = ChangeBy {
        client: "media library".into(),
        client_id: None,
        machine: sh.auth().identity().id.to_string(),
    };
    let mut per: BTreeMap<CollectionId, Vec<Readback>> = BTreeMap::new();
    for r in readbacks {
        per.entry(r.collection).or_default().push(r);
    }
    for (collection, rs) in per {
        let lib = sh.library().clone();
        // The read-backs the bins took in (kept in the record once written).
        let mut taken: Vec<Readback> = Vec::new();
        let mut waiting = 0usize;
        let written = sh
            .codex_writer()
            .media(
                sh,
                show,
                collection,
                |c| {
                    let mut plan = super::writer::MediaPlan::default();
                    let mut assets = (*c.assets).clone();
                    for r in &rs {
                        let Some(bin) = c.media_bins.iter().find(|b| b.id == r.bin) else {
                            continue;
                        };
                        let Some((b, made)) = apply_readback(
                            bin,
                            r,
                            &assets,
                            |id| lib.canonical(id),
                            |id| {
                                let Some(srv) = lib.server() else {
                                    return NewAsset::NotYet;
                                };
                                let Some(item) = srv.item(id) else {
                                    return NewAsset::Never;
                                };
                                match asset_for_item(&item) {
                                    NewAsset::Made(mut a) => {
                                        super::item_data::seed(&mut a, lib.file_data(id).as_ref());
                                        NewAsset::Made(a)
                                    }
                                    other => other,
                                }
                            },
                        ) else {
                            // An item it gained can't be taken in yet: the next pass.
                            waiting += 1;
                            continue;
                        };
                        for a in made {
                            assets.insert(a.id, a.clone());
                            plan.assets.push(a);
                        }
                        if b != *bin {
                            plan.bins.push(b);
                        }
                        taken.push(r.clone());
                    }
                    Ok(plan)
                },
                None,
                by.clone(),
            )
            .await;
        if waiting > 0 {
            tracing::debug!(%collection, waiting, "Codex: a bin's set changed in the media library waits for its new items (not hashed yet)");
        }
        match written {
            Ok(_) if !taken.is_empty() => {
                let dir = record_dir(sh);
                let kept = tokio::task::spawn_blocking(move || {
                    let mut record = Record::load(&dir);
                    for r in &taken {
                        record.read_back(r);
                    }
                    record.save(&dir)
                })
                .await;
                match kept {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => tracing::warn!("Codex: {e}"),
                    Err(e) => tracing::error!("Codex: keeping the bins' sets: {e}"),
                }
            }
            Ok(_) => {}
            // Not kept: read back again at the next pass, the set never written over meanwhile.
            Err(e) => {
                tracing::warn!(%collection, "Codex: a bin's set changed in the media library isn't taken into the bin: {}", e.error.message)
            }
        }
    }
    cut
}

/// Bins made for sets of shared collections made at another campus ([`Adopted`]), each
/// recorded with its set (and its folders' sets) once written.
async fn take_adopted(sh: &Arc<Shared>, show: &dyn Show, adopted: Vec<Adopted>) {
    let by = ChangeBy {
        client: "media library".into(),
        client_id: None,
        machine: sh.auth().identity().id.to_string(),
    };
    let mut per: BTreeMap<CollectionId, Vec<Adopted>> = BTreeMap::new();
    for a in adopted {
        per.entry(a.collection).or_default().push(a);
    }
    for (collection, list) in per {
        let lib = sh.library().clone();
        let mut made_bins: Vec<(MediaBinId, Adopted)> = Vec::new();
        let written = sh
            .codex_writer()
            .media(
                sh,
                show,
                collection,
                |c| {
                    let mut plan = super::writer::MediaPlan::default();
                    let mut assets = (*c.assets).clone();
                    made_bins.clear();
                    for a in &list {
                        let Some((b, made)) = bin_for_adopted(
                            a,
                            &assets,
                            |id| lib.canonical(id),
                            |id| {
                                let Some(srv) = lib.server() else {
                                    return NewAsset::NotYet;
                                };
                                let Some(item) = srv.item(id) else {
                                    return NewAsset::Never;
                                };
                                match asset_for_item(&item) {
                                    NewAsset::Made(mut a) => {
                                        super::item_data::seed(&mut a, lib.file_data(id).as_ref());
                                        NewAsset::Made(a)
                                    }
                                    other => other,
                                }
                            },
                        ) else {
                            // An item not hashed yet: adopted at a later pass.
                            continue;
                        };
                        for x in made {
                            assets.insert(x.id, x.clone());
                            plan.assets.push(x);
                        }
                        made_bins.push((b.id, a.clone()));
                        plan.bins.push(b);
                    }
                    Ok(plan)
                },
                None,
                by.clone(),
            )
            .await;
        match written {
            Ok(_) => {
                let dir = record_dir(sh);
                let mut record = Record::load(&dir);
                for (bin, a) in made_bins {
                    for (key, set) in &a.folder_sets {
                        record.folders.insert(key.clone(), set.clone());
                    }
                    record.bins.insert(
                        bin,
                        BinSet {
                            set: a.set.clone(),
                            collection: Some(collection),
                            rev: a.rev,
                            items: a.items.clone(),
                            name: a.name.clone(),
                        },
                    );
                    tracing::info!(%collection, bin = %bin.0, name = %a.name, "Codex: a bin shared by another campus taken in");
                }
                if let Err(e) = record.save(&dir) {
                    tracing::warn!("Codex: {e}");
                }
                sh.library().bins_due();
            }
            Err(e) => {
                tracing::warn!(%collection, "Codex: bins shared by another campus aren't taken in: {}", e.error.message)
            }
        }
    }
}

fn record_dir(sh: &Shared) -> PathBuf {
    sh.codex().layout.codex()
}

/// [`reconcile`] over this box's collections (blocking).
fn pass_blocking(sh: &Arc<Shared>) -> Result<Pass, String> {
    let lib = sh.library().clone();
    let codex = sh.codex();
    let dir = record_dir(sh);
    let sharing = super::campuses::load(&dir);
    let mut wanted = Vec::new();
    for c in &codex.collections {
        let Some(content) = sh.collection_content(c.collection.id) else {
            continue;
        };
        wanted.push(WantedCollection {
            id: c.collection.id,
            name: c.collection.name.clone(),
            bins: wanted_bins(&content.media_bins, &content.assets, |id| lib.listed_as(id)),
            shared: super::campuses::shared(&sharing, c.collection.id),
        });
    }
    let mut record = Record::load(&dir);
    let save = |r: &Record| {
        if let Err(e) = r.save(&dir) {
            tracing::warn!("Codex: {e}");
        }
    };
    let keep = super::campuses::sets_synced(&lib);
    let pass = reconcile(&lib, &wanted, &mut record, &save, Some(PASS_WRITES), &keep);
    lib.note_sets_in_use(record.collections.len() + record.folders.len() + record.bins.len());
    pass
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn asset(lib_id: &str) -> MediaAsset {
        MediaAsset {
            id: MediaAssetId::new(),
            kind: MediaKind::Video,
            location: AssetLocation::Library {
                id: lib_id.into(),
                sha256: "ab".repeat(32),
            },
            ..MediaAsset::default()
        }
    }

    fn bin_of(assets: &[&MediaAsset]) -> MediaBin {
        MediaBin {
            name: "Loops".into(),
            kind: MediaBinKind::Manual {
                items: assets
                    .iter()
                    .map(|a| MediaBinItem {
                        id: MediaBinItemId::new(),
                        name: Some(format!("own name {}", a.id.0)),
                        enabled: true,
                        trigger: MediaTrigger::new(a.id, MediaLayer::Foreground),
                    })
                    .collect(),
            },
            ..MediaBin::default()
        }
    }

    fn lib_ids(
        b: &MediaBin,
        assets: &HashMap<MediaAssetId, MediaAsset>,
        extra: &[MediaAsset],
    ) -> Vec<String> {
        let MediaBinKind::Manual { items } = &b.kind else {
            panic!()
        };
        items
            .iter()
            .filter_map(|i| {
                assets
                    .get(&i.trigger.asset)
                    .or_else(|| extra.iter().find(|a| a.id == i.trigger.asset))
                    .and_then(library_id)
            })
            .collect()
    }

    #[test]
    fn wanted_bins_hold_library_items_once_in_order() {
        let (a, b, linked) = (asset("aaaa"), asset("bbbb"), MediaAsset::default());
        let assets: HashMap<_, _> = [&a, &b, &linked]
            .iter()
            .map(|x| (x.id, (*x).clone()))
            .collect();
        let mut bin = bin_of(&[&b, &a, &b, &linked]);
        bin.folder = vec!["Motion".into()];
        let watched = MediaBin {
            kind: MediaBinKind::Watched {
                folder: model::WatchedFolder {
                    root: model::MediaRootId::new(),
                    path: String::new(),
                    recursive: false,
                },
                import_behavior: Default::default(),
                last_scan: Vec::new(),
                scanned_at: None,
            },
            ..MediaBin::default()
        };
        let w = wanted_bins(&[bin.clone(), watched], &assets, |id| Some(id.to_string()));
        assert_eq!(w.len(), 1, "a watched bin has no set");
        assert_eq!(w[0].items, ids(&["bbbb", "aaaa"]));
        assert_eq!(w[0].folder, ["Motion"]);
        // An item the library doesn't list is left out (until it is back).
        let w = wanted_bins(&[bin], &assets, |id| (id != "aaaa").then(|| id.to_string()));
        assert_eq!(w[0].items, ids(&["bbbb"]));
    }

    #[test]
    fn a_read_back_keeps_the_bins_own_settings_and_both_sides_changes() {
        let (a, b, c) = (asset("aaaa"), asset("bbbb"), asset("cccc"));
        let assets: HashMap<_, _> = [&a, &b, &c].iter().map(|x| (x.id, (*x).clone())).collect();
        let bin = bin_of(&[&a, &b]);
        // The set lost a, gained c then d (an item the collection has no asset for), and was
        // renamed.
        let r = Readback {
            collection: CollectionId::new(),
            bin: bin.id,
            name: Some("Walk-in".into()),
            added: ids(&["cccc", "dddd"]),
            removed: ids(&["aaaa"]),
            order: ids(&["dddd", "bbbb", "cccc"]),
            take_order: true,
            seen: BinSet::default(),
        };
        let (out, made) = apply_readback(
            &bin,
            &r,
            &assets,
            |s| s.to_string(),
            |id| NewAsset::Made(Box::new(asset(id))),
        )
        .unwrap();
        assert_eq!(out.name, "Walk-in");
        assert_eq!(made.len(), 1, "one new asset, for dddd");
        assert_eq!(
            lib_ids(&out, &assets, &made),
            ids(&["dddd", "bbbb", "cccc"])
        );
        // b's bin item kept its own settings.
        let MediaBinKind::Manual { items } = &out.kind else {
            panic!()
        };
        let kept = items.iter().find(|i| i.trigger.asset == b.id).unwrap();
        assert_eq!(kept.trigger.layer, MediaLayer::Foreground);
        assert!(kept.name.as_deref().unwrap().starts_with("own name"));
        // The bin changed meanwhile too (not taking the set's order): its own order stays,
        // the set's additions go after their neighbours.
        let bin2 = bin_of(&[&b, &a]);
        let r2 = Readback {
            take_order: false,
            ..r
        };
        let (out2, made2) = apply_readback(
            &bin2,
            &r2,
            &assets,
            |s| s.to_string(),
            |id| NewAsset::Made(Box::new(asset(id))),
        )
        .unwrap();
        assert_eq!(
            lib_ids(&out2, &assets, &made2),
            ids(&["dddd", "bbbb", "cccc"])
        );
    }

    /// An item the set gained whose file isn't hashed yet: nothing of the read-back is taken
    /// (it waits for a later pass); once hashed, it is taken in. An item a bin can't play is
    /// left out, the rest taken.
    #[test]
    fn a_read_back_waits_for_an_item_not_hashed_yet() {
        let (a, b) = (asset("aaaa"), asset("bbbb"));
        let assets: HashMap<_, _> = [&a, &b].iter().map(|x| (x.id, (*x).clone())).collect();
        let bin = bin_of(&[&a]);
        let r = Readback {
            collection: CollectionId::new(),
            bin: bin.id,
            name: None,
            added: ids(&["bbbb", "eeee"]),
            removed: Vec::new(),
            order: ids(&["aaaa", "bbbb", "eeee"]),
            take_order: true,
            seen: BinSet::default(),
        };
        assert!(
            apply_readback(&bin, &r, &assets, |s| s.to_string(), |_| NewAsset::NotYet).is_none(),
            "not taken while eeee isn't hashed"
        );
        let (out, made) = apply_readback(
            &bin,
            &r,
            &assets,
            |s| s.to_string(),
            |id| NewAsset::Made(Box::new(asset(id))),
        )
        .unwrap();
        assert_eq!(made.len(), 1);
        assert_eq!(
            lib_ids(&out, &assets, &made),
            ids(&["aaaa", "bbbb", "eeee"])
        );
        let (out, made) =
            apply_readback(&bin, &r, &assets, |s| s.to_string(), |_| NewAsset::Never).unwrap();
        assert!(made.is_empty());
        assert_eq!(lib_ids(&out, &assets, &made), ids(&["aaaa", "bbbb"]));
    }

    #[test]
    fn bin_edits_past_the_librarys_limits_are_refused_plainly() {
        let mut b = MediaBin::default();
        assert!(check_bin(&b, true, Some(0)).is_ok());
        b.folder = vec!["f".into(); MAX_BIN_FOLDER_DEPTH + 1];
        assert!(check_bin(&b, false, None).unwrap_err().contains("deep"));
        b.folder.clear();
        assert!(
            check_bin(&b, true, Some(MAX_SETS))
                .unwrap_err()
                .contains("at most")
        );
        assert!(
            check_bin(&b, false, Some(MAX_SETS)).is_ok(),
            "an existing bin has its set"
        );
    }

    /// A set's name another campus gave becomes a bin's or folder's only when the content
    /// rules take it as it is; a renamed set with a name they don't take leaves the bin's name.
    #[test]
    fn names_from_another_campus_follow_the_content_rules() {
        assert!(bin_name_ok("Walk-in") && bin_name_ok(&"x".repeat(MAX_BIN_NAME)));
        for bad in [
            String::new(),
            " Walk-in".to_string(),
            "Walk-in ".to_string(),
            "Walk\tin".to_string(),
            "Walk\nin".to_string(),
            "x".repeat(MAX_BIN_NAME + 1),
        ] {
            assert!(!bin_name_ok(&bad), "{bad:?}");
        }
        let a = asset("aaaa");
        let assets: HashMap<_, _> = [(a.id, a.clone())].into_iter().collect();
        let bin = bin_of(&[&a]);
        let r = Readback {
            collection: CollectionId::new(),
            bin: bin.id,
            name: Some("Walk\tin".into()),
            added: Vec::new(),
            removed: Vec::new(),
            order: ids(&["aaaa"]),
            take_order: true,
            seen: BinSet::default(),
        };
        let (out, _) =
            apply_readback(&bin, &r, &assets, |s| s.to_string(), |_| NewAsset::Never).unwrap();
        assert_eq!(out.name, "Loops", "a name bins can't have isn't taken");
    }

    /// A test library with `n` synthetic pictures: its folder, the library and the items.
    fn library(n: usize) -> (PathBuf, Arc<MediaLibrary>, Vec<String>) {
        let dir = std::env::temp_dir().join(format!("vesper-bin-sets-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..n {
            std::fs::write(
                dir.join(format!("pic{i}.png")),
                format!("synthetic picture {i} ").repeat(40),
            )
            .unwrap();
        }
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        let srv = lib.server().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let items = loop {
            let found: Vec<String> = (0..n)
                .filter_map(|i| srv.id_of(&format!("pic{i}.png")))
                .collect();
            if found.len() == n {
                break found;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        (dir, lib, items)
    }

    fn wanted(c: CollectionId, bins: Vec<WantedBin>) -> Vec<WantedCollection> {
        vec![WantedCollection {
            shared: false,
            id: c,
            name: "Sunday".into(),
            bins,
        }]
    }

    fn bin(id: MediaBinId, name: &str, folder: &[&str], items: &[String]) -> WantedBin {
        WantedBin {
            id,
            name: name.into(),
            folder: folder.iter().map(|s| s.to_string()).collect(),
            audio: false,
            items: items.to_vec(),
        }
    }

    fn ours(lib: &MediaLibrary) -> Vec<idn_library::Set> {
        library_sets(lib)
            .unwrap()
            .into_values()
            .filter(|s| s.holder.as_deref() == Some(HOLDER))
            .collect()
    }

    /// The conversion gives every bin its set, and a run cut off part way (or one whose last
    /// set was made but not recorded: a crash) goes on where it stopped, never making a set
    /// twice; run again, nothing changes.
    #[test]
    fn the_conversion_is_idempotent_and_survives_an_interrupted_run() {
        let (dir, lib, items) = library(3);
        let c = CollectionId::new();
        let (b1, b2, b3) = (MediaBinId::new(), MediaBinId::new(), MediaBinId::new());
        let w = wanted(
            c,
            vec![
                bin(b1, "Backgrounds", &[], &items[..2]),
                bin(b2, "Walk-in", &["Motion"], &items[1..]),
                bin(b3, "Loops", &["Motion"], &[]),
            ],
        );
        let mut record = Record::default();
        // Cut off after two writes (the collection's set and the first bin's).
        let p = reconcile(&lib, &w, &mut record, &|_| {}, Some(2), &BTreeSet::new()).unwrap();
        assert!(p.cut && !record.converted);
        assert_eq!(ours(&lib).len(), 2);
        // A set made but not recorded (a crash between the two): found again by its name.
        let motion = lib
            .local_request(json!({"op": "set_make", "name": "Motion", "holder": HOLDER,
                                  "parent": record.collections[&c]}))
            .unwrap();
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert!(!p.cut && p.problems.is_empty(), "{p:?}");
        assert!(record.converted);
        assert_eq!(
            record.folders[&folder_key(c, false, &["Motion".into()])],
            motion["id"]
        );
        let sets = ours(&lib);
        // Sunday, Backgrounds, Motion, Walk-in, Loops: each once.
        assert_eq!(sets.len(), 5, "{sets:?}");
        let by_id: BTreeMap<_, _> = sets.iter().map(|s| (s.id.clone(), s)).collect();
        let walk = by_id[&record.bins[&b2].set];
        assert_eq!(walk.items, items[1..].to_vec());
        assert_eq!(walk.parent.as_deref(), motion["id"].as_str());
        assert_eq!(by_id[&record.bins[&b1].set].items, items[..2].to_vec());
        // Again: nothing to do.
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!((p.made, p.changed, p.deleted), (0, 0, 0), "{p:?}");
        // Saved and loaded: the same.
        record.save(&dir).unwrap();
        assert_eq!(Record::load(&dir), record);
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Bin edits (add, remove, reorder, rename, move to a folder, delete) reach the sets; a
    /// change of a bin's set by someone else is found and read back; a caller giving no
    /// holder (an operator) is refused by the library, as IDN documents for owned sets.
    #[test]
    fn bin_edits_round_trip_through_the_sets() {
        let (dir, lib, items) = library(3);
        let c = CollectionId::new();
        let b1 = MediaBinId::new();
        let mut record = Record::default();
        let mut w = wanted(c, vec![bin(b1, "Backgrounds", &[], &items[..1])]);
        reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let set_id = record.bins[&b1].set.clone();
        let set = |lib: &MediaLibrary| library_sets(lib).unwrap()[&set_id].clone();
        // Add, reorder, rename, move into a folder.
        w[0].bins[0].items = vec![items[2].clone(), items[0].clone(), items[1].clone()];
        w[0].bins[0].name = "Stills".into();
        w[0].bins[0].folder = vec!["Seasons".into()];
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert!(
            p.readbacks.is_empty(),
            "the Codex's own writes are no change elsewhere"
        );
        let s = set(&lib);
        assert_eq!(s.items, w[0].bins[0].items);
        assert_eq!(s.name, "Stills");
        assert_eq!(
            s.parent.as_deref(),
            Some(record.folders[&folder_key(c, false, &["Seasons".into()])].as_str())
        );
        // Remove.
        w[0].bins[0].items.remove(1);
        reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!(set(&lib).items, w[0].bins[0].items);
        // An operator naming no holder can't change it (IDN: an owned set).
        let refused = lib.local_request(
            json!({"op": "set_items", "id": set_id, "how": "add", "ids": [items[0]]}),
        );
        assert!(
            matches!(refused, Err(LibraryRefusal::Refused(ref e)) if e.contains("owned by")),
            "{refused:?}"
        );
        // An administrator may (adds one, reorders): read back (the Codex's own bin
        // unchanged: the set's order taken whole).
        let srv = lib.server().unwrap();
        srv.local(
            &json!({"op": "set_items", "id": set_id, "how": "set", "ids": [items[1], items[0], items[2]]}),
        )
        .unwrap();
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!(p.readbacks.len(), 1, "{p:?}");
        let r = &p.readbacks[0];
        assert_eq!(
            (r.added.clone(), r.removed.clone()),
            (vec![items[0].clone()], Vec::<String>::new())
        );
        assert_eq!(
            r.order,
            vec![items[1].clone(), items[0].clone(), items[2].clone()]
        );
        assert!(r.take_order);
        // Once the bin took it in (and the record says so), nothing more to do.
        w[0].bins[0].items = r.order.clone();
        let r = r.clone();
        record.read_back(&r);
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert!(p.readbacks.is_empty() && p.changed == 0, "{p:?}");
        // Deleted: its set and its emptied folder's go; the collection's stays.
        w[0].bins.clear();
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!(p.deleted, 2, "{p:?}");
        assert_eq!(ours(&lib).len(), 1);
        // The collection gone: its set too.
        let p = reconcile(&lib, &[], &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!(p.deleted, 1);
        assert!(ours(&lib).is_empty());
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// What an administrator added to a bin's set is never erased while the bin hasn't taken
    /// it in (an item not hashed yet, a write of the bin refused: the record not moved on):
    /// pass after pass it is read back and the set left as it is; once the bin took it in
    /// (`Record::read_back`), nothing more to do.
    #[test]
    fn a_read_back_not_taken_in_yet_never_erases_the_set() {
        let (dir, lib, items) = library(2);
        let c = CollectionId::new();
        let b1 = MediaBinId::new();
        let mut record = Record::default();
        let w = wanted(c, vec![bin(b1, "Backgrounds", &[], &items[..1])]);
        reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let set_id = record.bins[&b1].set.clone();
        let kept = record.bins[&b1].clone();
        let srv = lib.server().unwrap();
        srv.local(
            &json!({"op": "set_items", "id": set_id, "how": "set", "ids": [items[0], items[1]]}),
        )
        .unwrap();
        let theirs = vec![items[0].clone(), items[1].clone()];
        // The bin hasn't taken it in (waiting, or its write refused): the bin unchanged.
        for _ in 0..2 {
            let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
            assert_eq!(p.readbacks.len(), 1, "{p:?}");
            assert_eq!(p.readbacks[0].added, vec![items[1].clone()]);
            assert_eq!(p.readbacks[0].seen.items, theirs);
            assert_eq!(p.changed, 0, "the set isn't written: {p:?}");
            assert_eq!(library_sets(&lib).unwrap()[&set_id].items, theirs);
            assert_eq!(record.bins[&b1], kept, "the kept revision didn't move on");
        }
        // Taken in: kept; the bin as the set is now, nothing more to do.
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let r = p.readbacks[0].clone();
        record.read_back(&r);
        assert_eq!(record.bins[&b1], r.seen);
        let mut w = w;
        w[0].bins[0].items = r.order.clone();
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert!(p.readbacks.is_empty() && p.changed == 0, "{p:?}");
        assert_eq!(library_sets(&lib).unwrap()[&set_id].items, theirs);
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A pass holds the writer for at most its budget of writes: cut off, the next goes on,
    /// and the conversion ends as one uncut pass would.
    #[test]
    fn a_pass_stops_at_its_budget_and_the_next_goes_on() {
        let (dir, lib, items) = library(1);
        let c = CollectionId::new();
        let bins: Vec<WantedBin> = (0..5)
            .map(|n| bin(MediaBinId::new(), &format!("Bin {n}"), &[], &items))
            .collect();
        let w = wanted(c, bins);
        let mut record = Record::default();
        let mut passes = 0;
        loop {
            passes += 1;
            assert!(passes < 20, "never done");
            let p = reconcile(&lib, &w, &mut record, &|_| {}, Some(3), &BTreeSet::new()).unwrap();
            if !p.cut {
                break;
            }
        }
        assert!(passes > 1 && record.converted);
        // The collection's set and five bins' sets, each filled once.
        assert_eq!(ours(&lib).len(), 6);
        for b in &w[0].bins {
            assert_eq!(
                library_sets(&lib).unwrap()[&record.bins[&b.id].set].items,
                items
            );
        }
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A shared collection: sets under its top-level set that the Codex doesn't know (made at
    /// another campus) become bins (a set with sets under it a folder, "Audio" the audio bins'
    /// folder) once their items are here; the top-level set keeps its name; a recorded bin's
    /// set deleted elsewhere isn't made again; a synced set of a collection gone stays.
    #[test]
    fn a_shared_collection_takes_sets_made_elsewhere_as_bins() {
        let (dir, lib, items) = library(3);
        let c = CollectionId::new();
        let mut record = Record::default();
        let mut w = wanted(c, vec![]);
        w[0].shared = true;
        reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let top = record.collections[&c].clone();
        // Another campus: renames the top set, adds a folder with a bin, an audio bin, and a
        // bin holding an item not here.
        let mk = |name: &str, parent: &str| -> String {
            lib.local_request(
                json!({"op": "set_make", "name": name, "parent": parent, "holder": HOLDER}),
            )
            .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let rev = library_sets(&lib).unwrap()[&top].rev;
        lib.local_request(json!({"op": "set_change", "id": top, "holder": HOLDER, "rev": rev, "name": "Their name"}))
            .unwrap();
        let folder = mk("Motion", &top);
        let loops = mk("Loops", &folder);
        let audio = mk(AUDIO_SET, &top);
        let pads = mk("Pads", &audio);
        let fill = |set: &str, ids: &[String]| {
            let rev = library_sets(&lib).unwrap()[set].rev;
            lib.local_request(json!({"op": "set_items", "id": set, "how": "set", "ids": ids, "holder": HOLDER, "rev": rev}))
                .unwrap();
        };
        fill(&loops, &items[..2]);
        fill(&pads, &items[2..]);
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let mut got: Vec<(String, Vec<String>, bool, Vec<String>)> = p
            .adopted
            .iter()
            .map(|a| (a.name.clone(), a.folder.clone(), a.audio, a.items.clone()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                (
                    "Loops".into(),
                    vec!["Motion".to_string()],
                    false,
                    items[..2].to_vec()
                ),
                ("Pads".into(), vec![], true, items[2..].to_vec()),
            ],
            "{p:?}"
        );
        let loops_a = p.adopted.iter().find(|a| a.name == "Loops").unwrap();
        assert_eq!(
            loops_a.folder_sets,
            vec![(folder_key(c, false, &["Motion".into()]), folder.clone())]
        );
        assert_eq!(
            library_sets(&lib).unwrap()[&top].name,
            "Their name",
            "not renamed back"
        );
        // Made into bins and recorded (as the pass's writer does): known from then on.
        let (b1, b2) = (MediaBinId::new(), MediaBinId::new());
        for (b, a) in [
            (b1, loops_a),
            (b2, p.adopted.iter().find(|a| a.name == "Pads").unwrap()),
        ] {
            for (k, set) in &a.folder_sets {
                record.folders.insert(k.clone(), set.clone());
            }
            record.bins.insert(
                b,
                BinSet {
                    set: a.set.clone(),
                    collection: Some(c),
                    rev: a.rev,
                    items: a.items.clone(),
                    name: a.name.clone(),
                },
            );
        }
        let mut b_loops = bin(b1, "Loops", &["Motion"], &items[..2]);
        b_loops.audio = false;
        let mut b_pads = bin(b2, "Pads", &[], &items[2..]);
        b_pads.audio = true;
        w[0].bins = vec![b_loops, b_pads];
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert!(p.adopted.is_empty() && p.made == 0, "{p:?}");
        // Deleted elsewhere: not made again.
        lib.local_request(json!({"op": "set_delete", "id": loops, "holder": HOLDER}))
            .unwrap();
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        assert_eq!(p.made, 0, "{p:?}");
        assert!(
            p.problems
                .iter()
                .any(|x| x.contains("deleted at another campus")),
            "{p:?}"
        );
        // The collection gone while its set is synced: the set stays.
        let keep: BTreeSet<String> = [top.clone()].into_iter().collect();
        reconcile(&lib, &[], &mut record, &|_| {}, None, &keep).unwrap();
        assert!(library_sets(&lib).unwrap().contains_key(&top));
        assert!(!record.collections.contains_key(&c));
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A set made at another campus deeper than bins' folders go here (the content rules':
    /// [`MAX_CONTENT_FOLDER_DEPTH`]) doesn't become a bin (it couldn't be moved later): said,
    /// while one within the depth does.
    #[test]
    fn a_set_from_another_campus_deeper_than_bins_go_is_not_taken() {
        let (dir, lib, items) = library(2);
        let c = CollectionId::new();
        let mut record = Record::default();
        let mut w = wanted(c, vec![]);
        w[0].shared = true;
        reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let top = record.collections[&c].clone();
        let mk = |name: &str, parent: &str| -> String {
            lib.local_request(
                json!({"op": "set_make", "name": name, "parent": parent, "holder": HOLDER}),
            )
            .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let fill = |set: &str, ids: &[String]| {
            let rev = library_sets(&lib).unwrap()[set].rev;
            lib.local_request(json!({"op": "set_items", "id": set, "how": "set", "ids": ids, "holder": HOLDER, "rev": rev}))
                .unwrap();
        };
        // Folders one deeper than allowed, a bin in the deepest; a bin in the one allowed.
        let mut parent = top.clone();
        let mut at_most = String::new();
        for level in 1..=MAX_BIN_FOLDER_DEPTH + 1 {
            parent = mk(&format!("Level {level}"), &parent);
            if level == MAX_BIN_FOLDER_DEPTH {
                at_most = parent.clone();
            }
        }
        let deep = mk("Too deep", &parent);
        fill(&deep, &items[..1]);
        let fits = mk("Fits", &at_most);
        fill(&fits, &items[1..]);
        let p = reconcile(&lib, &w, &mut record, &|_| {}, None, &BTreeSet::new()).unwrap();
        let names: Vec<&str> = p.adopted.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec!["Fits"], "{p:?}");
        assert_eq!(p.adopted[0].folder.len(), MAX_BIN_FOLDER_DEPTH);
        assert!(
            p.problems
                .iter()
                .any(|x| x.contains("Too deep") && x.contains("deeper than bins go")),
            "{p:?}"
        );
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }
}

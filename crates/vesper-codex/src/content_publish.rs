//! Publishing a collection's content to its part sets (the richer-sets plan, stage 2: "Truth"
//! and "Conversion"; owner 2026-12-17).
//!
//! **The documents stay the Codex's working copy.** Every edit is written by the one writer
//! into `portable/` first, as before; within about a second the publish pass ([`run`], woken
//! with the bins' pass after every write, [`super::library::MediaLibrary::content_due`], and
//! every [`FULL_EVERY`] for a full check) brings the collection's part sets
//! ([`super::content_sets`]) up to date: a presentation, theme or playlist is an entry with its
//! content file, a library (shelf) a set folder in the Presentations part (its presentations
//! in it) and a `library` entry (`{v, id, defaultTemplate}`), a playlist folder a set folder in
//! the Playlists part (a top-level set of its own, `<collection> · Playlists`, renamed with
//! the collection's set when this Codex made it). No order is ever sent.
//!
//! **Playlists moved to their own set** (stage 6): a collection whose Playlists part is
//! still under its top-level set (stage 2's place) gets the top-level one at its next pass;
//! the old one is a duplicate ([`cs::find_or_make_parts`]): its playlists' entries are made
//! again in the new set naming the same content items, its folders made again, and (this
//! Codex's own) it is emptied and deleted ([`retire`]).
//!
//! **What is published** is told by each document's fingerprint (the collection's
//! [`CollectionContent::hashes`]) against the one recorded at its last publish
//! ([`DocRecord::hash`]): a document whose fingerprint differs is **unpublished**
//! ([`Record::unpublished`]: the read-back of stage 3 never lays a set's copy over it). Its
//! content file is built again; the same bytes as published ([`DocRecord::sha256`]) only move
//! the fingerprint on, other bytes change the entry against its recorded revision (the entry
//! and its file in one call; the item keeps its id). A change refused as made elsewhere is
//! never overwritten here: the document is marked [`DocRecord::needs_choice`] (stage 4's
//! choice) and left until then; one whose entry already holds these very bytes (a stop
//! before the record was saved) is taken as published.
//!
//! - A document deleted: its entry goes with its content file (into the library's trash),
//!   here only.
//! - A content file superseded by another item (an entry given a new file) goes into the
//!   library's trash (owner Q3); one put into the trash by hand is published again and logged
//!   (Q8; checked at the full passes, while its entry is there: an entry gone with its file,
//!   as a delete made at another campus for every campus takes them, is the read-back's).
//! - A collection in the collection trash keeps its sets and its record; purged, its content
//!   files go into the library's trash once its top-level set is gone (a set synced with other
//!   campuses stays, and so do its files: then the record is only forgotten).
//! - Two part sets for one part (two campuses made one each before they synced): the lowest id
//!   is the part's. One this Codex made and lost to another campus's is emptied by publishing
//!   its content into the winner (entries naming the same items), then deleted with its
//!   entries (not their items) at every campus (it is this Codex's own); a duplicate another
//!   campus made is never touched.
//! - A document found in a part's set by its id without a record (another campus's entry,
//!   or one made here just before a stop) is taken only when its content is the very same;
//!   other content waits for a person's choice ([`ChoiceWhy::BothCampuses`]), never
//!   overwritten.
//!
//! **The conversion** is a collection's first passes: `portable/` copied to
//! `collections/<id>/`[`PRE_SETS`] (kept), every document published, `converted` recorded once
//! a pass has published all of them. Progress is in `<data>/codex/`[`RECORD_FILE`] after every
//! step; a document whose entry was made just before a crash (not recorded) is found again in
//! its part by its id ([`super::content_file::EntryData::id`]) and taken (an entry and its
//! content file are one journal record in IDN, a big file's too), so nothing is published
//! twice.
//!
//! **The documents' media travel with them** (stage 6): the library media a published
//! document names (its content file's `assets`) are items of the collection's set of
//! documents' media (a child of its top-level set, marker part `media`,
//! [`cs::find_or_make_media_set`]), put there when it is published, under the item the set
//! already has for those bytes ([`as_in_set`]), and taken out when no published document
//! names them any more ([`media`]). That set is not pinned with the content parts: another
//! campus lists its items and fetches them by its own rules ("keep ready", on demand, "Fetch
//! now"); its read-back matches one to an item of its own with the same SHA-256 when it has
//! one ([`super::content_readback`]). They are never a bin's and count as the collection's
//! media.
//!
//! **Pins**: the part sets are pinned on the Codex box under holder [`PIN_HOLDER`] (IDN's pins:
//! an on-demand library keeps their items here). Content files are not media: the media
//! lists and duplicates list only video, picture and sound items, and bins never take them.

use crate::Shared;
use crate::content_file::{AssetRef, ContentFile, ContentFormat, MAX_NAME, canonical_bytes};
use crate::content_sets::{
    self as cs, ContentEntry, ContentSetError, ContentWrite, EntryKind, PART_KIND, Part, PartSets,
};
use crate::data::CollectionContent;
use crate::library::{HOLDER, MediaLibrary};
use model::{
    AssetLocation, CollectionId, DocumentKind, MediaAsset, MediaAssetId, PlaylistId,
    PlaylistNodeKind, PresentationId, ThemeId,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The record's file in `<data>/codex/`.
pub const RECORD_FILE: &str = "content-sets.json";
/// The copy of a collection's `portable/` made before its conversion (kept).
pub const PRE_SETS: &str = "pre-sets";
/// The copy of a collection's `portable/` made before it took another campus's top-level
/// set (the latest attach's).
pub const PRE_ATTACH: &str = "pre-attach";
/// The holder the part sets are pinned under.
pub const PIN_HOLDER: &str = "vesper-codex-content";
/// At most this many writes to the library in one pass (a bigger conversion goes on at once
/// in the next).
pub const PASS_WRITES: usize = 200;
/// A full pass (content files trashed by hand, duplicate parts) at least this often.
pub const FULL_EVERY: Duration = Duration::from_secs(60);
/// A `library` entry's data version.
pub const LIBRARY_DATA_VERSION: u64 = 1;
/// How many rows IDN's `sync_deleted` keeps per synced set (its last ones).
pub const SYNC_DELETED_KEPT: usize = 500;
/// How deep set folders nest (IDN's).
pub const MAX_FOLDER_DEPTH: usize = idn_library::index::MAX_SET_FOLDER_DEPTH;

/// Held around every change of the [`Record`] made apart from a publish pass: the runner
/// holds it for a pass and its read-back, a person's choice
/// ([`super::content_choices::choose`]) and a delete's scope
/// ([`super::content_deletes::scoped`]) for theirs.
pub static RECORD_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What the Codex records of its collections' part sets (`<data>/codex/content-sets.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    pub collections: BTreeMap<CollectionId, CollectionRecord>,
    /// The place (`seq`) in the library's set events read back up to
    /// ([`super::content_readback`]); `None`: never (every part is listed once).
    pub seq: Option<u64>,
    /// Entries to read back again (their file wasn't on this box yet, or their write didn't
    /// happen), with their set.
    pub retry: BTreeMap<String, String>,
}

/// One collection's part sets and what was published to them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CollectionRecord {
    /// Its top-level set (the bins' record's) when the parts were found.
    pub top: String,
    /// Its part sets.
    pub parts: PartSets,
    /// Part sets this Codex made (only these are ever emptied and deleted by it).
    pub made: Vec<String>,
    /// Part sets this Codex made that lost to another campus's (lower id): emptied and
    /// deleted once their content is in the winner.
    pub retiring: Vec<String>,
    /// `portable/` was copied to [`PRE_SETS`].
    pub pre_sets: bool,
    /// Every document was published once (the conversion is done).
    pub converted: bool,
    /// Each document's entry ([`doc_key`]).
    pub docs: BTreeMap<String, DocRecord>,
    /// Each shelf's and playlist folder's set folder ([`library_folder_key`],
    /// [`playlist_folder_key`]), those made elsewhere included (a playlist folder made
    /// without Vesper's data: its id a UUID v5 of the set and folder,
    /// [`super::content_readback::folder_playlist_id`]).
    pub folders: BTreeMap<String, FolderRecord>,
    /// Its parts are to be read back whole (new parts: the collection took another campus's
    /// top-level set).
    pub reread: bool,
    /// Documents and folders ([`doc_key`], [`library_folder_key`], [`playlist_folder_key`])
    /// whose delete goes to every campus the collection is synced with (a person's choice,
    /// [`super::content_deletes`]): taken by the pass that deletes their entry or folder.
    pub everywhere: BTreeSet<String>,
    /// The set of its documents' media ([`cs::find_or_make_media_set`]; [`media`]).
    pub media_set: String,
    /// The library items its published documents named at the last look ([`media`]).
    pub media_wanted: BTreeSet<String>,
    /// The items of the media set this Codex put there (only these are ever taken out).
    pub media_ours: BTreeSet<String>,
    /// Documents ([`doc_key`]) whose entry this campus took out of a synced set while the
    /// other campuses keep it (deleted "only here", or removed from its set by hand): the
    /// document published again (an Undo, a restore from the trash) takes that entry again
    /// with IDN's `rejoin` and goes on in it, never a second entry for one document.
    pub left: BTreeMap<String, LeftEntry>,
}

/// An entry this campus took out of a synced set ([`CollectionRecord::left`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LeftEntry {
    pub entry: String,
    pub set: String,
    /// Its content item (taken out here with it: taken again with it).
    pub item: Option<String>,
    /// The content file's SHA-256 when it left: the entry taken again with other content was
    /// changed elsewhere meanwhile (a person chooses).
    pub sha256: String,
    /// When it left (Unix ms): IDN lists what a campus took out from the sync pass after it,
    /// so for [`LEFT_WAIT`] a document published again waits for that list.
    pub at: u64,
}

/// How long a document published again waits for IDN to list its entry as taken out here
/// ([`LeftEntry::at`]); after that it gets a new entry.
pub const LEFT_WAIT: Duration = Duration::from_secs(30);

/// Now, in Unix ms.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

/// A document's entry as last published or read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DocRecord {
    /// The entry and its set.
    pub entry: String,
    pub set: String,
    /// Its content item (none for a `library`).
    pub item: Option<String>,
    /// The entry's revision then.
    pub entry_rev: u64,
    /// The document's fingerprint then (its collection's `hashes`).
    pub hash: u64,
    /// The content file's SHA-256 then (a `library`: its data's).
    pub sha256: String,
    /// The document's revision then (Vesper's).
    pub rev: String,
    /// The set folder it is in (`None`: the part's top).
    pub folder: Option<String>,
    /// The entry was changed elsewhere since (or is kept twice, or the document was at both
    /// campuses with other content): nothing is published over it, nor read back into it,
    /// until a person chooses (stage 4).
    pub needs_choice: bool,
    /// Why it needs a choice.
    pub why: Option<ChoiceWhy>,
    /// The other entry of the choice: the second of a pair kept twice.
    pub other: Option<String>,
    /// Its entry's content can't be read by this Vesper (a newer format or schema): kept
    /// unread (said once in the log), neither read back nor published over until a Vesper
    /// that reads it does.
    pub held: Option<String>,
    /// Its entry was deleted at another campus for every campus while the document was in
    /// use here: never published again; it goes into the trash once it isn't in use (unless
    /// it is edited here first: then it is published again).
    pub gone_elsewhere: bool,
    /// Its entry went from its set while this server wasn't reading the set's events, and
    /// IDN's list of what sync deleted here was full ([`SYNC_DELETED_KEPT`] rows): whether
    /// it was deleted at another campus for every campus or taken out here by hand can't be
    /// told. It waits for a person ([`ChoiceWhy::ChangedElsewhere`]; nothing published or
    /// trashed meanwhile): "mine" publishes it again, "theirs" puts it into the trash.
    pub gone_unknown: bool,
    /// The library items its content file names (its `assets`) as this collection has it,
    /// for its part's set ([`media`]). `None`: not known yet (read back, or published before
    /// they were kept): worked out from the document at the next pass.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<Vec<String>>,
}

/// Why a document needs a person's choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceWhy {
    /// Its entry was changed elsewhere while it had an edit here not yet published.
    ChangedElsewhere,
    /// IDN kept its entry twice (changed at two campuses at once).
    Conflict,
    /// It was at both campuses, with other content, when their sets met (an attach).
    BothCampuses,
}

/// A set folder the Codex made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderRecord {
    pub id: String,
    pub set: String,
    pub name: String,
    /// The folder it is in (`None`: the part's top).
    pub parent: Option<String>,
}

impl Record {
    /// The record in `codex` (`<data>/codex/`); none or unreadable: a new one (entries are
    /// found again by their documents' ids).
    pub fn load(codex: &Path) -> Record {
        std::fs::read(codex.join(RECORD_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes it (atomically; not when the file holds it already).
    pub fn save(&self, codex: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let path = codex.join(RECORD_FILE);
        // (Nothing changed: nothing written.)
        if std::fs::read(&path).is_ok_and(|now| now == bytes) {
            return Ok(());
        }
        vesper_core::fs::write_atomic(&path, &bytes)
            .map_err(|e| format!("keeping the content's sets: {e}"))
    }

    /// Whether document `id` of `kind` in `collection`, whose fingerprint is `hash` now, has
    /// an edit not yet published (or was never published): a set's copy must not be laid over
    /// it (stage 3's read-back).
    pub fn unpublished(
        &self,
        collection: CollectionId,
        kind: EntryKind,
        id: uuid::Uuid,
        hash: u64,
    ) -> bool {
        self.collections
            .get(&collection)
            .and_then(|c| c.docs.get(&doc_key(kind, id)))
            .is_none_or(|d| d.hash != hash)
    }

    /// The documents waiting for a person's choice: (collection, [`doc_key`]).
    pub fn needs_choice(&self) -> Vec<(CollectionId, String)> {
        self.collections
            .iter()
            .flat_map(|(c, r)| {
                r.docs
                    .iter()
                    .filter(|(_, d)| d.needs_choice)
                    .map(move |(k, _)| (*c, k.clone()))
            })
            .collect()
    }

    /// Every document waiting for a choice or held: (collection, [`doc_key`]).
    pub fn waiting(&self) -> BTreeSet<(CollectionId, String)> {
        self.collections
            .iter()
            .flat_map(|(c, r)| {
                r.docs
                    .iter()
                    .filter(|(_, d)| d.needs_choice || d.held.is_some())
                    .map(move |(k, _)| (*c, k.clone()))
            })
            .collect()
    }

    /// Every part set recorded (to pin).
    pub fn part_sets(&self) -> Vec<String> {
        self.collections
            .values()
            .flat_map(|c| Part::ALL.map(|p| c.parts.of(p).to_string()))
            .filter(|s| !s.is_empty())
            .collect()
    }
}

/// A document's key in the record: `presentation/<id>`.
pub fn doc_key(kind: EntryKind, id: uuid::Uuid) -> String {
    format!("{}/{id}", kind.as_str())
}

/// A shelf's set folder's key: `library/<id>`.
pub fn library_folder_key(id: uuid::Uuid) -> String {
    format!("library/{id}")
}

/// A playlist folder's set folder's key: `playlist/<id>`.
pub fn playlist_folder_key(id: uuid::Uuid) -> String {
    format!("playlist/{id}")
}

/// A name as an entry or a set folder takes it: no control characters, no spaces around it,
/// 1 to [`MAX_NAME`] characters (`fallback` for a name that leaves nothing).
pub fn entry_name(name: &str, fallback: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_NAME)
        .collect();
    let n = n.trim().to_string();
    if n.is_empty() { fallback.into() } else { n }
}

/// A document to publish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantedDoc {
    pub kind: EntryKind,
    pub id: uuid::Uuid,
    /// Its fingerprint now.
    pub hash: u64,
    /// The set folder it goes in (a folder key; `None`: the part's top).
    pub folder: Option<String>,
}

/// A set folder to keep.
#[derive(Clone, Debug, PartialEq)]
pub struct WantedFolder {
    pub key: String,
    pub part: Part,
    pub name: String,
    /// The folder it is in (a key; `None`: the part's top).
    pub parent: Option<String>,
    /// Its data: `{"library"|"playlist": id, "v": 1}`.
    pub data: Value,
}

/// A collection's content as its part sets should hold it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub docs: Vec<WantedDoc>,
    /// Parents before their children.
    pub folders: Vec<WantedFolder>,
}

fn hash_of(c: &CollectionContent, kind: DocumentKind, id: uuid::Uuid, doc: impl Serialize) -> u64 {
    c.hashes
        .get(&(kind, id))
        .copied()
        .unwrap_or_else(|| crate::data::doc_hash(&doc))
}

/// What collection `c`'s part sets should hold: its presentations (each in its shelf's
/// folder), shelves (a folder and a `library` entry), themes, playlists (each in its folder)
/// and playlist folders (nested as they are, at most [`MAX_FOLDER_DEPTH`] deep: what is
/// deeper goes in the deepest folder allowed).
pub fn wanted(c: &CollectionContent) -> Wanted {
    let mut w = Wanted::default();
    for l in c.libraries.values() {
        w.folders.push(WantedFolder {
            key: library_folder_key(l.id.0),
            part: Part::Presentations,
            name: entry_name(&l.name, "Library"),
            parent: None,
            data: json!({"library": l.id.0.to_string(), "v": 1}),
        });
        w.docs.push(WantedDoc {
            kind: EntryKind::Library,
            id: l.id.0,
            hash: hash_of(c, DocumentKind::Library, l.id.0, l),
            folder: None,
        });
    }
    for p in c.presentations.iter() {
        w.docs.push(WantedDoc {
            kind: EntryKind::Presentation,
            id: p.id.0,
            hash: hash_of(c, DocumentKind::Presentation, p.id.0, p.as_ref()),
            folder: p
                .library
                .filter(|l| c.libraries.contains_key(l))
                .map(|l| library_folder_key(l.0)),
        });
    }
    for t in c.themes.values() {
        w.docs.push(WantedDoc {
            kind: EntryKind::Theme,
            id: t.id.0,
            hash: hash_of(c, DocumentKind::Theme, t.id.0, t),
            folder: None,
        });
    }
    // Playlist folders: each with the chain of folders above it, outermost first.
    let is_folder = |id: &PlaylistId| {
        c.playlists
            .get(id)
            .is_some_and(|n| matches!(n.kind, PlaylistNodeKind::Folder))
    };
    let chain = |mut at: Option<PlaylistId>| -> Vec<PlaylistId> {
        let mut out = Vec::new();
        while let Some(id) = at.filter(is_folder) {
            if out.contains(&id) || out.len() > c.playlists.len() {
                break;
            }
            out.push(id);
            at = c.playlists.get(&id).and_then(|n| n.parent);
        }
        out.reverse();
        out
    };
    // The folder a thing whose folders are `ch` (outermost first) goes in.
    let home = |ch: &[PlaylistId]| -> Option<String> {
        ch.get(ch.len().min(MAX_FOLDER_DEPTH).checked_sub(1)?)
            .map(|id| playlist_folder_key(id.0))
    };
    let mut folders: Vec<(usize, WantedFolder)> = Vec::new();
    for n in c.playlists.values() {
        match &n.kind {
            PlaylistNodeKind::Folder => {
                let above = chain(n.parent);
                if above.len() >= MAX_FOLDER_DEPTH {
                    continue;
                }
                folders.push((
                    above.len(),
                    WantedFolder {
                        key: playlist_folder_key(n.id.0),
                        part: Part::Playlists,
                        name: entry_name(&n.name, "Folder"),
                        parent: home(&above),
                        data: json!({"playlist": n.id.0.to_string(), "v": 1}),
                    },
                ));
            }
            PlaylistNodeKind::Playlist { .. } => w.docs.push(WantedDoc {
                kind: EntryKind::Playlist,
                id: n.id.0,
                hash: hash_of(c, DocumentKind::PlaylistNode, n.id.0, n),
                folder: home(&chain(n.parent)),
            }),
            PlaylistNodeKind::Unknown => {}
        }
    }
    folders.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.key.cmp(&b.1.key)));
    w.folders.extend(folders.into_iter().map(|(_, f)| f));
    w.docs.sort_by_key(|a| (a.kind, a.id));
    w
}

/// The media assets document `doc` names (any `asset` or `artwork` with an asset id), those
/// that are library items, as its content file lists them.
pub fn asset_refs(
    doc: &Value,
    assets: &HashMap<MediaAssetId, MediaAsset>,
) -> BTreeMap<String, AssetRef> {
    fn walk(v: &Value, out: &mut BTreeSet<uuid::Uuid>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    match (k.as_str(), x.as_str().and_then(|s| s.parse().ok())) {
                        ("asset" | "artwork", Some(id)) => {
                            out.insert(id);
                        }
                        _ => walk(x, out),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut ids = BTreeSet::new();
    walk(doc, &mut ids);
    ids.into_iter()
        .filter_map(|id| {
            let a = assets.get(&MediaAssetId(id))?;
            let AssetLocation::Library { id: item, sha256 } = &a.location else {
                return None;
            };
            Some((
                id.to_string(),
                AssetRef {
                    item: item.clone(),
                    sha256: sha256.clone(),
                    kind: serde_json::to_value(a.kind)
                        .ok()
                        .and_then(|k| k.as_str().map(str::to_string))
                        .unwrap_or_default(),
                    name: a.name.clone(),
                },
            ))
        })
        .collect()
}

/// Document `id` of `kind` in `c` as its content file, with its revision (Vesper's) and name;
/// `None` when it isn't there (or is a `library`, which has no file).
pub fn file_of(
    c: &CollectionContent,
    kind: EntryKind,
    id: uuid::Uuid,
) -> Option<(ContentFile, String, String)> {
    fn of<T: Serialize>(
        format: ContentFormat,
        doc: &T,
        name: &str,
        assets: &HashMap<MediaAssetId, MediaAsset>,
    ) -> Option<(ContentFile, String, String)> {
        let document = serde_json::to_value(doc).ok()?;
        let refs = asset_refs(&document, assets);
        Some((
            ContentFile {
                format,
                document,
                assets: refs,
            },
            vesper_core::change::revision(doc),
            name.to_string(),
        ))
    }
    match kind {
        EntryKind::Presentation => c
            .presentation(PresentationId(id))
            .and_then(|p| of(ContentFormat::Presentation, p, &p.name, &c.assets)),
        EntryKind::Theme => c
            .themes
            .get(&ThemeId(id))
            .and_then(|t| of(ContentFormat::Theme, t, &t.name, &c.assets)),
        EntryKind::Playlist => c
            .playlists
            .get(&PlaylistId(id))
            .and_then(|n| of(ContentFormat::Playlist, n, &n.name, &c.assets)),
        EntryKind::Library => None,
    }
}

/// The library items document `id` of `kind` in `c` names (its content file's `assets`),
/// each once.
pub fn doc_media(c: &CollectionContent, kind: EntryKind, id: uuid::Uuid) -> Vec<String> {
    let mut items: Vec<String> = file_of(c, kind, id)
        .map(|(f, _, _)| f.assets.into_values().map(|a| a.item).collect())
        .unwrap_or_default();
    items.sort();
    items.dedup();
    items
}

/// A shelf's `library` entry: its name and data (`{v, id, defaultTemplate}`).
pub fn library_entry(c: &CollectionContent, id: uuid::Uuid) -> Option<(String, Value)> {
    let l = c.libraries.get(&model::LibraryId(id))?;
    let mut data = json!({"v": LIBRARY_DATA_VERSION, "id": id.to_string()});
    if let Some(t) = &l.default_template {
        data["defaultTemplate"] = serde_json::to_value(t).unwrap_or(Value::Null);
    }
    Some((entry_name(&l.name, "Library"), data))
}

/// A collection to publish.
#[derive(Clone)]
pub struct PublishInput {
    pub id: CollectionId,
    /// Its top-level set (the bins' record's).
    pub top: String,
    /// Its folder in the media library ([`super::library::folder_for`]).
    pub library_folder: String,
    pub content: Arc<CollectionContent>,
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishPass {
    /// Entries made, changed (or moved), deleted; set folders too.
    pub made: usize,
    pub changed: usize,
    pub deleted: usize,
    /// Documents whose content file had been put into the trash by hand: published again.
    pub republished: Vec<String>,
    /// Documents waiting for a person's choice: (collection, key).
    pub needs_choice: Vec<(CollectionId, String)>,
    /// Content files of superseded items or purged collections put into the library's trash.
    pub trashed: usize,
    /// What didn't happen, and why.
    pub problems: Vec<String>,
    /// Cut off at its budget: more to do at once.
    pub cut: bool,
    /// A collection's top-level set isn't there yet (the bins' pass makes it), or a document
    /// published again waits for IDN to list its entry as taken out here
    /// ([`CollectionRecord::left`]): another pass soon.
    pub waiting: bool,
}

/// What a pass works with.
pub struct Context<'a> {
    pub lib: &'a MediaLibrary,
    /// Every collection there now (not in the trash), published or not yet.
    pub live: &'a BTreeSet<CollectionId>,
    /// Collections in the collection trash.
    pub trashed: &'a BTreeSet<CollectionId>,
    /// Top-level sets synced with other campuses.
    pub synced: &'a BTreeSet<String>,
    /// Sets the bins' record knows (never a part set).
    pub exclude: &'a BTreeSet<String>,
    /// A full pass: content items checked for the trash, duplicate parts looked for.
    pub full: bool,
}

struct Budget(usize);

impl Budget {
    fn spend(&mut self) -> bool {
        if self.0 == 0 {
            return false;
        }
        self.0 -= 1;
        true
    }
}

/// One pass over `inputs` (see the module docs), the record kept up to date and saved after
/// every step (`save`). `budget`: at most this many writes (`None`: [`PASS_WRITES`]).
/// Blocking.
pub fn publish(
    cx: &Context,
    inputs: &[PublishInput],
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: Option<usize>,
) -> Result<PublishPass, String> {
    let mut pass = PublishPass::default();
    let mut budget = Budget(budget.unwrap_or(PASS_WRITES));
    let brief = cs::sets_brief(cx.lib).map_err(|e| e.to_string())?;
    for input in inputs {
        if pass.cut {
            break;
        }
        if !brief.contains_key(&input.top) {
            // The bins' pass makes it (or it is waited for from another campus).
            pass.waiting = true;
            continue;
        }
        let before = pass.problems.len();
        let done = collection(cx, &brief, input, record, save, &mut budget, &mut pass);
        if let Err(e) = done {
            pass.problems.push(format!("collection {}: {e}", input.id));
        }
        let rec = record.collections.entry(input.id).or_default();
        if !pass.cut && pass.problems.len() == before && !rec.converted {
            rec.converted = true;
            tracing::info!(collection = %input.id, "Codex: the collection's content is on its sets (converted)");
            save(record);
        }
    }
    if !pass.cut {
        forget_gone(cx, &brief, record, save, &mut pass);
    }
    Ok(pass)
}

/// Collections recorded that are neither there nor in the trash (purged): once the bins'
/// pass has deleted the top-level set, their playlists' own set goes, their content files go
/// into the library's trash and the record forgets them; a set synced with other campuses
/// stays, with its files.
fn forget_gone(
    cx: &Context,
    brief: &BTreeMap<String, cs::BriefSet>,
    record: &mut Record,
    save: &dyn Fn(&Record),
    pass: &mut PublishPass,
) {
    let gone: Vec<CollectionId> = record
        .collections
        .keys()
        .filter(|c| !cx.live.contains(c) && !cx.trashed.contains(c))
        .copied()
        .collect();
    for c in gone {
        let rec = &record.collections[&c];
        if brief.contains_key(&rec.top) {
            if cx.synced.contains(&rec.top) {
                record.collections.remove(&c);
                save(record);
            }
            // Else the bins' pass deletes it first.
            continue;
        }
        // The playlists' own set (this Codex's, not synced with another campus) goes too.
        let lists = rec.parts.playlists.clone();
        if brief.contains_key(&lists)
            && rec.made.contains(&lists)
            && !cx.synced.contains(&lists)
            && let Err(e) = cs::delete_set(cx.lib, &lists, true, false)
        {
            pass.problems
                .push(format!("a purged collection's playlists' set: {e}"));
            continue;
        }
        for d in rec.docs.values() {
            if let Some(item) = &d.item
                && cx.lib.delete_item(item, HOLDER).is_ok()
            {
                pass.trashed += 1;
            }
        }
        record.collections.remove(&c);
        save(record);
    }
}

fn collection(
    cx: &Context,
    brief: &BTreeMap<String, cs::BriefSet>,
    input: &PublishInput,
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: &mut Budget,
    pass: &mut PublishPass,
) -> Result<(), ContentSetError> {
    let c = &input.content;
    {
        let rec = record.collections.entry(input.id).or_default();
        if rec.top != input.top {
            // A new top-level set (first pass, or the collection took another campus's set):
            // the parts are found or made under it and everything is published there.
            let pre_sets = rec.pre_sets;
            let mut made = std::mem::take(&mut rec.made);
            // The playlists' own set of the old top-level set (deleted with its parts by the
            // bins' attach): this Codex's, not synced, it goes too; the playlists are
            // published again with the rest.
            let lists = std::mem::take(&mut rec.parts.playlists);
            if !lists.is_empty()
                && made.contains(&lists)
                && brief.contains_key(&lists)
                && !cx.synced.contains(&lists)
            {
                match cs::delete_set(cx.lib, &lists, true, false) {
                    Ok(_) => made.retain(|m| *m != lists),
                    Err(e) => pass
                        .problems
                        .push(format!("the old playlists' set {lists}: {e}")),
                }
            }
            *rec = CollectionRecord {
                top: input.top.clone(),
                pre_sets,
                made,
                reread: true,
                ..CollectionRecord::default()
            };
            save(record);
        }
    }
    // The copy kept from before the conversion.
    if !record.collections[&input.id].pre_sets {
        copy_pre_sets(&c.root).map_err(|e| {
            ContentSetError::Refused(format!("copying the documents to {PRE_SETS}: {e}"))
        })?;
        record.collections.get_mut(&input.id).unwrap().pre_sets = true;
        save(record);
    }
    parts(cx, brief, input, record, save, pass)?;
    let w = wanted(c);
    // A delete "everywhere" whose document or folder is here again (an Undo before the pass
    // took it, or a delete that failed): the choice goes with it.
    {
        let rec = record.collections.get_mut(&input.id).unwrap();
        let before = rec.everywhere.len();
        rec.everywhere.retain(|k| {
            !w.docs.iter().any(|d| doc_key(d.kind, d.id) == *k)
                && !w.folders.iter().any(|f| f.key == *k)
        });
        if rec.everywhere.len() != before {
            save(record);
        }
    }
    folders(cx.lib, input.id, &w, record, save, budget, pass);
    if pass.cut {
        return Ok(());
    }
    docs(cx, input, &w, record, save, budget, pass);
    if pass.cut {
        return Ok(());
    }
    media(cx, brief, input, record, save, budget, pass);
    if pass.cut {
        return Ok(());
    }
    // Shelves and playlist folders no longer there.
    let wanted_folders: BTreeSet<&str> = w.folders.iter().map(|f| f.key.as_str()).collect();
    let rec = record.collections.get_mut(&input.id).unwrap();
    let gone: Vec<(String, FolderRecord)> = rec
        .folders
        .iter()
        .filter(|(k, _)| !wanted_folders.contains(k.as_str()))
        .map(|(k, f)| (k.clone(), f.clone()))
        .collect();
    for (k, f) in gone {
        if !budget.spend() {
            pass.cut = true;
            return Ok(());
        }
        let everywhere = record.collections[&input.id].everywhere.contains(&k);
        if let Err(e) = delete_set_folder(cx.lib, &f, everywhere) {
            // Still there: kept, tried again at the next pass.
            pass.problems.push(format!("{k}: {e}"));
            continue;
        }
        pass.deleted += 1;
        let rec = record.collections.get_mut(&input.id).unwrap();
        rec.everywhere.remove(&k);
        rec.folders.remove(&k);
        save(record);
    }
    retire(cx.lib, input.id, record, save, pass);
    Ok(())
}

/// Deletes a shelf's or playlist folder's set folder `f` (`everywhere`: for every campus;
/// refused so, here at least). An error only while the folder is still there (or can't be
/// looked at): one gone already is done. Blocking.
fn delete_set_folder(lib: &MediaLibrary, f: &FolderRecord, everywhere: bool) -> Result<(), String> {
    let done = cs::delete_folder(lib, &f.set, &f.id, everywhere).or_else(|e| {
        if !everywhere {
            return Err(e);
        }
        tracing::warn!(folder = %f.id, "Codex: a folder's delete for every campus refused ({e}): deleted here only");
        cs::delete_folder(lib, &f.set, &f.id, false)
    });
    let Err(e) = done else { return Ok(()) };
    match cs::sets_brief(lib) {
        Ok(b) if !b.contains_key(&f.set) => return Ok(()),
        Ok(_) => {}
        Err(_) => return Err(e.to_string()),
    }
    match cs::read_set(lib, &f.set, &[PART_KIND]) {
        Ok(s) if !s.folders.contains_key(&f.id) => Ok(()),
        _ => Err(e.to_string()),
    }
}

/// Library items `wanted` as the media set names them: an item whose bytes (SHA-256,
/// `sha_of`) an item already in the set (`have`) has is named as that one (the lowest id), so
/// a campus that matched another campus's media to its own copy never adds a second item for
/// the same bytes.
pub fn as_in_set(
    wanted: &BTreeSet<String>,
    have: &[String],
    sha_of: impl Fn(&str) -> Option<String>,
) -> BTreeSet<String> {
    let mut by_sha: BTreeMap<String, &String> = BTreeMap::new();
    for i in have {
        if let Some(h) = sha_of(i) {
            by_sha
                .entry(h)
                .and_modify(|x| {
                    if i < *x {
                        *x = i;
                    }
                })
                .or_insert(i);
        }
    }
    let in_set: BTreeSet<&str> = have.iter().map(String::as_str).collect();
    wanted
        .iter()
        .map(|i| {
            if in_set.contains(i.as_str()) {
                return i.clone();
            }
            sha_of(i)
                .and_then(|h| by_sha.get(&h).map(|x| (*x).clone()))
                .unwrap_or_else(|| i.clone())
        })
        .collect()
}

/// The library media the collection's published documents name, as items of its set of
/// documents' media ([`cs::find_or_make_media_set`]: a child of its top-level set, so they
/// travel with the collection; never pinned with the content, so another campus fetches them
/// by its "keep ready" and on-demand rules; never a bin's). Put there when a document naming
/// them is published, under the id the set already has for those bytes ([`as_in_set`]);
/// taken out when no published document names them any more (only those this Codex put
/// there: another campus's stay), at every campus once the collection is synced (a campus
/// whose documents still name one puts it back at its next full look; taken out here only,
/// the set would only grow at the others).
fn media(
    cx: &Context,
    brief: &BTreeMap<String, cs::BriefSet>,
    input: &PublishInput,
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: &mut Budget,
    pass: &mut PublishPass,
) {
    let c = &input.content;
    // Documents whose media aren't known yet (read back, or published before they were kept).
    let rec = record.collections.get_mut(&input.id).unwrap();
    let mut filled = false;
    for (key, d) in rec.docs.iter_mut() {
        if d.media.is_some() || d.entry.is_empty() {
            continue;
        }
        let Some((kind, id)) = key
            .split_once('/')
            .and_then(|(k, id)| Some((EntryKind::parse(k)?, id.parse().ok()?)))
        else {
            continue;
        };
        d.media = Some(doc_media(c, kind, id));
        filled = true;
    }
    if filled {
        save(record);
    }
    let rec = &record.collections[&input.id];
    let wanted: BTreeSet<String> = rec
        .docs
        .values()
        .filter(|d| !d.gone_elsewhere)
        .flat_map(|d| d.media.iter().flatten())
        .filter_map(|i| cx.lib.listed_as(i))
        .collect();
    let known = !rec.media_set.is_empty() && brief.contains_key(&rec.media_set);
    // (Nothing changed: the set is looked at by the full passes only.)
    if known && wanted == rec.media_wanted && !cx.full {
        return;
    }
    // Nothing named and no set yet: none made.
    if !known && wanted.is_empty() && rec.media_ours.is_empty() {
        return;
    }
    let set = if known {
        rec.media_set.clone()
    } else {
        if !budget.spend() {
            pass.cut = true;
            return;
        }
        match cs::find_or_make_media_set(cx.lib, &input.top, cx.exclude) {
            Ok((set, made)) => {
                pass.made += made;
                let rec = record.collections.get_mut(&input.id).unwrap();
                rec.media_set = set.clone();
                // (Another set: what this Codex put in the old one is not its own here.)
                rec.media_ours.clear();
                save(record);
                set
            }
            Err(e) => {
                pass.problems.push(format!("the documents' media set: {e}"));
                return;
            }
        }
    };
    let s = match cs::read_set(cx.lib, &set, &[PART_KIND]) {
        Ok(s) => s,
        Err(e) => {
            pass.problems.push(format!("the documents' media: {e}"));
            return;
        }
    };
    let sha_of = |i: &str| cx.lib.item(i).and_then(|f| f.sha256);
    let named = as_in_set(&wanted, &s.items, sha_of);
    let have: BTreeSet<&String> = s.items.iter().collect();
    let ours = record.collections[&input.id].media_ours.clone();
    let add: Vec<String> = named
        .iter()
        .filter(|i| !have.contains(i))
        .cloned()
        .collect();
    let remove: Vec<String> = ours
        .iter()
        .filter(|i| !named.contains(*i) && have.contains(i))
        .cloned()
        .collect();
    let mut done = true;
    for (how, ids) in [("add", &add), ("remove", &remove)] {
        for chunk in ids.chunks(cs::MAX_SET_ENTRIES_ASKED) {
            if !budget.spend() {
                pass.cut = true;
                return;
            }
            let mut v = json!({"op": "set_items", "id": set, "how": how, "ids": chunk,
                               "holder": HOLDER});
            // Out of the set at every campus (the items stay): a campus whose documents
            // still name one puts it back at its next look; here only, the set would only
            // grow at the others.
            if how == "remove" && cx.synced.contains(&input.top) {
                v["everywhere"] = json!(true);
            }
            match cx.lib.local_request(v) {
                Ok(_) => pass.changed += 1,
                Err(e) => {
                    pass.problems.push(format!("the documents' media: {e}"));
                    done = false;
                }
            }
        }
    }
    if done {
        let rec = record.collections.get_mut(&input.id).unwrap();
        let ours: BTreeSet<String> = ours
            .into_iter()
            .filter(|i| named.contains(i))
            .chain(add)
            .collect();
        if rec.media_wanted != wanted || rec.media_ours != ours {
            rec.media_wanted = wanted;
            rec.media_ours = ours;
            save(record);
        }
    }
}

/// Copies `<root>/portable` to `<root>/pre-sets` (by way of `pre-sets.part`, renamed once
/// whole); one there already is kept as it is.
pub fn copy_pre_sets(root: &Path) -> std::io::Result<()> {
    copy_documents(root, PRE_SETS, false)
}

/// Copies `<root>/portable` to `<root>/<name>` (by way of `<name>.part`, renamed once
/// whole); one there already is kept as it is, or (`replace`) replaced.
pub fn copy_documents(root: &Path, name: &str, replace: bool) -> std::io::Result<()> {
    let to = root.join(name);
    if to.is_dir() && !replace {
        return Ok(());
    }
    let part = root.join(format!("{name}.part"));
    if part.exists() {
        std::fs::remove_dir_all(&part)?;
    }
    let from = root.join("portable");
    if from.is_dir() {
        copy_dir(&from, &part)?;
    } else {
        std::fs::create_dir_all(&part)?;
    }
    if to.is_dir() {
        std::fs::remove_dir_all(&to)?;
    }
    std::fs::rename(&part, &to)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        let dest = to.join(e.file_name());
        if t.is_dir() {
            copy_dir(&e.path(), &dest)?;
        } else if t.is_file() {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

/// The collection's part sets: those recorded while they are there and no other set under
/// the top is marked as a part (else found again: [`cs::find_or_make_parts`]). A part this
/// Codex made that lost to another campus's is retired: its documents are published again
/// into the winner, then it is emptied and deleted ([`retire`]).
fn parts(
    cx: &Context,
    brief: &BTreeMap<String, cs::BriefSet>,
    input: &PublishInput,
    record: &mut Record,
    save: &dyn Fn(&Record),
    pass: &mut PublishPass,
) -> Result<(), ContentSetError> {
    let rec = &record.collections[&input.id];
    let marked_under_top = brief
        .get(&input.top)
        .map(|t| {
            t.set
                .children
                .iter()
                .filter(|c| brief.get(*c).is_some_and(cs::BriefSet::is_part))
                .count()
        })
        .unwrap_or(0);
    let recorded_ok = Part::ALL.iter().all(|p| {
        let s = rec.parts.of(*p);
        !s.is_empty() && brief.get(s).is_some_and(cs::BriefSet::is_part)
    }) && brief
        .get(&rec.parts.playlists)
        .is_some_and(|b| b.set.parent.is_none());
    // A top-level part set no collection has recorded (another campus's playlists, synced
    // in): looked at at the full passes.
    let known: BTreeSet<&str> = record
        .collections
        .values()
        .flat_map(|c| {
            std::iter::once(c.parts.playlists.as_str()).chain(c.retiring.iter().map(String::as_str))
        })
        .collect();
    let unknown_top_parts = brief
        .values()
        .any(|b| b.set.parent.is_none() && b.is_part() && !known.contains(b.set.id.as_str()));
    // (Another campus's duplicate stays until that campus empties it: looked for again at
    // the full passes only. Presentations and Themes are under the top.)
    let under_top = Part::ALL.len() - 1;
    if recorded_ok
        && (!cx.full || (marked_under_top <= under_top + rec.retiring.len() && !unknown_top_parts))
    {
        rename_playlists(cx.lib, brief, input, rec, pass);
        return Ok(());
    }
    let found = cs::find_or_make_parts(cx.lib, &input.top, cx.exclude)?;
    pass.made += found.made;
    let rec = record.collections.get_mut(&input.id).unwrap();
    for p in Part::ALL {
        let s = found.parts.of(p);
        if !brief.contains_key(s) && !rec.made.iter().any(|m| m == s) {
            rec.made.push(s.to_string());
        }
    }
    for p in Part::ALL {
        let ours = rec.parts.of(p).to_string();
        let winner = found.parts.of(p);
        if ours.is_empty() || ours == winner {
            continue;
        }
        let lost = found.duplicates.iter().any(|(q, s)| *q == p && *s == ours);
        if lost && rec.made.contains(&ours) {
            // Ours lost: its documents go again into the winner, then it is emptied.
            tracing::info!(collection = %input.id, part = p.key(), set = %ours, winner, "Codex: two sets for one part of the content; this Codex's own goes");
            if !rec.retiring.contains(&ours) {
                rec.retiring.push(ours.clone());
            }
        }
        // Either way what was recorded in it is published into the part's set now: each
        // document's entry made there naming the same content item (no file twice), its
        // record moved over as it is; the folders made again.
        rec.folders.retain(|_, f| f.set != ours);
    }
    rec.parts = found.parts;
    save(record);
    Ok(())
}

/// The playlists' own set renamed after its collection's set ([`cs::playlists_set_name`]),
/// when this Codex made it (another campus's keeps the name it gave it).
fn rename_playlists(
    lib: &MediaLibrary,
    brief: &BTreeMap<String, cs::BriefSet>,
    input: &PublishInput,
    rec: &CollectionRecord,
    pass: &mut PublishPass,
) {
    let (Some(top), Some(own)) = (brief.get(&input.top), brief.get(&rec.parts.playlists)) else {
        return;
    };
    let name = cs::playlists_set_name(&top.set.name);
    if own.set.name == name || !rec.made.contains(&own.set.id) {
        return;
    }
    let r = lib.local_request(
        json!({"op": "set_change", "id": own.set.id, "holder": HOLDER,
                                     "rev": own.set.rev, "name": name}),
    );
    match r {
        Ok(_) => pass.changed += 1,
        Err(e) => pass
            .problems
            .push(format!("the playlists' set isn't renamed {name:?}: {e}")),
    }
}

/// Part sets this Codex made that lost to another campus's, once nothing recorded is in
/// them: emptied (their entries, never their items: the winner's entries name them now) and
/// deleted, at every campus (they are this Codex's own).
fn retire(
    lib: &MediaLibrary,
    collection: CollectionId,
    record: &mut Record,
    save: &dyn Fn(&Record),
    pass: &mut PublishPass,
) {
    let rec = &record.collections[&collection];
    let ready: Vec<String> = rec
        .retiring
        .iter()
        .filter(|s| !rec.docs.values().any(|d| d.set == **s))
        .cloned()
        .collect();
    let all: Vec<&str> = EntryKind::ALL
        .iter()
        .map(|k| k.as_str())
        .chain([PART_KIND])
        .collect();
    for set in ready {
        let emptied = cs::list_raw(lib, &set, &all, None).and_then(|entries| {
            let ids: Vec<String> = entries.into_iter().map(|e| e.id).collect();
            if ids.is_empty() {
                return Ok(());
            }
            // Without their items: the part's set names the same items now (and at another
            // campus, its entries may arrive after this delete).
            cs::delete_entries(lib, &set, &ids, false, true).map(|_| ())
        });
        match emptied.and_then(|_| cs::delete_set(lib, &set, false, true)) {
            Ok(_) => {
                pass.deleted += 1;
                let rec = record.collections.get_mut(&collection).unwrap();
                rec.retiring.retain(|s| *s != set);
                rec.made.retain(|s| *s != set);
                save(record);
            }
            Err(e) => pass
                .problems
                .push(format!("a duplicate part set {set} isn't emptied yet: {e}")),
        }
    }
}

/// The shelves' and playlist folders' set folders made, renamed and moved as they should be.
fn folders(
    lib: &MediaLibrary,
    collection: CollectionId,
    w: &Wanted,
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: &mut Budget,
    pass: &mut PublishPass,
) {
    for f in &w.folders {
        let rec = &record.collections[&collection];
        let set = rec.parts.of(f.part).to_string();
        let parent = f
            .parent
            .as_ref()
            .and_then(|k| rec.folders.get(k))
            .map(|r| r.id.clone());
        if f.parent.is_some() && parent.is_none() {
            // Its parent wasn't made (refused): this one waits.
            continue;
        }
        let now = rec.folders.get(&f.key).filter(|r| r.set == set).cloned();
        let step = match now {
            Some(r) if r.name == f.name && r.parent == parent => continue,
            Some(r) => {
                if !budget.spend() {
                    pass.cut = true;
                    return;
                }
                let mut done = Ok(());
                if r.name != f.name {
                    done = cs::change_folder(lib, &set, &r.id, &f.name, None);
                }
                if done.is_ok() && r.parent != parent {
                    done = cs::move_folder(lib, &set, &r.id, parent.as_deref());
                }
                done.map(|_| {
                    pass.changed += 1;
                    r.id.clone()
                })
            }
            None => {
                if !budget.spend() {
                    pass.cut = true;
                    return;
                }
                cs::make_folder(lib, &set, &f.name, parent.as_deref(), Some(f.data.clone()))
                    .inspect(|_| pass.made += 1)
            }
        };
        let rec = record.collections.get_mut(&collection).unwrap();
        match step {
            Ok(id) => {
                rec.folders.insert(
                    f.key.clone(),
                    FolderRecord {
                        id,
                        set,
                        name: f.name.clone(),
                        parent,
                    },
                );
            }
            Err(e) => {
                // (A folder gone elsewhere: made again at the next pass.)
                rec.folders.remove(&f.key);
                pass.problems.push(format!("folder {:?}: {e}", f.name));
            }
        }
        save(record);
    }
}

/// What a document's entry should hold now.
enum Built {
    File(ContentWrite),
    Library {
        name: String,
        data: Value,
        sha256: String,
    },
}

impl Built {
    fn sha256(&self) -> &str {
        match self {
            Built::File(w) => w.sha256(),
            Built::Library { sha256, .. } => sha256,
        }
    }
}

fn build(
    input: &PublishInput,
    d: &WantedDoc,
    folder: Option<String>,
) -> Result<(Built, String), String> {
    let c = &input.content;
    if d.kind == EntryKind::Library {
        let (name, data) = library_entry(c, d.id).ok_or("the library is gone")?;
        let sha256 = crate::content_file::sha256_hex(&canonical_bytes(&data));
        return Ok((Built::Library { name, data, sha256 }, String::new()));
    }
    let (file, rev, name) = file_of(c, d.kind, d.id).ok_or("the document is gone")?;
    let fallback = match d.kind {
        EntryKind::Theme => "Untitled theme",
        EntryKind::Playlist => "Untitled playlist",
        _ => "Untitled",
    };
    let w = ContentWrite::named(
        &file,
        &entry_name(&name, fallback),
        &rev,
        &input.library_folder,
        folder,
    )
    .map_err(|e| e.to_string())?;
    Ok((Built::File(w), rev))
}

/// The SHA-256 of the content file (a `library`: of its entry's data) that document `id` of
/// `kind` of `input` would be published with now (`None`: it isn't there, or can't be).
pub(crate) fn local_sha(input: &PublishInput, kind: EntryKind, id: uuid::Uuid) -> Option<String> {
    let d = WantedDoc {
        kind,
        id,
        hash: 0,
        folder: None,
    };
    build(input, &d, None)
        .ok()
        .map(|(b, _)| b.sha256().to_string())
}

/// Document `id` of `kind` of `input` written over entry `entry` of set `set` whatever it
/// holds now (a person chose this campus's version): its record then (its fingerprint
/// `hash`, its folder as the entry has it). Blocking.
pub(crate) fn overwrite(
    lib: &MediaLibrary,
    input: &PublishInput,
    kind: EntryKind,
    id: uuid::Uuid,
    hash: u64,
    set: &str,
    entry: &str,
) -> Result<DocRecord, String> {
    let d = WantedDoc {
        kind,
        id,
        hash,
        folder: None,
    };
    let (built, rev) = build(input, &d, None)?;
    let e = match &built {
        Built::File(w) => cs::change_entry(lib, set, entry, 0, true, w),
        Built::Library { name, data, .. } => cs::change_fields(
            lib,
            set,
            entry,
            None,
            json!({"name": name, "data": data, "overwrite": true}),
        ),
    }
    .map_err(|e| e.to_string())?;
    Ok(DocRecord {
        entry: e.id.clone(),
        set: set.to_string(),
        item: e.item.clone(),
        entry_rev: e.rev,
        hash,
        sha256: built.sha256().to_string(),
        rev,
        folder: e.folder.clone(),
        media: Some(doc_media(&input.content, kind, id)),
        ..DocRecord::default()
    })
}

/// Each document's entry made, changed or moved as it should be; documents gone deleted.
fn docs(
    cx: &Context,
    input: &PublishInput,
    w: &Wanted,
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: &mut Budget,
    pass: &mut PublishPass,
) {
    let lib = cx.lib;
    let server = lib.server();
    // A part's entries by their documents' ids, read once when a document has no record
    // (an entry made just before a crash is taken, never made twice).
    let mut listed: BTreeMap<Part, HashMap<String, ContentEntry>> = BTreeMap::new();
    for d in &w.docs {
        let key = doc_key(d.kind, d.id);
        let rec = &record.collections[&input.id];
        let set = rec.parts.of(d.kind.part()).to_string();
        let folder = d
            .folder
            .as_ref()
            .and_then(|k| rec.folders.get(k))
            .map(|f| f.id.clone());
        let mut known = rec.docs.get(&key).filter(|r| r.set == set).cloned();
        if let Some(r) = &known
            && r.gone_elsewhere
            && r.hash == d.hash
        {
            continue;
        }
        if let Some(r) = &known
            && (r.needs_choice || r.held.is_some())
        {
            if r.needs_choice {
                pass.needs_choice.push((input.id, key));
            }
            continue;
        }
        // Published again after this campus took its entry out of a synced set (an Undo, a
        // restore): that entry taken again (IDN's `rejoin`, as the others have it now) and
        // gone on in, never a second entry; changed elsewhere meanwhile, a person chooses.
        if known.is_none()
            && let Some(l) = record.collections[&input.id].left.get(&key).cloned()
        {
            let rec = record.collections.get_mut(&input.id).unwrap();
            let synced = if d.kind.part() == Part::Playlists {
                rec.parts.playlists.clone()
            } else {
                rec.top.clone()
            };
            let taken = server
                .as_ref()
                .map(|s| rejoin(s, &synced, &l.entry, l.item.as_deref()));
            let find = || {
                cs::entries_by_id(lib, std::slice::from_ref(&l.entry))
                    .ok()
                    .and_then(|b| b.entries.into_iter().find(|e| e.id == l.entry))
            };
            if matches!(taken, Some(Ok(false)))
                && now_ms() < l.at.saturating_add(LEFT_WAIT.as_millis() as u64)
                && find().is_none()
            {
                // (Not listed as taken out here yet: looked at again in a moment.)
                pass.waiting = true;
                continue;
            }
            let rec = record.collections.get_mut(&input.id).unwrap();
            rec.left.remove(&key);
            save(record);
            let back = matches!(taken, Some(Ok(_)))
                .then(find)
                .flatten()
                .filter(|e| e.set.as_deref() == Some(set.as_str()));
            if let Some(e) = back {
                let sha = crate::content_readback::entry_sha(d.kind, &e);
                let r = DocRecord {
                    entry: e.id.clone(),
                    set: set.clone(),
                    item: e.item.clone(),
                    entry_rev: e.rev,
                    sha256: sha.clone(),
                    folder: e.folder.clone(),
                    ..DocRecord::default()
                };
                if sha != l.sha256 {
                    tracing::info!(collection = %input.id, doc = %key, "Codex: a document taken again into its set was changed elsewhere meanwhile: waits for a choice");
                    let rec = record.collections.get_mut(&input.id).unwrap();
                    rec.docs.insert(
                        key.clone(),
                        DocRecord {
                            needs_choice: true,
                            why: Some(ChoiceWhy::ChangedElsewhere),
                            ..r
                        },
                    );
                    save(record);
                    pass.needs_choice.push((input.id, key));
                    continue;
                }
                tracing::info!(collection = %input.id, doc = %key, "Codex: a document published again takes its entry again (rejoin)");
                known = Some(r);
            }
        }
        // (Its entry gone too: a removal, the read-back's to tell, e.g. a delete made at
        // another campus for every campus, which takes the content file along.)
        let trashed_by_hand = cx.full
            && known.as_ref().is_some_and(|r| {
                r.item
                    .as_ref()
                    .is_some_and(|i| server.as_ref().is_some_and(|s| s.item(i).is_none()))
                    && cs::entries_by_id(lib, std::slice::from_ref(&r.entry))
                        .is_ok_and(|b| b.entries.iter().any(|e| e.id == r.entry))
            });
        if let Some(r) = &known
            && r.hash == d.hash
            && !trashed_by_hand
        {
            if r.folder != folder {
                move_to(lib, input.id, &key, r, folder, record, save, budget, pass);
                if pass.cut {
                    return;
                }
            }
            continue;
        }
        // An entry found in the part by the document's id, not recorded: one made here just
        // before a stop, or another campus's (sets that met in an attach, a republish into
        // another campus's part).
        let mut adopted = false;
        if known.is_none() {
            // Not recorded: an entry made just before a stop is found by its document's id
            // (each part listed once a pass) and taken, never made twice.
            let part = d.kind.part();
            if let std::collections::btree_map::Entry::Vacant(slot) = listed.entry(part) {
                let parts = &record.collections[&input.id].parts;
                let found: HashMap<String, ContentEntry> = cs::list_part(lib, parts, part)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|e| {
                        let id = e.data.as_ref()?.get("id")?.as_str()?.to_string();
                        Some((format!("{}/{id}", e.kind), e))
                    })
                    .collect();
                slot.insert(found);
            }
            if let Some(e) = listed.get_mut(&part).and_then(|m| m.remove(&key)) {
                known = Some(DocRecord {
                    entry: e.id.clone(),
                    set: set.clone(),
                    item: e.item.clone(),
                    entry_rev: e.rev,
                    hash: 0,
                    sha256: e
                        .data
                        .as_ref()
                        .and_then(|x| x.get("sha256"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    rev: String::new(),
                    folder: e.folder.clone(),
                    ..DocRecord::default()
                });
                adopted = true;
            }
        }
        let (built, rev) = match build(input, d, folder.clone()) {
            Ok(b) => b,
            Err(e) => {
                pass.problems.push(format!("{key}: {e}"));
                continue;
            }
        };
        if let Some(r) = &known
            && !trashed_by_hand
            && r.sha256 == built.sha256()
        {
            // The same content as published (a fingerprint from a reload, or an entry taken
            // again): nothing to write.
            let r2 = DocRecord {
                hash: d.hash,
                rev: if r.rev.is_empty() { rev } else { r.rev.clone() },
                ..r.clone()
            };
            let rec = record.collections.get_mut(&input.id).unwrap();
            rec.docs.insert(key.clone(), r2.clone());
            save(record);
            if r2.folder != folder {
                move_to(lib, input.id, &key, &r2, folder, record, save, budget, pass);
                if pass.cut {
                    return;
                }
            }
            continue;
        }
        if adopted && let Some(r) = known {
            // Taken only with the very same content: other content is never overwritten
            // blind; a person chooses (stage 4).
            tracing::info!(collection = %input.id, doc = %key, "Codex: a document is in the part's set with other content already: waits for a choice");
            let rec = record.collections.get_mut(&input.id).unwrap();
            rec.docs.insert(
                key.clone(),
                DocRecord {
                    needs_choice: true,
                    why: Some(ChoiceWhy::BothCampuses),
                    ..r
                },
            );
            save(record);
            pass.needs_choice.push((input.id, key));
            continue;
        }
        if !budget.spend() {
            pass.cut = true;
            return;
        }
        // A document recorded in another set (a part's set that lost to another campus's):
        // its content item, to name in the new entry.
        let moving = record.collections[&input.id]
            .docs
            .get(&key)
            .filter(|r| r.set != set)
            .and_then(|r| Some((r.item.clone()?, r.sha256.clone())))
            .filter(|(i, _)| server.as_ref().is_some_and(|s| s.item(i).is_some()));
        let result = match known {
            None => match (&built, moving) {
                (Built::File(w), Some((item, sha))) => cs::make_entry_naming(lib, &set, w, &item)
                    .and_then(|e| {
                        if sha == w.sha256() {
                            Ok(e)
                        } else {
                            cs::change_entry(lib, &set, &e.id, e.rev, false, w)
                        }
                    }),
                _ => make(lib, &set, &built, folder.as_deref()),
            }
            .map(|e| (Outcome::Written(e), None)),
            Some(r) => change(lib, &set, &r, &built, trashed_by_hand).map(|e| (e, Some(r))),
        };
        let rec = record.collections.get_mut(&input.id).unwrap();
        match result {
            Ok((Outcome::Written(e), was)) => {
                if trashed_by_hand {
                    tracing::warn!(collection = %input.id, doc = %key, "Codex: a content file was put into the media library's trash by hand: published again");
                    pass.republished.push(key.clone());
                }
                // A content file the entry no longer names: into the trash (owner Q3).
                if let Some(old) = was.as_ref().and_then(|r| r.item.clone())
                    && e.item.as_deref() != Some(old.as_str())
                    && !trashed_by_hand
                    && lib.delete_item(&old, HOLDER).is_ok()
                {
                    pass.trashed += 1;
                }
                if was.is_some() {
                    pass.changed += 1;
                } else {
                    pass.made += 1;
                }
                let r = DocRecord {
                    entry: e.id.clone(),
                    set: set.clone(),
                    item: e.item.clone(),
                    entry_rev: e.rev,
                    hash: d.hash,
                    sha256: built.sha256().to_string(),
                    rev,
                    // (A change leaves its folder; a new entry is made in it.)
                    folder: match was {
                        Some(w) => w.folder,
                        None => folder.clone(),
                    },
                    media: Some(doc_media(&input.content, d.kind, d.id)),
                    ..DocRecord::default()
                };
                rec.docs.insert(key.clone(), r.clone());
                save(record);
                if r.folder != folder {
                    move_to(lib, input.id, &key, &r, folder, record, save, budget, pass);
                    if pass.cut {
                        return;
                    }
                }
            }
            Ok((Outcome::Elsewhere(now), was)) => {
                tracing::info!(collection = %input.id, doc = %key, "Codex: a document's entry was changed elsewhere: waits for a choice");
                let was = was.unwrap_or_default();
                rec.docs.insert(
                    key.clone(),
                    DocRecord {
                        entry: now.id.clone(),
                        set: set.clone(),
                        item: now.item.clone().or(was.item),
                        entry_rev: now.rev,
                        needs_choice: true,
                        why: Some(ChoiceWhy::ChangedElsewhere),
                        ..was
                    },
                );
                save(record);
                pass.needs_choice.push((input.id, key));
            }
            Ok((Outcome::Gone, _)) => {
                // The entry was deleted (here, by hand): made again at the next pass.
                rec.docs.remove(&key);
                save(record);
            }
            Err(e) => pass.problems.push(format!("{key}: {e}")),
        }
    }
    // Documents no longer there: their entries go with their content files, here only.
    let wanted_keys: BTreeSet<String> = w.docs.iter().map(|d| doc_key(d.kind, d.id)).collect();
    let gone: Vec<(String, DocRecord)> = record.collections[&input.id]
        .docs
        .iter()
        .filter(|(k, _)| !wanted_keys.contains(*k))
        .map(|(k, r)| (k.clone(), r.clone()))
        .collect();
    for (k, r) in gone {
        if !budget.spend() {
            pass.cut = true;
            return;
        }
        let everywhere = record
            .collections
            .get(&input.id)
            .is_some_and(|c| c.everywhere.contains(&k));
        let one = std::slice::from_ref(&r.entry);
        let done = cs::delete_entries(lib, &r.set, one, true, everywhere).or_else(|e| {
            if !everywhere || !entry_exists(lib, &r.entry) {
                return Err(e);
            }
            // (Refused for every campus, e.g. the set no longer synced: here at least.)
            tracing::warn!(collection = %input.id, doc = %k, "Codex: a delete for every campus refused ({e}): deleted here only");
            cs::delete_entries(lib, &r.set, one, true, false)
        });
        match done {
            Ok(_) => pass.deleted += 1,
            Err(e) if entry_exists(lib, &r.entry) => {
                pass.problems.push(format!("{k}: {e}"));
                continue;
            }
            // Gone already.
            Err(_) => {}
        }
        let rec = record.collections.get_mut(&input.id).unwrap();
        rec.docs.remove(&k);
        // Deleted here only in a synced set: the others keep the entry; an Undo takes it
        // again.
        let synced_set = match k.split_once('/').and_then(|(x, _)| EntryKind::parse(x)) {
            Some(EntryKind::Playlist) => &rec.parts.playlists,
            _ => &rec.top,
        };
        if !everywhere && cx.synced.contains(synced_set) {
            rec.left.insert(
                k.clone(),
                LeftEntry {
                    entry: r.entry.clone(),
                    set: r.set.clone(),
                    item: r.item.clone(),
                    sha256: r.sha256.clone(),
                    at: now_ms(),
                },
            );
        }
        // (A shelf's key is its folder's too: taken when its folder goes.)
        if !rec.folders.contains_key(&k) {
            rec.everywhere.remove(&k);
        }
        save(record);
    }
}

#[allow(clippy::too_many_arguments)]
fn move_to(
    lib: &MediaLibrary,
    collection: CollectionId,
    key: &str,
    r: &DocRecord,
    folder: Option<String>,
    record: &mut Record,
    save: &dyn Fn(&Record),
    budget: &mut Budget,
    pass: &mut PublishPass,
) {
    if !budget.spend() {
        pass.cut = true;
        return;
    }
    match cs::move_entry(lib, &r.set, &r.entry, folder.as_deref()) {
        Ok(e) => {
            pass.changed += 1;
            if let Some(d) = record
                .collections
                .get_mut(&collection)
                .and_then(|c| c.docs.get_mut(key))
            {
                d.folder = folder;
                d.entry_rev = e.rev;
            }
            save(record);
        }
        Err(e) => pass.problems.push(format!("{key}: moving it: {e}")),
    }
}

/// Takes entry `entry` (and its content `item`, when taken out here too) again into synced
/// set `synced`: IDN's `rejoin` of the ids `sync_left` lists them under (what this campus
/// took out, taken as the other campuses have it now). Whether the entry was listed (and
/// asked again). Blocking.
pub(crate) fn rejoin(
    srv: &idn_library::server::LibraryServer,
    synced: &str,
    entry: &str,
    item: Option<&str>,
) -> Result<bool, String> {
    let left = srv.sync_left(synced)?;
    let is = |i: &str, id: &str| i == id || i.rsplit('/').next() == Some(id);
    let ids: Vec<String> = left
        .iter()
        .filter_map(|l| Some((l["what"].as_str()?, l["id"].as_str()?)))
        .filter(|(what, i)| match *what {
            "entry" => is(i, entry),
            "item" => item.is_some_and(|x| is(i, x)),
            _ => false,
        })
        .map(|(_, i)| i.to_string())
        .collect();
    let listed = left
        .iter()
        .any(|l| l["what"] == "entry" && l["id"].as_str().is_some_and(|i| is(i, entry)));
    if ids.is_empty() {
        return Ok(false);
    }
    srv.sync_rejoin(synced, &ids)?;
    Ok(listed)
}

fn entry_exists(lib: &MediaLibrary, id: &str) -> bool {
    cs::entries_by_id(lib, &[id.to_string()]).map_or(true, |b| !b.entries.is_empty())
}

/// What a change came to.
enum Outcome {
    Written(ContentEntry),
    /// Changed elsewhere since (the entry as it is now).
    Elsewhere(ContentEntry),
    /// The entry is gone.
    Gone,
}

fn make(
    lib: &MediaLibrary,
    set: &str,
    b: &Built,
    folder: Option<&str>,
) -> Result<ContentEntry, ContentSetError> {
    match b {
        Built::File(w) => cs::make_entry(lib, set, w),
        Built::Library { name, data, .. } => {
            cs::make_plain_entry(lib, set, EntryKind::Library, name, data, folder)
        }
    }
}

fn change(
    lib: &MediaLibrary,
    set: &str,
    r: &DocRecord,
    b: &Built,
    trashed_by_hand: bool,
) -> Result<Outcome, ContentSetError> {
    let mut rev = r.entry_rev;
    if trashed_by_hand {
        // Its item taken away first, so the change makes a new one (IDN: an entry without an
        // item gets a new item of the file).
        match cs::change_fields(lib, set, &r.entry, Some(rev), json!({"item": null})) {
            Ok(e) => rev = e.rev,
            Err(e) => return settle(lib, r, b, e),
        }
    }
    let done = match b {
        Built::File(w) => cs::change_entry(lib, set, &r.entry, rev, false, w),
        Built::Library { name, data, .. } => cs::change_fields(
            lib,
            set,
            &r.entry,
            Some(rev),
            json!({"name": name, "data": data}),
        ),
    };
    match done {
        Ok(e) => Ok(Outcome::Written(e)),
        Err(e) => settle(lib, r, b, e),
    }
}

/// A change refused: changed elsewhere (unless the entry already holds these very bytes, a
/// stop before the record was saved: then it is published), or gone.
fn settle(
    lib: &MediaLibrary,
    r: &DocRecord,
    b: &Built,
    e: ContentSetError,
) -> Result<Outcome, ContentSetError> {
    match &e {
        ContentSetError::ChangedElsewhere(_) => {
            let now = e.entry_now().ok_or_else(|| e.clone())?;
            let holds = now
                .data
                .as_ref()
                .and_then(|x| x.get("sha256"))
                .and_then(Value::as_str)
                == Some(b.sha256());
            if holds {
                Ok(Outcome::Written(now))
            } else {
                Ok(Outcome::Elsewhere(now))
            }
        }
        _ if !entry_exists(lib, &r.entry) => Ok(Outcome::Gone),
        _ => Err(e),
    }
}

/// [`publish`] over this box's collections (blocking): those whose top-level set the bins'
/// record holds (every collection, once the bins' pass has made its set). The part sets to
/// pin, and the pass.
fn pass_blocking(sh: &Arc<Shared>, full: bool) -> Result<(PublishPass, Vec<String>), String> {
    let lib = sh.library().clone();
    let codex = sh.codex();
    let dir = codex.layout.codex();
    let bins = super::bin_sets::Record::load(&dir);
    let mut live = BTreeSet::new();
    let mut inputs = Vec::new();
    let mut waiting = false;
    for c in &codex.collections {
        let id = c.collection.id;
        live.insert(id);
        let Some(content) = sh.collection_content(id) else {
            continue;
        };
        let Some(top) = bins.collections.get(&id) else {
            // Its top-level set is made by the bins' pass first.
            waiting = true;
            continue;
        };
        inputs.push(PublishInput {
            id,
            top: top.clone(),
            library_folder: super::library::folder_for(&c.collection.name, id),
            content,
        });
    }
    let trashed: BTreeSet<CollectionId> = codex.deleted.iter().map(|d| d.collection.id).collect();
    // (The Codex's state not held while the library writes.)
    drop(codex);
    let synced = super::campuses::sets_synced(&lib);
    let exclude = bins.known_sets();
    let cx = Context {
        lib: &lib,
        live: &live,
        trashed: &trashed,
        synced: &synced,
        exclude: &exclude,
        full,
    };
    let mut record = Record::load(&dir);
    let save = |r: &Record| {
        if let Err(e) = r.save(&dir) {
            tracing::warn!("Codex: {e}");
        }
    };
    let mut pass = publish(&cx, &inputs, &mut record, &save, None)?;
    pass.waiting |= waiting;
    Ok((pass, record.part_sets()))
}

/// The collections' content published to their part sets on the box that hosts the Codex
/// (see the module docs), then what reached them from elsewhere read back
/// ([`super::content_readback::read_back`], written through `show`'s collection): a pass at
/// start, after writes and set changes and at least every [`FULL_EVERY`] (a full one), until
/// `stop`.
pub async fn run(
    sh: Arc<Shared>,
    show: Arc<dyn crate::Show>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let mut last_full: Option<Instant> = None;
    let mut pinned: Option<Vec<String>> = None;
    let mut waiting_before: Option<BTreeSet<(CollectionId, String)>> = None;
    loop {
        let mut more = false;
        let mut waiting = false;
        if sh.library().is_open() {
            // (The record isn't changed by a choice or a delete's scope meanwhile.)
            let _record = RECORD_LOCK.lock().await;
            let full = last_full.is_none_or(|t| t.elapsed() >= FULL_EVERY);
            let s = sh.clone();
            match tokio::task::spawn_blocking(move || pass_blocking(&s, full)).await {
                Ok(Ok((p, mut sets))) => {
                    if full {
                        last_full = Some(Instant::now());
                    }
                    if p.made + p.changed + p.deleted + p.trashed > 0 {
                        tracing::info!(
                            made = p.made,
                            changed = p.changed,
                            deleted = p.deleted,
                            trashed = p.trashed,
                            cut = p.cut,
                            "Codex: the collections' content published to their sets"
                        );
                    }
                    for problem in &p.problems {
                        tracing::warn!("Codex: publishing the content: {problem}");
                    }
                    sets.sort();
                    if pinned.as_ref() != Some(&sets) {
                        pin(&sh, &sets);
                        pinned = Some(sets);
                    }
                    more = p.cut;
                    waiting = p.waiting;
                    if !p.cut {
                        // What reached the sets from elsewhere, read back (after this
                        // Codex's own content went out).
                        let r = super::content_readback::read_back(&sh, &*show).await;
                        if r.written + r.trashed + r.needs_choice + r.held > 0 {
                            tracing::info!(
                                written = r.written,
                                trashed = r.trashed,
                                needs_choice = r.needs_choice,
                                held = r.held,
                                "Codex: the collections' content read back from their sets"
                            );
                        }
                        for problem in &r.problems {
                            tracing::warn!("Codex: reading the content back: {problem}");
                        }
                        // Oriel badges what waits for a choice without asking.
                        if waiting_before.as_ref() != Some(&r.waiting) {
                            if waiting_before.is_some() || !r.waiting.is_empty() {
                                crate::writer::codex_changed(
                                    &*sh,
                                    &[protocol::CodexPart::Choices],
                                    None,
                                );
                            }
                            waiting_before = Some(r.waiting);
                        }
                    }
                }
                Ok(Err(e)) => tracing::warn!("Codex: publishing the content: {e}"),
                Err(e) => tracing::error!("Codex: publishing the content: {e}"),
            }
        } else {
            // (Not open yet, or not the box that hosts the Codex: a cheap look.)
            waiting = true;
        }
        if more {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(200)) => continue,
                _ = stop.wait_for(|s| *s) => return,
            }
        }
        // A collection without its top-level set yet: looked at again in two seconds.
        let wait = if waiting {
            Duration::from_secs(2)
        } else {
            FULL_EVERY
        };
        tokio::select! {
            _ = sh.library().wait_content_due() => {}
            _ = tokio::time::sleep(wait) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
        // Gathered for half a second (an edit's writes come together); the bins' pass, woken
        // at the same time, makes a new collection's set meanwhile.
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            _ = stop.wait_for(|s| *s) => return,
        }
    }
}

/// The part sets pinned under [`PIN_HOLDER`] (IDN's pins: kept on this machine when the
/// library syncs on demand; otherwise they change nothing).
fn pin(sh: &Arc<Shared>, sets: &[String]) {
    let Some(srv) = sh.library().server() else {
        return;
    };
    if let Err(e) = srv.pins(PIN_HOLDER, "set", &[], sets, &BTreeMap::new()) {
        tracing::debug!("Codex: pinning the content's sets: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Library, LibraryId, MediaKind, PlaylistNode, Presentation, Section, Slide, Theme};
    use std::path::PathBuf;

    struct Fx {
        dir: PathBuf,
        lib: Arc<MediaLibrary>,
        root: PathBuf,
        id: CollectionId,
        top: String,
    }

    impl Drop for Fx {
        fn drop(&mut self) {
            self.lib.stop();
            std::fs::remove_dir_all(&self.dir).ok();
        }
    }

    fn fx() -> Fx {
        let dir =
            std::env::temp_dir().join(format!("vesper-content-publish-{}", uuid::Uuid::new_v4()));
        let root = dir.join("collection");
        std::fs::create_dir_all(root.join("portable")).unwrap();
        std::fs::create_dir_all(dir.join("library")).unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir.join("library"));
        assert!(lib.server().is_some(), "{:?}", lib.problem());
        let id = CollectionId::new();
        let top = lib
            .local_request(
                json!({"op": "set_make", "name": "Example Collection", "holder": HOLDER}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        Fx {
            dir,
            lib,
            root,
            id,
            top,
        }
    }

    fn put<T: Serialize>(root: &Path, kind: &str, id: uuid::Uuid, doc: &T) {
        let d = root.join("portable").join(kind);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(format!("{id}.json")),
            serde_json::to_vec(doc).unwrap(),
        )
        .unwrap();
    }

    fn remove(root: &Path, kind: &str, id: uuid::Uuid) {
        std::fs::remove_file(root.join("portable").join(kind).join(format!("{id}.json"))).unwrap();
    }

    fn content(f: &Fx) -> Arc<CollectionContent> {
        Arc::new(CollectionContent::load(
            &f.root,
            f.dir.join("media"),
            f.lib.clone(),
            Arc::new(HashMap::new()),
        ))
    }

    fn song(name: &str, library: Option<LibraryId>) -> Presentation {
        Presentation {
            name: name.into(),
            library,
            sections: vec![Section {
                slides: vec![Slide::default()],
                ..Section::default()
            }],
            ..Presentation::default()
        }
    }

    fn run_pass(f: &Fx, record: &mut Record, full: bool, budget: Option<usize>) -> PublishPass {
        let live: BTreeSet<CollectionId> = [f.id].into_iter().collect();
        let none = BTreeSet::new();
        let cx = Context {
            lib: &f.lib,
            live: &live,
            trashed: &BTreeSet::new(),
            synced: &none,
            exclude: &none,
            full,
        };
        publish(&cx, &[input(f)], record, &|_| {}, budget).unwrap()
    }

    fn input(f: &Fx) -> PublishInput {
        PublishInput {
            id: f.id,
            top: f.top.clone(),
            library_folder: "Example Collection".into(),
            content: content(f),
        }
    }

    fn entries(f: &Fx, record: &Record, part: Part) -> Vec<ContentEntry> {
        cs::list_part(&f.lib, &record.collections[&f.id].parts, part).unwrap()
    }

    /// The conversion: the documents copied to `pre-sets/`, every presentation, theme,
    /// playlist and shelf published (shelves and playlist folders as set folders), recorded;
    /// again, nothing is written.
    #[test]
    fn the_conversion_publishes_everything_once_and_keeps_a_copy() {
        let f = fx();
        let shelf = Library {
            name: "Invented Songs".into(),
            ..Library::default()
        };
        put(&f.root, "library", shelf.id.0, &shelf);
        let p1 = song("First Example Song", Some(shelf.id));
        let p2 = song("Loose Example Reading", None);
        put(&f.root, "presentation", p1.id.0, &p1);
        put(&f.root, "presentation", p2.id.0, &p2);
        let theme = Theme {
            name: "Plain Example".into(),
            ..Theme::default()
        };
        put(&f.root, "theme", theme.id.0, &theme);
        let folder = PlaylistNode {
            name: "Services".into(),
            kind: PlaylistNodeKind::Folder,
            ..PlaylistNode::default()
        };
        let list = PlaylistNode {
            name: "Example Sunday".into(),
            parent: Some(folder.id),
            ..PlaylistNode::default()
        };
        put(&f.root, "playlistNode", folder.id.0, &folder);
        put(&f.root, "playlistNode", list.id.0, &list);
        let mut record = Record::default();
        let p = run_pass(&f, &mut record, true, None);
        assert!(p.problems.is_empty() && !p.cut, "{p:?}");
        let rec = &record.collections[&f.id];
        assert!(rec.converted && rec.pre_sets);
        assert!(
            f.root
                .join(PRE_SETS)
                .join("presentation")
                .join(format!("{}.json", p1.id.0))
                .is_file()
        );
        assert_eq!(rec.docs.len(), 5, "{:?}", rec.docs.keys());
        // Presentations: the songs and the shelf's entry; the song in its shelf's folder.
        let pres = entries(&f, &record, Part::Presentations);
        assert_eq!(pres.len(), 3);
        let shelf_folder = &rec.folders[&library_folder_key(shelf.id.0)];
        let e1 = pres
            .iter()
            .find(|e| e.name == "First Example Song")
            .unwrap();
        assert_eq!(e1.folder.as_deref(), Some(shelf_folder.id.as_str()));
        assert!(pres.iter().any(|e| e.kind == "library" && e.item.is_none()));
        // The playlist in its folder; the theme.
        let lists = entries(&f, &record, Part::Playlists);
        assert_eq!(lists.len(), 1);
        assert_eq!(
            lists[0].folder.as_deref(),
            Some(rec.folders[&playlist_folder_key(folder.id.0)].id.as_str())
        );
        assert_eq!(entries(&f, &record, Part::Themes).len(), 1);
        // The content file holds the document.
        let srv = f.lib.server().unwrap();
        let bytes = std::fs::read(srv.path_of(e1.item.as_ref().unwrap()).unwrap()).unwrap();
        let file = ContentFile::decode_as(&bytes, ContentFormat::Presentation).unwrap();
        assert_eq!(file.id(), Some(p1.id.0.to_string().as_str()));
        // Again: nothing written.
        let again = run_pass(&f, &mut record, true, None);
        assert_eq!(
            (again.made, again.changed, again.deleted),
            (0, 0, 0),
            "{again:?}"
        );
    }

    /// A pass cut off at its budget goes on in the next; an entry made just before a crash (not
    /// recorded) is found by its document's id and never made twice.
    #[test]
    fn an_interrupted_conversion_resumes_without_publishing_twice() {
        let f = fx();
        for n in 0..4 {
            let p = song(&format!("Example Song {n}"), None);
            put(&f.root, "presentation", p.id.0, &p);
        }
        let mut record = Record::default();
        let p = run_pass(&f, &mut record, true, Some(2));
        assert!(p.cut);
        assert!(!record.collections[&f.id].converted);
        // A crash: the record lost one entry it had made.
        let lost = record
            .collections
            .get_mut(&f.id)
            .unwrap()
            .docs
            .pop_first()
            .unwrap();
        let mut passes = 0;
        loop {
            passes += 1;
            assert!(passes < 10);
            if !run_pass(&f, &mut record, true, Some(2)).cut {
                break;
            }
        }
        let rec = &record.collections[&f.id];
        assert!(rec.converted);
        assert_eq!(
            rec.docs[&lost.0].entry, lost.1.entry,
            "taken again, not made twice"
        );
        assert_eq!(entries(&f, &record, Part::Presentations).len(), 4);
    }

    /// An edit is published with the same item (its bytes replaced); a change made elsewhere
    /// is never overwritten (needs a choice; the document stays unpublished); a document
    /// deleted takes its entry and its content file (into the library's trash).
    #[test]
    fn edits_deletes_and_changes_made_elsewhere() {
        let f = fx();
        let mut p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let other = song("Other Example", None);
        put(&f.root, "presentation", other.id.0, &other);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let first = record.collections[&f.id].docs[&key].clone();
        // Edited: the same entry and item, new bytes.
        p.name = "Example Song (Edited)".into();
        put(&f.root, "presentation", p.id.0, &p);
        let c = content(&f);
        let hash = c.hashes[&(DocumentKind::Presentation, p.id.0)];
        assert!(record.unpublished(f.id, EntryKind::Presentation, p.id.0, hash));
        let r = run_pass(&f, &mut record, false, None);
        assert_eq!(r.changed, 1, "{r:?}");
        let now = record.collections[&f.id].docs[&key].clone();
        assert_eq!(
            (now.entry.as_str(), now.item.as_deref()),
            (first.entry.as_str(), first.item.as_deref())
        );
        assert_ne!(now.sha256, first.sha256);
        assert!(!record.unpublished(f.id, EntryKind::Presentation, p.id.0, hash));
        // Changed elsewhere (by another campus, or by hand), then edited here: not
        // overwritten.
        cs::change_fields(
            &f.lib,
            &now.set,
            &now.entry,
            None,
            json!({"name": "Their Name"}),
        )
        .unwrap();
        p.name = "Example Song (Edited Again)".into();
        put(&f.root, "presentation", p.id.0, &p);
        let r = run_pass(&f, &mut record, false, None);
        assert_eq!(r.needs_choice, vec![(f.id, key.clone())], "{r:?}");
        let rec = &record.collections[&f.id].docs[&key];
        assert!(rec.needs_choice);
        assert_eq!(record.needs_choice(), vec![(f.id, key.clone())]);
        let e = cs::entries_by_id(&f.lib, std::slice::from_ref(&now.entry)).unwrap();
        assert_eq!(e.entries[0].name, "Their Name");
        // Deleted: its entry and its content file go.
        let item = record.collections[&f.id].docs[&doc_key(EntryKind::Presentation, other.id.0)]
            .item
            .clone()
            .unwrap();
        remove(&f.root, "presentation", other.id.0);
        let r = run_pass(&f, &mut record, false, None);
        assert_eq!(r.deleted, 1, "{r:?}");
        assert!(
            f.lib.server().unwrap().item(&item).is_none(),
            "in the library's trash"
        );
        assert_eq!(entries(&f, &record, Part::Presentations).len(), 1);
    }

    /// A content file put into the library's trash by hand is published again (a new item) at
    /// the next full pass; a shelf renamed renames its folder; a presentation moved to another
    /// shelf moves.
    #[test]
    fn a_content_file_trashed_by_hand_comes_back_and_shelves_follow() {
        let f = fx();
        let mut a = Library {
            name: "Shelf A".into(),
            ..Library::default()
        };
        let b = Library {
            name: "Shelf B".into(),
            ..Library::default()
        };
        put(&f.root, "library", a.id.0, &a);
        put(&f.root, "library", b.id.0, &b);
        let mut p = song("Moving Example", Some(a.id));
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let item = record.collections[&f.id].docs[&key].item.clone().unwrap();
        f.lib.delete_item(&item, "someone").unwrap();
        let r = run_pass(&f, &mut record, true, None);
        assert_eq!(r.republished, vec![key.clone()], "{r:?}");
        let new = record.collections[&f.id].docs[&key].item.clone().unwrap();
        assert_ne!(new, item);
        assert!(f.lib.server().unwrap().item(&new).is_some());
        // Renamed shelf, moved presentation.
        a.name = "Shelf A Renamed".into();
        put(&f.root, "library", a.id.0, &a);
        p.library = Some(b.id);
        put(&f.root, "presentation", p.id.0, &p);
        let r = run_pass(&f, &mut record, false, None);
        assert!(r.problems.is_empty(), "{r:?}");
        let rec = &record.collections[&f.id];
        assert_eq!(
            rec.folders[&library_folder_key(a.id.0)].name,
            "Shelf A Renamed"
        );
        let e = cs::entries_by_id(&f.lib, std::slice::from_ref(&rec.docs[&key].entry)).unwrap();
        assert_eq!(
            e.entries[0].folder.as_deref(),
            Some(rec.folders[&library_folder_key(b.id.0)].id.as_str())
        );
    }

    /// A collection in the trash keeps its record and entries; purged, once its top-level set
    /// is gone, its content files go into the library's trash and the record forgets it.
    #[test]
    fn a_purged_collections_content_files_go_once_its_set_is_gone() {
        let f = fx();
        let p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let item = record.collections[&f.id].docs[&doc_key(EntryKind::Presentation, p.id.0)]
            .item
            .clone()
            .unwrap();
        fn alone(f: &Fx, record: &mut Record, trashed: &BTreeSet<CollectionId>) {
            let none = BTreeSet::new();
            let cx = Context {
                lib: &f.lib,
                live: &BTreeSet::new(),
                trashed,
                synced: &none,
                exclude: &none,
                full: false,
            };
            publish(&cx, &[], record, &|_| {}, None).unwrap();
        }
        // In the trash: kept.
        alone(&f, &mut record, &[f.id].into_iter().collect());
        assert!(record.collections.contains_key(&f.id));
        // Purged, its set still there (the bins' pass deletes it first): waits.
        alone(&f, &mut record, &BTreeSet::new());
        assert!(record.collections.contains_key(&f.id));
        cs::delete_set(&f.lib, &f.top, true, false).unwrap();
        alone(&f, &mut record, &BTreeSet::new());
        assert!(record.collections.is_empty());
        assert!(f.lib.server().unwrap().item(&item).is_none());
    }

    /// Asset references: library media only, by asset id, with the item, its SHA-256, kind
    /// and name.
    #[test]
    fn a_content_file_lists_the_library_media_it_uses() {
        let item_asset = MediaAsset {
            name: "Sunrise backdrop".into(),
            kind: MediaKind::Image,
            location: AssetLocation::Library {
                id: "00aa11bb22cc33dd".into(),
                sha256: "ab".repeat(32),
            },
            ..MediaAsset::default()
        };
        let other = MediaAsset {
            name: "Somewhere else".into(),
            ..MediaAsset::default()
        };
        let assets: HashMap<MediaAssetId, MediaAsset> = [
            (item_asset.id, item_asset.clone()),
            (other.id, other.clone()),
        ]
        .into_iter()
        .collect();
        let doc = json!({"sections": [{"slides": [{"fill": {"asset": item_asset.id.0.to_string()}},
                                                   {"asset": other.id.0.to_string()}]}],
                         "songInfo": {"artwork": item_asset.id.0.to_string()}});
        let refs = asset_refs(&doc, &assets);
        assert_eq!(refs.len(), 1);
        let r = &refs[&item_asset.id.0.to_string()];
        assert_eq!(
            (r.item.as_str(), r.kind.as_str()),
            ("00aa11bb22cc33dd", "image")
        );
        assert_eq!(r.name, "Sunrise backdrop");
    }

    /// A published document's library media are items of the collection's set of documents'
    /// media (a child of its top-level set with its own marker: never pinned with the content
    /// parts, never a bin's); taken out once no published document names them, another
    /// campus's staying. Read back elsewhere, an item not known there is matched by its
    /// SHA-256 to one of its own.
    #[test]
    fn a_documents_library_media_travel_in_its_media_set() {
        let f = fx();
        let pic = f.dir.join("Sunrise backdrop.png");
        std::fs::write(&pic, b"synthetic picture bytes for one test").unwrap();
        let (item, sha, _) = f.lib.import(&pic, "Example Collection").unwrap();
        let asset = MediaAsset {
            name: "Sunrise backdrop".into(),
            kind: MediaKind::Image,
            location: AssetLocation::Library {
                id: item.clone(),
                sha256: sha.clone(),
            },
            ..MediaAsset::default()
        };
        put(&f.root, "mediaAsset", asset.id.0, &asset);
        let mut p = song("Morning", None);
        p.sections[0].slides[0]
            .actions
            .push(model::SlideAction::media(model::MediaTrigger::new(
                asset.id,
                model::MediaLayer::Background,
            )));
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        let pass = run_pass(&f, &mut record, false, None);
        assert!(pass.problems.is_empty(), "{:?}", pass.problems);
        let set = record.collections[&f.id].media_set.clone();
        let items = || cs::read_set(&f.lib, &set, &[PART_KIND]).unwrap().items;
        assert_eq!(items(), std::slice::from_ref(&item));
        // Under the top-level set, a part (so never a bin's), not pinned with the content.
        let brief = cs::sets_brief(&f.lib).unwrap();
        assert_eq!(brief[&set].set.parent.as_deref(), Some(f.top.as_str()));
        assert!(cs::part_sets(&brief).contains(&set));
        assert!(!record.part_sets().contains(&set));
        let parts = &record.collections[&f.id].parts;
        assert_eq!(
            cs::read_set(&f.lib, &parts.presentations, &[PART_KIND])
                .unwrap()
                .items
                .len(),
            0
        );
        // Found again by its marker.
        assert_eq!(
            cs::find_or_make_media_set(&f.lib, &f.top, &BTreeSet::new()).unwrap(),
            (set.clone(), 0)
        );
        let key = doc_key(EntryKind::Presentation, p.id.0);
        assert_eq!(
            record.collections[&f.id].docs[&key].media,
            Some(vec![item.clone()])
        );
        // Again, and a full pass: nothing written.
        let again = run_pass(&f, &mut record, true, None);
        assert_eq!((again.made, again.changed), (0, 0), "{again:?}");

        // Another campus's item in the set stays; ours goes with the last document naming it.
        let theirs = f.dir.join("Evening.png");
        std::fs::write(&theirs, b"another campus's synthetic bytes").unwrap();
        let (other, _, _) = f.lib.import(&theirs, "Example Collection").unwrap();
        f.lib
            .local_request(json!({"op": "set_items", "id": set, "how": "add",
                                  "ids": [other.clone()], "holder": HOLDER}))
            .unwrap();
        remove(&f.root, "presentation", p.id.0);
        let gone = run_pass(&f, &mut record, false, None);
        assert!(gone.problems.is_empty(), "{:?}", gone.problems);
        assert_eq!(items(), [other]);

        // Read back where its item isn't known: the item here with the same bytes.
        assert_eq!(f.lib.local_for("an-item-from-elsewhere", &sha), item);
        assert_eq!(f.lib.local_for(&item, &sha), item);
        assert_eq!(
            f.lib.local_for("an-item-from-elsewhere", &"0f".repeat(32)),
            "an-item-from-elsewhere"
        );
    }

    /// A campus that matched another campus's media to its own copy (the same bytes) names the
    /// item the set already has for them, never a second one.
    #[test]
    fn media_are_named_as_the_set_has_them() {
        let sha = |i: &str| match i {
            "mine-copy" | "theirs" => Some("aa".repeat(32)),
            "other" => Some("bb".repeat(32)),
            _ => None,
        };
        let wanted: BTreeSet<String> = ["mine-copy", "other", "unknown"].map(String::from).into();
        let have = vec!["theirs".to_string()];
        let named = as_in_set(&wanted, &have, sha);
        assert_eq!(
            named,
            ["theirs", "other", "unknown"].map(String::from).into()
        );
        // An item in the set is named as itself.
        let wanted: BTreeSet<String> = ["theirs".to_string()].into();
        assert_eq!(as_in_set(&wanted, &have, sha), wanted);
    }

    #[test]
    fn names_for_entries_and_folders() {
        assert_eq!(entry_name("  A\tName ", "X"), "A Name");
        assert_eq!(entry_name("   ", "Untitled"), "Untitled");
        assert_eq!(entry_name(&"n".repeat(300), "X").chars().count(), MAX_NAME);
    }

    /// Playlist folders nest as set folders, at most as deep as IDN allows: what is deeper
    /// goes in the deepest folder allowed.
    #[test]
    fn playlist_folders_deeper_than_sets_allow_fold_into_the_deepest() {
        let f = fx();
        let mut parent = None;
        let mut ids = Vec::new();
        for n in 0..MAX_FOLDER_DEPTH + 2 {
            let node = PlaylistNode {
                name: format!("Level {n}"),
                parent,
                kind: PlaylistNodeKind::Folder,
                ..PlaylistNode::default()
            };
            put(&f.root, "playlistNode", node.id.0, &node);
            parent = Some(node.id);
            ids.push(node.id);
        }
        let list = PlaylistNode {
            name: "Deep Example".into(),
            parent,
            ..PlaylistNode::default()
        };
        put(&f.root, "playlistNode", list.id.0, &list);
        let w = wanted(&content(&f));
        assert_eq!(w.folders.len(), MAX_FOLDER_DEPTH);
        let d = w
            .docs
            .iter()
            .find(|d| d.kind == EntryKind::Playlist)
            .unwrap();
        assert_eq!(
            d.folder.as_deref(),
            Some(playlist_folder_key(ids[MAX_FOLDER_DEPTH - 1].0).as_str())
        );
        // Parents first.
        for (n, f) in w.folders.iter().enumerate() {
            if let Some(p) = &f.parent {
                assert!(w.folders[..n].iter().any(|x| &x.key == p));
            }
        }
    }

    fn child_set(f: &Fx, name: &str) -> String {
        f.lib
            .local_request(
                json!({"op": "set_make", "name": name, "parent": f.top, "holder": HOLDER}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn mark(f: &Fx, set: &str, p: Part) {
        f.lib
            .local_request(json!({
                "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": PART_KIND,
                "name": p.set_name(), "data": p.marker_data(&f.top),
            }))
            .unwrap();
    }

    /// Stage 6: playlists published under the collection's set (stage 2's place) move to
    /// their own top-level set at the next pass: their entries made there naming the same
    /// content items, the old set emptied and deleted.
    #[test]
    fn playlists_under_the_top_move_to_their_own_set() {
        let f = fx();
        let list = PlaylistNode {
            name: "Example Sunday".into(),
            ..PlaylistNode::default()
        };
        put(&f.root, "playlistNode", list.id.0, &list);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let key = doc_key(EntryKind::Playlist, list.id.0);
        let new = record.collections[&f.id].parts.playlists.clone();
        let d = record.collections[&f.id].docs[&key].clone();
        let item = d.item.clone().unwrap();
        let data = cs::entries_by_id(&f.lib, std::slice::from_ref(&d.entry))
            .unwrap()
            .entries[0]
            .data
            .clone();
        // As stage 2 left it: the Playlists part under the top, its marker without `top`.
        let old = child_set(&f, "Playlists");
        f.lib
            .local_request(json!({"op": "set_entry_make", "set": old, "holder": HOLDER,
                                  "kind": PART_KIND, "name": "Playlists",
                                  "data": {"part": "playlists", "v": 1}}))
            .unwrap();
        let e = f
            .lib
            .local_request(json!({"op": "set_entry_make", "set": old, "holder": HOLDER,
                                  "kind": "playlist", "name": "Example Sunday",
                                  "item": item, "data": data}))
            .unwrap();
        cs::delete_set(&f.lib, &new, true, false).unwrap();
        let rec = record.collections.get_mut(&f.id).unwrap();
        rec.parts.playlists = old.clone();
        rec.made.retain(|m| *m != new);
        rec.made.push(old.clone());
        let r = rec.docs.get_mut(&key).unwrap();
        r.set = old.clone();
        r.entry = e["id"].as_str().unwrap().to_string();
        let p = run_pass(&f, &mut record, false, None);
        assert!(p.problems.is_empty(), "{p:?}");
        let rec = &record.collections[&f.id];
        let brief = cs::sets_brief(&f.lib).unwrap();
        assert_eq!(brief[&rec.parts.playlists].set.parent, None);
        assert_eq!(
            brief[&rec.parts.playlists].set.name,
            "Example Collection · Playlists"
        );
        assert_eq!(rec.docs[&key].set, rec.parts.playlists);
        assert_eq!(rec.docs[&key].item.as_deref(), Some(item.as_str()));
        assert!(
            !brief.contains_key(&old),
            "the old place is emptied and deleted"
        );
        assert!(rec.retiring.is_empty());
        let listed = entries(&f, &record, Part::Playlists);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].item.as_deref(), Some(item.as_str()));
    }

    /// Correction A: a part set this Codex made that lost to another campus's (a lower id) is
    /// emptied into the winner, its entries naming the same items, and deleted; the items
    /// stay (the winner's entries name them).
    #[test]
    fn a_lost_part_set_of_ours_goes_and_the_items_stay() {
        let f = fx();
        let a = child_set(&f, "Presentations");
        let b = child_set(&f, "Presentations Elsewhere");
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        mark(&f, &hi, Part::Presentations);
        let p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        assert_eq!(record.collections[&f.id].parts.presentations, hi);
        // As if this Codex had made it; then another campus's part with a lower id arrives.
        record
            .collections
            .get_mut(&f.id)
            .unwrap()
            .made
            .push(hi.clone());
        let item = record.collections[&f.id].docs[&key].item.clone().unwrap();
        mark(&f, &lo, Part::Presentations);
        let r = run_pass(&f, &mut record, true, None);
        assert!(r.problems.is_empty(), "{r:?}");
        let rec = &record.collections[&f.id];
        assert_eq!(rec.parts.presentations, lo);
        assert!(rec.retiring.is_empty());
        let d = &rec.docs[&key];
        assert_eq!(d.set, lo);
        assert_eq!(
            d.item.as_deref(),
            Some(item.as_str()),
            "the same item named"
        );
        let in_lo = entries(&f, &record, Part::Presentations);
        assert_eq!(in_lo.len(), 1);
        assert_eq!(in_lo[0].item.as_deref(), Some(item.as_str()));
        assert!(
            f.lib.server().unwrap().item(&item).is_some(),
            "the item stays out of the trash"
        );
        assert!(!cs::sets_brief(&f.lib).unwrap().contains_key(&hi));
    }

    /// Correction B: an entry already in the part for a document with other content (another
    /// campus's) is never overwritten: the document waits for a choice.
    #[test]
    fn another_campus_entry_with_other_content_is_never_overwritten() {
        let f = fx();
        let mut p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let entry = record.collections[&f.id].docs[&key].entry.clone();
        // The record forgotten (the entry is another campus's now, as at an attach) and the
        // document other here.
        record.collections.get_mut(&f.id).unwrap().docs.clear();
        p.name = "Example Song (Ours)".into();
        put(&f.root, "presentation", p.id.0, &p);
        let r = run_pass(&f, &mut record, true, None);
        assert_eq!(r.needs_choice, vec![(f.id, key.clone())], "{r:?}");
        let d = &record.collections[&f.id].docs[&key];
        assert!(d.needs_choice);
        assert_eq!(d.why, Some(ChoiceWhy::BothCampuses));
        let e = cs::entries_by_id(&f.lib, std::slice::from_ref(&entry)).unwrap();
        assert_eq!(e.entries[0].name, "Example Song", "not overwritten");
    }

    fn file_of_doc<T: Serialize>(format: ContentFormat, doc: &T) -> ContentWrite {
        let file =
            ContentFile::of(format, &serde_json::to_value(doc).unwrap(), BTreeMap::new()).unwrap();
        ContentWrite::of(&file, "elsewhere", "Example Collection", None).unwrap()
    }

    fn read(f: &Fx, record: &mut Record) -> crate::content_readback::ReadPlan {
        let catch = crate::content_readback::events(&f.lib, record).unwrap();
        crate::content_readback::plan(&f.lib, &[input(f)], record, catch)
    }

    /// Read-back: nothing to do at first (this Codex's own entries); an entry changed
    /// elsewhere is read back, its shelf from its set folder; never over an edit here not
    /// yet published; a document new from elsewhere is added in its shelf.
    #[test]
    fn changes_from_elsewhere_are_read_back_but_never_over_an_unpublished_edit() {
        let f = fx();
        let shelf = Library {
            name: "Invented Songs".into(),
            ..Library::default()
        };
        put(&f.root, "library", shelf.id.0, &shelf);
        let mut p = song("Example Song", Some(shelf.id));
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let first = read(&f, &mut record);
        assert!(
            first.docs.is_empty() && first.needs_choice.is_empty(),
            "{first:?}"
        );
        assert!(record.seq.is_some());
        // Changed elsewhere.
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let d = record.collections[&f.id].docs[&key].clone();
        let mut theirs = p.clone();
        theirs.name = "Their Name".into();
        cs::change_entry(
            &f.lib,
            &d.set,
            &d.entry,
            d.entry_rev,
            false,
            &file_of_doc(ContentFormat::Presentation, &theirs),
        )
        .unwrap();
        let r = read(&f, &mut record);
        assert_eq!(r.docs.len(), 1, "{r:?}");
        assert_eq!(r.docs[0].doc["name"], "Their Name");
        assert_eq!(r.docs[0].doc["library"], shelf.id.0.to_string());
        assert!(r.docs[0].record.is_some());
        // (Not written in this test: read again, it is planned again.)
        assert_eq!(record.retry.len(), 1);
        // An edit here not yet published: nothing laid over it.
        p.name = "Local Edit".into();
        put(&f.root, "presentation", p.id.0, &p);
        record.retry.clear();
        theirs.name = "Their Second Name".into();
        let now = cs::entries_by_id(&f.lib, std::slice::from_ref(&d.entry)).unwrap();
        cs::change_entry(
            &f.lib,
            &d.set,
            &d.entry,
            now.entries[0].rev,
            false,
            &file_of_doc(ContentFormat::Presentation, &theirs),
        )
        .unwrap();
        let r = read(&f, &mut record);
        assert!(r.docs.is_empty(), "{r:?}");
        // New from elsewhere, in the shelf's folder.
        let rec = &record.collections[&f.id];
        let folder = rec.folders[&library_folder_key(shelf.id.0)].id.clone();
        let new = song("From Elsewhere", None);
        let mut w = file_of_doc(ContentFormat::Presentation, &new);
        w.folder = Some(folder);
        cs::make_entry(&f.lib, &rec.parts.presentations.clone(), &w).unwrap();
        let r = read(&f, &mut record);
        let added = r
            .docs
            .iter()
            .find(|d| d.id == new.id.0)
            .expect("the new document");
        assert_eq!(added.doc["library"], shelf.id.0.to_string());
    }

    /// A delete made at another campus for every campus puts the document into the trash; a
    /// removal here only drops the record (published again); an entry kept twice and a
    /// content file of a newer schema wait.
    #[test]
    fn deletes_pairs_and_newer_files_from_elsewhere() {
        use crate::content_readback::{ToTrash, plan};
        use crate::content_sets::{CatchUp, SetChange, SetEvent};
        let f = fx();
        let a = song("First Example", None);
        let b = song("Second Example", None);
        put(&f.root, "presentation", a.id.0, &a);
        put(&f.root, "presentation", b.id.0, &b);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        read(&f, &mut record);
        let (ka, kb) = (
            doc_key(EntryKind::Presentation, a.id.0),
            doc_key(EntryKind::Presentation, b.id.0),
        );
        let da = record.collections[&f.id].docs[&ka].clone();
        let db = record.collections[&f.id].docs[&kb].clone();
        let event = |change| SetEvent {
            set: da.set.clone(),
            rev: None,
            seq: Some(1),
            more: false,
            change,
        };
        let catch = CatchUp::Events {
            events: vec![
                event(SetChange::DeletedElsewhere {
                    ids: vec![da.entry.clone()],
                    by: None,
                }),
                event(SetChange::Entries {
                    added: vec![],
                    changed: vec![],
                    removed: vec![db.entry.clone()],
                    conflicts: vec![],
                    chosen: vec![],
                }),
            ],
            // (The library's own place kept: events made up here take none of its numbers,
            // so the entry made below is still read after them.)
            seq: record.seq.unwrap(),
        };
        let r = plan(&f.lib, &[input(&f)], &mut record, catch);
        assert_eq!(
            r.trash,
            vec![ToTrash {
                collection: f.id,
                kind: DocumentKind::Presentation,
                id: a.id.0,
                key: ka.clone(),
            }]
        );
        assert_eq!(r.dropped, vec![(f.id, kb.clone())]);
        assert!(!record.collections[&f.id].docs.contains_key(&kb));
        // A content file of a newer schema: kept unread.
        let mut newer = serde_json::to_value(song("Future Example", None)).unwrap();
        newer["schemaVersion"] = json!(9999);
        let id: uuid::Uuid = newer["id"].as_str().unwrap().parse().unwrap();
        let file = ContentFile::of(ContentFormat::Presentation, &newer, BTreeMap::new()).unwrap();
        let w = ContentWrite::of(&file, "future", "Example Collection", None).unwrap();
        cs::make_entry(&f.lib, &da.set, &w).unwrap();
        let r = read(&f, &mut record);
        let kf = doc_key(EntryKind::Presentation, id);
        assert_eq!(r.held, vec![(f.id, kf.clone())], "{r:?}");
        assert!(record.collections[&f.id].docs[&kf].held.is_some());
        assert!(!r.docs.iter().any(|d| d.id == id));
    }

    /// A playlist folder made elsewhere without Vesper's data becomes a playlist folder here,
    /// its id a UUID v5 of the set and folder.
    #[test]
    fn a_set_folder_made_elsewhere_becomes_a_playlist_folder() {
        use crate::content_readback::folder_playlist_id;
        let f = fx();
        let list = PlaylistNode {
            name: "Example Sunday".into(),
            ..PlaylistNode::default()
        };
        put(&f.root, "playlistNode", list.id.0, &list);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        read(&f, &mut record);
        let set = record.collections[&f.id].parts.playlists.clone();
        let folder = cs::make_folder(&f.lib, &set, "Made Elsewhere", None, None).unwrap();
        let r = read(&f, &mut record);
        let pid = folder_playlist_id(&set, &folder);
        let d = r
            .docs
            .iter()
            .find(|d| d.id == pid)
            .unwrap_or_else(|| panic!("the folder: {r:?}"));
        assert_eq!(d.doc["name"], "Made Elsewhere");
        assert_eq!(d.doc["kind"]["type"], "folder");
        assert_eq!(
            d.folder.as_ref().map(|(k, _)| k.as_str()),
            Some(playlist_folder_key(pid).as_str())
        );
    }

    /// A delete made "everywhere" (a person's choice recorded first): the pass deleting the
    /// entry and the shelf's folder takes it; a document deleted "only here" leaves none.
    #[test]
    fn a_delete_everywhere_is_taken_by_the_pass_that_deletes_the_entry() {
        let f = fx();
        let shelf = Library {
            name: "Invented Songs".into(),
            ..Library::default()
        };
        put(&f.root, "library", shelf.id.0, &shelf);
        let p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let pk = doc_key(EntryKind::Presentation, p.id.0);
        let lk = library_folder_key(shelf.id.0);
        assert_eq!(
            lk,
            doc_key(EntryKind::Library, shelf.id.0),
            "one key for both"
        );
        let rec = record.collections.get_mut(&f.id).unwrap();
        assert!(rec.folders.contains_key(&lk) && rec.docs.contains_key(&lk));
        let entry = rec.docs[&pk].entry.clone();
        rec.everywhere.insert(pk.clone());
        rec.everywhere.insert(lk.clone());
        remove(&f.root, "presentation", p.id.0);
        remove(&f.root, "library", shelf.id.0);
        let pass = run_pass(&f, &mut record, true, None);
        assert!(pass.problems.is_empty(), "{pass:?}");
        let rec = &record.collections[&f.id];
        assert!(!rec.docs.contains_key(&pk) && !rec.folders.contains_key(&lk));
        assert!(rec.everywhere.is_empty(), "taken: {:?}", rec.everywhere);
        assert!(
            cs::entries_by_id(&f.lib, &[entry])
                .unwrap()
                .entries
                .is_empty(),
            "the entry is gone"
        );
    }

    /// A document changed elsewhere over an edit here waits; "mine" writes this campus's
    /// version over the entry (published, nothing left to do), "theirs" reads the other one
    /// back (into the document, at the next read-back).
    #[test]
    fn a_choice_takes_mine_or_theirs() {
        use protocol::ChoiceTake;
        let f = fx();
        let mut p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        read(&f, &mut record);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let changed_elsewhere =
            |record: &mut Record, theirs: &str, mine: &str, p: &mut Presentation| {
                let d = record.collections[&f.id].docs[&key].clone();
                let now = cs::entries_by_id(&f.lib, std::slice::from_ref(&d.entry)).unwrap();
                let mut t = p.clone();
                t.name = theirs.into();
                cs::change_entry(
                    &f.lib,
                    &d.set,
                    &d.entry,
                    now.entries[0].rev,
                    false,
                    &file_of_doc(ContentFormat::Presentation, &t),
                )
                .unwrap();
                p.name = mine.into();
                put(&f.root, "presentation", p.id.0, &*p);
                let pass = run_pass(&f, record, true, None);
                assert_eq!(pass.needs_choice.len(), 1, "{pass:?}");
                let d = &record.collections[&f.id].docs[&key];
                assert_eq!(d.why, Some(ChoiceWhy::ChangedElsewhere));
            };

        // Mine.
        changed_elsewhere(&mut record, "Their Name", "Local Edit", &mut p);
        let read_back = crate::content_choices::settle_in(
            &f.lib,
            &mut record,
            f.id,
            Some(&input(&f)),
            EntryKind::Presentation,
            p.id.0,
            ChoiceTake::Mine,
            || None,
        )
        .unwrap();
        assert!(!read_back);
        let d = record.collections[&f.id].docs[&key].clone();
        assert!(!d.needs_choice && d.why.is_none());
        let e = cs::entries_by_id(&f.lib, std::slice::from_ref(&d.entry)).unwrap();
        assert_eq!(e.entries[0].name, "Local Edit");
        assert_eq!(
            Some(d.sha256.clone()),
            local_sha(&input(&f), EntryKind::Presentation, p.id.0)
        );
        let pass = run_pass(&f, &mut record, true, None);
        assert_eq!((pass.changed, pass.made), (0, 0), "{pass:?}");
        // Nothing to read back of it either.
        let r = read(&f, &mut record);
        assert!(r.docs.is_empty() && r.needs_choice.is_empty(), "{r:?}");

        // Theirs.
        changed_elsewhere(&mut record, "Their Third", "Local Second", &mut p);
        let read_back = crate::content_choices::settle_in(
            &f.lib,
            &mut record,
            f.id,
            Some(&input(&f)),
            EntryKind::Presentation,
            p.id.0,
            ChoiceTake::Theirs,
            || None,
        )
        .unwrap();
        assert!(read_back);
        let d = record.collections[&f.id].docs[&key].clone();
        assert!(!d.needs_choice);
        assert!(record.retry.contains_key(&d.entry));
        let r = read(&f, &mut record);
        let doc = r.docs.iter().find(|x| x.id == p.id.0).expect("read back");
        assert_eq!(doc.doc["name"], "Their Third");
        // A document that doesn't wait: refused.
        let again = crate::content_choices::settle_in(
            &f.lib,
            &mut record,
            f.id,
            Some(&input(&f)),
            EntryKind::Presentation,
            p.id.0,
            ChoiceTake::Mine,
            || None,
        );
        assert!(again.is_err());
    }

    /// A document deleted at another campus for every campus while in use here is never
    /// published again, and goes into the trash at a later read-back.
    #[test]
    fn a_document_gone_elsewhere_while_in_use_waits_for_the_trash() {
        let f = fx();
        let p = song("Example Song", None);
        put(&f.root, "presentation", p.id.0, &p);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        read(&f, &mut record);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let d = record.collections[&f.id].docs[&key].clone();
        cs::delete_entries(&f.lib, &d.set, std::slice::from_ref(&d.entry), false, false).unwrap();
        record
            .collections
            .get_mut(&f.id)
            .unwrap()
            .docs
            .get_mut(&key)
            .unwrap()
            .gone_elsewhere = true;
        let pass = run_pass(&f, &mut record, true, None);
        assert_eq!(
            (pass.made, pass.changed),
            (0, 0),
            "not published again: {pass:?}"
        );
        let r = read(&f, &mut record);
        assert!(
            r.trash.iter().any(|t| t.key == key),
            "into the trash once not in use: {r:?}"
        );
    }

    /// The events of one set: entries `ids` deleted at another campus for every campus.
    fn deleted_elsewhere(
        record: &Record,
        set: &str,
        ids: &[String],
    ) -> crate::content_sets::CatchUp {
        use crate::content_sets::{CatchUp, SetChange, SetEvent};
        CatchUp::Events {
            events: vec![SetEvent {
                set: set.to_string(),
                rev: None,
                seq: Some(1),
                more: false,
                change: SetChange::DeletedElsewhere {
                    ids: ids.to_vec(),
                    by: None,
                },
            }],
            // (The library's own place kept, as in the test above.)
            seq: record.seq.unwrap(),
        }
    }

    /// A song published and read back once: (its key, its record).
    fn one_song(f: &Fx, record: &mut Record, name: &str) -> (Presentation, String, DocRecord) {
        let p = song(name, None);
        put(&f.root, "presentation", p.id.0, &p);
        run_pass(f, record, true, None);
        read(f, record);
        let key = doc_key(EntryKind::Presentation, p.id.0);
        let d = record.collections[&f.id].docs[&key].clone();
        (p, key, d)
    }

    /// Bug run 8 (I1): two entries for one document (the campuses' sets met), the other
    /// campus chose and deleted this campus's entry for every campus (the lower id stays): the
    /// document goes over to the entry that stays, still waiting for its own choice; nothing
    /// goes into the trash.
    #[test]
    fn the_other_of_two_entries_takes_a_document_over_when_its_entry_goes() {
        use crate::content_readback::plan;
        let f = fx();
        let mut record = Record::default();
        let (p, key, d) = one_song(&f, &mut record, "Example Song");
        let mut theirs = p.clone();
        theirs.name = "Their Name".into();
        let e2 = cs::make_entry(
            &f.lib,
            &d.set,
            &file_of_doc(ContentFormat::Presentation, &theirs),
        )
        .unwrap();
        let r = read(&f, &mut record);
        assert_eq!(r.needs_choice, vec![(f.id, key.clone())], "{r:?}");
        assert_eq!(
            record.collections[&f.id].docs[&key].other.as_deref(),
            Some(e2.id.as_str())
        );
        cs::delete_entries(&f.lib, &d.set, std::slice::from_ref(&d.entry), true, false).unwrap();
        let catch = deleted_elsewhere(&record, &d.set, std::slice::from_ref(&d.entry));
        let r = plan(&f.lib, &[input(&f)], &mut record, catch);
        assert!(r.trash.is_empty() && r.dropped.is_empty(), "{r:?}");
        let now = &record.collections[&f.id].docs[&key];
        assert_eq!(now.entry, e2.id, "{now:?}");
        assert!(now.needs_choice && now.other.is_none() && !now.gone_elsewhere);
    }

    /// Bug run 8 (O5): a campus whose record is still in a duplicate part set (another
    /// campus's, which lost) when that campus empties it for every campus: the document goes
    /// over to its entry in the part's winning set, never into the trash.
    #[test]
    fn a_part_set_emptied_elsewhere_leaves_the_document_in_the_winner() {
        use crate::content_readback::plan;
        let f = fx();
        let mut record = Record::default();
        let (_, key, d) = one_song(&f, &mut record, "Example Song");
        let lost = child_set(&f, "Presentations Elsewhere");
        mark(&f, &lost, Part::Presentations);
        let data = cs::entries_by_id(&f.lib, std::slice::from_ref(&d.entry))
            .unwrap()
            .entries[0]
            .data
            .clone();
        let e = f
            .lib
            .local_request(
                json!({"op": "set_entry_make", "set": lost, "holder": HOLDER,
                                  "kind": "presentation", "name": "Example Song",
                                  "item": d.item, "data": data}),
            )
            .unwrap();
        let in_lost = e["id"].as_str().unwrap().to_string();
        let rec = record.collections.get_mut(&f.id).unwrap();
        rec.parts.presentations = lost.clone();
        let r = rec.docs.get_mut(&key).unwrap();
        r.set = lost.clone();
        r.entry = in_lost.clone();
        cs::delete_entries(&f.lib, &lost, std::slice::from_ref(&in_lost), false, false).unwrap();
        let catch = deleted_elsewhere(&record, &lost, std::slice::from_ref(&in_lost));
        let r = plan(&f.lib, &[input(&f)], &mut record, catch);
        assert!(r.trash.is_empty() && r.dropped.is_empty(), "{r:?}");
        let now = &record.collections[&f.id].docs[&key];
        assert_eq!((&now.entry, &now.set), (&d.entry, &d.set), "{now:?}");
        assert!(!now.needs_choice && !now.gone_elsewhere);
    }

    /// Bug run 8 (I3): a delete made at another campus for every campus is marked in the
    /// record before the trash (saved with the place in the events): a trash that fails, or a
    /// stop before it, is tried again at the next pass.
    #[test]
    fn a_delete_from_elsewhere_is_marked_before_its_trash() {
        use crate::content_readback::plan;
        let f = fx();
        let mut record = Record::default();
        let (_, key, d) = one_song(&f, &mut record, "Example Song");
        cs::delete_entries(&f.lib, &d.set, std::slice::from_ref(&d.entry), true, false).unwrap();
        let catch = deleted_elsewhere(&record, &d.set, std::slice::from_ref(&d.entry));
        let r = plan(&f.lib, &[input(&f)], &mut record, catch);
        assert!(r.trash.iter().any(|t| t.key == key), "{r:?}");
        assert!(record.collections[&f.id].docs[&key].gone_elsewhere);
        // (Not trashed: asked again.)
        let r = read(&f, &mut record);
        assert!(r.trash.iter().any(|t| t.key == key), "{r:?}");
        let pass = run_pass(&f, &mut record, true, None);
        assert_eq!((pass.made, pass.changed), (0, 0), "{pass:?}");
    }

    /// Bug run 8 (I2): a document held unread (a newer format) is read again at each pass:
    /// once its entry holds what this server reads it is taken and no longer held; a record
    /// held by a server since updated is read again though its entry didn't change.
    #[test]
    fn a_held_document_is_read_once_readable() {
        let f = fx();
        let mut record = Record::default();
        let (p, pk, _) = one_song(&f, &mut record, "Example Song");
        let set = record.collections[&f.id].parts.presentations.clone();
        let mut newer = serde_json::to_value(song("Future Example", None)).unwrap();
        newer["schemaVersion"] = json!(9999);
        let id: uuid::Uuid = newer["id"].as_str().unwrap().parse().unwrap();
        let file = ContentFile::of(ContentFormat::Presentation, &newer, BTreeMap::new()).unwrap();
        let w = ContentWrite::of(&file, "future", "Example Collection", None).unwrap();
        let e = cs::make_entry(&f.lib, &set, &w).unwrap();
        let kf = doc_key(EntryKind::Presentation, id);
        let r = read(&f, &mut record);
        assert_eq!(r.held, vec![(f.id, kf.clone())], "{r:?}");
        // Read again: still held, told once.
        let r = read(&f, &mut record);
        assert!(
            r.held.is_empty() && !r.docs.iter().any(|d| d.id == id),
            "{r:?}"
        );
        assert!(record.collections[&f.id].docs[&kf].held.is_some());
        // Changed elsewhere to what this server reads: taken.
        let mut readable = song("Readable Example", None);
        readable.id = model::PresentationId(id);
        let rev = cs::entries_by_id(&f.lib, std::slice::from_ref(&e.id))
            .unwrap()
            .entries[0]
            .rev;
        cs::change_entry(
            &f.lib,
            &set,
            &e.id,
            rev,
            false,
            &file_of_doc(ContentFormat::Presentation, &readable),
        )
        .unwrap();
        let r = read(&f, &mut record);
        let got = r
            .docs
            .iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("read once readable: {r:?}"));
        assert_eq!(got.doc["name"], "Readable Example");
        assert!(got.record.as_ref().unwrap().1.held.is_none());
        // A record held by this server before an update (its entry unchanged since).
        let rec = record.collections.get_mut(&f.id).unwrap();
        rec.docs.get_mut(&pk).unwrap().held = Some("a newer schema".into());
        record.retry.clear();
        let r = read(&f, &mut record);
        assert!(
            r.docs.iter().any(|d| d.id == p.id.0),
            "read again once this server reads it: {r:?}"
        );
    }

    /// Bug run 8 (I5): a set a reset (or a reread) couldn't list is listed again at the next
    /// pass: the reread kept, the place in the events not moved on.
    #[test]
    fn a_listing_that_fails_is_listed_again() {
        let f = fx();
        let mut record = Record::default();
        one_song(&f, &mut record, "Example Song");
        let rec = record.collections.get_mut(&f.id).unwrap();
        rec.parts.themes = "0000000000000000".into();
        record.seq = None;
        let r = read(&f, &mut record);
        assert!(
            r.problems.iter().any(|p| p.contains("listing set")),
            "{r:?}"
        );
        assert!(record.collections[&f.id].reread, "listed again");
        assert_eq!(record.seq, None, "the reset is done again");
    }

    /// Bug run 8 (I7): an entry's content file over [`MAX_CONTENT_FILE`] is never read: a
    /// problem says so.
    #[test]
    fn a_content_file_over_the_limit_is_not_read() {
        use crate::content_readback::MAX_CONTENT_FILE;
        let f = fx();
        let mut record = Record::default();
        one_song(&f, &mut record, "Example Song");
        let set = record.collections[&f.id].parts.presentations.clone();
        let mut big = serde_json::to_value(song("Big Example", None)).unwrap();
        big["padding"] = json!("x".repeat(MAX_CONTENT_FILE as usize + 1));
        let id: uuid::Uuid = big["id"].as_str().unwrap().parse().unwrap();
        let file = ContentFile::of(ContentFormat::Presentation, &big, BTreeMap::new()).unwrap();
        let w = ContentWrite::of(&file, "elsewhere", "Example Collection", None).unwrap();
        cs::make_entry(&f.lib, &set, &w).unwrap();
        let r = read(&f, &mut record);
        assert!(!r.docs.iter().any(|d| d.id == id), "not read");
        assert!(
            r.problems.iter().any(|p| p.contains("over the")),
            "{:?}",
            r.problems
        );
    }

    /// Bug run 8 (I8): after a reset whose list of deletes from elsewhere was full, a removal
    /// not in it can't be told from one made here by hand: it waits for a person, never
    /// published again nor trashed meanwhile; "theirs" puts it into the trash.
    #[test]
    fn after_a_full_list_of_deletes_a_removal_waits_for_a_person() {
        use crate::content_readback::{ReadPlan, removals};
        use crate::content_sets::Pending;
        use protocol::ChoiceTake;
        let f = fx();
        let mut record = Record::default();
        let (p, key, d) = one_song(&f, &mut record, "Example Song");
        cs::delete_entries(&f.lib, &d.set, std::slice::from_ref(&d.entry), true, false).unwrap();
        let mut pending = Pending::default();
        pending.removed.insert(d.entry.clone(), d.set.clone());
        let part_of: BTreeMap<String, (usize, Part)> = [(d.set.clone(), (0, Part::Presentations))]
            .into_iter()
            .collect();
        let cut: BTreeSet<CollectionId> = [f.id].into_iter().collect();
        let mut plan = ReadPlan::default();
        removals(
            &f.lib,
            &[input(&f)],
            &mut record,
            &pending,
            &BTreeSet::new(),
            &part_of,
            &cut,
            &mut plan,
        );
        assert!(plan.dropped.is_empty() && plan.trash.is_empty(), "{plan:?}");
        assert_eq!(plan.needs_choice, vec![(f.id, key.clone())]);
        let now = &record.collections[&f.id].docs[&key];
        assert!(now.needs_choice && now.gone_unknown, "{now:?}");
        let pass = run_pass(&f, &mut record, true, None);
        assert_eq!((pass.made, pass.changed), (0, 0), "{pass:?}");
        let again = crate::content_choices::settle_in(
            &f.lib,
            &mut record,
            f.id,
            Some(&input(&f)),
            EntryKind::Presentation,
            p.id.0,
            ChoiceTake::Theirs,
            || None,
        )
        .unwrap();
        assert!(again, "read back: the trash");
        let r = read(&f, &mut record);
        assert!(r.trash.iter().any(|t| t.key == key), "{r:?}");
    }

    /// Bug run 8 (O7): a shelf's set folder that can't be deleted (nor looked at) keeps its
    /// record (tried again, a problem said); one gone already is done.
    #[test]
    fn a_folder_delete_that_fails_keeps_its_record() {
        let f = fx();
        let shelf = Library {
            name: "Invented Songs".into(),
            ..Library::default()
        };
        put(&f.root, "library", shelf.id.0, &shelf);
        let mut record = Record::default();
        run_pass(&f, &mut record, true, None);
        let fr = record.collections[&f.id].folders[&library_folder_key(shelf.id.0)].clone();
        // Gone already: done.
        let gone = FolderRecord {
            id: "no-such-folder".into(),
            ..fr.clone()
        };
        assert_eq!(delete_set_folder(&f.lib, &gone, false), Ok(()));
        f.lib.stop();
        assert!(delete_set_folder(&f.lib, &fr, false).is_err(), "kept");
    }

    /// Bug run 8 (O8): a delete "everywhere" chosen for a document that is here again (undone
    /// before the pass took it): the choice goes, a later delete is here only unless chosen
    /// again.
    #[test]
    fn an_everywhere_choice_goes_when_its_document_is_back() {
        let f = fx();
        let mut record = Record::default();
        let (_, key, _) = one_song(&f, &mut record, "Example Song");
        record
            .collections
            .get_mut(&f.id)
            .unwrap()
            .everywhere
            .insert(key.clone());
        run_pass(&f, &mut record, false, None);
        assert!(
            record.collections[&f.id].everywhere.is_empty(),
            "{:?}",
            record.collections[&f.id].everywhere
        );
    }
}

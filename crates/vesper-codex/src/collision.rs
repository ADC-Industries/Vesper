//! The collision model of every import into a collection (Vesper packages, Send to, and the
//! importers of other programs' files): the single home of its rules.
//!
//! **Classes** ([`classify`]). Each incoming document is compared with the collection:
//!
//! - `identical`: the collection has its ID with the same content: left alone, silently;
//! - `new`: neither its ID nor (see below) its name is there: added;
//! - `conflict`: the collection has its ID with other content: the user chooses per item,
//!   `replace` (the collection's version goes to the document's history), `keepExisting`
//!   (default) or `keepBoth` (the incoming one gets a new ID and a name suffix);
//! - `sameName`: its ID isn't there, but a document of the same kind and name is (a
//!   presentation, a playlist, a library or a theme; names compared trimmed, ignoring case):
//!   `keepBoth` (default: added with a name suffix), `replace` (it takes the existing
//!   document's ID and replaces it) or `keepExisting` (skipped). A library defaults to
//!   `keepExisting`: the package's presentations go into the collection's library of that name.
//!
//! **Where.** Everything here compares with an [`Existing`]: a collection
//! ([`CollectionContent`]), or a server's own documents ([`BoxDocuments`]: its looks, masks and
//! audio inputs, which Import ▸ ProPresenter Library… sends to the server the user picks), with the same
//! classes and choices.
//!
//! **Content.** A playlist or presentation is compared as it would replace the collection's
//! one (keeping its folder or library and place, [`crate::writer::as_replacement`]). A media
//! asset is compared without what is the box's own (its location, status, probe, preparation
//! and relinks), and by its file's SHA-256 when both sides know it: the same picture packaged
//! elsewhere is `identical` here.
//!
//! **References** ([`resolve`]). An incoming document's ID can change: a `keepBoth` conflict
//! gets a new one, a `sameName` document chosen `replace` or `keepExisting` becomes the
//! existing one. Every incoming document's references follow (every UUID string equal to an
//! old ID is rewritten), so a kept-both playlist points at the kept-both presentation, and a
//! presentation of a merged library is in the collection's library. An `identical` document
//! isn't written, so the collection's own one keeps pointing where it did.
//!
//! **Re-imports** (a package from another program's library, `PackageManifest::origin`:
//! Import ▸ ProPresenter Library…). The collection records, per imported document, where it
//! came from (the program and the library) and two hashes at import ([`Baselines`],
//! `<collection>/imports.json`): the incoming document's and the one written here (placement
//! left out: a playlist's folder and place, a presentation's library and place, an asset's
//! box-own fields). A later import of the same documents compares both sides with them
//! ([`classify_with`]):
//!
//! - unchanged on both sides: `identical`, left alone silently;
//! - changed there, untouched here: `updated` (replaced; the version here goes to its history);
//! - edited here, unchanged there: `editedHere` (the version here is kept);
//! - changed on both sides: `conflict` (asked, with Replace all and Skip all);
//! - deleted here since: `deletedHere` (not brought back; `replace` restores it);
//! - removed from the other program since: not in the package, left alone here.
//!
//! What an import decided is remembered: a document kept beside one of the same name keeps its
//! ID and its suffix (`(ProPresenter)`, [`suffix_for`]); one that went into an existing
//! document (a merged library, a same-name `replace` or `keepExisting`, a `keepBoth` conflict's
//! copy) is mapped there again next time ([`Baselines::remap`]); a conflict answered
//! `keepExisting` is the program's version seen, so the next import keeps the one here
//! silently (`editedHere`).

use crate::data::CollectionContent;
use model::{AssetLocation, DocumentKind};
use protocol::{
    ApiError, CollisionChoice, ImportProgram, ImportSourceSummary, PackageDecision,
    PackageItemClass, PackageOrigin,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The name suffix a `keepBoth` document gets by default (`Song` → `Song (imported)`; taken:
/// `Song (imported 2)`). An importer passes its own (`(ProPresenter)`).
pub const DEFAULT_KEEP_BOTH_SUFFIX: &str = "(imported)";

/// Kinds that can be `sameName`.
pub const SAME_NAME_KINDS: &[DocumentKind] = &[
    DocumentKind::Library,
    DocumentKind::Presentation,
    DocumentKind::PlaylistNode,
    DocumentKind::Theme,
    DocumentKind::ClearGroup,
    DocumentKind::Macro,
    DocumentKind::Look,
    DocumentKind::Mask,
    DocumentKind::AudioInput,
];

/// What an import compares with: a collection, or a server's own documents
/// ([`BoxDocuments`]).
pub trait Existing {
    /// Whether it has `kind` `id`: `Some(true)` with the same content as incoming `v`,
    /// `Some(false)` with other content, `None` not at all. `asset_sha`: an incoming media
    /// asset's file's SHA-256, when known.
    fn compare(
        &self,
        kind: DocumentKind,
        id: uuid::Uuid,
        v: &Value,
        asset_sha: Option<&str>,
    ) -> Option<bool>;
    /// Its documents of the [`SAME_NAME_KINDS`] (kind, ID, name), playlists only (not
    /// folders).
    fn named(&self) -> Vec<(DocumentKind, uuid::Uuid, String)>;
    /// Every name it has, by kind (a `keepBoth` suffix avoids them).
    fn taken(&self) -> Vec<(DocumentKind, String)>;
}

impl Existing for CollectionContent {
    fn compare(
        &self,
        kind: DocumentKind,
        id: uuid::Uuid,
        v: &Value,
        asset_sha: Option<&str>,
    ) -> Option<bool> {
        crate::writer::current_revision(self, kind, id)?;
        Some(same_content(self, kind, id, v, asset_sha))
    }

    fn named(&self) -> Vec<(DocumentKind, uuid::Uuid, String)> {
        let mut out = Vec::new();
        for l in self.libraries.values() {
            out.push((DocumentKind::Library, l.id.0, l.name.clone()));
        }
        for p in self.presentations.iter() {
            out.push((DocumentKind::Presentation, p.id.0, p.name.clone()));
        }
        for p in self.playlists.values() {
            if matches!(p.kind, model::PlaylistNodeKind::Playlist { .. }) {
                out.push((DocumentKind::PlaylistNode, p.id.0, p.name.clone()));
            }
        }
        for t in self.themes.values() {
            out.push((DocumentKind::Theme, t.id.0, t.name.clone()));
        }
        for g in self.clear_groups.iter() {
            out.push((DocumentKind::ClearGroup, g.id.0, g.name.clone()));
        }
        for m in self.macros.iter() {
            out.push((DocumentKind::Macro, m.id.0, m.name.clone()));
        }
        out
    }

    fn taken(&self) -> Vec<(DocumentKind, String)> {
        let mut out: Vec<(DocumentKind, String)> =
            self.named().into_iter().map(|(k, _, n)| (k, n)).collect();
        // (Folders' names too: a kept-both playlist avoids them.)
        for p in self.playlists.values() {
            out.push((DocumentKind::PlaylistNode, p.name.clone()));
        }
        for x in self.assets.values() {
            out.push((DocumentKind::MediaAsset, x.name.clone()));
        }
        for x in self.global_groups.iter() {
            out.push((DocumentKind::GlobalGroup, x.name.clone()));
        }
        for x in self.media_bins.iter() {
            out.push((DocumentKind::MediaBin, x.name.clone()));
        }
        out
    }
}

/// A server's own documents an import compares with: its looks, masks and audio inputs (each
/// server has its own; Import ▸ ProPresenter Library… sends the program's there).
#[derive(Clone, Copy, Debug)]
pub struct BoxDocuments<'a> {
    /// Its looks.
    pub looks: &'a [model::Look],
    /// Its masks.
    pub masks: &'a [model::Mask],
    /// Its audio inputs.
    pub audio_inputs: &'a [model::AudioInput],
}

impl Existing for BoxDocuments<'_> {
    fn compare(
        &self,
        kind: DocumentKind,
        id: uuid::Uuid,
        v: &Value,
        _: Option<&str>,
    ) -> Option<bool> {
        let cur = match kind {
            DocumentKind::Look => serde_json::to_value(self.looks.iter().find(|l| l.id.0 == id)?),
            DocumentKind::Mask => serde_json::to_value(self.masks.iter().find(|m| m.id.0 == id)?),
            DocumentKind::AudioInput => {
                serde_json::to_value(self.audio_inputs.iter().find(|a| a.id.0 == id)?)
            }
            _ => return None,
        }
        .ok()?;
        Some(import_hash(kind, &cur).is_some() && import_hash(kind, &cur) == import_hash(kind, v))
    }

    fn named(&self) -> Vec<(DocumentKind, uuid::Uuid, String)> {
        let looks = self
            .looks
            .iter()
            .map(|l| (DocumentKind::Look, l.id.0, l.name.clone()));
        let masks = self
            .masks
            .iter()
            .map(|m| (DocumentKind::Mask, m.id.0, m.name.clone()));
        let inputs = self
            .audio_inputs
            .iter()
            .map(|a| (DocumentKind::AudioInput, a.id.0, a.name.clone()));
        looks.chain(masks).chain(inputs).collect()
    }

    fn taken(&self) -> Vec<(DocumentKind, String)> {
        self.named().into_iter().map(|(k, _, n)| (k, n)).collect()
    }
}

/// One incoming document, classified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Classified {
    /// Kind.
    pub kind: DocumentKind,
    /// Its ID (in the package).
    pub id: uuid::Uuid,
    /// Its name.
    pub name: String,
    /// Its class.
    pub class: PackageItemClass,
    /// `sameName`: the collection's document (ID, name).
    pub existing: Option<(uuid::Uuid, String)>,
}

impl Classified {
    /// What an apply does without a decision (`conflict`, `sameName`).
    pub fn default_choice(&self) -> Option<CollisionChoice> {
        default_choice(self.kind, self.class)
    }
}

/// The class default: `conflict` keeps the collection's own, `sameName` keeps both (a library:
/// the collection's own), `deletedHere` isn't restored.
pub fn default_choice(kind: DocumentKind, class: PackageItemClass) -> Option<CollisionChoice> {
    match class {
        PackageItemClass::Conflict | PackageItemClass::DeletedHere => {
            Some(CollisionChoice::KeepExisting)
        }
        PackageItemClass::SameName if kind == DocumentKind::Library => {
            Some(CollisionChoice::KeepExisting)
        }
        PackageItemClass::SameName => Some(CollisionChoice::KeepBoth),
        _ => None,
    }
}

fn id_of(v: &Value) -> Option<uuid::Uuid> {
    v.get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
}

fn name_of(v: &Value) -> String {
    v.get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// A playlist node that is a playlist (not a folder).
fn is_playlist(v: &Value) -> bool {
    serde_json::from_value::<model::PlaylistNode>(v.clone())
        .is_ok_and(|p| matches!(p.kind, model::PlaylistNodeKind::Playlist { .. }))
}

/// The SHA-256 of an asset's file, when its location names it.
fn location_sha(l: &AssetLocation) -> Option<&str> {
    match l {
        AssetLocation::Library { sha256, .. } | AssetLocation::Managed { sha256, .. }
            if crate::blobs::is_sha256(sha256) =>
        {
            Some(sha256)
        }
        _ => None,
    }
}

/// An asset without what is its box's own.
fn portable_asset(mut a: model::MediaAsset) -> Value {
    a.location = AssetLocation::default();
    a.status = Default::default();
    a.checked_at = None;
    a.relinks.clear();
    a.probe = None;
    a.prep = None;
    a.schema_version = 0;
    serde_json::to_value(&a).unwrap_or(Value::Null)
}

/// Whether incoming `v` (of `kind`, ID in `c`) has the content `c` has. `asset_sha`: an
/// incoming asset's file's SHA-256 (from its package), when known.
fn same_content(
    c: &CollectionContent,
    kind: DocumentKind,
    id: uuid::Uuid,
    v: &Value,
    asset_sha: Option<&str>,
) -> bool {
    if kind == DocumentKind::MediaAsset {
        let Some(cur) = c.assets.get(&model::MediaAssetId(id)) else {
            return false;
        };
        let Ok(inc) = serde_json::from_value::<model::MediaAsset>(v.clone()) else {
            return false;
        };
        let incoming_sha = asset_sha.or_else(|| location_sha(&inc.location));
        if let (Some(a), Some(b)) = (location_sha(&cur.location), incoming_sha)
            && a != b
        {
            return false;
        }
        return portable_asset(cur.clone()) == portable_asset(inc);
    }
    let Some(cur) = crate::writer::current_revision(c, kind, id) else {
        return false;
    };
    crate::writer::doc_revision(kind, &crate::writer::as_replacement(c, kind, v)).as_deref()
        == Some(cur.as_str())
}

/// The target's documents of a `sameName` kind by name (lowercase), each with its ID and
/// name, leaving out `except` (IDs the package has: those compare by ID). The first by ID
/// when several share a name.
fn names(
    c: &dyn Existing,
    except: &HashSet<uuid::Uuid>,
) -> HashMap<(DocumentKind, String), (uuid::Uuid, String)> {
    let mut out: HashMap<(DocumentKind, String), (uuid::Uuid, String)> = HashMap::new();
    for (kind, id, name) in c.named() {
        if except.contains(&id) || name.trim().is_empty() {
            continue;
        }
        let e = out
            .entry((kind, name_key(&name)))
            .or_insert((id, name.clone()));
        if id < e.0 {
            *e = (id, name);
        }
    }
    out
}

/// Every incoming document classified against `c` (`None`: a new collection, everything
/// `new`). `asset_sha`: each incoming media asset's file's SHA-256, by asset ID.
pub fn classify(
    c: Option<&dyn Existing>,
    docs: &[(DocumentKind, Value)],
    asset_sha: &HashMap<uuid::Uuid, String>,
) -> Vec<Classified> {
    let ids: HashSet<uuid::Uuid> = docs.iter().filter_map(|(_, v)| id_of(v)).collect();
    let by_name = c.map(|c| names(c, &ids)).unwrap_or_default();
    docs.iter()
        .filter_map(|(kind, v)| {
            let id = id_of(v)?;
            let name = name_of(v);
            let compared =
                c.and_then(|c| c.compare(*kind, id, v, asset_sha.get(&id).map(String::as_str)));
            let (class, existing) = match (c, compared) {
                (None, _) => (PackageItemClass::New, None),
                (Some(_), Some(true)) => (PackageItemClass::Identical, None),
                (Some(_), Some(false)) => (PackageItemClass::Conflict, None),
                (Some(_), None) => {
                    let named = SAME_NAME_KINDS.contains(kind)
                        && (*kind != DocumentKind::PlaylistNode || is_playlist(v));
                    match by_name.get(&(*kind, name_key(&name))).filter(|_| named) {
                        Some(e) => (PackageItemClass::SameName, Some(e.clone())),
                        None => (PackageItemClass::New, None),
                    }
                }
            };
            Some(Classified {
                kind: *kind,
                id,
                name,
                class,
                existing,
            })
        })
        .collect()
}

/// The user's choices for an apply: per item (kind, ID in the package), then for every
/// `conflict` and every `sameName` left, then the class default.
#[derive(Clone, Debug, Default)]
pub struct Decisions {
    /// Per item.
    pub items: HashMap<(DocumentKind, uuid::Uuid), CollisionChoice>,
    /// Every conflict without its own.
    pub conflicts: Option<CollisionChoice>,
    /// Every same-name document without its own.
    pub same_name: Option<CollisionChoice>,
}

impl Decisions {
    /// From the wire, checked against the package's documents (`docs`): a decision for a
    /// document it lacks is refused (`400` with `field` `decisions`).
    pub fn from_wire(
        items: &[PackageDecision],
        conflicts: Option<CollisionChoice>,
        same_name: Option<CollisionChoice>,
        docs: &[(DocumentKind, Value)],
    ) -> Result<Decisions, ApiError> {
        let known: HashSet<(DocumentKind, uuid::Uuid)> = docs
            .iter()
            .filter_map(|(k, v)| Some((*k, id_of(v)?)))
            .collect();
        let mut out = Decisions {
            conflicts,
            same_name,
            ..Default::default()
        };
        for d in items {
            let id = d.id.parse::<uuid::Uuid>().ok();
            match id.filter(|id| known.contains(&(d.kind, *id))) {
                Some(id) => {
                    out.items.insert((d.kind, id), d.choice);
                }
                None => {
                    return Err(ApiError::invalid(
                        "decisions",
                        format!("the package has no {:?} {}", d.kind, d.id),
                    ));
                }
            }
        }
        Ok(out)
    }

    fn choice(&self, c: &Classified) -> Option<CollisionChoice> {
        let bulk = match c.class {
            PackageItemClass::Conflict => self.conflicts,
            PackageItemClass::SameName => self.same_name,
            PackageItemClass::DeletedHere => None,
            _ => return None,
        };
        self.items
            .get(&(c.kind, c.id))
            .copied()
            .or(bulk)
            .or_else(|| c.default_choice())
    }
}

/// What an import writes, and what it leaves.
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    /// The documents to write (each added, or replacing the collection's one with its ID),
    /// in the incoming order, references rewritten.
    pub docs: Vec<(DocumentKind, Value)>,
    /// `identical` documents left alone.
    pub identical: u32,
    /// `conflict` and `sameName` documents whose collection's one was kept.
    pub kept: u32,
    /// `keepBoth` documents (kind, ID as written).
    pub kept_both: Vec<(DocumentKind, uuid::Uuid)>,
    /// Incoming IDs that changed (old → new).
    pub remap: HashMap<uuid::Uuid, uuid::Uuid>,
    /// `sameName` libraries kept: the collection's library's name (the package's
    /// presentations went into it).
    pub merged_libraries: Vec<String>,
    /// `updated` documents written (kind, ID).
    pub updated: Vec<(DocumentKind, uuid::Uuid)>,
    /// `editedHere` documents kept.
    pub kept_here: u32,
    /// `deletedHere` documents left deleted.
    pub not_restored: u32,
    /// What a re-import records ([`Baselines::record`]), one per incoming document.
    pub outcomes: Vec<Outcome>,
}

/// What became of one incoming document (for [`Baselines::record`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Kind.
    pub kind: DocumentKind,
    /// Its ID as it came (after [`Baselines::remap`]).
    pub incoming: uuid::Uuid,
    /// The collection's document it is now (its own ID, a new one, or the existing one's).
    pub id: uuid::Uuid,
    /// How it is recorded.
    pub how: Recorded,
}

/// How an [`Outcome`] is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    /// Written, or the same as the collection's: both hashes recorded anew.
    Both,
    /// The program's version seen, the collection's kept: the incoming hash recorded (the
    /// collection's stays, or is taken now when there was none).
    Seen,
    /// Nothing recorded (kept as it is: edited here, deleted here).
    Nothing,
}

/// `name` with `suffix` ("Song (imported)"), numbered when that is taken too ("Song
/// (imported 2)"); `taken` holds lowercase names and gets the result.
pub fn suffixed(name: &str, suffix: &str, taken: &mut HashSet<String>) -> String {
    let base = name.trim();
    let suffix = suffix.trim();
    let mut n = 1;
    loop {
        let s = match (n, suffix.strip_suffix(')')) {
            (1, _) => format!("{base} {suffix}"),
            (_, Some(open)) => format!("{base} {open} {n})"),
            (_, None) => format!("{base} {suffix} {n}"),
        };
        if taken.insert(name_key(&s)) {
            return s;
        }
        n += 1;
    }
}

/// Rewrites every UUID string of `v` found in `remap`.
pub fn remap_ids(v: &mut Value, remap: &HashMap<uuid::Uuid, uuid::Uuid>) {
    match v {
        Value::String(s) if s.len() == 36 => {
            if let Some(to) = s.parse().ok().and_then(|u| remap.get(&u)) {
                *s = to.to_string();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| remap_ids(x, remap)),
        Value::Object(o) => o.values_mut().for_each(|x| remap_ids(x, remap)),
        _ => {}
    }
}

/// The plan of an import: `docs` classified (`classes`, from [`classify`] in the same order)
/// with `decisions` applied, against `c` (the collection's names, for the suffixes). `suffix`:
/// a `keepBoth` document's ([`DEFAULT_KEEP_BOTH_SUFFIX`]).
pub fn resolve(
    docs: Vec<(DocumentKind, Value)>,
    classes: &[Classified],
    decisions: &Decisions,
    c: Option<&dyn Existing>,
    suffix: &str,
) -> Resolved {
    let class_of: HashMap<(DocumentKind, uuid::Uuid), &Classified> =
        classes.iter().map(|x| ((x.kind, x.id), x)).collect();
    // Names taken per kind (the target's and the package's), for the suffixes.
    let mut taken: HashMap<DocumentKind, HashSet<String>> = HashMap::new();
    if let Some(c) = c {
        for (k, n) in c.taken() {
            taken.entry(k).or_default().insert(name_key(&n));
        }
    }
    for (k, v) in &docs {
        taken.entry(*k).or_default().insert(name_key(&name_of(v)));
    }
    let mut out = Resolved::default();
    // Existing documents a same-name `replace` took already (a second one keeps both).
    let mut replaced: HashSet<uuid::Uuid> = HashSet::new();
    let mut write: Vec<(DocumentKind, Value)> = Vec::new();
    for (kind, mut v) in docs {
        let Some(id) = id_of(&v) else { continue };
        let Some(cl) = class_of.get(&(kind, id)) else {
            continue;
        };
        let mut keep_both = |v: &mut Value, new_id: Option<uuid::Uuid>, out: &mut Resolved| {
            let id = match new_id {
                Some(n) => {
                    out.remap.insert(id, n);
                    n
                }
                None => id,
            };
            let name = name_of(v);
            if !name.is_empty() {
                let t = taken.entry(kind).or_default();
                v["name"] = Value::String(suffixed(&name, suffix, t));
            }
            out.kept_both.push((kind, id));
        };
        let outcome = |id_now: uuid::Uuid, how: Recorded| Outcome {
            kind,
            incoming: id,
            id: id_now,
            how,
        };
        match (cl.class, decisions.choice(cl)) {
            (PackageItemClass::New, _) => {
                out.outcomes.push(outcome(id, Recorded::Both));
                write.push((kind, v));
            }
            (PackageItemClass::Identical, _) => {
                out.outcomes.push(outcome(id, Recorded::Both));
                out.identical += 1;
            }
            (PackageItemClass::Updated, _) => {
                out.outcomes.push(outcome(id, Recorded::Both));
                out.updated.push((kind, id));
                write.push((kind, v));
            }
            (PackageItemClass::EditedHere, _) => {
                out.outcomes.push(outcome(id, Recorded::Nothing));
                out.kept_here += 1;
            }
            (PackageItemClass::DeletedHere, Some(CollisionChoice::Replace)) => {
                out.outcomes.push(outcome(id, Recorded::Both));
                write.push((kind, v));
            }
            (PackageItemClass::DeletedHere, _) => {
                out.outcomes.push(outcome(id, Recorded::Nothing));
                out.not_restored += 1;
            }
            (PackageItemClass::Conflict, Some(CollisionChoice::Replace)) => {
                out.outcomes.push(outcome(id, Recorded::Both));
                write.push((kind, v));
            }
            (PackageItemClass::Conflict, Some(CollisionChoice::KeepBoth)) => {
                let new_id = uuid::Uuid::new_v4();
                out.outcomes.push(outcome(new_id, Recorded::Both));
                keep_both(&mut v, Some(new_id), &mut out);
                write.push((kind, v));
            }
            (PackageItemClass::Conflict, _) => {
                out.outcomes.push(outcome(id, Recorded::Seen));
                out.kept += 1;
            }
            (PackageItemClass::SameName, choice) => {
                let (eid, ename) = cl.existing.clone().unwrap_or((id, String::new()));
                match choice {
                    Some(CollisionChoice::Replace) if replaced.insert(eid) => {
                        out.outcomes.push(outcome(eid, Recorded::Both));
                        out.remap.insert(id, eid);
                        write.push((kind, v));
                    }
                    Some(CollisionChoice::KeepExisting) => {
                        out.outcomes.push(outcome(eid, Recorded::Seen));
                        out.remap.insert(id, eid);
                        out.kept += 1;
                        if kind == DocumentKind::Library {
                            out.merged_libraries.push(ename);
                        }
                    }
                    _ => {
                        out.outcomes.push(outcome(id, Recorded::Both));
                        keep_both(&mut v, None, &mut out);
                        write.push((kind, v));
                    }
                }
            }
        }
    }
    for (_, v) in write.iter_mut() {
        remap_ids(v, &out.remap);
    }
    out.docs = write;
    out
}

/// The `keepBoth` suffix of an import: the program's name for a package from another program's
/// library ("Song (ProPresenter)"), else [`DEFAULT_KEEP_BOTH_SUFFIX`].
pub fn suffix_for(origin: Option<&PackageOrigin>) -> String {
    match origin {
        Some(o) => format!("({})", o.program.label()),
        None => DEFAULT_KEEP_BOTH_SUFFIX.to_string(),
    }
}

/// Fields of a document's place, times and use, not its content: a re-import compares without
/// them (showing a song changes when it was last used, on either side; a copy made elsewhere
/// has its own times).
const PLACEMENT: &[&str] = &[
    "library",
    "sortKey",
    "parent",
    "schemaVersion",
    "createdAt",
    "modifiedAt",
    "lastUsedAt",
];

/// A document as its kind's model reads it (defaults filled, unknown fields gone).
fn typed(kind: DocumentKind, v: &Value) -> Option<Value> {
    fn r<T: serde::de::DeserializeOwned + Serialize>(v: &Value) -> Option<Value> {
        serde_json::from_value::<T>(v.clone())
            .ok()
            .and_then(|d| serde_json::to_value(d).ok())
    }
    match kind {
        DocumentKind::Library => r::<model::Library>(v),
        DocumentKind::Presentation => r::<model::Presentation>(v),
        DocumentKind::PlaylistNode => r::<model::PlaylistNode>(v),
        DocumentKind::Theme => r::<model::Theme>(v),
        DocumentKind::MediaAsset => serde_json::from_value::<model::MediaAsset>(v.clone())
            .ok()
            .map(portable_asset),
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
        DocumentKind::Look => r::<model::Look>(v),
        DocumentKind::Mask => r::<model::Mask>(v),
        DocumentKind::AudioInput => r::<model::AudioInput>(v),
        _ => None,
    }
}

/// A document's content hash for re-imports: as its model reads it, without its place
/// ([`PLACEMENT`]) and, for a media asset, without what is its box's own.
pub fn import_hash(kind: DocumentKind, v: &Value) -> Option<String> {
    let mut t = typed(kind, v)?;
    if let Value::Object(o) = &mut t {
        for k in PLACEMENT {
            o.remove(*k);
        }
    }
    Some(vesper_core::change::revision(&t))
}

/// The collection's document of `kind` and `id`, as stored.
pub fn current_value(c: &CollectionContent, kind: DocumentKind, id: uuid::Uuid) -> Option<Value> {
    fn v<T: Serialize>(d: &T) -> Option<Value> {
        serde_json::to_value(d).ok()
    }
    match kind {
        DocumentKind::Library => c.libraries.get(&model::LibraryId(id)).and_then(v),
        DocumentKind::Presentation => c.presentation(model::PresentationId(id)).and_then(v),
        DocumentKind::PlaylistNode => c.playlists.get(&model::PlaylistId(id)).and_then(v),
        DocumentKind::Theme => c.themes.get(&model::ThemeId(id)).and_then(v),
        DocumentKind::MediaAsset => c.assets.get(&model::MediaAssetId(id)).and_then(v),
        DocumentKind::MediaBin => c.media_bins.iter().find(|b| b.id.0 == id).and_then(v),
        DocumentKind::GlobalGroup => c.global_groups.iter().find(|g| g.id.0 == id).and_then(v),
        DocumentKind::Timer => c.timers.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::Message => c.messages.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::Prop => c.props.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::StageLayout => c.stage_layouts.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::ClearGroup => c.clear_groups.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::Macro => c.macros.iter().find(|d| d.id.0 == id).and_then(v),
        DocumentKind::TranseptScene => c
            .transept_scenes
            .iter()
            .find(|d| model::Document::id(*d) == id)
            .and_then(v),
        DocumentKind::TranseptTitle => c
            .transept_titles
            .iter()
            .find(|d| model::Document::id(*d) == id)
            .and_then(v),
        _ => None,
    }
}

/// One document a collection took from another program's library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Baseline {
    /// Kind.
    pub kind: DocumentKind,
    /// The collection's document.
    pub id: uuid::Uuid,
    /// Its ID in the program's library, when it went into another document here (a merged
    /// library, a same-name replace or skip, a kept-both conflict's copy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<uuid::Uuid>,
    /// The program.
    pub program: ImportProgram,
    /// The library's identity.
    pub library: String,
    /// The library's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub library_name: String,
    /// [`import_hash`] of the incoming document at the last import.
    pub incoming: String,
    /// [`import_hash`] of the collection's document right after it.
    pub here: String,
    /// When (RFC 3339 UTC).
    pub at: String,
}

/// `<collection>/imports.json`: the documents a collection took from other programs'
/// libraries ([`Baseline`]), the base of re-imports (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Baselines {
    /// Format version (1).
    #[serde(default)]
    pub version: u32,
    /// By (kind, the collection's ID).
    #[serde(with = "baseline_list")]
    pub documents: HashMap<(DocumentKind, uuid::Uuid), Baseline>,
}

mod baseline_list {
    //! Written as a list.
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        m: &HashMap<(DocumentKind, uuid::Uuid), Baseline>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut v: Vec<&Baseline> = m.values().collect();
        v.sort_by_key(|b| (vesper_package::kind_dir(b.kind), b.id));
        s.collect_seq(v)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<HashMap<(DocumentKind, uuid::Uuid), Baseline>, D::Error> {
        let v: Vec<Baseline> = Vec::deserialize(d)?;
        Ok(v.into_iter().map(|b| ((b.kind, b.id), b)).collect())
    }
}

impl Baselines {
    /// `<collection>/imports.json`.
    pub fn path(collection_dir: &Path) -> PathBuf {
        collection_dir.join("imports.json")
    }

    /// The recorded baselines (none when missing or unreadable).
    pub fn load(collection_dir: &Path) -> Baselines {
        std::fs::read(Self::path(collection_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes them.
    pub fn save(&self, collection_dir: &Path) -> std::io::Result<()> {
        let mut me = self.clone();
        me.version = 1;
        let bytes = serde_json::to_vec_pretty(&me).map_err(std::io::Error::other)?;
        vesper_core::fs::write_atomic(&Self::path(collection_dir), &bytes)
    }

    /// The incoming IDs that became another document here (source ID → the collection's).
    pub fn remap(&self) -> HashMap<uuid::Uuid, uuid::Uuid> {
        self.documents
            .values()
            .filter_map(|b| Some((b.source_id?, b.id)))
            .collect()
    }

    /// The libraries recorded, each with its documents and last import (newest first).
    pub fn sources(&self) -> Vec<ImportSourceSummary> {
        let mut by: BTreeMap<(String, String), ImportSourceSummary> = BTreeMap::new();
        for b in self.documents.values() {
            let key = (format!("{:?}", b.program), b.library.clone());
            let e = by.entry(key).or_insert_with(|| ImportSourceSummary {
                program: b.program,
                library: b.library.clone(),
                name: b.library_name.clone(),
                documents: 0,
                last_import: String::new(),
            });
            e.documents += 1;
            if b.at > e.last_import {
                e.last_import = b.at.clone();
                if !b.library_name.is_empty() {
                    e.name = b.library_name.clone();
                }
            }
        }
        let mut v: Vec<_> = by.into_values().collect();
        v.sort_by(|a, b| b.last_import.cmp(&a.last_import));
        v
    }

    /// Records an import's outcomes (`plan`'s): `docs` the incoming documents (as classified,
    /// after [`Baselines::remap`]), `remapped` their IDs before it (the collection's → the
    /// program's), `after` the collection once written, `skipped` the documents the writer
    /// refused (kind, ID as written: nothing recorded for them).
    pub fn record(
        &mut self,
        origin: &PackageOrigin,
        docs: &[(DocumentKind, Value)],
        plan: &Resolved,
        remapped: &HashMap<uuid::Uuid, uuid::Uuid>,
        after: &CollectionContent,
        skipped: &HashSet<(DocumentKind, uuid::Uuid)>,
    ) {
        let at = crate::auth::rfc3339(std::time::SystemTime::now(), true);
        let incoming: HashMap<(DocumentKind, uuid::Uuid), &Value> = docs
            .iter()
            .filter_map(|(k, v)| Some(((*k, id_of(v)?), v)))
            .collect();
        for o in &plan.outcomes {
            if o.how == Recorded::Nothing || skipped.contains(&(o.kind, o.id)) {
                continue;
            }
            let Some(v) = incoming.get(&(o.kind, o.incoming)) else {
                continue;
            };
            // As the next import will see it: mapped where this one put it (the IDs this
            // import changed are mapped again then, [`Baselines::remap`]).
            let mut mapped = (*v).clone();
            remap_ids(&mut mapped, &plan.remap);
            let Some(h_in) = import_hash(o.kind, &mapped) else {
                continue;
            };
            let here = current_value(after, o.kind, o.id).and_then(|c| import_hash(o.kind, &c));
            let Some(here) = here else { continue };
            // The program's ID: as it came (before an earlier import's mapping).
            let source = remapped.get(&o.incoming).copied().unwrap_or(o.incoming);
            let key = (o.kind, o.id);
            let kept_here = match (o.how, self.documents.get(&key)) {
                (Recorded::Seen, Some(b)) => b.here.clone(),
                _ => here,
            };
            self.documents.insert(
                key,
                Baseline {
                    kind: o.kind,
                    id: o.id,
                    source_id: (source != o.id).then_some(source),
                    program: origin.program,
                    library: origin.library.clone(),
                    library_name: origin.name.clone(),
                    incoming: h_in,
                    here: kept_here,
                    at: at.clone(),
                },
            );
        }
    }
}

/// Every incoming document classified against `c` ([`classify`]), then, for a re-import
/// (`baselines`: what the collection recorded of earlier imports; the documents already
/// mapped with [`Baselines::remap`]), each one the collection took before compared on both
/// sides (module docs).
pub fn classify_with(
    c: Option<&CollectionContent>,
    docs: &[(DocumentKind, Value)],
    asset_sha: &HashMap<uuid::Uuid, String>,
    baselines: Option<&Baselines>,
) -> Vec<Classified> {
    let mut out = classify(c.map(|c| c as &dyn Existing), docs, asset_sha);
    let (Some(c), Some(b)) = (c, baselines) else {
        return out;
    };
    let by_id: HashMap<(DocumentKind, uuid::Uuid), &Value> = docs
        .iter()
        .filter_map(|(k, v)| Some(((*k, id_of(v)?), v)))
        .collect();
    for x in &mut out {
        let Some(base) = b.documents.get(&(x.kind, x.id)) else {
            continue;
        };
        x.class = match x.class {
            PackageItemClass::New | PackageItemClass::SameName => {
                x.existing = None;
                PackageItemClass::DeletedHere
            }
            PackageItemClass::Conflict => {
                let theirs = by_id
                    .get(&(x.kind, x.id))
                    .and_then(|v| import_hash(x.kind, v));
                let ours = current_value(c, x.kind, x.id).and_then(|v| import_hash(x.kind, &v));
                let changed_there = theirs.as_deref() != Some(base.incoming.as_str());
                let changed_here = ours.as_deref() != Some(base.here.as_str());
                match (changed_there, changed_here) {
                    (true, false) => PackageItemClass::Updated,
                    (false, true) => PackageItemClass::EditedHere,
                    (true, true) => PackageItemClass::Conflict,
                    // Only what a comparison leaves out differs: nothing to do.
                    (false, false) => PackageItemClass::Identical,
                }
            }
            other => other,
        };
    }
    out
}

/// A re-import's documents mapped where earlier imports put them ([`Baselines::remap`]: every
/// UUID string, IDs and references), with the map applied (the collection's ID → the
/// program's) for [`Baselines::record`]. Media assets' file SHA-256s follow their IDs.
pub fn remap_incoming(
    docs: &mut [(DocumentKind, Value)],
    asset_sha: &mut HashMap<uuid::Uuid, String>,
    baselines: &Baselines,
) -> HashMap<uuid::Uuid, uuid::Uuid> {
    let map = baselines.remap();
    if map.is_empty() {
        return HashMap::new();
    }
    let present: HashSet<uuid::Uuid> = docs.iter().filter_map(|(_, v)| id_of(v)).collect();
    for (_, v) in docs.iter_mut() {
        remap_ids(v, &map);
    }
    let shas: Vec<(uuid::Uuid, String)> = asset_sha.drain().collect();
    for (id, sha) in shas {
        asset_sha.insert(map.get(&id).copied().unwrap_or(id), sha);
    }
    map.into_iter()
        .filter(|(from, _)| present.contains(from))
        .map(|(from, to)| (to, from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::ContentChange;
    use protocol::PackageItemClass as C;
    use serde_json::json;
    use std::sync::Arc;

    /// An empty collection with `change` in it.
    fn content(change: ContentChange) -> (CollectionContent, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codex-collision-{}", uuid::Uuid::new_v4()));
        let col = dir.join("collection");
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        let d = crate::data::ShowData::load_from(
            &dir,
            &col,
            dir.join("blobs"),
            crate::library::MediaLibrary::detached(),
        )
        .unwrap();
        (d.content.with_change(&change), dir)
    }

    fn library(name: &str) -> model::Library {
        model::Library {
            id: model::LibraryId(uuid::Uuid::new_v4()),
            name: name.into(),
            ..Default::default()
        }
    }

    fn song(name: &str, lib: &model::Library) -> model::Presentation {
        model::Presentation {
            id: model::PresentationId(uuid::Uuid::new_v4()),
            name: name.into(),
            library: Some(lib.id),
            ..Default::default()
        }
    }

    fn playlist(name: &str, songs: &[&model::Presentation]) -> Value {
        let items: Vec<Value> = songs
            .iter()
            .map(|s| {
                json!({"id": uuid::Uuid::new_v4(),
                    "kind": {"type": "presentation", "presentation": {"id": s.id.0}}})
            })
            .collect();
        let mut v = serde_json::to_value(model::PlaylistNode {
            id: model::PlaylistId(uuid::Uuid::new_v4()),
            name: name.into(),
            kind: model::PlaylistNodeKind::Playlist {
                purpose: Default::default(),
                items: Vec::new(),
            },
            ..Default::default()
        })
        .unwrap();
        // (An empty service playlist is the default kind, left out when written.)
        v["kind"] = json!({"type": "playlist", "items": items});
        // Round trip: the playlist as the model reads it.
        let p: model::PlaylistNode = serde_json::from_value(v).unwrap();
        serde_json::to_value(p).unwrap()
    }

    fn v<T: serde::Serialize>(d: &T) -> Value {
        serde_json::to_value(d).unwrap()
    }

    fn class(cs: &[Classified], id: uuid::Uuid) -> C {
        cs.iter().find(|c| c.id == id).unwrap().class
    }

    fn refs(v: &Value) -> Vec<String> {
        let mut s = HashSet::new();
        crate::package::uuids(v, &mut s);
        s.into_iter().map(|u| u.to_string()).collect()
    }

    #[test]
    fn clear_groups_and_macros_compare_by_id_and_name() {
        let (c, dir) = content(ContentChange::default());
        let clear = model::ClearGroup::clear_all();
        let walk_in = model::Macro {
            name: "Walk-in".into(),
            ..Default::default()
        };
        let c = c.with_actions(Some(vec![walk_in.clone()]), Some(vec![clear.clone()]));
        // The program's own "Clear All" (another ID) and an edited copy of the macro.
        let theirs = model::ClearGroup::clear_all();
        let mut edited = walk_in.clone();
        edited.run_on_startup = true;
        let other = model::Macro {
            name: "Lights".into(),
            ..Default::default()
        };
        let docs = vec![
            (DocumentKind::ClearGroup, v(&theirs)),
            (DocumentKind::Macro, v(&edited)),
            (DocumentKind::Macro, v(&other)),
        ];
        let cs = classify(Some(&c), &docs, &HashMap::new());
        assert_eq!(class(&cs, theirs.id.0), C::SameName);
        assert_eq!(cs[0].existing.as_ref().unwrap().0, clear.id.0);
        assert_eq!(class(&cs, walk_in.id.0), C::Conflict);
        assert_eq!(class(&cs, other.id.0), C::New);
        // Kept both: suffixed; a re-import's hashes cover both kinds.
        let r = resolve(
            docs.clone(),
            &cs,
            &Decisions::default(),
            Some(&c),
            "(ProPresenter)",
        );
        assert_eq!(r.docs[0].1["name"], "Clear All (ProPresenter)");
        assert!(import_hash(DocumentKind::Macro, &v(&edited)).is_some());
        assert!(current_value(&c, DocumentKind::ClearGroup, clear.id.0).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_servers_looks_and_masks_are_a_target_too() {
        let screen = model::ScreenId::new();
        let mask = model::Mask {
            name: "Logo".into(),
            sort_key: "a".into(),
            ..Default::default()
        };
        let look = model::Look {
            name: "Lyrics".into(),
            sort_key: "b".into(),
            screens: vec![model::ScreenLook {
                screen,
                mask: Some(mask.id),
                ..Default::default()
            }],
            ..Default::default()
        };
        let (looks, masks) = (vec![look.clone()], vec![mask.clone()]);
        let inputs = vec![model::AudioInput {
            name: "Pulpit mic".into(),
            sort_key: "a".into(),
            ..Default::default()
        }];
        let t = BoxDocuments {
            looks: &looks,
            masks: &masks,
            audio_inputs: &inputs,
        };
        // The same look in another place: identical; changed: a conflict; another one of the
        // same name: same name; a new mask: new.
        let mut moved = look.clone();
        moved.sort_key = "zz".into();
        let mut changed = look.clone();
        changed.transition = Some(model::Transition::dissolve(1.0));
        let named = model::Mask {
            name: "logo ".into(),
            ..Default::default()
        };
        let fresh = model::Mask {
            name: "Corner".into(),
            ..Default::default()
        };
        let cs = classify(
            Some(&t),
            &[
                (DocumentKind::Look, v(&moved)),
                (DocumentKind::Mask, v(&fresh)),
            ],
            &HashMap::new(),
        );
        assert_eq!(class(&cs, look.id.0), C::Identical);
        assert_eq!(class(&cs, fresh.id.0), C::New);
        let docs = vec![
            (DocumentKind::Mask, v(&named)),
            (DocumentKind::Look, v(&changed)),
        ];
        let cs = classify(Some(&t), &docs, &HashMap::new());
        assert_eq!(class(&cs, look.id.0), C::Conflict);
        assert_eq!(class(&cs, named.id.0), C::SameName);
        // Same-name replace: the mask takes the server's ID, and the look follows it.
        let mut changed2 = changed.clone();
        changed2.screens[0].mask = Some(named.id);
        let docs = vec![
            (DocumentKind::Mask, v(&named)),
            (DocumentKind::Look, v(&changed2)),
        ];
        let cs = classify(Some(&t), &docs, &HashMap::new());
        let d = Decisions {
            same_name: Some(CollisionChoice::Replace),
            conflicts: Some(CollisionChoice::Replace),
            ..Default::default()
        };
        let r = resolve(docs, &cs, &d, Some(&t), "(ProPresenter)");
        assert_eq!(r.remap.get(&named.id.0), Some(&mask.id.0));
        assert_eq!(r.docs[0].1["id"], mask.id.0.to_string());
        assert_eq!(r.docs[1].1["screens"][0]["mask"], mask.id.0.to_string());
        // Audio inputs too: the same one elsewhere in the list is identical; another one of
        // the same name is same-name.
        let mut moved_input = inputs[0].clone();
        moved_input.sort_key = "zz".into();
        let other_input = model::AudioInput {
            name: "pulpit MIC".into(),
            ..Default::default()
        };
        let cs = classify(
            Some(&t),
            &[(DocumentKind::AudioInput, v(&moved_input))],
            &HashMap::new(),
        );
        assert_eq!(class(&cs, inputs[0].id.0), C::Identical);
        let cs = classify(
            Some(&t),
            &[(DocumentKind::AudioInput, v(&other_input))],
            &HashMap::new(),
        );
        assert_eq!(class(&cs, other_input.id.0), C::SameName);
    }

    #[test]
    fn documents_are_classified_new_identical_conflict_and_same_name() {
        let lib = library("Songs");
        let same = song("Amazing Light", &lib);
        let changed = song("River Song", &lib);
        let hand_made = song("Morning Hymn", &lib);
        let (c, dir) = content(ContentChange {
            libraries: vec![(lib.id, Some(lib.clone()))],
            presentations: vec![
                (same.id, Some(Arc::new(same.clone()))),
                (changed.id, Some(Arc::new(changed.clone()))),
                (hand_made.id, Some(Arc::new(hand_made.clone()))),
            ],
            ..Default::default()
        });
        let mut theirs = changed.clone();
        theirs.category = Some("Edited elsewhere".into());
        let other_lib = library("songs ");
        let incoming_hymn = song("morning hymn", &other_lib);
        let fresh = song("Brand New", &other_lib);
        let docs = vec![
            (DocumentKind::Library, v(&other_lib)),
            (DocumentKind::Presentation, v(&same)),
            (DocumentKind::Presentation, v(&theirs)),
            (DocumentKind::Presentation, v(&incoming_hymn)),
            (DocumentKind::Presentation, v(&fresh)),
        ];
        let cs = classify(Some(&c), &docs, &HashMap::new());
        assert_eq!(class(&cs, same.id.0), C::Identical);
        assert_eq!(class(&cs, changed.id.0), C::Conflict);
        assert_eq!(class(&cs, incoming_hymn.id.0), C::SameName);
        assert_eq!(class(&cs, fresh.id.0), C::New);
        // The library of the same name: same-name, merged by default.
        let l = cs.iter().find(|x| x.id == other_lib.id.0).unwrap();
        assert_eq!(l.class, C::SameName);
        assert_eq!(l.existing, Some((lib.id.0, "Songs".into())));
        assert_eq!(l.default_choice(), Some(CollisionChoice::KeepExisting));
        let h = cs.iter().find(|x| x.id == incoming_hymn.id.0).unwrap();
        assert_eq!(h.existing, Some((hand_made.id.0, "Morning Hymn".into())));
        assert_eq!(h.default_choice(), Some(CollisionChoice::KeepBoth));
        assert_eq!(
            cs.iter()
                .find(|x| x.id == changed.id.0)
                .unwrap()
                .default_choice(),
            Some(CollisionChoice::KeepExisting)
        );
        // Without a collection: everything new.
        let cs = classify(None, &docs, &HashMap::new());
        assert!(cs.iter().all(|c| c.class == C::New));

        // Defaults: the conflict kept, the hymn kept both (suffixed, its own ID), the
        // library merged (the hymn and the new song now in the collection's library).
        let cs = classify(Some(&c), &docs, &HashMap::new());
        let r = resolve(
            docs.clone(),
            &cs,
            &Decisions::default(),
            Some(&c),
            DEFAULT_KEEP_BOTH_SUFFIX,
        );
        assert_eq!((r.identical, r.kept), (1, 2), "{r:?}");
        assert_eq!(r.merged_libraries, ["Songs"]);
        let written: Vec<&Value> = r.docs.iter().map(|(_, v)| v).collect();
        assert_eq!(written.len(), 2, "{written:?}");
        let hymn = written
            .iter()
            .find(|v| v["id"] == incoming_hymn.id.0.to_string())
            .unwrap();
        assert_eq!(hymn["name"], "morning hymn (imported)");
        assert_eq!(hymn["library"], lib.id.0.to_string());
        assert!(written.iter().all(|v| v["library"] == lib.id.0.to_string()));
        assert_eq!(
            r.kept_both,
            vec![(DocumentKind::Presentation, incoming_hymn.id.0)]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keep_both_keeps_the_package_references_consistent() {
        let lib = library("Songs");
        let s = song("Evening Song", &lib);
        let pl = playlist("Sunday", &[&s]);
        let pl_id = id_of(&pl).unwrap();
        let mut pl_node: model::PlaylistNode = serde_json::from_value(pl.clone()).unwrap();
        pl_node.name = "Sunday (ours)".into();
        let (c, dir) = content(ContentChange {
            libraries: vec![(lib.id, Some(lib.clone()))],
            presentations: vec![(s.id, Some(Arc::new(s.clone())))],
            playlists: vec![(pl_node.id, Some(pl_node))],
            ..Default::default()
        });
        let mut theirs = s.clone();
        theirs.category = Some("Theirs".into());
        let docs = vec![
            (DocumentKind::Library, v(&lib)),
            (DocumentKind::Presentation, v(&theirs)),
            (DocumentKind::PlaylistNode, pl.clone()),
        ];
        let cs = classify(Some(&c), &docs, &HashMap::new());
        assert_eq!(class(&cs, s.id.0), C::Conflict);
        assert_eq!(class(&cs, pl_id), C::Conflict);
        assert_eq!(class(&cs, lib.id.0), C::Identical);
        // Both kept both (the bulk choice): the copy of the playlist points at the copy of the
        // presentation, under new IDs, both suffixed.
        let d = Decisions {
            conflicts: Some(CollisionChoice::KeepBoth),
            ..Default::default()
        };
        let r = resolve(docs.clone(), &cs, &d, Some(&c), "(ProPresenter)");
        assert_eq!(r.docs.len(), 2);
        let new_song = r.remap[&s.id.0];
        let new_pl = r.remap[&pl_id];
        assert_ne!(new_song, s.id.0);
        let (_, p) = r
            .docs
            .iter()
            .find(|(k, _)| *k == DocumentKind::Presentation)
            .unwrap();
        assert_eq!(p["id"], new_song.to_string());
        assert_eq!(p["name"], "Evening Song (ProPresenter)");
        let (_, l) = r
            .docs
            .iter()
            .find(|(k, _)| *k == DocumentKind::PlaylistNode)
            .unwrap();
        assert_eq!(l["id"], new_pl.to_string());
        let r_ = refs(l);
        assert!(r_.contains(&new_song.to_string()), "{l}");
        assert!(!r_.contains(&s.id.0.to_string()), "{l}");

        // The playlist kept both, the presentation replaced: the copy points at the
        // (replaced) presentation's own ID.
        let d = Decisions {
            items: HashMap::from([
                (
                    (DocumentKind::PlaylistNode, pl_id),
                    CollisionChoice::KeepBoth,
                ),
                (
                    (DocumentKind::Presentation, s.id.0),
                    CollisionChoice::Replace,
                ),
            ]),
            ..Default::default()
        };
        let r = resolve(docs.clone(), &cs, &d, Some(&c), DEFAULT_KEEP_BOTH_SUFFIX);
        let (_, l) = r
            .docs
            .iter()
            .find(|(k, _)| *k == DocumentKind::PlaylistNode)
            .unwrap();
        assert!(refs(l).contains(&s.id.0.to_string()), "{l}");
        assert_eq!(l["name"], "Sunday (imported)");
        assert!(
            r.docs
                .iter()
                .any(|(k, v)| *k == DocumentKind::Presentation && v["id"] == s.id.0.to_string())
        );

        // A same-name presentation replaced: it takes the collection's ID; the incoming new
        // playlist points there.
        let hand = song("Hand Made", &lib);
        let (c2, dir2) = content(ContentChange {
            libraries: vec![(lib.id, Some(lib.clone()))],
            presentations: vec![(hand.id, Some(Arc::new(hand.clone())))],
            ..Default::default()
        });
        let inc = song("Hand Made", &lib);
        let pl2 = playlist("Evening", &[&inc]);
        let docs = vec![
            (DocumentKind::Presentation, v(&inc)),
            (DocumentKind::PlaylistNode, pl2),
        ];
        let cs = classify(Some(&c2), &docs, &HashMap::new());
        assert_eq!(class(&cs, inc.id.0), C::SameName);
        for (choice, written) in [
            (CollisionChoice::Replace, 2),
            (CollisionChoice::KeepExisting, 1),
        ] {
            let d = Decisions {
                same_name: Some(choice),
                ..Default::default()
            };
            let r = resolve(docs.clone(), &cs, &d, Some(&c2), DEFAULT_KEEP_BOTH_SUFFIX);
            assert_eq!(r.docs.len(), written, "{choice:?}");
            let (_, l) = r
                .docs
                .iter()
                .find(|(k, _)| *k == DocumentKind::PlaylistNode)
                .unwrap();
            assert!(refs(l).contains(&hand.id.0.to_string()), "{choice:?}: {l}");
            if choice == CollisionChoice::Replace {
                assert!(r.docs.iter().any(|(k, v)| *k == DocumentKind::Presentation
                    && v["id"] == hand.id.0.to_string()
                    && v["name"] == "Hand Made"));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
    }

    #[test]
    fn media_assets_compare_without_what_is_the_boxs_own() {
        let sha = "a".repeat(64);
        let a = model::MediaAsset {
            id: model::MediaAssetId(uuid::Uuid::new_v4()),
            name: "Walk-in".into(),
            location: AssetLocation::Library {
                id: "item-here".into(),
                sha256: sha.clone(),
            },
            ..Default::default()
        };
        let (c, dir) = content(ContentChange {
            assets: vec![(a.id, Some(a.clone()))],
            ..Default::default()
        });
        // Packaged elsewhere: another library item, the same bytes.
        let mut there = a.clone();
        there.location = AssetLocation::Library {
            id: "item-there".into(),
            sha256: sha.clone(),
        };
        let docs = vec![(DocumentKind::MediaAsset, v(&there))];
        let shas = HashMap::from([(a.id.0, sha.clone())]);
        assert_eq!(classify(Some(&c), &docs, &shas)[0].class, C::Identical);
        // Other bytes: a conflict.
        let shas = HashMap::from([(a.id.0, "b".repeat(64))]);
        assert_eq!(classify(Some(&c), &docs, &shas)[0].class, C::Conflict);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suffixes_are_numbered_when_taken() {
        let mut taken: HashSet<String> = ["song (imported)".to_string()].into();
        assert_eq!(
            suffixed("Song", DEFAULT_KEEP_BOTH_SUFFIX, &mut taken),
            "Song (imported 2)"
        );
        assert_eq!(
            suffixed("Song", DEFAULT_KEEP_BOTH_SUFFIX, &mut taken),
            "Song (imported 3)"
        );
        assert_eq!(suffixed("Song", "copy", &mut taken), "Song copy");
        assert_eq!(suffixed("Song", "copy", &mut taken), "Song copy 2");
    }

    #[test]
    fn decisions_for_documents_the_package_lacks_are_refused() {
        let lib = library("Songs");
        let docs = vec![(DocumentKind::Library, v(&lib))];
        let ok = Decisions::from_wire(
            &[PackageDecision {
                kind: DocumentKind::Library,
                id: lib.id.0.to_string(),
                choice: CollisionChoice::Replace,
            }],
            None,
            None,
            &docs,
        )
        .unwrap();
        assert_eq!(ok.items.len(), 1);
        let e = Decisions::from_wire(
            &[PackageDecision {
                kind: DocumentKind::Presentation,
                id: lib.id.0.to_string(),
                choice: CollisionChoice::Replace,
            }],
            None,
            None,
            &docs,
        )
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("decisions"));
    }

    // ---- re-imports ------------------------------------------------------------------------

    fn origin() -> PackageOrigin {
        PackageOrigin {
            program: ImportProgram::ProPresenter,
            library: "made-up-library".into(),
            name: "Made-up Church".into(),
        }
    }

    /// `c` with `docs` written (libraries and presentations, as the writer would).
    fn written(c: &CollectionContent, docs: &[(DocumentKind, Value)]) -> CollectionContent {
        let mut change = ContentChange::default();
        for (k, v) in docs {
            match k {
                DocumentKind::Library => {
                    let l: model::Library = serde_json::from_value(v.clone()).unwrap();
                    change.libraries.push((l.id, Some(l)));
                }
                DocumentKind::Presentation => {
                    let p: model::Presentation = serde_json::from_value(v.clone()).unwrap();
                    change.presentations.push((p.id, Some(Arc::new(p))));
                }
                _ => panic!("{k:?}"),
            }
        }
        c.with_change(&change)
    }

    /// One import: classified, resolved with `d`, written, recorded. The plan and the
    /// collection after it.
    fn import_once(
        c: &CollectionContent,
        b: &mut Baselines,
        docs: &[(DocumentKind, Value)],
        d: &Decisions,
    ) -> (Resolved, Vec<Classified>, CollectionContent) {
        let mut docs = docs.to_vec();
        let mut shas = HashMap::new();
        let remapped = remap_incoming(&mut docs, &mut shas, b);
        let cs = classify_with(Some(c), &docs, &shas, Some(b));
        let plan = resolve(docs.clone(), &cs, d, Some(c), &suffix_for(Some(&origin())));
        let after = written(c, &plan.docs);
        b.record(&origin(), &docs, &plan, &remapped, &after, &HashSet::new());
        (plan, cs, after)
    }

    fn edited(
        c: &CollectionContent,
        p: &model::Presentation,
        f: impl FnOnce(&mut model::Presentation),
    ) -> CollectionContent {
        let mut p = c.presentation(p.id).unwrap().clone();
        f(&mut p);
        c.with_change(&ContentChange {
            presentations: vec![(p.id, Some(Arc::new(p)))],
            ..Default::default()
        })
    }

    #[test]
    fn reimports_compare_both_sides_with_what_the_last_import_recorded() {
        // The collection before: a hand-made song and a hand-made library of the same names
        // as two the program has.
        let ours = library("Songs");
        let hymn_here = song("Morning Hymn", &ours);
        let (c0, dir) = content(ContentChange {
            libraries: vec![(ours.id, Some(ours.clone()))],
            presentations: vec![(hymn_here.id, Some(Arc::new(hymn_here.clone())))],
            ..Default::default()
        });
        // The program's library.
        let theirs = library("Songs");
        let names = [
            "Same Both",
            "Changed There",
            "Edited Here",
            "Changed Both",
            "Deleted Here",
            "Removed There",
        ];
        let songs: Vec<model::Presentation> = names.iter().map(|n| song(n, &theirs)).collect();
        let hymn = song("Morning Hymn", &theirs);
        let mut docs = vec![(DocumentKind::Library, v(&theirs))];
        docs.extend(songs.iter().map(|s| (DocumentKind::Presentation, v(s))));
        docs.push((DocumentKind::Presentation, v(&hymn)));

        // First import: everything new; the library of the same name merged, the hymn kept
        // both with the program's name after it.
        let mut b = Baselines::default();
        let (plan, cs, c1) = import_once(&c0, &mut b, &docs, &Decisions::default());
        assert_eq!(class(&cs, songs[0].id.0), C::New);
        assert_eq!(class(&cs, hymn.id.0), C::SameName);
        assert_eq!(class(&cs, theirs.id.0), C::SameName);
        assert_eq!(plan.merged_libraries, ["Songs"]);
        let h = c1.presentation(hymn.id).unwrap();
        assert_eq!(h.name, "Morning Hymn (ProPresenter)");
        assert_eq!(c1.presentation(songs[0].id).unwrap().library, Some(ours.id));
        // The baseline: each one's source and hashes; the library mapped to ours.
        let base = &b.documents[&(DocumentKind::Presentation, songs[0].id.0)];
        assert_eq!(base.program, ImportProgram::ProPresenter);
        assert_eq!(base.library, "made-up-library");
        assert_eq!(
            Some(base.incoming.clone()),
            import_hash(DocumentKind::Presentation, &v(&songs[0]))
        );
        let lib = &b.documents[&(DocumentKind::Library, ours.id.0)];
        assert_eq!(lib.source_id, Some(theirs.id.0));
        assert_eq!(b.sources().len(), 1);
        assert_eq!(b.sources()[0].name, "Made-up Church");

        // Between the imports: edits here, changes there.
        let c2 = edited(&c1, &songs[2], |p| p.category = Some("Edited here".into()));
        let c2 = edited(&c2, &songs[3], |p| p.language = Some("fr".into()));
        let c2 = c2.with_change(&ContentChange {
            presentations: vec![(songs[4].id, None)],
            ..Default::default()
        });
        let mut there = songs.clone();
        there[1].category = Some("Changed there".into());
        there[3].category = Some("Theirs".into());
        let fresh = song("Brand New", &theirs);
        let mut docs2 = vec![(DocumentKind::Library, v(&theirs))];
        // ("Removed There" is gone from the program's library.)
        docs2.extend(
            there[..5]
                .iter()
                .map(|s| (DocumentKind::Presentation, v(s))),
        );
        docs2.push((DocumentKind::Presentation, v(&hymn)));
        docs2.push((DocumentKind::Presentation, v(&fresh)));

        let mut b2 = b.clone();
        let (plan, cs, c3) = import_once(&c2, &mut b2, &docs2, &Decisions::default());
        assert_eq!(class(&cs, songs[0].id.0), C::Identical);
        assert_eq!(class(&cs, songs[1].id.0), C::Updated);
        assert_eq!(class(&cs, songs[2].id.0), C::EditedHere);
        assert_eq!(class(&cs, songs[3].id.0), C::Conflict);
        assert_eq!(class(&cs, songs[4].id.0), C::DeletedHere);
        assert_eq!(class(&cs, fresh.id.0), C::New);
        // The hymn kept both last time: its own copy, unchanged on both sides.
        assert_eq!(class(&cs, hymn.id.0), C::Identical);
        // The library: mapped to ours, not a same-name question again.
        assert_eq!(class(&cs, ours.id.0), C::Identical);
        assert!(cs.iter().all(|x| x.id != theirs.id.0));
        assert_eq!(
            cs.iter()
                .find(|x| x.id == songs[4].id.0)
                .unwrap()
                .default_choice(),
            Some(CollisionChoice::KeepExisting)
        );
        assert_eq!(plan.updated, [(DocumentKind::Presentation, songs[1].id.0)]);
        assert_eq!((plan.kept_here, plan.not_restored, plan.kept), (1, 1, 1));
        assert_eq!(
            c3.presentation(songs[1].id).unwrap().category.as_deref(),
            Some("Changed there")
        );
        assert_eq!(
            c3.presentation(songs[2].id).unwrap().category.as_deref(),
            Some("Edited here")
        );
        assert_eq!(
            c3.presentation(songs[3].id).unwrap().language.as_deref(),
            Some("fr")
        );
        assert!(c3.presentation(songs[4].id).is_none(), "not brought back");
        assert!(
            c3.presentation(songs[5].id).is_some(),
            "removed there, left alone here"
        );
        assert_eq!(c3.presentation(fresh.id).unwrap().library, Some(ours.id));

        // The conflict answered keepExisting was seen: next time the one here is kept
        // silently. The deleted one stays deleted.
        let (_, cs, _) = import_once(&c3, &mut b2.clone(), &docs2, &Decisions::default());
        assert_eq!(class(&cs, songs[3].id.0), C::EditedHere);
        assert_eq!(class(&cs, songs[1].id.0), C::Identical);
        assert_eq!(class(&cs, songs[4].id.0), C::DeletedHere);

        // Chosen: the conflict replaced, the deleted one restored.
        let d = Decisions {
            items: HashMap::from([
                (
                    (DocumentKind::Presentation, songs[4].id.0),
                    CollisionChoice::Replace,
                ),
                (
                    (DocumentKind::Presentation, songs[3].id.0),
                    CollisionChoice::Replace,
                ),
            ]),
            ..Default::default()
        };
        let (plan, _, c4) = import_once(&c2, &mut b.clone(), &docs2, &d);
        assert_eq!(plan.not_restored, 0);
        assert!(c4.presentation(songs[4].id).is_some(), "restored");
        assert_eq!(
            c4.presentation(songs[3].id).unwrap().category.as_deref(),
            Some("Theirs")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_kept_both_conflict_is_mapped_to_its_copy_next_time() {
        let lib = library("Songs");
        let s = song("Evening Song", &lib);
        let (c0, dir) = content(ContentChange {
            libraries: vec![(lib.id, Some(lib.clone()))],
            presentations: vec![(s.id, Some(Arc::new(s.clone())))],
            ..Default::default()
        });
        let mut theirs = s.clone();
        theirs.category = Some("Theirs".into());
        let docs = vec![
            (DocumentKind::Library, v(&lib)),
            (DocumentKind::Presentation, v(&theirs)),
        ];
        let mut b = Baselines::default();
        let d = Decisions {
            conflicts: Some(CollisionChoice::KeepBoth),
            ..Default::default()
        };
        let (plan, cs, c1) = import_once(&c0, &mut b, &docs, &d);
        assert_eq!(class(&cs, s.id.0), C::Conflict);
        let copy = plan.remap[&s.id.0];
        assert_eq!(
            c1.presentation(model::PresentationId(copy)).unwrap().name,
            "Evening Song (ProPresenter)"
        );
        // Next time: compared with the copy (unchanged both sides), not asked again.
        let (_, cs, _) = import_once(&c1, &mut b.clone(), &docs, &Decisions::default());
        assert!(cs.iter().all(|x| x.id != s.id.0), "{cs:?}");
        assert_eq!(class(&cs, copy), C::Identical);
        // Saved and read back.
        b.save(&dir).unwrap();
        assert_eq!(Baselines::load(&dir).documents, b.documents);
        assert_eq!(suffix_for(None), DEFAULT_KEEP_BOTH_SUFFIX);
        let _ = std::fs::remove_dir_all(dir);
    }
}

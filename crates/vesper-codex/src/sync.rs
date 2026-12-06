//! Two-way sync of one collection between two Codexes of a site (owner, 2026-12-05): the
//! engine. Sync is explicit, per collection, and can be unlinked; nothing else syncs on its own.
//!
//! **The rules.** Each link keeps, per document, the content both sides last agreed on (each
//! side's file's SHA-256 then, the *base*: a side may store the same document a little
//! differently, a media asset pointing at its own library's item). A run compares each side's
//! documents with its base:
//!
//! - changed on one side only: the change goes to the other side (an edit as the document, a
//!   delete as a move to the trash there, never a hard delete);
//! - changed on both sides to the same content: nothing to do but note it;
//! - deleted on one side, edited on the other: the edit wins and comes back on the deleting
//!   side;
//! - edited on both sides: the newer edit wins. The loser is kept, in the document's history for
//!   the kinds with one ([`crate::history::KINDS`]: presentations and playlists), else as a
//!   "(conflict)" copy beside it (on both sides), and the conflict is flagged until dismissed.
//!
//! Kinds without a delete of their own (media assets and roots, which go with what uses them)
//! aren't deleted by a sync: one gone on one side comes back from the other.
//!
//! **Media**: a media asset copied to the other side brings its file when that side's library
//! hasn't the same bytes ([`SyncSide::media_item`], read and put in chunks), and points at the
//! item there.
//!
//! A side that was away catches up at the next run: the base says what each side last saw, so
//! every change made meanwhile on either side is found, however many there were.
//!
//! The engine works through [`SyncSide`], one per Codex; [`run`] plans with [`plan`] and applies
//! it. Links are kept in `codex/sync-links.json` ([`SyncLinks`]). Unlinking forgets the link
//! and its base and changes nothing on either side.

use model::{CollectionId, DocumentKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A document of a synced collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocKey {
    pub kind: DocumentKind,
    pub id: uuid::Uuid,
}

// (By kind folder, then ID: the order of a collection's index.)
impl Ord for DocKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (crate::data::kind_dir(self.kind), self.id)
            .cmp(&(crate::data::kind_dir(other.kind), other.id))
    }
}

impl PartialOrd for DocKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl DocKey {
    pub fn new(kind: DocumentKind, id: uuid::Uuid) -> Self {
        Self { kind, id }
    }

    /// Its key in [`SyncLink::base`] (`presentation/<id>`).
    pub fn text(&self) -> String {
        format!("{}/{}", crate::data::kind_dir(self.kind), self.id)
    }

    /// From [`Self::text`].
    pub fn parse(s: &str) -> Option<Self> {
        let (kind, id) = s.split_once('/')?;
        let kind = crate::data::COLLECTION_KINDS
            .iter()
            .copied()
            .find(|k| crate::data::kind_dir(*k) == kind)?;
        Some(Self::new(kind, id.parse().ok()?))
    }
}

/// A document as a side has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocState {
    /// The SHA-256 of its file.
    pub sha256: String,
    /// When it was last changed (milliseconds since the epoch): the time of its newest entry in
    /// the side's change log, so a rewrite that isn't a change (a file copied back, touched)
    /// doesn't make it newer. The log has whole seconds, so two edits in the same second are a
    /// tie (this side's wins), and each side's log is stamped by its own server's clock: a
    /// clock that is off still decides close calls (as file times would). A document the log
    /// doesn't reach (compacted away, or a change not appended yet): its file's time.
    pub at: u64,
}

/// One side's documents (those in its trash are not listed: deleted).
pub type Snapshot = BTreeMap<DocKey, DocState>;

/// What both sides last agreed on for a document: each side's file's SHA-256 then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Base {
    pub here: String,
    pub there: String,
}

/// The kinds a sync moves to the trash when deleted on the other side (the rest come back).
pub fn trashable(kind: DocumentKind) -> bool {
    !matches!(kind, DocumentKind::MediaAsset | DocumentKind::MediaRoot)
}

/// Which side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    /// This Codex.
    Here,
    /// The other Codex.
    There,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Side::Here => Side::There,
            Side::There => Side::Here,
        }
    }
}

/// How the loser of a conflict is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepLoser {
    /// In the document's history on the losing side (the winner replaces it there).
    History,
    /// As a "(conflict)" copy, a new document on both sides.
    Copy,
}

/// One step of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The document goes from `from` to the other side (new, edited, or back after a delete).
    Copy { key: DocKey, from: Side },
    /// The document is moved to the trash on `on` (deleted on the other side).
    Trash { key: DocKey, on: Side },
    /// Both sides have the same content now: the base takes it.
    Agree {
        key: DocKey,
        here: String,
        there: String,
    },
    /// Deleted on both sides: the base forgets it.
    Forget { key: DocKey },
    /// Edited on both sides: `winner`'s goes to the other side; the loser is kept by `keep`.
    Conflict {
        key: DocKey,
        winner: Side,
        keep: KeepLoser,
    },
}

/// What a run is to do, from the base and the two sides' documents now.
pub fn plan(base: &BTreeMap<DocKey, Base>, here: &Snapshot, there: &Snapshot) -> Vec<Action> {
    let keys: BTreeSet<DocKey> = base
        .keys()
        .chain(here.keys())
        .chain(there.keys())
        .copied()
        .collect();
    let mut out = Vec::new();
    for key in keys {
        let b = base.get(&key);
        let h = here.get(&key);
        let t = there.get(&key);
        let ch = h.map(|d| &d.sha256) != b.map(|b| &b.here);
        let ct = t.map(|d| &d.sha256) != b.map(|b| &b.there);
        let action = match (ch, ct) {
            (false, false) => None,
            (true, false) => Some(one_side(key, Side::Here, h, b.is_some())),
            (false, true) => Some(one_side(key, Side::There, t, b.is_some())),
            (true, true) => match (h, t) {
                (None, None) => Some(Action::Forget { key }),
                (Some(_), None) => Some(Action::Copy {
                    key,
                    from: Side::Here,
                }),
                (None, Some(_)) => Some(Action::Copy {
                    key,
                    from: Side::There,
                }),
                (Some(h), Some(t)) if h.sha256 == t.sha256 => Some(Action::Agree {
                    key,
                    here: h.sha256.clone(),
                    there: t.sha256.clone(),
                }),
                (Some(h), Some(t)) => Some(Action::Conflict {
                    key,
                    // (The same time: this side's, the side that runs the link.)
                    winner: if t.at > h.at { Side::There } else { Side::Here },
                    keep: if crate::history::KINDS.contains(&key.kind) {
                        KeepLoser::History
                    } else {
                        KeepLoser::Copy
                    },
                }),
            },
        };
        out.extend(action);
    }
    out
}

/// A change on `side` only: an edit (or a new document) goes over; a delete trashes the other's
/// (a kind without a delete comes back instead; the base had none: nothing anywhere).
fn one_side(key: DocKey, side: Side, now: Option<&DocState>, based: bool) -> Action {
    match (now, based) {
        (Some(_), _) => Action::Copy { key, from: side },
        (None, true) if trashable(key.kind) => Action::Trash {
            key,
            on: side.other(),
        },
        (None, true) => Action::Copy {
            key,
            from: side.other(),
        },
        (None, false) => Action::Forget { key },
    }
}

/// One Codex's end of a link.
pub trait SyncSide {
    /// The collection's documents now (none in the trash).
    fn snapshot(&mut self) -> Result<Snapshot, String>;
    /// The collection's change-log position read just before the last [`Self::snapshot`]: a
    /// change made after it (during the run, by the run or anyone) keeps the link due.
    fn snapshot_seq(&self) -> u64;
    /// A document's file.
    fn read(&mut self, key: DocKey) -> Result<Vec<u8>, String>;
    /// Writes a document (new or replacing; `keep_replaced`: the one it replaces goes into its
    /// history even when the last version kept is recent). Returns the stored file's SHA-256.
    fn write(&mut self, key: DocKey, bytes: &[u8], keep_replaced: bool) -> Result<String, String>;
    /// Moves a document to the trash.
    fn trash(&mut self, key: DocKey) -> Result<(), String>;
    /// `bytes` as a document `copy` beside `key`, its name followed by " (conflict)" (written
    /// again when it is there already: a step tried again). Returns its file and SHA-256.
    fn conflict_copy(
        &mut self,
        key: DocKey,
        copy: DocKey,
        bytes: &[u8],
    ) -> Result<(Vec<u8>, String), String>;
    /// The library item holding the file of SHA-256 `sha256`, and its size, if the side has it.
    fn media_item(&mut self, sha256: &str) -> Result<Option<(String, u64)>, String>;
    /// Up to `len` bytes of that file from `offset`.
    fn media_read(&mut self, sha256: &str, offset: u64, len: usize) -> Result<Vec<u8>, String>;
    /// Bytes of a file of SHA-256 `sha256` and size `size` (named `name`) at `offset`; once
    /// the last arrives the file goes into the library: its item.
    fn media_put(
        &mut self,
        sha256: &str,
        name: &str,
        size: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<Option<String>, String>;
}

/// The "(conflict)" copy of `key`'s losing version `lost`: its ID comes from both, so a step
/// tried again (in the run or the next) writes the same copy instead of another one.
pub fn conflict_copy_key(key: DocKey, lost: &[u8]) -> DocKey {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(b"vesper.codex.sync.conflict-copy\0");
    h.update(key.id.as_bytes());
    h.update(crate::link::sha_hex(lost).as_bytes());
    let d = h.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    DocKey::new(key.kind, uuid::Builder::from_random_bytes(b).into_uuid())
}

/// How many bytes of a media file go in one piece.
pub const MEDIA_CHUNK: usize = 2 << 20;

/// A media asset's file brought from `src` to `dst` when `dst`'s library hasn't the same
/// bytes; the asset (`bytes`) pointing at `dst`'s item. Other documents as they are.
fn carry_media(
    key: DocKey,
    bytes: &[u8],
    src: &mut dyn SyncSide,
    dst: &mut dyn SyncSide,
) -> Result<Vec<u8>, String> {
    if key.kind != DocumentKind::MediaAsset {
        return Ok(bytes.to_vec());
    }
    let Ok(mut asset) = serde_json::from_slice::<model::MediaAsset>(bytes) else {
        return Ok(bytes.to_vec());
    };
    let model::AssetLocation::Library { sha256, .. } = &asset.location else {
        return Ok(bytes.to_vec());
    };
    let sha256 = sha256.clone();
    let item = match dst.media_item(&sha256)? {
        Some((item, _)) => item,
        None => {
            let (_, size) = src
                .media_item(&sha256)?
                .ok_or_else(|| format!("the media file of “{}” isn't there", asset.name))?;
            let mut offset = 0u64;
            let mut item = None;
            while item.is_none() {
                let chunk = src.media_read(&sha256, offset, MEDIA_CHUNK)?;
                if chunk.is_empty() && offset < size {
                    return Err(format!("the media file of “{}” ended early", asset.name));
                }
                item = dst.media_put(&sha256, &asset.name, size, offset, &chunk)?;
                offset += chunk.len() as u64;
                if item.is_none() && offset >= size && chunk.is_empty() {
                    return Err(format!("“{}” wasn't taken in", asset.name));
                }
            }
            item.expect("set")
        }
    };
    asset.location = model::AssetLocation::Library { id: item, sha256 };
    serde_json::to_vec(&asset).map_err(|e| e.to_string())
}

/// A conflict flagged for Oriel (until dismissed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflict {
    /// The document (`presentation/<id>`).
    pub doc: String,
    /// Its name.
    #[serde(default)]
    pub name: String,
    /// The side whose edit won.
    pub winner: Side,
    /// The loser's copy (`presentation/<id>`), when it was kept as one; none: in the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// When (RFC 3339).
    pub at: String,
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Documents copied to this side and to the other.
    pub to_here: usize,
    pub to_there: usize,
    /// Documents moved to the trash on this side and on the other.
    pub trashed_here: usize,
    pub trashed_there: usize,
    /// Conflicts settled (also added to the link's [`SyncLink::conflicts`]).
    pub conflicts: Vec<SyncConflict>,
    /// Steps that failed (the base keeps the last agreed content: the next run tries again).
    pub failed: Vec<String>,
}

/// A collection of this Codex synced with one of another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLink {
    /// The link's ID.
    pub id: uuid::Uuid,
    /// This Codex's collection.
    pub collection: CollectionId,
    /// The other Codex: its server's ID, and its collection.
    pub server_id: String,
    pub remote_collection: CollectionId,
    /// The other server's name, as last seen (for Oriel).
    #[serde(default)]
    pub server_name: String,
    /// What both sides last agreed on (`presentation/<id>` → each side's SHA-256 then).
    #[serde(default)]
    pub base: BTreeMap<String, Base>,
    /// The change-log positions of both collections at the last run (a run is due when
    /// either moved on).
    #[serde(default)]
    pub seqs: (u64, u64),
    /// When the last run finished (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run: Option<String>,
    /// Conflicts not dismissed yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<SyncConflict>,
    /// The other collection's name, as last seen (for Oriel).
    #[serde(default)]
    pub remote_name: String,
    /// What kept the last run from finishing (the other Codex away, a step that failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl SyncLink {
    /// Keeps what a run of this link did (`ran`, the run's copy of it, and the conflicts it
    /// `added`) on the link as stored now, which may have changed while it ran (conflicts
    /// dismissed, say): only the fields a run owns, its base, positions, last run and problem,
    /// and the conflicts it added.
    pub fn keep_run(&mut self, ran: SyncLink, added: &[SyncConflict]) {
        self.base = ran.base;
        self.seqs = ran.seqs;
        self.last_run = ran.last_run;
        self.problem = ran.problem;
        self.conflicts.extend(added.iter().cloned());
    }

    fn base_keys(&self) -> BTreeMap<DocKey, Base> {
        self.base
            .iter()
            .filter_map(|(k, v)| Some((DocKey::parse(k)?, v.clone())))
            .collect()
    }
}

/// One run: plans from the link's base and the two sides, applies the plan and moves the base
/// on for every step that worked; the link's positions become the sides' as of their
/// snapshots. `now` is the run's time (for the conflicts' flags).
pub fn run(
    link: &mut SyncLink,
    here: &mut dyn SyncSide,
    there: &mut dyn SyncSide,
    now: std::time::SystemTime,
) -> Result<Outcome, String> {
    let h = here.snapshot()?;
    let t = there.snapshot()?;
    let actions = plan(&link.base_keys(), &h, &t);
    let at = crate::auth::rfc3339(now, true);
    let mut out = Outcome::default();
    // Passes while one gets anything done: a document refused because another it refers to
    // (a playlist's folder, say) wasn't there yet is tried again once that one is.
    let mut pending = actions;
    loop {
        let before = pending.len();
        let mut again = Vec::new();
        let mut errors = Vec::new();
        for action in pending {
            if let Err(e) = apply(link, &action, here, there, (&h, &t), &at, &mut out) {
                again.push(action);
                errors.push(e);
            }
        }
        if again.is_empty() || again.len() == before {
            out.failed = errors;
            break;
        }
        pending = again;
    }
    link.conflicts.extend(out.conflicts.iter().cloned());
    link.last_run = Some(at);
    link.seqs = (here.snapshot_seq(), there.snapshot_seq());
    Ok(out)
}

/// The base of a document stored as `a` on side `side` and `b` on the other.
fn base_of(side: Side, a: String, b: String) -> Base {
    match side {
        Side::Here => Base { here: a, there: b },
        Side::There => Base { here: b, there: a },
    }
}

#[allow(clippy::too_many_arguments)]
fn apply(
    link: &mut SyncLink,
    action: &Action,
    here: &mut dyn SyncSide,
    there: &mut dyn SyncSide,
    snaps: (&Snapshot, &Snapshot),
    at: &str,
    out: &mut Outcome,
) -> Result<(), String> {
    let sha_on = |side: Side, key: &DocKey| {
        let snap = match side {
            Side::Here => snaps.0,
            Side::There => snaps.1,
        };
        snap.get(key).map(|d| d.sha256.clone()).unwrap_or_default()
    };
    match *action {
        Action::Copy { key, from } => {
            let (src, dst) = pick(from, here, there);
            let bytes = src.read(key)?;
            let bytes = carry_media(key, &bytes, src, dst)?;
            let sha = dst.write(key, &bytes, false)?;
            link.base
                .insert(key.text(), base_of(from, sha_on(from, &key), sha));
            match from {
                Side::Here => out.to_there += 1,
                Side::There => out.to_here += 1,
            }
        }
        Action::Trash { key, on } => {
            let (side, _) = pick(on, here, there);
            side.trash(key)?;
            link.base.remove(&key.text());
            match on {
                Side::Here => out.trashed_here += 1,
                Side::There => out.trashed_there += 1,
            }
        }
        Action::Agree {
            key,
            ref here,
            ref there,
        } => {
            link.base.insert(
                key.text(),
                Base {
                    here: here.clone(),
                    there: there.clone(),
                },
            );
        }
        Action::Forget { key } => {
            link.base.remove(&key.text());
        }
        Action::Conflict { key, winner, keep } => {
            let (win, lose) = pick(winner, here, there);
            let won = win.read(key)?;
            let won = carry_media(key, &won, win, lose)?;
            let mut copy = None;
            if keep == KeepLoser::Copy {
                // The loser as a copy on its side, then on the winner's.
                let lost = lose.read(key)?;
                let ckey = conflict_copy_key(key, &lost);
                let (cbytes, csha) = lose.conflict_copy(key, ckey, &lost)?;
                let carried = carry_media(ckey, &cbytes, lose, win)?;
                let wsha = win.write(ckey, &carried, false)?;
                link.base.insert(ckey.text(), base_of(winner, wsha, csha));
                copy = Some(ckey.text());
            }
            let sha = lose.write(key, &won, keep == KeepLoser::History)?;
            link.base
                .insert(key.text(), base_of(winner, sha_on(winner, &key), sha));
            match winner {
                Side::Here => out.to_there += 1,
                Side::There => out.to_here += 1,
            }
            let name = serde_json::from_slice::<serde_json::Value>(&won)
                .ok()
                .and_then(|v| v.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_default();
            out.conflicts.push(SyncConflict {
                doc: key.text(),
                name,
                winner,
                copy,
                at: at.to_string(),
            });
        }
    }
    Ok(())
}

/// (`side`'s end, the other end.)
fn pick<'a>(
    side: Side,
    here: &'a mut dyn SyncSide,
    there: &'a mut dyn SyncSide,
) -> (&'a mut dyn SyncSide, &'a mut dyn SyncSide) {
    match side {
        Side::Here => (here, there),
        Side::There => (there, here),
    }
}

/// `codex/sync-links.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLinks {
    #[serde(default)]
    pub links: Vec<SyncLink>,
}

impl SyncLinks {
    /// Where they are kept.
    pub fn path(codex_dir: &Path) -> std::path::PathBuf {
        codex_dir.join("sync-links.json")
    }

    /// The links kept (none: an empty list).
    pub fn load(codex_dir: &Path) -> Self {
        std::fs::read(Self::path(codex_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, codex_dir: &Path) -> std::io::Result<()> {
        let b = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        vesper_core::fs::write_atomic(&Self::path(codex_dir), &b)
    }

    /// Links `collection` with `remote_collection` of the Codex of `server_id`. A collection is
    /// synced with one other at most. The first run copies each side's documents to the other.
    pub fn link(
        &mut self,
        collection: CollectionId,
        server_id: &str,
        server_name: &str,
        remote_collection: CollectionId,
    ) -> Result<&SyncLink, String> {
        if self.links.iter().any(|l| l.collection == collection) {
            return Err("this collection is already synced".into());
        }
        self.links.push(SyncLink {
            id: uuid::Uuid::new_v4(),
            collection,
            server_id: server_id.to_string(),
            remote_collection,
            server_name: server_name.to_string(),
            base: BTreeMap::new(),
            seqs: (0, 0),
            remote_name: String::new(),
            problem: None,
            last_run: None,
            conflicts: Vec::new(),
        });
        Ok(self.links.last().expect("pushed"))
    }

    /// Forgets the link `id` (nothing changes in either collection). Returns it.
    pub fn unlink(&mut self, id: uuid::Uuid) -> Option<SyncLink> {
        let i = self.links.iter().position(|l| l.id == id)?;
        Some(self.links.remove(i))
    }

    /// Dismisses the conflicts flagged on the link `id`.
    pub fn dismiss(&mut self, id: uuid::Uuid) -> bool {
        match self.links.iter_mut().find(|l| l.id == id) {
            Some(l) => {
                l.conflicts.clear();
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Codex in memory: documents by key, as JSON with a `name`, and a trash.
    #[derive(Default)]
    struct Mem {
        docs: BTreeMap<DocKey, (Vec<u8>, u64)>,
        trash: BTreeMap<DocKey, Vec<u8>>,
        /// Versions kept by `write(.., keep_replaced)`.
        history: BTreeMap<DocKey, Vec<Vec<u8>>>,
        clock: u64,
        away: bool,
        /// The library: SHA-256 → (item, bytes); a file put in pieces.
        media: BTreeMap<String, (String, Vec<u8>)>,
        part: Vec<u8>,
        /// The change log's position (one per change), and where it was at the last snapshot.
        head: u64,
        snap_head: u64,
        /// Writes (of any document) that fail before the next one works.
        fail_writes: usize,
    }

    fn sha(b: &[u8]) -> String {
        crate::link::sha_hex(b)
    }

    fn doc(name: &str, body: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "name": name, "body": body })).unwrap()
    }

    fn body(b: &[u8]) -> String {
        let v: serde_json::Value = serde_json::from_slice(b).unwrap();
        v["body"].as_str().unwrap().to_string()
    }

    impl Mem {
        /// An edit by a user on this side at time `at`.
        fn edit(&mut self, key: DocKey, name: &str, text: &str, at: u64) {
            self.head += 1;
            self.docs.insert(key, (doc(name, text), at));
        }
        fn delete(&mut self, key: DocKey) {
            self.head += 1;
            if let Some((b, _)) = self.docs.remove(&key) {
                self.trash.insert(key, b);
            }
        }
        fn text(&self, key: DocKey) -> Option<String> {
            self.docs.get(&key).map(|(b, _)| body(b))
        }
        fn tick(&mut self) -> u64 {
            self.head += 1;
            self.clock += 1;
            self.clock
        }
        fn check(&self) -> Result<(), String> {
            if self.away {
                Err("away".into())
            } else {
                Ok(())
            }
        }
    }

    impl SyncSide for Mem {
        fn snapshot(&mut self) -> Result<Snapshot, String> {
            self.check()?;
            self.snap_head = self.head;
            Ok(self
                .docs
                .iter()
                .map(|(k, (b, at))| {
                    (
                        *k,
                        DocState {
                            sha256: sha(b),
                            at: *at,
                        },
                    )
                })
                .collect())
        }
        fn read(&mut self, key: DocKey) -> Result<Vec<u8>, String> {
            self.check()?;
            self.docs
                .get(&key)
                .map(|(b, _)| b.clone())
                .ok_or_else(|| "missing".into())
        }
        fn snapshot_seq(&self) -> u64 {
            self.snap_head
        }
        fn write(&mut self, key: DocKey, bytes: &[u8], keep: bool) -> Result<String, String> {
            self.check()?;
            if self.fail_writes > 0 {
                self.fail_writes -= 1;
                return Err("timed out".into());
            }
            let at = self.tick();
            if let Some((old, _)) = self.docs.insert(key, (bytes.to_vec(), at))
                && keep
            {
                self.history.entry(key).or_default().push(old);
            }
            self.trash.remove(&key);
            Ok(sha(bytes))
        }
        fn trash(&mut self, key: DocKey) -> Result<(), String> {
            self.check()?;
            self.delete(key);
            Ok(())
        }
        fn conflict_copy(
            &mut self,
            _key: DocKey,
            copy: DocKey,
            bytes: &[u8],
        ) -> Result<(Vec<u8>, String), String> {
            self.check()?;
            let mut v: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            v["name"] = format!("{} (conflict)", v["name"].as_str().unwrap()).into();
            let b = serde_json::to_vec(&v).unwrap();
            let at = self.tick();
            self.docs.insert(copy, (b.clone(), at));
            Ok((b.clone(), sha(&b)))
        }
        fn media_item(&mut self, sha256: &str) -> Result<Option<(String, u64)>, String> {
            Ok(self
                .media
                .get(sha256)
                .map(|(i, b)| (i.clone(), b.len() as u64)))
        }
        fn media_read(&mut self, sha256: &str, offset: u64, len: usize) -> Result<Vec<u8>, String> {
            let (_, b) = self.media.get(sha256).ok_or("no such file")?;
            let start = (offset as usize).min(b.len());
            Ok(b[start..(start + len).min(b.len())].to_vec())
        }
        fn media_put(
            &mut self,
            sha256: &str,
            _name: &str,
            size: u64,
            offset: u64,
            bytes: &[u8],
        ) -> Result<Option<String>, String> {
            if offset == 0 {
                self.part.clear();
            }
            self.part.extend_from_slice(bytes);
            if (self.part.len() as u64) < size {
                return Ok(None);
            }
            if sha(&self.part) != sha256 {
                return Err("the file's SHA-256 differs".into());
            }
            let item = format!("item-{}", self.media.len() + 1);
            self.media.insert(
                sha256.to_string(),
                (item.clone(), std::mem::take(&mut self.part)),
            );
            Ok(Some(item))
        }
    }

    fn link() -> SyncLink {
        let mut links = SyncLinks::default();
        links
            .link(
                CollectionId::new(),
                "server-b",
                "BOX-B",
                CollectionId::new(),
            )
            .unwrap()
            .clone()
    }

    fn pres() -> DocKey {
        DocKey::new(DocumentKind::Presentation, uuid::Uuid::new_v4())
    }

    fn theme() -> DocKey {
        DocKey::new(DocumentKind::Theme, uuid::Uuid::new_v4())
    }

    fn sync(l: &mut SyncLink, a: &mut Mem, b: &mut Mem) -> Outcome {
        run(l, a, b, std::time::SystemTime::UNIX_EPOCH).unwrap()
    }

    #[test]
    fn the_first_run_copies_each_sides_documents_to_the_other() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let (p, q) = (pres(), pres());
        a.edit(p, "Song A", "one", 1);
        b.edit(q, "Song B", "two", 1);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!((o.to_here, o.to_there), (1, 1));
        assert_eq!(b.text(p).as_deref(), Some("one"));
        assert_eq!(a.text(q).as_deref(), Some("two"));
        assert_eq!(l.base.len(), 2);
        // Nothing changed: nothing to do.
        assert!(
            plan(
                &l.base_keys(),
                &a.snapshot().unwrap(),
                &b.snapshot().unwrap()
            )
            .is_empty()
        );
    }

    #[test]
    fn an_edit_on_either_side_goes_to_the_other() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        b.edit(p, "Song", "v2 on b", 5);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(o.to_here, 1);
        assert_eq!(a.text(p).as_deref(), Some("v2 on b"));
        a.edit(p, "Song", "v3 on a", 9);
        sync(&mut l, &mut a, &mut b);
        assert_eq!(b.text(p).as_deref(), Some("v3 on a"));
        assert!(l.conflicts.is_empty());
    }

    #[test]
    fn edits_on_both_sides_the_newer_wins_and_the_loser_goes_into_the_history() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.edit(p, "Song", "older on a", 10);
        b.edit(p, "Song", "newer on b", 20);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(a.text(p).as_deref(), Some("newer on b"));
        assert_eq!(b.text(p).as_deref(), Some("newer on b"));
        // The loser, a's edit, kept in a's history.
        let kept = &a.history[&p];
        assert_eq!(body(kept.last().unwrap()), "older on a");
        assert_eq!(o.conflicts.len(), 1);
        assert_eq!(o.conflicts[0].winner, Side::There);
        assert_eq!(o.conflicts[0].copy, None);
        assert_eq!(l.conflicts.len(), 1, "flagged until dismissed");
        // The other way round: a newer.
        a.edit(p, "Song", "newest on a", 40);
        b.edit(p, "Song", "older on b", 30);
        sync(&mut l, &mut a, &mut b);
        assert_eq!(b.text(p).as_deref(), Some("newest on a"));
        assert_eq!(body(b.history[&p].last().unwrap()), "older on b");
    }

    #[test]
    fn a_conflict_on_a_kind_without_history_keeps_the_loser_as_a_conflict_copy_on_both_sides() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let t = theme();
        a.edit(t, "Theme", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.edit(t, "Theme", "newer on a", 20);
        b.edit(t, "Theme", "older on b", 10);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(b.text(t).as_deref(), Some("newer on a"));
        let copy = DocKey::parse(o.conflicts[0].copy.as_deref().unwrap()).unwrap();
        for side in [&a, &b] {
            let (bytes, _) = &side.docs[&copy];
            let v: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(v["name"], "Theme (conflict)");
            assert_eq!(v["body"], "older on b");
        }
        assert!(b.history.is_empty());
        // Both sides agree afterwards.
        assert!(
            plan(
                &l.base_keys(),
                &a.snapshot().unwrap(),
                &b.snapshot().unwrap()
            )
            .is_empty()
        );
    }

    #[test]
    fn the_same_edit_on_both_sides_is_no_conflict() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.edit(p, "Song", "same", 5);
        b.edit(p, "Song", "same", 6);
        let o = sync(&mut l, &mut a, &mut b);
        assert!(o.conflicts.is_empty());
        assert_eq!((o.to_here, o.to_there), (0, 0));
        assert_eq!(l.base[&p.text()].here, sha(&doc("Song", "same")));
    }

    #[test]
    fn a_delete_goes_to_the_trash_on_the_other_side_never_a_hard_delete() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.delete(p);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(o.trashed_there, 1);
        assert_eq!(b.text(p), None);
        assert_eq!(body(&b.trash[&p]), "v1", "in b's trash");
        assert!(!l.base.contains_key(&p.text()));
        // Restored from the trash on b: it is a new document again, and goes back to a.
        let restored = b.trash.remove(&p).unwrap();
        b.docs.insert(p, (restored, 9));
        sync(&mut l, &mut a, &mut b);
        assert_eq!(a.text(p).as_deref(), Some("v1"));
    }

    #[test]
    fn an_edit_wins_over_a_delete_on_the_other_side() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.delete(p);
        b.edit(p, "Song", "edited on b", 5);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(o.trashed_there, 0);
        assert_eq!(a.text(p).as_deref(), Some("edited on b"));
        // Deleted on both sides: forgotten.
        a.delete(p);
        b.delete(p);
        sync(&mut l, &mut a, &mut b);
        assert!(!l.base.contains_key(&p.text()));
        assert!(a.trash.contains_key(&p) && b.trash.contains_key(&p));
    }

    #[test]
    fn a_side_that_was_away_catches_up_on_every_change_made_meanwhile() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let (p, q, r) = (pres(), pres(), theme());
        a.edit(p, "One", "v1", 1);
        a.edit(q, "Two", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        // b goes away: the run fails and changes nothing.
        b.away = true;
        a.edit(p, "One", "v2", 5);
        assert!(run(&mut l, &mut a, &mut b, std::time::SystemTime::UNIX_EPOCH).is_err());
        a.edit(p, "One", "v3", 6);
        a.delete(q);
        a.edit(r, "Three", "new", 7);
        // Back: everything made meanwhile arrives in one run.
        b.away = false;
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(b.text(p).as_deref(), Some("v3"));
        assert!(b.trash.contains_key(&q));
        assert_eq!(b.text(r).as_deref(), Some("new"));
        assert_eq!((o.to_there, o.trashed_there), (2, 1));
        assert!(o.failed.is_empty());
    }

    #[test]
    fn a_failed_step_keeps_the_base_so_the_next_run_tries_again() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        // b lists and reads, but every write fails.
        struct Flaky<'a>(&'a mut Mem);
        impl SyncSide for Flaky<'_> {
            fn snapshot(&mut self) -> Result<Snapshot, String> {
                self.0.snapshot()
            }
            fn snapshot_seq(&self) -> u64 {
                self.0.snapshot_seq()
            }
            fn read(&mut self, k: DocKey) -> Result<Vec<u8>, String> {
                self.0.read(k)
            }
            fn write(&mut self, _: DocKey, _: &[u8], _: bool) -> Result<String, String> {
                Err("disk full".into())
            }
            fn trash(&mut self, k: DocKey) -> Result<(), String> {
                self.0.trash(k)
            }
            fn conflict_copy(
                &mut self,
                k: DocKey,
                c: DocKey,
                b: &[u8],
            ) -> Result<(Vec<u8>, String), String> {
                self.0.conflict_copy(k, c, b)
            }
            fn media_item(&mut self, s: &str) -> Result<Option<(String, u64)>, String> {
                self.0.media_item(s)
            }
            fn media_read(&mut self, s: &str, o: u64, l: usize) -> Result<Vec<u8>, String> {
                self.0.media_read(s, o, l)
            }
            fn media_put(
                &mut self,
                s: &str,
                n: &str,
                z: u64,
                o: u64,
                b: &[u8],
            ) -> Result<Option<String>, String> {
                self.0.media_put(s, n, z, o, b)
            }
        }
        let o = run(
            &mut l,
            &mut a,
            &mut Flaky(&mut b),
            std::time::SystemTime::UNIX_EPOCH,
        )
        .unwrap();
        assert_eq!(o.failed.len(), 1);
        assert!(l.base.is_empty());
        sync(&mut l, &mut a, &mut b);
        assert_eq!(b.text(p).as_deref(), Some("v1"));
    }

    #[test]
    fn a_document_refused_until_another_arrives_lands_in_the_same_run() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let (p, q) = (pres(), pres());
        // (The one copied first refers to the other: a playlist in a new folder, say.)
        let (child, parent) = if p < q { (p, q) } else { (q, p) };
        a.edit(child, "In the folder", "child", 1);
        a.edit(parent, "Folder", "parent", 1);
        struct Needs<'a>(&'a mut Mem, DocKey, DocKey);
        impl SyncSide for Needs<'_> {
            fn snapshot(&mut self) -> Result<Snapshot, String> {
                self.0.snapshot()
            }
            fn snapshot_seq(&self) -> u64 {
                self.0.snapshot_seq()
            }
            fn read(&mut self, k: DocKey) -> Result<Vec<u8>, String> {
                self.0.read(k)
            }
            fn write(&mut self, k: DocKey, b: &[u8], keep: bool) -> Result<String, String> {
                if k == self.1 && !self.0.docs.contains_key(&self.2) {
                    return Err("that folder does not exist".into());
                }
                self.0.write(k, b, keep)
            }
            fn trash(&mut self, k: DocKey) -> Result<(), String> {
                self.0.trash(k)
            }
            fn conflict_copy(
                &mut self,
                k: DocKey,
                c: DocKey,
                b: &[u8],
            ) -> Result<(Vec<u8>, String), String> {
                self.0.conflict_copy(k, c, b)
            }
            fn media_item(&mut self, s: &str) -> Result<Option<(String, u64)>, String> {
                self.0.media_item(s)
            }
            fn media_read(&mut self, s: &str, o: u64, l: usize) -> Result<Vec<u8>, String> {
                self.0.media_read(s, o, l)
            }
            fn media_put(
                &mut self,
                s: &str,
                n: &str,
                z: u64,
                o: u64,
                b: &[u8],
            ) -> Result<Option<String>, String> {
                self.0.media_put(s, n, z, o, b)
            }
        }
        let o = run(
            &mut l,
            &mut a,
            &mut Needs(&mut b, child, parent),
            std::time::SystemTime::UNIX_EPOCH,
        )
        .unwrap();
        assert!(o.failed.is_empty(), "{:?}", o.failed);
        assert_eq!(o.to_there, 2);
        assert_eq!(b.text(child).as_deref(), Some("child"));
    }

    #[test]
    fn unlinking_forgets_the_link_and_changes_nothing() {
        let root = std::env::temp_dir().join(format!("codex-sync-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let dir = Dir(root);
        let mut links = SyncLinks::default();
        let col = CollectionId::new();
        let id = links
            .link(col, "server-b", "BOX-B", CollectionId::new())
            .unwrap()
            .id;
        assert!(
            links
                .link(col, "server-c", "BOX-C", CollectionId::new())
                .is_err(),
            "one link per collection"
        );
        links.save(dir.path()).unwrap();
        let mut back = SyncLinks::load(dir.path());
        assert_eq!(back, links);

        let (mut a, mut b) = (Mem::default(), Mem::default());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        let l = back.links.iter_mut().find(|l| l.id == id).unwrap();
        sync(l, &mut a, &mut b);
        let gone = back.unlink(id).unwrap();
        assert_eq!(gone.collection, col);
        assert!(back.links.is_empty());
        back.save(dir.path()).unwrap();
        assert!(SyncLinks::load(dir.path()).links.is_empty());
        // Both collections keep what they have.
        assert_eq!(a.text(p).as_deref(), Some("v1"));
        assert_eq!(b.text(p).as_deref(), Some("v1"));
        assert!(back.unlink(id).is_none());
    }

    #[test]
    fn conflicts_are_flagged_until_dismissed() {
        let mut links = SyncLinks::default();
        let id = links
            .link(CollectionId::new(), "s", "B", CollectionId::new())
            .unwrap()
            .id;
        let (mut a, mut b) = (Mem::default(), Mem::default());
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut links.links[0], &mut a, &mut b);
        a.edit(p, "Song", "a", 2);
        b.edit(p, "Song", "b", 3);
        sync(&mut links.links[0], &mut a, &mut b);
        assert_eq!(links.links[0].conflicts.len(), 1);
        assert!(links.dismiss(id));
        assert!(links.links[0].conflicts.is_empty());
    }

    /// Removes the folder when the test ends.
    struct Dir(std::path::PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_media_asset_brings_its_file_and_points_at_the_item_there() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        // A file bigger than one piece, on a only.
        let file: Vec<u8> = (0..(MEDIA_CHUNK + 1000)).map(|i| (i % 251) as u8).collect();
        let file_sha = sha(&file);
        a.media
            .insert(file_sha.clone(), ("a-item".into(), file.clone()));
        let k = DocKey::new(DocumentKind::MediaAsset, uuid::Uuid::new_v4());
        let asset = serde_json::json!({
            "id": k.id.to_string(),
            "name": "Sunrise loop",
            "location": {"type": "library", "id": "a-item", "sha256": file_sha},
        });
        let parsed: model::MediaAsset = serde_json::from_value(asset.clone()).unwrap();
        a.docs.insert(k, (serde_json::to_vec(&parsed).unwrap(), 1));
        let o = sync(&mut l, &mut a, &mut b);
        assert!(o.failed.is_empty(), "{:?}", o.failed);
        assert_eq!(b.media[&file_sha].1, file, "the file arrived whole");
        let there: model::MediaAsset = serde_json::from_slice(&b.docs[&k].0).unwrap();
        assert_eq!(
            there.location,
            model::AssetLocation::Library {
                id: "item-1".into(),
                sha256: file_sha.clone()
            }
        );
        // Stored differently on each side, it is still in step.
        assert!(
            plan(
                &l.base_keys(),
                &a.snapshot().unwrap(),
                &b.snapshot().unwrap()
            )
            .is_empty()
        );
        // Deleted on b: an asset isn't trashed by a sync; it comes back.
        b.delete(k);
        sync(&mut l, &mut a, &mut b);
        assert!(b.docs.contains_key(&k));
        assert!(a.trash.is_empty());
    }

    /// The "(conflict)" documents a side has.
    fn conflict_copies(m: &Mem) -> Vec<DocKey> {
        m.docs
            .iter()
            .filter(|(_, (b, _))| {
                serde_json::from_slice::<serde_json::Value>(b).unwrap()["name"]
                    .as_str()
                    .is_some_and(|n| n.ends_with("(conflict)"))
            })
            .map(|(k, _)| *k)
            .collect()
    }

    #[test]
    fn a_conflict_copy_step_tried_again_makes_no_second_copy() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let t = theme();
        a.edit(t, "Theme", "v1", 1);
        sync(&mut l, &mut a, &mut b);
        a.edit(t, "Theme", "newer on a", 20);
        b.edit(t, "Theme", "older on b", 10);
        // The copy is made on b, then writing it on a times out: the step fails.
        a.fail_writes = 1;
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(o.failed.len(), 1, "{o:?}");
        assert_eq!(conflict_copies(&b).len(), 1);
        // The next run tries again: the same copy, on both sides, once.
        let o = sync(&mut l, &mut a, &mut b);
        assert!(o.failed.is_empty(), "{:?}", o.failed);
        assert_eq!(conflict_copies(&b).len(), 1, "one copy on b");
        assert_eq!(
            conflict_copies(&a),
            conflict_copies(&b),
            "the same copy on a"
        );
        assert_eq!(b.text(t).as_deref(), Some("newer on a"));
        assert!(
            plan(
                &l.base_keys(),
                &a.snapshot().unwrap(),
                &b.snapshot().unwrap()
            )
            .is_empty()
        );
    }

    #[test]
    fn the_positions_kept_are_those_before_the_snapshot_so_changes_during_a_run_stay_due() {
        let (mut a, mut b, mut l) = (Mem::default(), Mem::default(), link());
        let p = pres();
        b.edit(p, "Song", "v1", 1);
        let (before_a, before_b) = (a.head, b.head);
        let o = sync(&mut l, &mut a, &mut b);
        assert_eq!(o.to_here, 1);
        // The run's write (as any change after the snapshot) moved a's log on: a's position
        // kept is the one before, so the link is due once more and nothing is missed.
        assert_eq!(l.seqs, (before_a, before_b));
        assert!(a.head > l.seqs.0);
        // That next run finds nothing to do and catches up.
        sync(&mut l, &mut a, &mut b);
        assert_eq!(l.seqs, (a.head, b.head));
    }

    #[test]
    fn a_run_keeps_only_its_own_fields_on_the_link_as_stored_now() {
        let (mut a, mut b) = (Mem::default(), Mem::default());
        let mut stored = link();
        let p = pres();
        a.edit(p, "Song", "v1", 1);
        sync(&mut stored, &mut a, &mut b);
        a.edit(p, "Song", "a", 2);
        b.edit(p, "Song", "b", 3);
        sync(&mut stored, &mut a, &mut b);
        assert_eq!(stored.conflicts.len(), 1);
        // A run starts from the link as stored; meanwhile the conflict is dismissed and the
        // other collection's name is seen anew.
        let mut ran = stored.clone();
        stored.conflicts.clear();
        stored.remote_name = "Main Hall".into();
        a.edit(p, "Song", "a2", 4);
        b.edit(p, "Song", "b2", 5);
        let o = sync(&mut ran, &mut a, &mut b);
        assert_eq!(o.conflicts.len(), 1);
        stored.keep_run(ran.clone(), &o.conflicts);
        assert_eq!(
            stored.conflicts, o.conflicts,
            "the dismissed one stays dismissed"
        );
        assert_eq!(stored.remote_name, "Main Hall");
        assert_eq!(
            (&stored.base, stored.seqs, &stored.last_run),
            (&ran.base, ran.seqs, &ran.last_run)
        );
    }

    #[test]
    fn doc_keys_read_back() {
        let k = pres();
        assert_eq!(DocKey::parse(&k.text()), Some(k));
        assert_eq!(DocKey::parse("nope/123"), None);
    }
}

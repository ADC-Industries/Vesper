//! Two-way sync of a collection between a box's own Codex and the site server's (owner,
//! 2026-12-05): the two ends of [`super::sync`] and the runs.
//!
//! **Who runs it.** The box showing its own Codex (it keeps the links,
//! `codex/sync-links.json`, and its link to the site's server, [`super::mirror`]). The site
//! server's Codex is the other end: the box asks it over that link ([`SYNC_APPLY`] for the
//! documents, [`SYNC_MEDIA`] for media files), and it answers with its own end, [`Local`], as
//! for its own edits (the writer, its history, its trash).
//!
//! **When.** At each poll of the site's server (`CodexOptions::mirror_poll`, 30 s) when either
//! collection's change log moved on since the last run, at once after the site's server
//! pushes a change of the synced collection ([`super::link::CHANGED`]: the box asks about it
//! in its `hello`), and on `POST /codex/sync-links/{id}/run`. A box that was away (or the
//! site's server) catches up at its next poll: the base says what each side last saw.
//!
//! | Kind | Request | Answer |
//! |---|---|---|
//! | [`SYNC_APPLY`] | [`SyncOp`] `{op: snapshot \| read \| write \| trash \| conflictCopy \| mediaItem, …}` | [`SyncAnswer`] |
//! | [`SYNC_MEDIA`] | JSON [`MediaPiece`] `{sha256, name, size, offset, len?}`, then (a put) a NUL byte and the bytes | a read: the bytes; a put: `{item?}` |

use crate::Shared;
use crate::mirror::Way;
use crate::sync::{self, DocKey, DocState, Snapshot, SyncLink, SyncLinks, SyncSide};
use idn_open_protocol::channel::Reply;
use model::{ChangeBy, CollectionId, DocumentKind};
use protocol::{ApiError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The site server's end of a sync: documents.
pub const SYNC_APPLY: &str = "vesper.codex.sync_apply";
/// The site server's end of a sync: media files, in pieces.
pub const SYNC_MEDIA: &str = "vesper.codex.sync_media";

/// How long one request may take (a write takes the writer; a media piece is 2 MiB).
const TIMEOUT: Duration = Duration::from_secs(60);

/// One load-change-save of the links at a time.
static LINKS: Mutex<()> = Mutex::new(());
/// One run at a time (the poll's and one asked for).
static RUN: Mutex<()> = Mutex::new(());

/// [`SYNC_APPLY`]'s request.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SyncOp {
    /// The collection's documents.
    Snapshot { collection: CollectionId },
    /// A document's file.
    Read {
        collection: CollectionId,
        doc: String,
    },
    /// Writes a document (`keep`: the one it replaces goes into its history).
    Write {
        collection: CollectionId,
        doc: String,
        body: String,
        keep: bool,
        machine: String,
    },
    /// Moves a document to the trash.
    Trash {
        collection: CollectionId,
        doc: String,
        machine: String,
    },
    /// A "(conflict)" copy (`copy`) beside a document.
    ConflictCopy {
        collection: CollectionId,
        doc: String,
        copy: String,
        body: String,
        machine: String,
    },
    /// The library item with a file of that SHA-256.
    MediaItem { sha256: String },
}

/// [`SYNC_APPLY`]'s answer (the fields of its op).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncAnswer {
    /// `snapshot`: the documents (`presentation/<id>`, SHA-256, last change in ms).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docs: Vec<(String, String, u64)>,
    /// `snapshot`: the change log's position.
    #[serde(default)]
    pub seq: u64,
    /// `read`, `conflictCopy`: the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// `write`, `conflictCopy`: the stored file's SHA-256.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// `mediaItem`: the item and its file's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<(String, u64)>,
}

/// [`SYNC_MEDIA`]'s header: a read (`len`) or a put (the bytes after a NUL byte).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaPiece {
    pub sha256: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub offset: u64,
    /// A read: how many bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len: Option<usize>,
    /// The collection a put is for (its library folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionId>,
}

fn bad(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn key_of(doc: &str) -> Result<DocKey, String> {
    DocKey::parse(doc).ok_or_else(|| format!("not a document of a collection: {doc}"))
}

/// The REST path that deletes a document of `kind` (into the trash), for the kinds a sync
/// deletes ([`sync::trashable`]).
fn delete_path(kind: DocumentKind) -> Option<&'static str> {
    Some(match kind {
        DocumentKind::Library => "/libraries",
        DocumentKind::Presentation => "/presentations",
        DocumentKind::PlaylistNode => "/playlists",
        DocumentKind::Theme => "/themes",
        DocumentKind::MediaBin => "/media-bins",
        DocumentKind::GlobalGroup => "/groups",
        DocumentKind::Timer => "/timers",
        DocumentKind::Message => "/messages",
        DocumentKind::Prop => "/props",
        DocumentKind::Macro => "/macros",
        DocumentKind::ClearGroup => "/clear-groups",
        DocumentKind::StageLayout => "/stage-layouts",
        DocumentKind::TranseptScene => "/transept-scenes",
        DocumentKind::TranseptTitle => "/transept-titles",
        _ => return None,
    })
}

/// A collection of this server's Codex as one end of a sync: written as its own edits are
/// (the writer, its history and trash; by `machine`, the box running the sync).
pub struct Local {
    sh: Arc<Shared>,
    collection: CollectionId,
    by: ChangeBy,
    /// The change log's position read before the last snapshot.
    snap_seq: u64,
}

impl Local {
    pub fn new(sh: &Arc<Shared>, collection: CollectionId, machine: &str) -> Local {
        Local {
            sh: sh.clone(),
            collection,
            by: ChangeBy {
                client: "sync".into(),
                client_id: None,
                machine: machine.to_string(),
            },
            snap_seq: 0,
        }
    }

    fn dir(&self) -> Result<PathBuf, String> {
        let codex = self.sh.codex();
        if codex.collection(self.collection).is_none() {
            return Err(format!(
                "collection {} is not in the Codex",
                self.collection
            ));
        }
        Ok(codex.layout.collection(self.collection))
    }

    fn path(&self, key: DocKey) -> Result<PathBuf, String> {
        Ok(self
            .dir()?
            .join("portable")
            .join(crate::data::kind_dir(key.kind))
            .join(format!("{}.json", key.id)))
    }

    fn runtime(&self) -> Result<(Arc<dyn crate::Show>, tokio::runtime::Handle), String> {
        self.sh
            .mirror()
            .show()
            .ok_or_else(|| "the server isn't started yet".to_string())
    }

    /// Writes `v` through the writer; the stored file and its SHA-256.
    fn merge(&self, key: DocKey, v: Value) -> Result<(Vec<u8>, String), String> {
        let (show, rt) = self.runtime()?;
        let (sh, col, by) = (self.sh.clone(), self.collection, self.by.clone());
        let r = rt
            .block_on(async move {
                sh.codex_writer()
                    .merge(&sh, &*show, col, vec![(key.kind, v)], by)
                    .await
            })
            .map_err(|e| e.error.message)?;
        if let Some(s) = r.skipped.first() {
            return Err(format!("{}: {}", s.name, s.reason));
        }
        let stored = std::fs::read(self.path(key)?).map_err(bad)?;
        let sha = crate::link::sha_hex(&stored);
        Ok((stored, sha))
    }

    /// The media library's folder for files a sync brings.
    fn folder(&self) -> String {
        let name = self
            .sh
            .codex()
            .collection(self.collection)
            .map(|c| c.collection.name.clone())
            .unwrap_or_default();
        crate::library::folder_for(&name, self.collection)
    }

    fn staging(&self, sha256: &str) -> PathBuf {
        self.sh
            .codex()
            .layout
            .codex()
            .join("sync-staging")
            .join(format!("{}.part", &sha256[..sha256.len().min(64)]))
    }

    /// The change log's position.
    pub fn seq(&self) -> u64 {
        self.sh.codex_writer().head(&self.sh, self.collection)
    }
}

impl SyncSide for Local {
    fn snapshot(&mut self) -> Result<Snapshot, String> {
        // (The position first: a change made while the files are read stays due.)
        self.snap_seq = self.seq();
        Ok(snapshot_of(&self.dir()?))
    }

    fn snapshot_seq(&self) -> u64 {
        self.snap_seq
    }

    fn read(&mut self, key: DocKey) -> Result<Vec<u8>, String> {
        std::fs::read(self.path(key)?).map_err(|e| format!("{}: {e}", key.text()))
    }

    fn write(&mut self, key: DocKey, bytes: &[u8], keep_replaced: bool) -> Result<String, String> {
        let v: Value = serde_json::from_slice(bytes).map_err(bad)?;
        let path = self.path(key)?;
        if keep_replaced
            && crate::history::kept(key.kind)
            && let Ok(old) = std::fs::read(&path)
        {
            let settings = self.sh.codex_writer().history_settings(&self.sh);
            crate::history::keep(
                &crate::history::dir(&self.dir()?, key.kind, key.id),
                &old,
                &self.by,
                SystemTime::now(),
                crate::history::rules(key.kind, &settings),
                true,
            )
            .map_err(bad)?;
        }
        Ok(self.merge(key, v)?.1)
    }

    fn trash(&mut self, key: DocKey) -> Result<(), String> {
        let Some(base) = delete_path(key.kind) else {
            return Ok(());
        };
        let router = self
            .sh
            .codex_link()
            .router()
            .ok_or("the server's routes aren't up yet")?;
        let (_, rt) = self.runtime()?;
        let req = crate::write_through::WriteRequest {
            v: crate::link::VERSION,
            id: uuid::Uuid::new_v4().to_string(),
            valid_ms: crate::write_through::valid_for(crate::write_through::TIMEOUT),
            collection: self.collection,
            machine: self.by.machine.clone(),
            client: crate::write_through::WriteClient {
                access: crate::write_through::ClientAccess::Local,
                id: None,
                name: None,
            },
            method: "DELETE".into(),
            path: format!("{base}/{}", key.id),
            query: None,
            headers: Vec::new(),
            body: String::new(),
        };
        let sh = self.sh.clone();
        let a = rt
            .block_on(crate::write_through::execute(
                sh,
                router,
                req,
                tokio::time::Instant::now(),
            ))
            .map_err(|e| e.message)?;
        // (Gone already: as good.)
        if (200..300).contains(&a.status) || a.status == 404 {
            Ok(())
        } else {
            Err(format!("deleting {}: {} {}", key.text(), a.status, a.body))
        }
    }

    fn conflict_copy(
        &mut self,
        key: DocKey,
        copy: DocKey,
        bytes: &[u8],
    ) -> Result<(Vec<u8>, String), String> {
        if copy.kind != key.kind {
            return Err(format!("{} is no copy of {}", copy.text(), key.text()));
        }
        let mut v: Value = serde_json::from_slice(bytes).map_err(bad)?;
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        v["id"] = Value::String(copy.id.to_string());
        v["name"] = Value::String(format!("{name} (conflict)"));
        self.merge(copy, v)
    }

    fn media_item(&mut self, sha256: &str) -> Result<Option<(String, u64)>, String> {
        Ok(self.sh.library().by_sha(sha256).map(|(item, path)| {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            (item, size)
        }))
    }

    fn media_read(&mut self, sha256: &str, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        let (_, path) = self
            .sh
            .library()
            .by_sha(sha256)
            .ok_or("the media library hasn't that file")?;
        let mut f = std::fs::File::open(&path).map_err(bad)?;
        f.seek(SeekFrom::Start(offset)).map_err(bad)?;
        let mut buf = Vec::with_capacity(len.min(sync::MEDIA_CHUNK));
        f.take(len.min(sync::MEDIA_CHUNK) as u64)
            .read_to_end(&mut buf)
            .map_err(bad)?;
        Ok(buf)
    }

    fn media_put(
        &mut self,
        sha256: &str,
        name: &str,
        size: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<Option<String>, String> {
        if !sha256.chars().all(|c| c.is_ascii_hexdigit()) || sha256.len() != 64 {
            return Err("not a SHA-256".into());
        }
        let part = self.staging(sha256);
        std::fs::create_dir_all(part.parent().expect("in a folder")).map_err(bad)?;
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if offset == 0 {
            let _ = std::fs::remove_file(&part);
        } else if have != offset {
            return Err(format!("expected the piece at {have}, not {offset}"));
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(bad)?;
        f.write_all(bytes).map_err(bad)?;
        drop(f);
        if offset + (bytes.len() as u64) < size {
            return Ok(None);
        }
        // Whole: checked, then into the library under its name.
        let mut h = sha2::Sha256::new();
        let mut rd = std::fs::File::open(&part).map_err(bad)?;
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = std::io::Read::read(&mut rd, &mut buf).map_err(bad)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != sha256 {
            let _ = std::fs::remove_file(&part);
            return Err("the media file arrived with another SHA-256".into());
        }
        let named = part
            .with_extension("")
            .join(vesper_package::safe_file_name(name));
        std::fs::create_dir_all(named.parent().expect("in a folder")).map_err(bad)?;
        std::fs::rename(&part, &named).map_err(bad)?;
        let r = self.sh.library().import(&named, &self.folder());
        let _ = std::fs::remove_dir_all(named.parent().expect("in a folder"));
        let (item, _, _) = r.map_err(|e| format!("taking “{name}” into the media library: {e}"))?;
        Ok(Some(item))
    }
}

/// A collection's documents (none in the trash) from its folder: each one's SHA-256, and when
/// it last changed from the collection's change log ([`DocState::at`]: the newest entry for
/// it; its file's time when the log doesn't reach it or a change of it isn't appended yet).
pub fn snapshot_of(collection_dir: &std::path::Path) -> Snapshot {
    let log = crate::log::path(collection_dir);
    let mut changed: std::collections::HashMap<(DocumentKind, uuid::Uuid), u64> =
        std::collections::HashMap::new();
    // (An unreadable log: the files' times, as for a document it doesn't reach.)
    for e in crate::log::read(&log).map(|(_, e)| e).unwrap_or_default() {
        if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&e.at) {
            changed.insert((e.kind, e.id), t.timestamp_millis().max(0) as u64);
        }
    }
    for (c, _) in crate::log::pending(&log) {
        changed.remove(&(c.kind, c.id));
    }
    let dir = collection_dir.join("portable");
    let mut out = Snapshot::new();
    for kind in crate::data::COLLECTION_KINDS {
        let Ok(rd) = std::fs::read_dir(dir.join(crate::data::kind_dir(*kind))) else {
            continue;
        };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            let Some(id) = p
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
                .and_then(|n| n.parse::<uuid::Uuid>().ok())
            else {
                continue;
            };
            // (A file gone meanwhile: the next run sees it.)
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            let at = changed.get(&(*kind, id)).copied().unwrap_or_else(|| {
                e.metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            });
            out.insert(
                DocKey::new(*kind, id),
                DocState {
                    sha256: crate::link::sha_hex(&bytes),
                    at,
                },
            );
        }
    }
    out
}

/// The site server's Codex as the other end, over this box's link.
pub struct Remote {
    channel: Way,
    fp: String,
    collection: CollectionId,
    machine: String,
    /// The change log's position at the last snapshot.
    pub seq: u64,
}

impl Remote {
    pub fn new(channel: Way, fp: &str, collection: CollectionId, machine: &str) -> Remote {
        Remote {
            channel,
            fp: fp.to_string(),
            collection,
            machine: machine.to_string(),
            seq: 0,
        }
    }

    fn ask(&self, op: &SyncOp) -> Result<SyncAnswer, String> {
        crate::mirror::ask_api(&self.channel, &self.fp, SYNC_APPLY, op, TIMEOUT)
            .map_err(|e| e.message)
    }

    fn piece(&self, head: &MediaPiece, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut payload = serde_json::to_vec(head).map_err(bad)?;
        if head.len.is_none() {
            payload.push(0);
            payload.extend_from_slice(bytes);
        }
        match self
            .channel
            .request(&self.fp, SYNC_MEDIA, &payload, TIMEOUT)
        {
            Ok(Reply::Ok(b)) => Ok(b),
            Ok(Reply::Error(e)) => Err(e),
            Ok(r) => Err(format!("the site's Codex answered {r:?}")),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl SyncSide for Remote {
    fn snapshot(&mut self) -> Result<Snapshot, String> {
        let a = self.ask(&SyncOp::Snapshot {
            collection: self.collection,
        })?;
        self.seq = a.seq;
        Ok(a.docs
            .into_iter()
            .filter_map(|(doc, sha256, at)| Some((DocKey::parse(&doc)?, DocState { sha256, at })))
            .collect())
    }

    fn snapshot_seq(&self) -> u64 {
        self.seq
    }

    fn read(&mut self, key: DocKey) -> Result<Vec<u8>, String> {
        let a = self.ask(&SyncOp::Read {
            collection: self.collection,
            doc: key.text(),
        })?;
        Ok(a.body.unwrap_or_default().into_bytes())
    }

    fn write(&mut self, key: DocKey, bytes: &[u8], keep_replaced: bool) -> Result<String, String> {
        let a = self.ask(&SyncOp::Write {
            collection: self.collection,
            doc: key.text(),
            body: String::from_utf8(bytes.to_vec()).map_err(bad)?,
            keep: keep_replaced,
            machine: self.machine.clone(),
        })?;
        a.sha256.ok_or_else(|| "no SHA-256 in the answer".into())
    }

    fn trash(&mut self, key: DocKey) -> Result<(), String> {
        self.ask(&SyncOp::Trash {
            collection: self.collection,
            doc: key.text(),
            machine: self.machine.clone(),
        })
        .map(|_| ())
    }

    fn conflict_copy(
        &mut self,
        key: DocKey,
        copy: DocKey,
        bytes: &[u8],
    ) -> Result<(Vec<u8>, String), String> {
        let a = self.ask(&SyncOp::ConflictCopy {
            collection: self.collection,
            doc: key.text(),
            copy: copy.text(),
            body: String::from_utf8(bytes.to_vec()).map_err(bad)?,
            machine: self.machine.clone(),
        })?;
        Ok((
            a.body.unwrap_or_default().into_bytes(),
            a.sha256.unwrap_or_default(),
        ))
    }

    fn media_item(&mut self, sha256: &str) -> Result<Option<(String, u64)>, String> {
        Ok(self
            .ask(&SyncOp::MediaItem {
                sha256: sha256.to_string(),
            })?
            .item)
    }

    fn media_read(&mut self, sha256: &str, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        self.piece(
            &MediaPiece {
                sha256: sha256.to_string(),
                name: String::new(),
                size: 0,
                offset,
                len: Some(len),
                collection: None,
            },
            &[],
        )
    }

    fn media_put(
        &mut self,
        sha256: &str,
        name: &str,
        size: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<Option<String>, String> {
        let b = self.piece(
            &MediaPiece {
                sha256: sha256.to_string(),
                name: name.to_string(),
                size,
                offset,
                len: None,
                collection: Some(self.collection),
            },
            bytes,
        )?;
        #[derive(Deserialize)]
        struct Put {
            item: Option<String>,
        }
        Ok(serde_json::from_slice::<Put>(&b).map_err(bad)?.item)
    }
}

/// The site server's answer to [`SYNC_APPLY`] (from a box of its site).
pub fn serve_apply(sh: Arc<Shared>, payload: &[u8]) -> Reply {
    let op: SyncOp = match serde_json::from_slice(payload) {
        Ok(o) => o,
        Err(e) => return Reply::Error(format!("bad request: {e}")),
    };
    let r = (|| -> Result<SyncAnswer, String> {
        Ok(match op {
            SyncOp::Snapshot { collection } => {
                let mut l = Local::new(&sh, collection, "");
                let docs = l
                    .snapshot()?
                    .into_iter()
                    .map(|(k, d)| (k.text(), d.sha256, d.at))
                    .collect();
                SyncAnswer {
                    docs,
                    seq: l.snapshot_seq(),
                    ..SyncAnswer::default()
                }
            }
            SyncOp::Read { collection, doc } => {
                let body = Local::new(&sh, collection, "").read(key_of(&doc)?)?;
                SyncAnswer {
                    body: Some(String::from_utf8(body).map_err(bad)?),
                    ..SyncAnswer::default()
                }
            }
            SyncOp::Write {
                collection,
                doc,
                body,
                keep,
                machine,
            } => SyncAnswer {
                sha256: Some(Local::new(&sh, collection, &machine).write(
                    key_of(&doc)?,
                    body.as_bytes(),
                    keep,
                )?),
                ..SyncAnswer::default()
            },
            SyncOp::Trash {
                collection,
                doc,
                machine,
            } => {
                Local::new(&sh, collection, &machine).trash(key_of(&doc)?)?;
                SyncAnswer::default()
            }
            SyncOp::ConflictCopy {
                collection,
                doc,
                copy,
                body,
                machine,
            } => {
                let (stored, sha) = Local::new(&sh, collection, &machine).conflict_copy(
                    key_of(&doc)?,
                    key_of(&copy)?,
                    body.as_bytes(),
                )?;
                SyncAnswer {
                    body: Some(String::from_utf8(stored).map_err(bad)?),
                    sha256: Some(sha),
                    ..SyncAnswer::default()
                }
            }
            SyncOp::MediaItem { sha256 } => SyncAnswer {
                item: Local::new(&sh, CollectionId::default(), "").media_item(&sha256)?,
                ..SyncAnswer::default()
            },
        })
    })();
    match r {
        Ok(a) => Reply::Ok(serde_json::to_vec(&a).unwrap_or_default()),
        Err(e) => Reply::Error(e),
    }
}

/// The site server's answer to [`SYNC_MEDIA`].
pub fn serve_media(sh: Arc<Shared>, payload: &[u8]) -> Reply {
    let (head, bytes) = match payload.iter().position(|b| *b == 0) {
        Some(i) => (&payload[..i], &payload[i + 1..]),
        None => (payload, &[][..]),
    };
    let head: MediaPiece = match serde_json::from_slice(head) {
        Ok(h) => h,
        Err(e) => return Reply::Error(format!("bad request: {e}")),
    };
    let mut l = Local::new(&sh, head.collection.unwrap_or_default(), "");
    let r = match head.len {
        Some(len) => l.media_read(&head.sha256, head.offset, len),
        None => l
            .media_put(&head.sha256, &head.name, head.size, head.offset, bytes)
            .map(|item| {
                serde_json::to_vec(&serde_json::json!({ "item": item })).unwrap_or_default()
            }),
    };
    match r {
        Ok(b) => Reply::Ok(b),
        Err(e) => Reply::Error(e),
    }
}

/// Where this server keeps its links.
fn codex_dir(sh: &Shared) -> PathBuf {
    sh.codex().layout.codex()
}

/// The links kept (a copy).
pub fn links(sh: &Shared) -> SyncLinks {
    let _g = crate::lock(&LINKS);
    SyncLinks::load(&codex_dir(sh))
}

/// Changes the links kept (saved after).
pub fn change<R>(sh: &Shared, f: impl FnOnce(&mut SyncLinks) -> R) -> Result<R, ApiError> {
    let _g = crate::lock(&LINKS);
    let dir = codex_dir(sh);
    let mut l = SyncLinks::load(&dir);
    let r = f(&mut l);
    l.save(&dir)
        .map_err(|e| ApiError::new(ErrorCode::Internal, format!("keeping the sync links: {e}")))?;
    Ok(r)
}

/// The site server's collection a box's sync follows first (asked about in its `hello`, so
/// the site's server pushes its changes).
pub fn followed(sh: &Shared, site_server: &str) -> Option<CollectionId> {
    links(sh)
        .links
        .iter()
        .find(|l| l.server_id == site_server)
        .map(|l| l.remote_collection)
}

/// Runs one link (by ID) now, over `channel` to the site's Codex `fp` (blocking): what it
/// did. The link's base, positions, last run and conflicts are kept.
pub fn run_link(
    sh: &Arc<Shared>,
    channel: &Way,
    fp: &str,
    id: uuid::Uuid,
) -> Result<sync::Outcome, ApiError> {
    let _r = crate::lock(&RUN);
    let machine = sh.auth().identity().id.to_string();
    let Some(mut link) = links(sh).links.into_iter().find(|l| l.id == id) else {
        return Err(ApiError::new(ErrorCode::NotFound, "no such sync link"));
    };
    let mut here = Local::new(sh, link.collection, &machine);
    let mut there = Remote::new(channel.clone(), fp, link.remote_collection, &machine);
    let r = sync::run(&mut link, &mut here, &mut there, SystemTime::now());
    let outcome = match r {
        Ok(o) => {
            link.problem = o.failed.first().cloned();
            Some(o)
        }
        Err(e) => {
            link.problem = Some(e);
            None
        }
    };
    let problem = link.problem.clone();
    let added = outcome
        .as_ref()
        .map(|o| o.conflicts.clone())
        .unwrap_or_default();
    // Only what the run owns, on the link as stored now (a Dismiss meanwhile stays; unlinked
    // meanwhile: nothing kept).
    change(sh, |l| {
        if let Some(x) = l.links.iter_mut().find(|x| x.id == id) {
            x.keep_run(link, &added);
        }
    })?;
    super::writer::codex_changed(sh, &[protocol::CodexPart::Collections], None);
    outcome.ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            problem.unwrap_or_else(|| "the sync didn't run".into()),
        )
    })
}

/// At a poll of the site's server (its `hello`): runs every link with it whose collections
/// moved on since its last run (`force`: every link: after a push, or back after being away).
pub fn run_due(sh: &Arc<Shared>, channel: &Way, fp: &str, hello: &super::link::Hello, force: bool) {
    for link in links(sh).links {
        if link.server_id != hello.server_id {
            continue;
        }
        let there = hello
            .collections
            .iter()
            .find(|c| c.collection.id == link.remote_collection)
            .map(|c| c.seq);
        let here = sh.codex_writer().head(sh, link.collection);
        let due = force
            || link.last_run.is_none()
            || link.problem.is_some()
            || there != Some(link.seqs.1)
            || here != link.seqs.0;
        if !due {
            continue;
        }
        match run_link(sh, channel, fp, link.id) {
            Ok(o) if o.to_here + o.to_there + o.trashed_here + o.trashed_there > 0 => {
                tracing::info!(collection = %link.collection, to_here = o.to_here, to_there = o.to_there, trashed_here = o.trashed_here, trashed_there = o.trashed_there, conflicts = o.conflicts.len(), "Codex sync: ran")
            }
            Ok(_) => {}
            Err(e) => tracing::debug!(collection = %link.collection, "Codex sync: {}", e.message),
        }
    }
}

/// A link as Oriel shows it.
pub fn info(sh: &Shared, l: &SyncLink, site_name: &str) -> protocol::SyncLinkInfo {
    let name = sh
        .codex()
        .collection(l.collection)
        .map(|c| c.collection.name.clone())
        .unwrap_or_default();
    protocol::SyncLinkInfo {
        id: l.id.to_string(),
        collection: l.collection,
        collection_name: name,
        server_id: l.server_id.clone(),
        server_name: if site_name.is_empty() {
            l.server_name.clone()
        } else {
            site_name.to_string()
        },
        remote_collection: l.remote_collection,
        remote_name: l.remote_name.clone(),
        last_run: l.last_run.clone(),
        problem: l.problem.clone(),
        conflicts: l
            .conflicts
            .iter()
            .map(|c| protocol::SyncConflictInfo {
                doc: c.doc.clone(),
                name: c.name.clone(),
                won_here: c.winner == sync::Side::Here,
                copy: c.copy.clone(),
                at: c.at.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::{self, NewChange};
    use model::DocChange;

    fn change(id: uuid::Uuid) -> NewChange {
        NewChange {
            kind: DocumentKind::Presentation,
            id,
            change: DocChange::Changed,
            revision: None,
        }
    }

    #[test]
    fn a_documents_time_comes_from_the_change_log_not_its_file() {
        let dir = std::env::temp_dir().join(format!("codex-sync-snap-{}", uuid::Uuid::new_v4()));
        let docs = dir
            .join("portable")
            .join(crate::data::kind_dir(DocumentKind::Presentation));
        std::fs::create_dir_all(&docs).unwrap();
        let (logged, unlogged, pending) = (
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
            uuid::Uuid::new_v4(),
        );
        // Changed (and logged) at 2026-01-01T00:00:00Z; the files written now.
        let by = ChangeBy::default();
        let then = UNIX_EPOCH + Duration::from_secs(1_767_225_600);
        let log = log::path(&dir);
        let mut state = log::LogState::default();
        log::append(
            &log,
            &mut state,
            &[change(logged), change(pending)],
            &by,
            then,
        )
        .unwrap();
        // A later change of `pending` on disk, not appended yet.
        log::note_pending(&log, &[change(pending)], &by).unwrap();
        for id in [logged, unlogged, pending] {
            std::fs::write(docs.join(format!("{id}.json")), br#"{"name":"Song"}"#).unwrap();
        }
        let file_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            - 60_000;

        let snap = snapshot_of(&dir);
        let at = |id| snap[&DocKey::new(DocumentKind::Presentation, id)].at;
        assert_eq!(
            at(logged),
            1_767_225_600_000,
            "the log's time, not the file's"
        );
        // Not in the log, or a change not appended yet: the file's time.
        assert!(at(unlogged) > file_time, "{}", at(unlogged));
        assert!(at(pending) > file_time, "{}", at(pending));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

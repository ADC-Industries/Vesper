//! The Codex's own data on its media library's items: IDN's `item_data` for holder
//! [`HOLDER`](crate::library::HOLDER) (`vesper-codex`), which travels with the file (to
//! every Codex and campus that has the item; IDN keeps at most 8 KB per program on an item, Vesper stays far under:
//! [`MAX_BYTES`], refused cleanly beyond).
//!
//! What it holds ([`FileData`]): the relink hint (what the file was called and where it came
//! from, so a box that misses it can look for it) and the file's own settings, those a media
//! asset keeps per file: its trim (in and out points), its level (the loudness gain added at
//! playback) and its poster frame (`MediaPrep::{trim_in, trim_out, gain_db, poster_at}`).
//! Per-use settings (a cue's or bin item's loop, layer, scaling, own level) are the use's, not
//! the file's, and stay in the documents. The asset keeps its fields as before.
//!
//! **Which side wins** when an asset and its item's data differ: the asset's own explicit value
//! (a setting it holds) always wins; the item's data fills what the asset leaves unset, and
//! seeds a new asset made from the item (an upload of bytes the library has, a relink to the
//! item, an asset made for an item a bin's set gained) and an asset whose item's data changed
//! elsewhere (another Codex, another campus: on `data_changed`, [`run`]). After every write of
//! a library asset ([`crate::writer::Writer::media`]: uploads, relinks, trims, media
//! preparation) the Codex writes the asset's settings as the item's data when they differ
//! ([`keep_settings`]): an asset that clears a setting clears it in the item's data too, and
//! of two collections' assets of one item with different settings, each keeps its own and the
//! item's data is the last one written.
//!
//! Writes are made against the revision the writer saw (IDN's `rev`): a change made elsewhere
//! since is refused as `changed_elsewhere` ([`LibraryRefusal::ChangedElsewhere`]) unless sent
//! to overwrite (IDN keeps what an overwrite replaced: [`MediaLibrary::versions`]).

use crate::library::{LibraryRefusal, MediaLibrary};
use crate::{Shared, Show};
use model::{AssetLocation, ChangeBy, CollectionId, MediaAsset};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The most bytes (as JSON) of the Codex's data on one item: a quarter of what IDN takes
/// (8 KB per program), so a file's data never comes near IDN's limit.
pub const MAX_BYTES: usize = 2048;

/// The Codex's data on one library item (camelCase JSON; fields it doesn't know, written by a
/// newer Vesper, are kept as they are).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileData {
    /// What the file was called and where it came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relink: Option<RelinkHint>,
    /// Trim in point, seconds from the file's start (`MediaPrep::trim_in`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_in: Option<f64>,
    /// Trim out point, seconds from the file's start (`MediaPrep::trim_out`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim_out: Option<f64>,
    /// Level: the gain added at playback, dB (`MediaPrep::gain_db`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    /// The poster frame's time, seconds (`MediaPrep::poster_at`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster_at: Option<f64>,
    /// Fields of a newer Vesper.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// What a file was called and where it came from (an asset's name and its original path),
/// for a relink search on a box that misses it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RelinkHint {
    /// The asset's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The path the file had where it came from (an import's original path).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl RelinkHint {
    /// Asset `a`'s hint.
    pub fn of(a: &MediaAsset) -> RelinkHint {
        RelinkHint {
            name: a.name.clone(),
            path: a
                .origin
                .as_ref()
                .and_then(|o| o.absolute_hint.clone().or_else(|| o.relative_path.clone())),
        }
    }
}

impl FileData {
    /// As the library holds it (`None` or data that can't be read: none).
    pub fn read(v: Option<&Value>) -> FileData {
        v.and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    /// As written to the library: refused (plainly) beyond [`MAX_BYTES`].
    pub fn to_value(&self) -> Result<Value, String> {
        let v = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let len = v.to_string().len();
        if len > MAX_BYTES {
            return Err(format!(
                "the file's settings take {len} bytes; at most {MAX_BYTES} travel with a media file"
            ));
        }
        Ok(v)
    }
}

impl FileData {
    /// This data with the file's settings as asset `a` holds them (its explicit ones; one it
    /// leaves unset is unset here too), the rest kept (the relink hint, a newer Vesper's
    /// fields).
    pub fn with_settings_of(&self, a: &MediaAsset) -> FileData {
        let p = a.prep.as_ref();
        let ok = |v: Option<f64>| v.filter(|x| x.is_finite());
        FileData {
            trim_in: ok(p.and_then(|p| p.trim_in)),
            trim_out: ok(p.and_then(|p| p.trim_out)),
            gain_db: ok(p.and_then(|p| p.gain_db)),
            poster_at: ok(p.and_then(|p| p.poster_at)),
            ..self.clone()
        }
    }

    /// Whether it holds any of the file's settings.
    pub fn has_settings(&self) -> bool {
        self.trim_in.is_some()
            || self.trim_out.is_some()
            || self.gain_db.is_some()
            || self.poster_at.is_some()
    }
}

/// Fills what asset `a` leaves unset from the item's data `d` (see the module docs: the
/// asset's own values win). Whether anything was filled.
pub fn fill(a: &mut MediaAsset, d: &FileData) -> bool {
    if !d.has_settings() {
        return false;
    }
    let mut p = a.prep.clone().unwrap_or_default();
    let mut filled = false;
    let mut take = |mine: &mut Option<f64>, theirs: Option<f64>| {
        if mine.is_none()
            && let Some(v) = theirs.filter(|v| v.is_finite())
        {
            *mine = Some(v);
            filled = true;
        }
    };
    take(&mut p.trim_in, d.trim_in);
    take(&mut p.trim_out, d.trim_out);
    take(&mut p.gain_db, d.gain_db);
    take(&mut p.poster_at, d.poster_at);
    // An out point not after the in point (the two from different sides) isn't taken.
    if let (Some(i), Some(o)) = (p.trim_in, p.trim_out)
        && o <= i
        && a.prep.as_ref().and_then(|x| x.trim_out).is_none()
    {
        p.trim_out = None;
    }
    if filled && Some(&p) != a.prep.as_ref() {
        a.prep = Some(p);
        true
    } else {
        false
    }
}

/// After a write of library asset `a`: its settings kept as its item's data when they differ
/// from what the item holds (blocking). Whether anything was written.
pub fn keep_settings(lib: &MediaLibrary, a: &MediaAsset) -> Result<bool, String> {
    let AssetLocation::Library { id, .. } = &a.location else {
        return Ok(false);
    };
    if lib.server().is_none() {
        return Ok(false);
    }
    let now = FileData::read(lib.file_data(id).as_ref());
    let want = now.with_settings_of(a);
    if want == now {
        return Ok(false);
    }
    let v = want.to_value()?;
    lib.set_file_data(id, &v, None, false)
        .map(|_| true)
        .map_err(|e| e.to_string())
}

/// The file's settings of the assets whose items' data changed elsewhere (`data_changed` on
/// the library's feed) filled into what they leave unset, until `stop` (see the module docs).
pub async fn run(
    sh: Arc<Shared>,
    show: Arc<dyn Show>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = sh.library().wait_changed() => {}
            _ = stop.wait_for(|s| *s) => return,
        }
        let told = sh.library().take_changed();
        if told.data.is_empty() && !told.all {
            continue;
        }
        fill_changed(&sh, &*show, &told.data, told.all).await;
    }
}

/// Fills the assets of every collection whose items are in `items` (all: every library
/// asset) from their items' data.
pub async fn fill_changed(sh: &Arc<Shared>, show: &dyn Show, items: &BTreeSet<String>, all: bool) {
    let lib = sh.library().clone();
    let by = ChangeBy {
        client: "media library".into(),
        client_id: None,
        machine: sh.auth().identity().id.to_string(),
    };
    let collections: Vec<CollectionId> = sh
        .codex()
        .collections
        .iter()
        .map(|c| c.collection.id)
        .collect();
    for collection in collections {
        let Some(content) = sh.collection_content(collection) else {
            continue;
        };
        let touched = |a: &MediaAsset| match &a.location {
            AssetLocation::Library { id, .. } => all || items.contains(&lib.canonical(id)),
            _ => false,
        };
        if !content.assets.values().any(touched) {
            continue;
        }
        let l = lib.clone();
        let written = sh
            .codex_writer()
            .media(
                sh,
                show,
                collection,
                |c| {
                    let mut plan = crate::writer::MediaPlan::default();
                    for a in c.assets.values().filter(|a| touched(a)) {
                        let AssetLocation::Library { id, .. } = &a.location else {
                            continue;
                        };
                        let d = FileData::read(l.file_data(id).as_ref());
                        let mut a = a.clone();
                        if fill(&mut a, &d) {
                            plan.assets.push(a);
                        }
                    }
                    Ok(plan)
                },
                None,
                by.clone(),
            )
            .await;
        if let Err(e) = written {
            tracing::warn!(%collection, "Codex: a media item's settings from the library aren't taken: {}", e.error.message);
        }
    }
}

/// Keeps `hint` on item `id` as part of the Codex's data on it, made against revision `rev`
/// (`overwrite`: over a change made elsewhere). Nothing is written when the item has it
/// already and no revision is checked. The refusal comes with what would have been written.
/// Blocking.
pub fn note_relink(
    lib: &MediaLibrary,
    id: &str,
    hint: RelinkHint,
    rev: Option<u64>,
    overwrite: bool,
) -> Result<(), (Value, LibraryRefusal)> {
    let mut data = FileData::read(lib.file_data(id).as_ref());
    if data.relink.as_ref() == Some(&hint) && rev.is_none() {
        return Ok(());
    }
    data.relink = Some(hint);
    let v = data
        .to_value()
        .map_err(|e| (Value::Null, LibraryRefusal::Refused(e)))?;
    lib.set_file_data(id, &v, rev, overwrite)
        .map(|_| ())
        .map_err(|e| (v, e))
}

/// Fills what asset `a` (new, made from a library item, or relinked to one) leaves unset from
/// the item's data `data` (the Codex's, as the library holds it): its name from the relink
/// hint, its file's settings ([`fill`]).
pub fn seed(a: &mut MediaAsset, data: Option<&Value>) {
    let d = FileData::read(data);
    if a.name.is_empty()
        && let Some(h) = &d.relink
        && !h.name.is_empty()
    {
        a.name = h.name.clone();
    }
    fill(a, &d);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_round_trips_and_keeps_what_it_does_not_know() {
        let v = serde_json::json!({"relink": {"name": "Sunrise", "path": "X:/Media/Sunrise.jpg"}, "newer": {"x": 1}});
        let d = FileData::read(Some(&v));
        assert_eq!(d.relink.as_ref().unwrap().name, "Sunrise");
        assert_eq!(d.to_value().unwrap(), v);
        // Too big: refused plainly, nothing cut.
        let big = FileData {
            relink: Some(RelinkHint {
                name: "n".repeat(MAX_BYTES),
                path: None,
            }),
            ..FileData::default()
        };
        assert!(big.to_value().unwrap_err().contains("at most"));
        assert_eq!(FileData::read(None), FileData::default());
        assert_eq!(
            FileData::read(Some(&serde_json::json!(3))),
            FileData::default()
        );
    }

    /// An asset's settings are written as its item's data once (the same again writes
    /// nothing), seed a new asset of that item, and data past the Codex's cap is refused
    /// cleanly with nothing written. A synthetic file.
    #[test]
    fn an_assets_settings_travel_with_its_file() {
        let dir = std::env::temp_dir().join(format!("vesper-item-data-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("clip.mp4"),
            b"synthetic clip for item data ".repeat(40),
        )
        .unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        let srv = lib.server().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let (id, sha) = loop {
            if let Some(i) = srv.id_of("clip.mp4").and_then(|id| srv.item(&id))
                && let Some(sha) = i.sha256.clone()
                && lib.item(&i.id).is_some()
            {
                break (i.id, sha);
            }
            assert!(std::time::Instant::now() < deadline, "never listed");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let location = AssetLocation::Library {
            id: id.clone(),
            sha256: sha,
        };
        let a = MediaAsset {
            location: location.clone(),
            prep: Some(model::MediaPrep {
                trim_in: Some(1.5),
                gain_db: Some(-2.0),
                ..model::MediaPrep::default()
            }),
            ..MediaAsset::default()
        };
        assert!(keep_settings(&lib, &a).unwrap());
        assert!(
            !keep_settings(&lib, &a).unwrap(),
            "the same again: nothing written"
        );
        let d = FileData::read(lib.file_data(&id).as_ref());
        assert_eq!((d.trim_in, d.gain_db), (Some(1.5), Some(-2.0)));
        let mut b = MediaAsset {
            location,
            ..MediaAsset::default()
        };
        seed(&mut b, lib.file_data(&id).as_ref());
        assert_eq!(b.prep.as_ref().unwrap().gain_db, Some(-2.0));
        let rev = lib.item(&id).unwrap().rev;
        let big = RelinkHint {
            name: "n".repeat(MAX_BYTES),
            path: None,
        };
        match note_relink(&lib, &id, big, None, false) {
            Err((_, LibraryRefusal::Refused(e))) => assert!(e.contains("at most"), "{e}"),
            other => panic!("not refused: {other:?}"),
        }
        assert_eq!(lib.item(&id).unwrap().rev, rev, "nothing written");
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    fn with_prep(p: model::MediaPrep) -> MediaAsset {
        MediaAsset {
            prep: Some(p),
            ..MediaAsset::default()
        }
    }

    /// The asset's own explicit values win; the item's data fills what it leaves unset (and
    /// seeds a new asset); an out point from the data before the asset's own in point isn't
    /// taken.
    #[test]
    fn the_assets_own_values_win_and_the_items_data_fills_the_rest() {
        let d = FileData {
            trim_in: Some(1.0),
            trim_out: Some(9.0),
            gain_db: Some(-3.0),
            poster_at: Some(2.5),
            relink: Some(RelinkHint {
                name: "Sunrise".into(),
                path: None,
            }),
            ..FileData::default()
        };
        let mut a = with_prep(model::MediaPrep {
            trim_in: Some(4.0),
            gain_db: Some(0.0),
            ..model::MediaPrep::default()
        });
        assert!(fill(&mut a, &d));
        let p = a.prep.as_ref().unwrap();
        assert_eq!(
            (p.trim_in, p.trim_out, p.gain_db, p.poster_at),
            (Some(4.0), Some(9.0), Some(0.0), Some(2.5)),
            "own values kept, the rest filled"
        );
        assert!(!fill(&mut a, &d), "nothing left to fill");
        let mut late = with_prep(model::MediaPrep {
            trim_in: Some(10.0),
            ..model::MediaPrep::default()
        });
        fill(&mut late, &d);
        assert_eq!(late.prep.as_ref().unwrap().trim_out, None);
        // A new asset: seeded whole, its name from the relink hint.
        let mut new = MediaAsset::default();
        seed(&mut new, Some(&d.to_value().unwrap()));
        assert_eq!(new.name, "Sunrise");
        assert_eq!(new.prep.as_ref().unwrap().trim_in, Some(1.0));
        // Written back: the asset's settings, unset ones unset, the hint kept.
        let back = d.with_settings_of(&with_prep(model::MediaPrep {
            gain_db: Some(-6.0),
            ..model::MediaPrep::default()
        }));
        assert_eq!(
            (back.trim_in, back.gain_db, back.relink.is_some()),
            (None, Some(-6.0), true)
        );
        assert_eq!(FileData::read(Some(&back.to_value().unwrap())), back);
    }
}

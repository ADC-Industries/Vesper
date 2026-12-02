//! Choosing what to take from an imported library (Import ▸ ProPresenter Library… in Oriel, which
//! converts the library on the operator's computer and sends the chosen part as a Vesper
//! package):
//!
//! - [`catalog`]: the bundle's documents by section (libraries and their presentations,
//!   playlists, themes, media bins, audio playlists, and each kind of configuration), the
//!   sections a collection can't take yet marked so;
//! - [`closure`]: the picked documents and everything they refer to (a presentation's library,
//!   themes, groups and media; a playlist's presentations and folders), in the order an import
//!   adds them;
//! - [`local_file`]: where a media asset's file is on this computer.
//!
//! Nothing here reads or writes the library: it works on the [`ImportBundle`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use model::{
    AssetLocation, BinBrowser, Document, DocumentKind, MediaAsset, PlaylistNodeKind,
    PlaylistPurpose,
};
use serde::Serialize;
use serde_json::Value;

use crate::ImportBundle;

/// The kinds a Vesper package holds, in the order an import adds them (`vesper_package::KINDS`).
pub const PACKAGE_KINDS: &[DocumentKind] = &[
    DocumentKind::MediaAsset,
    DocumentKind::GlobalGroup,
    DocumentKind::Theme,
    DocumentKind::Library,
    DocumentKind::MediaBin,
    DocumentKind::Presentation,
    DocumentKind::PlaylistNode,
    DocumentKind::Timer,
    DocumentKind::Message,
    DocumentKind::Prop,
    DocumentKind::StageLayout,
];

/// One document to pick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickItem {
    /// Kind.
    pub kind: DocumentKind,
    /// ID.
    pub id: String,
    /// Name.
    pub name: String,
    /// The library a presentation is in (its ID), the folder path of a playlist or bin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// One section of the picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickSection {
    /// `libraries`, `playlists`, `themes`, `mediaBins`, `audioPlaylists`, or a configuration
    /// kind (`groups`, `timers`, `stageLayouts`, `props`, `messages`, `macros`,
    /// `clearGroups`, `looks`, `screens`, `masks`, `videoInputs`, `audioInputs`).
    pub key: String,
    /// Its heading.
    pub label: String,
    /// Configuration (ticked by default on the first import into a collection only).
    pub config: bool,
    /// Why a collection can't take it (it isn't imported), if so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    /// Its documents, by name (a library's presentations after their library).
    pub items: Vec<PickItem>,
}

fn item<D: Document>(d: &D, name: &str, group: Option<String>) -> PickItem {
    PickItem {
        kind: D::KIND,
        id: d.id().to_string(),
        name: name.to_string(),
        group,
    }
}

fn by_name(v: &mut [PickItem]) {
    v.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.id.cmp(&b.id))
    });
}

fn section(key: &str, label: &str, config: bool, mut items: Vec<PickItem>) -> PickSection {
    by_name(&mut items);
    PickSection {
        key: key.into(),
        label: label.into(),
        config,
        unavailable: None,
        items,
    }
}

/// Not in a collection (yet): listed, not imported.
fn unavailable(key: &str, label: &str, why: &str, items: Vec<PickItem>) -> PickSection {
    PickSection {
        unavailable: Some(why.into()),
        ..section(key, label, true, items)
    }
}

/// The picker's sections (empty ones left out).
pub fn catalog(b: &ImportBundle) -> Vec<PickSection> {
    let mut out = Vec::new();

    // Libraries, each followed by its presentations.
    let mut libs: Vec<PickItem> = b.libraries.iter().map(|l| item(l, &l.name, None)).collect();
    by_name(&mut libs);
    let mut items = Vec::new();
    for l in libs {
        let mut songs: Vec<PickItem> = b
            .presentations
            .iter()
            .filter(|p| p.library.map(|x| x.to_string()) == Some(l.id.clone()))
            .map(|p| item(p, &p.name, Some(l.id.clone())))
            .collect();
        by_name(&mut songs);
        items.push(l);
        items.extend(songs);
    }
    let known: HashSet<String> = b.libraries.iter().map(|l| l.id.to_string()).collect();
    let mut loose: Vec<PickItem> = b
        .presentations
        .iter()
        .filter(|p| !p.library.is_some_and(|l| known.contains(&l.to_string())))
        .map(|p| item(p, &p.name, None))
        .collect();
    by_name(&mut loose);
    items.extend(loose);
    out.push(PickSection {
        key: "libraries".into(),
        label: "Libraries".into(),
        config: false,
        unavailable: None,
        items,
    });

    // Playlists (service and audio), with their folder paths.
    let nodes: HashMap<_, _> = b.playlist_nodes.iter().map(|n| (n.id, n)).collect();
    let path = |mut p: Option<model::PlaylistId>| {
        let mut names = Vec::new();
        while let Some(id) = p {
            let Some(n) = nodes.get(&id) else { break };
            names.push(n.name.clone());
            p = n.parent;
            if names.len() > 64 {
                break;
            }
        }
        names.reverse();
        (!names.is_empty()).then(|| names.join(" ▸ "))
    };
    let playlists = |purpose: fn(&PlaylistPurpose) -> bool| -> Vec<PickItem> {
        b.playlist_nodes
            .iter()
            .filter(
                |n| matches!(&n.kind, PlaylistNodeKind::Playlist { purpose: p, .. } if purpose(p)),
            )
            .map(|n| item(n, &n.name, path(n.parent)))
            .collect()
    };
    out.push(section(
        "playlists",
        "Playlists",
        false,
        playlists(|p| !matches!(p, PlaylistPurpose::Audio)),
    ));
    out.push(section(
        "themes",
        "Themes",
        false,
        b.themes.iter().map(|t| item(t, &t.name, None)).collect(),
    ));
    let bins = |browser: BinBrowser| -> Vec<PickItem> {
        b.media_bins
            .iter()
            .filter(|x| x.browser == browser)
            .map(|x| {
                item(
                    x,
                    &x.name,
                    (!x.folder.is_empty()).then(|| x.folder.join(" ▸ ")),
                )
            })
            .collect()
    };
    out.push(section(
        "mediaBins",
        "Media bins",
        false,
        bins(BinBrowser::Media),
    ));
    let mut audio = playlists(|p| matches!(p, PlaylistPurpose::Audio));
    audio.extend(bins(BinBrowser::Audio));
    out.push(section("audioPlaylists", "Audio playlists", false, audio));

    // Configuration.
    out.push(section(
        "groups",
        "Groups",
        true,
        b.global_groups
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.push(section(
        "timers",
        "Timers",
        true,
        b.timers.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(section(
        "stageLayouts",
        "Stage layouts",
        true,
        b.stage_layouts
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.push(section(
        "props",
        "Props",
        true,
        b.props.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(section(
        "messages",
        "Messages",
        true,
        b.messages.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    let not_yet = "Not imported yet: a collection can't take these over the network";
    let per_box = "Not imported: each Vesper sets these up for its own screens (Screens & Looks)";
    out.push(unavailable(
        "macros",
        "Macros",
        not_yet,
        b.macros.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(unavailable(
        "clearGroups",
        "Clear groups",
        not_yet,
        b.clear_groups
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.push(unavailable(
        "looks",
        "Looks",
        per_box,
        b.looks.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(unavailable(
        "screens",
        "Screens",
        per_box,
        b.screens.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(unavailable(
        "masks",
        "Masks",
        per_box,
        b.masks.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(unavailable(
        "videoInputs",
        "Video inputs",
        per_box,
        b.video_inputs
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.push(unavailable(
        "audioInputs",
        "Audio inputs",
        per_box,
        b.audio_inputs
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.retain(|s| !s.items.is_empty());
    out
}

fn to_value<T: Serialize>(d: &T) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// Every document a package can hold, by kind in [`PACKAGE_KINDS`] order (playlist folders
/// before what they hold).
fn package_documents(b: &ImportBundle) -> Vec<(DocumentKind, Value)> {
    let mut out = Vec::new();
    out.extend(
        b.media_assets
            .iter()
            .map(|d| (DocumentKind::MediaAsset, to_value(d))),
    );
    out.extend(
        b.global_groups
            .iter()
            .map(|d| (DocumentKind::GlobalGroup, to_value(d))),
    );
    out.extend(b.themes.iter().map(|d| (DocumentKind::Theme, to_value(d))));
    out.extend(
        b.libraries
            .iter()
            .map(|d| (DocumentKind::Library, to_value(d))),
    );
    out.extend(
        b.media_bins
            .iter()
            .map(|d| (DocumentKind::MediaBin, to_value(d))),
    );
    out.extend(
        b.presentations
            .iter()
            .map(|d| (DocumentKind::Presentation, to_value(d))),
    );
    let nodes: HashMap<_, _> = b.playlist_nodes.iter().map(|n| (n.id, n)).collect();
    let depth = |mut p: Option<model::PlaylistId>| {
        let mut n = 0;
        while let Some(id) = p {
            n += 1;
            if n > 64 {
                break;
            }
            p = nodes.get(&id).and_then(|x| x.parent);
        }
        n
    };
    let mut pl: Vec<_> = b.playlist_nodes.iter().collect();
    pl.sort_by_key(|n| (depth(n.parent), n.sort_key.clone(), n.id));
    out.extend(
        pl.into_iter()
            .map(|d| (DocumentKind::PlaylistNode, to_value(d))),
    );
    out.extend(b.timers.iter().map(|d| (DocumentKind::Timer, to_value(d))));
    out.extend(
        b.messages
            .iter()
            .map(|d| (DocumentKind::Message, to_value(d))),
    );
    out.extend(b.props.iter().map(|d| (DocumentKind::Prop, to_value(d))));
    out.extend(
        b.stage_layouts
            .iter()
            .map(|d| (DocumentKind::StageLayout, to_value(d))),
    );
    out
}

fn id_of(v: &Value) -> Option<uuid::Uuid> {
    v.get("id")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
}

/// Every UUID-shaped string in `v`.
fn uuids(v: &Value, out: &mut HashSet<uuid::Uuid>) {
    match v {
        Value::String(s) if s.len() == 36 => {
            if let Ok(u) = s.parse() {
                out.insert(u);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| uuids(x, out)),
        Value::Object(o) => o.values().for_each(|x| uuids(x, out)),
        _ => {}
    }
}

fn is_folder(v: &Value) -> bool {
    v.get("kind")
        .and_then(|k| k.get("type"))
        .and_then(Value::as_str)
        == Some("folder")
}

/// The `picked` documents (by ID) and everything they refer to, followed through the IDs
/// they hold (a presentation's library, themes, groups, timers and media; a playlist's
/// presentations and its folders; a theme's or bin's media), in [`PACKAGE_KINDS`] order. A
/// playlist is never taken because another document names it, only its folders are.
pub fn closure(b: &ImportBundle, picked: &HashSet<uuid::Uuid>) -> Vec<(DocumentKind, Value)> {
    let all = package_documents(b);
    let by_id: HashMap<uuid::Uuid, &(DocumentKind, Value)> =
        all.iter().filter_map(|d| Some((id_of(&d.1)?, d))).collect();
    let mut taken: HashSet<uuid::Uuid> = HashSet::new();
    let mut queue: Vec<&Value> = Vec::new();
    for id in picked {
        if let Some(d) = by_id.get(id)
            && taken.insert(*id)
        {
            queue.push(&d.1);
        }
    }
    while let Some(v) = queue.pop() {
        let mut found = HashSet::new();
        uuids(v, &mut found);
        for u in found {
            let Some(d) = by_id.get(&u) else { continue };
            if d.0 == DocumentKind::PlaylistNode && !is_folder(&d.1) {
                continue;
            }
            if taken.insert(u) {
                queue.push(&d.1);
            }
        }
    }
    all.into_iter()
        .filter(|(_, v)| id_of(v).is_some_and(|id| taken.contains(&id)))
        .collect()
}

/// The library's name for a new collection: its only library's, else the data folder's.
pub fn library_name(b: &ImportBundle, root: &Path) -> String {
    match b.libraries.as_slice() {
        [one] if !one.name.trim().is_empty() => one.name.clone(),
        _ => root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "ProPresenter".into()),
    }
}

/// Where a media asset's file is on this computer: inside the library's folder (the
/// program's own media, a theme's assets), or on the drive, share or volume the program
/// used (when this computer has it). Else why not.
pub fn local_file(b: &ImportBundle, asset: &MediaAsset) -> Result<PathBuf, String> {
    let under = |base: PathBuf, rel: &str| -> Option<PathBuf> {
        if !base.is_absolute() {
            return None;
        }
        let mut p = base;
        for seg in rel.split('/').filter(|s| !s.is_empty() && *s != ".") {
            if seg == ".." {
                return None;
            }
            p.push(seg);
        }
        p.is_file().then_some(p)
    };
    match &asset.location {
        AssetLocation::Linked { root, path } => {
            let mut bases: Vec<PathBuf> = b
                .media_root_bindings
                .iter()
                .filter(|x| x.root == *root)
                .map(|x| PathBuf::from(&x.local_path))
                .collect();
            for r in b.media_roots.iter().filter(|r| r.id == *root) {
                for h in &r.hints {
                    if let Some(d) = &h.drive_letter {
                        bases.push(PathBuf::from(format!("{d}:\\")));
                    }
                    if let Some(u) = &h.unc_prefix {
                        bases.push(PathBuf::from(u));
                    }
                    if let Some(v) = &h.volume_name {
                        bases.push(Path::new("/Volumes").join(v));
                    }
                }
            }
            bases
                .into_iter()
                .find_map(|base| under(base, path))
                .ok_or_else(|| "not found on this computer".to_string())
        }
        AssetLocation::ThemeAsset { theme, path } => {
            let folder = b
                .themes
                .iter()
                .find(|t| t.id == *theme)
                .and_then(|t| t.import.as_ref())
                .and_then(|i| i.document_path.as_deref())
                .and_then(|d| d.rsplit_once('/').map(|(dir, _)| dir.to_string()));
            let root = b
                .backup_root
                .as_ref()
                .and_then(|r| std::path::absolute(r).ok());
            match (folder, root) {
                (Some(f), Some(r)) => under(r, &format!("{f}/{path}"))
                    .ok_or_else(|| "not in the theme's folder".to_string()),
                _ => Err("its theme's folder is unknown".into()),
            }
        }
        _ => Err("the library doesn't say where it is".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{
        GlobalGroup, Library, MediaAssetId, MediaRoot, MediaRootBinding, PlaylistNode,
        Presentation, Theme,
    };

    fn bundle() -> (
        ImportBundle,
        Library,
        Vec<Presentation>,
        PlaylistNode,
        PlaylistNode,
    ) {
        let lib = Library {
            name: "Made-up Songs".into(),
            ..Library::default()
        };
        let group = GlobalGroup {
            name: "Chorus".into(),
            ..GlobalGroup::default()
        };
        let theme = Theme {
            name: "Plain".into(),
            ..Theme::default()
        };
        let asset = MediaAsset {
            id: MediaAssetId(uuid::Uuid::from_u128(77)),
            name: "Walk-in".into(),
            ..MediaAsset::default()
        };
        let mut songs: Vec<Presentation> = ["Bright Morning", "Calm River", "Unused Tune"]
            .iter()
            .map(|n| Presentation {
                library: Some(lib.id),
                ..Presentation::new(*n)
            })
            .collect();
        // The first song names the group, the theme and the media asset.
        songs[0].category = Some(group.id.0.to_string());
        songs[0].language = Some(theme.id.0.to_string());
        songs[0].import = Some(model::ImportInfo {
            original_id: Some(asset.id.0.to_string()),
            ..Default::default()
        });
        let folder = PlaylistNode {
            name: "Sundays".into(),
            kind: PlaylistNodeKind::Folder,
            ..PlaylistNode::default()
        };
        let pl: PlaylistNode = serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::new_v4(), "name": "Week 1", "parent": folder.id,
            "kind": {"type": "playlist", "items": [
                {"id": uuid::Uuid::new_v4(), "kind": {"type": "presentation", "presentation": {"id": songs[1].id}}}
            ]}
        }))
        .unwrap();
        let b = ImportBundle {
            libraries: vec![lib.clone()],
            presentations: songs.clone(),
            global_groups: vec![group],
            themes: vec![theme],
            media_assets: vec![asset],
            playlist_nodes: vec![pl.clone(), folder.clone()],
            ..ImportBundle::default()
        };
        (b, lib, songs, pl, folder)
    }

    #[test]
    fn the_catalog_lists_sections_with_libraries_before_their_songs() {
        let (b, lib, songs, pl, _) = bundle();
        let c = catalog(&b);
        let keys: Vec<&str> = c.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["libraries", "playlists", "themes", "groups"]);
        let libs = &c[0].items;
        assert_eq!(libs[0].kind, DocumentKind::Library);
        assert_eq!(libs[0].name, "Made-up Songs");
        assert_eq!(libs.len(), 4);
        assert!(
            libs[1..]
                .iter()
                .all(|i| i.group.as_deref() == Some(&*lib.id.to_string()))
        );
        assert_eq!(libs[1].id, songs[0].id.to_string());
        let p = &c[1].items[0];
        assert_eq!(
            (p.id.clone(), p.group.as_deref()),
            (pl.id.to_string(), Some("Sundays"))
        );
        assert!(c[3].config && !c[0].config);
        // A macro is listed, not importable.
        let mut b2 = b.clone();
        b2.macros.push(model::Macro {
            name: "Walk-in".into(),
            ..model::Macro::default()
        });
        let m = catalog(&b2)
            .into_iter()
            .find(|s| s.key == "macros")
            .unwrap();
        assert!(m.unavailable.is_some() && m.config);
    }

    #[test]
    fn the_closure_takes_what_the_picked_documents_use() {
        let (b, lib, songs, pl, folder) = bundle();
        // A song: its library, group, theme and media; not the other songs or the playlist.
        let docs = closure(&b, &[songs[0].id.0].into());
        let kinds: Vec<DocumentKind> = docs.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            [
                DocumentKind::MediaAsset,
                DocumentKind::GlobalGroup,
                DocumentKind::Theme,
                DocumentKind::Library,
                DocumentKind::Presentation
            ]
        );
        // A playlist: its song (and that song's library) and its folder, folder first.
        let docs = closure(&b, &[pl.id.0].into());
        let ids: Vec<String> = docs
            .iter()
            .map(|(_, v)| v["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            ids,
            [
                lib.id.to_string(),
                songs[1].id.to_string(),
                folder.id.to_string(),
                pl.id.to_string()
            ]
        );
        // A song never pulls in a playlist that names it.
        let docs = closure(&b, &[songs[1].id.0].into());
        assert!(docs.iter().all(|(k, _)| *k != DocumentKind::PlaylistNode));
        assert!(closure(&b, &HashSet::new()).is_empty());
    }

    #[test]
    fn media_files_are_found_in_the_library_folder_or_reported() {
        let dir = std::env::temp_dir().join(format!("pro-import-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Media/Assets")).unwrap();
        std::fs::create_dir_all(dir.join("Themes/Plain/Assets")).unwrap();
        std::fs::write(dir.join("Media/Assets/walk-in.png"), b"made-up").unwrap();
        std::fs::write(dir.join("Themes/Plain/Assets/bg.png"), b"made-up").unwrap();
        let root = MediaRoot::default();
        let theme = Theme {
            name: "Plain".into(),
            import: Some(model::ImportInfo {
                document_path: Some("Themes/Plain/Theme".into()),
                ..Default::default()
            }),
            ..Theme::default()
        };
        let b = ImportBundle {
            media_roots: vec![root.clone()],
            media_root_bindings: vec![MediaRootBinding {
                schema_version: model::SCHEMA_VERSION,
                root: root.id,
                local_path: dir.to_string_lossy().into_owned(),
            }],
            themes: vec![theme.clone()],
            backup_root: Some(dir.clone()),
            ..ImportBundle::default()
        };
        let linked = |path: &str| MediaAsset {
            location: AssetLocation::Linked {
                root: root.id,
                path: path.into(),
            },
            ..MediaAsset::default()
        };
        assert_eq!(
            local_file(&b, &linked("Media/Assets/walk-in.png")).unwrap(),
            dir.join("Media/Assets/walk-in.png")
        );
        assert!(local_file(&b, &linked("Media/Assets/gone.png")).is_err());
        assert!(local_file(&b, &linked("../outside.png")).is_err());
        let t = MediaAsset {
            location: AssetLocation::ThemeAsset {
                theme: theme.id,
                path: "Assets/bg.png".into(),
            },
            ..MediaAsset::default()
        };
        assert_eq!(
            local_file(&b, &t).unwrap(),
            dir.join("Themes/Plain/Assets/bg.png")
        );
        assert!(local_file(&b, &MediaAsset::default()).is_err());
        assert_eq!(
            library_name(&b, &dir),
            dir.file_name().unwrap().to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

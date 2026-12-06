//! Choosing what to take from an imported library (Import ▸ ProPresenter Library… in Oriel, which
//! converts the library on the operator's computer and sends the chosen part as a Vesper
//! package):
//!
//! - [`catalog`]: the bundle's documents by section (libraries and their presentations,
//!   playlists, themes, media bins, audio playlists, and each kind of configuration), the
//!   sections a collection can't take marked so, and the ones that go to a Vesper server
//!   instead (looks, masks and audio inputs: each server has its own);
//! - [`closure`]: the picked documents and everything they refer to (a presentation's library,
//!   themes, groups and media; a playlist's presentations and folders; a macro's props,
//!   messages, timers and clear groups; the themes and media of the picked looks and masks), in
//!   the order an import adds them;
//! - [`screens`], [`look_uses`]: the program's screens and which ones each look restyles or
//!   sets the stage theme of (the import matches them to a server's audience and stage
//!   screens);
//! - [`server_documents`]: the picked looks (on the matched screens) and masks (with the ones
//!   those looks use), for that server; [`server_audio_inputs`]: the picked audio inputs, with
//!   the capture device each one used in the program (the import binds it on that server only
//!   when the server has a device of exactly that name);
//! - [`local_file`]: where a media asset's file is on this computer.
//!
//! Nothing here reads or writes the library: it works on the [`ImportBundle`].

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use model::{
    AssetLocation, AudioInput, AudioInputBinding, BinBrowser, Document, DocumentKind, InputSource,
    Look, Mask, MediaAsset, PlaylistNodeKind, PlaylistPurpose,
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
    DocumentKind::ClearGroup,
    DocumentKind::Macro,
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
    /// Its documents go to a Vesper server the user picks, not the collection (looks, masks,
    /// audio inputs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub server: bool,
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
        server: false,
        unavailable: None,
        items,
    }
}

/// Goes to a Vesper server (looks, masks, audio inputs).
fn per_server(key: &str, label: &str, items: Vec<PickItem>) -> PickSection {
    PickSection {
        server: true,
        ..section(key, label, true, items)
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
        server: false,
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
    out.push(section(
        "macros",
        "Macros",
        true,
        b.macros.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(section(
        "clearGroups",
        "Clear groups",
        true,
        b.clear_groups
            .iter()
            .map(|x| item(x, &x.name, None))
            .collect(),
    ));
    out.push(per_server(
        "looks",
        "Looks",
        b.looks.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    out.push(per_server(
        "masks",
        "Masks",
        b.masks.iter().map(|x| item(x, &x.name, None)).collect(),
    ));
    let per_box = "Not imported: each Vesper sets these up for its own screens (Screens & Looks)";
    out.push(unavailable(
        "screens",
        "Screens",
        "Not imported: the Looks' screens are matched to the chosen Vesper's own screens",
        b.screens.iter().map(|x| item(x, &x.name, None)).collect(),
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
    out.push(per_server(
        "audioInputs",
        "Audio inputs",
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
    out.extend(
        b.clear_groups
            .iter()
            .map(|d| (DocumentKind::ClearGroup, to_value(d))),
    );
    out.extend(b.macros.iter().map(|d| (DocumentKind::Macro, to_value(d))));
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
/// presentations and its folders; a theme's or bin's media; a macro's props, messages, timers,
/// clear groups and presentations), in [`PACKAGE_KINDS`] order. A playlist is never taken
/// because another document names it, only its folders are. Picked looks and masks aren't in
/// a package (they go to a server, [`server_documents`]), but what they use is: a look's
/// themes and stage themes (stage layouts), a mask's media (and those of the masks the picked
/// looks use).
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
    // What the picked looks and masks use.
    let (looks, masks) = server_picks(b, picked);
    let followed: Vec<Value> = looks
        .iter()
        .map(to_value)
        .chain(masks.iter().map(to_value))
        .collect();
    for v in &followed {
        let mut found = HashSet::new();
        uuids(v, &mut found);
        for u in found {
            if let Some(d) = by_id.get(&u)
                && d.0 != DocumentKind::PlaylistNode
                && taken.insert(u)
            {
                queue.push(&d.1);
            }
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

/// One of the program's screens (for matching to a server's).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickScreen {
    /// ID (as the looks name it).
    pub id: String,
    /// Name.
    pub name: String,
    /// A stage screen (a look sets its stage theme; it is matched to a stage screen).
    pub stage: bool,
}

/// The screens a look restyles (its audience screens) or sets the stage theme of (its stage
/// screens), and the masks it puts on them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookUse {
    /// The look's ID.
    pub look: String,
    /// The screens it lists ([`PickScreen::id`]), in its order: audience screens, then stage
    /// screens.
    pub screens: Vec<String>,
    /// The masks it uses.
    pub masks: Vec<String>,
}

/// The program's screens, in their order.
pub fn screens(b: &ImportBundle) -> Vec<PickScreen> {
    let mut v: Vec<&model::Screen> = b.screens.iter().collect();
    v.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.0.cmp(&b.id.0)));
    v.into_iter()
        .map(|s| PickScreen {
            id: s.id.0.to_string(),
            name: s.name.clone(),
            stage: !matches!(
                s.kind,
                model::ScreenKind::Audience | model::ScreenKind::Unknown
            ),
        })
        .collect()
}

/// Every look's screens and masks.
pub fn look_uses(b: &ImportBundle) -> Vec<LookUse> {
    b.looks
        .iter()
        .map(|l| {
            let mut masks: Vec<String> = Vec::new();
            for m in l.screens.iter().filter_map(|s| s.mask) {
                if !masks.contains(&m.0.to_string()) {
                    masks.push(m.0.to_string());
                }
            }
            LookUse {
                look: l.id.0.to_string(),
                screens: l
                    .screens
                    .iter()
                    .map(|s| s.screen)
                    .chain(l.stage_screens.iter().map(|s| s.screen))
                    .map(|s| s.0.to_string())
                    .collect(),
                masks,
            }
        })
        .collect()
}

/// The picked looks (as they are) and masks: the picked ones and those the picked looks use.
fn server_picks(b: &ImportBundle, picked: &HashSet<uuid::Uuid>) -> (Vec<Look>, Vec<Mask>) {
    let looks: Vec<Look> = b
        .looks
        .iter()
        .filter(|l| picked.contains(&l.id.0))
        .cloned()
        .collect();
    let used: HashSet<uuid::Uuid> = looks
        .iter()
        .flat_map(|l| l.screens.iter().filter_map(|s| s.mask.map(|m| m.0)))
        .collect();
    let masks = b
        .masks
        .iter()
        .filter(|m| picked.contains(&m.id.0) || used.contains(&m.id.0))
        .cloned()
        .collect();
    (looks, masks)
}

/// What goes to the server the user picked for the looks: the `picked` looks, each with only
/// the entries of the screens `matched` maps (the program's screen → the server's, audience
/// to audience and stage to stage; a screen mapped to `None` or not at all is "not used": its
/// entry is left out, and so is a second entry for a server screen another one took), the
/// stage screens' entries naming the stage theme the program showed there, in the bundle's
/// order; and the picked masks
/// with the ones those looks still use. IDs stay the program's (a macro's look link keeps
/// working on that server).
pub fn server_documents(
    b: &ImportBundle,
    picked: &HashSet<uuid::Uuid>,
    matched: &HashMap<uuid::Uuid, Option<uuid::Uuid>>,
) -> (Vec<Look>, Vec<Mask>) {
    let (mut looks, _) = server_picks(b, picked);
    for l in &mut looks {
        let mut taken = HashSet::new();
        let mut to = |from: &mut model::ScreenId| match matched.get(&from.0).copied().flatten() {
            Some(to) if taken.insert(to) => {
                *from = model::ScreenId(to);
                true
            }
            _ => false,
        };
        l.screens.retain_mut(|sl| to(&mut sl.screen));
        l.stage_screens.retain_mut(|st| to(&mut st.screen));
    }
    let used: HashSet<uuid::Uuid> = looks
        .iter()
        .flat_map(|l| l.screens.iter().filter_map(|s| s.mask.map(|m| m.0)))
        .collect();
    let masks = b
        .masks
        .iter()
        .filter(|m| picked.contains(&m.id.0) || used.contains(&m.id.0))
        .cloned()
        .collect();
    (looks, masks)
}

/// The `picked` audio inputs for the server the user chose (IDs stay the program's: its audio
/// input actions name them), in the bundle's order, and the capture device each one used in
/// the program (a `device` binding by the input's ID; none for an input without one, or whose
/// source was a network video source). The device is the old computer's: the import binds it
/// on the server only when the server has a device of exactly that name.
pub fn server_audio_inputs(
    b: &ImportBundle,
    picked: &HashSet<uuid::Uuid>,
) -> (Vec<AudioInput>, Vec<AudioInputBinding>) {
    let inputs: Vec<AudioInput> = b
        .audio_inputs
        .iter()
        .filter(|a| picked.contains(&a.id.0))
        .cloned()
        .collect();
    let devices = b
        .audio_input_bindings
        .iter()
        .filter(|x| inputs.iter().any(|a| a.id == x.input))
        .filter(|x| matches!(&x.source, InputSource::Device { name } if !name.trim().is_empty()))
        .cloned()
        .collect();
    (inputs, devices)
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
        // Macros and clear groups go into the collection; looks and masks to a server;
        // screens are matched, not imported.
        let mut b2 = b.clone();
        b2.macros.push(model::Macro {
            name: "Walk-in".into(),
            ..model::Macro::default()
        });
        b2.clear_groups.push(model::ClearGroup::clear_all());
        b2.looks.push(model::Look {
            name: "Lyrics only".into(),
            ..model::Look::default()
        });
        b2.screens.push(model::Screen::default());
        let c2 = catalog(&b2);
        let get = |k: &str| c2.iter().find(|s| s.key == k).unwrap();
        for k in ["macros", "clearGroups"] {
            assert!(get(k).unavailable.is_none() && get(k).config && !get(k).server);
        }
        assert!(get("looks").server && get("looks").unavailable.is_none());
        assert!(get("screens").unavailable.is_some());
    }

    #[test]
    fn audio_inputs_go_to_a_server_with_the_device_they_used() {
        let (mut b, ..) = bundle();
        let input = |name: &str| AudioInput {
            name: name.into(),
            mode: model::AudioInputMode::On,
            audio: model::AudioSettings {
                volume_db: -3.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let (pulpit, band, spare) = (input("Pulpit mic"), input("Band feed"), input("Spare"));
        let bind = |a: &AudioInput, source: InputSource| AudioInputBinding {
            input: a.id,
            source,
            ..Default::default()
        };
        b.audio_inputs = vec![pulpit.clone(), band.clone(), spare.clone()];
        b.audio_input_bindings = vec![
            bind(
                &pulpit,
                InputSource::Device {
                    name: "Made-up USB Interface".into(),
                },
            ),
            // A network source: no capture device to match.
            bind(
                &band,
                InputSource::Idn {
                    source_name: "MADE-UP-PC (Band)".into(),
                },
            ),
            bind(
                &spare,
                InputSource::Device {
                    name: "Other Interface".into(),
                },
            ),
        ];
        let c = catalog(&b);
        let sec = c.iter().find(|s| s.key == "audioInputs").unwrap();
        assert!(sec.server && sec.unavailable.is_none() && sec.config);
        assert_eq!(
            sec.items
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            ["Band feed", "Pulpit mic", "Spare"]
        );
        assert!(sec.items.iter().all(|i| i.kind == DocumentKind::AudioInput));
        // The picked ones, as they are, with the device each used (not the network source's).
        let picked = HashSet::from([pulpit.id.0, band.id.0]);
        let (inputs, devices) = server_audio_inputs(&b, &picked);
        assert_eq!(inputs, [pulpit.clone(), band.clone()]);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].input, pulpit.id);
        // They don't go into the package.
        assert!(closure(&b, &picked).is_empty());
    }

    #[test]
    fn looks_go_to_the_matched_screens_with_their_masks_and_stage_themes_and_pull_their_themes() {
        let (mut b, ..) = bundle();
        let theme = b.themes[0].clone();
        let (front, side, stage) = (
            model::Screen {
                name: "Front".into(),
                sort_key: "a".into(),
                ..Default::default()
            },
            model::Screen {
                name: "Side".into(),
                sort_key: "b".into(),
                ..Default::default()
            },
            model::Screen {
                name: "Stage".into(),
                sort_key: "c".into(),
                kind: model::ScreenKind::Stage,
                ..Default::default()
            },
        );
        let band = model::StageLayout {
            name: "Band".into(),
            ..Default::default()
        };
        let unused = model::StageLayout {
            name: "Speaker".into(),
            ..Default::default()
        };
        let logo = model::Mask {
            name: "Logo".into(),
            ..Default::default()
        };
        let spare = model::Mask {
            name: "Spare".into(),
            ..Default::default()
        };
        let look = model::Look {
            name: "Lower third".into(),
            screens: vec![
                model::ScreenLook {
                    screen: front.id,
                    mask: Some(logo.id),
                    ..Default::default()
                },
                model::ScreenLook {
                    screen: side.id,
                    template_override: Some(model::TemplateOverride {
                        theme: model::Link::named(theme.id, "Plain"),
                        slide: model::TemplateSlideId::new(),
                        mapping: Default::default(),
                        keep_inline_formatting: true,
                        hide_when_empty: true,
                    }),
                    ..Default::default()
                },
            ],
            // ProPresenter's stage screen showed "Band": the look's stage theme there.
            stage_screens: vec![model::StageScreenLook {
                screen: stage.id,
                layout: model::Link::named(band.id, "Band"),
            }],
            ..Default::default()
        };
        b.screens = vec![stage.clone(), side.clone(), front.clone()];
        b.masks = vec![logo.clone(), spare.clone()];
        b.looks = vec![look.clone()];
        b.stage_layouts = vec![band.clone(), unused.clone()];
        let s = screens(&b);
        assert_eq!(
            s.iter()
                .map(|x| (x.name.as_str(), x.stage))
                .collect::<Vec<_>>(),
            [("Front", false), ("Side", false), ("Stage", true)]
        );
        let u = &look_uses(&b)[0];
        assert_eq!(
            u.screens,
            [
                front.id.to_string(),
                side.id.to_string(),
                stage.id.to_string()
            ]
        );
        assert_eq!(u.masks, [logo.id.to_string()]);
        // Front matched, Side not used: its entry goes; the look's mask comes along.
        let here = uuid::Uuid::new_v4();
        let matched = HashMap::from([(front.id.0, Some(here)), (side.id.0, None)]);
        let picked = HashSet::from([look.id.0]);
        let (looks, masks) = server_documents(&b, &picked, &matched);
        assert_eq!(looks.len(), 1);
        assert_eq!(looks[0].id, look.id);
        assert_eq!(looks[0].screens.len(), 1);
        assert_eq!(looks[0].screens[0].screen.0, here);
        assert_eq!(masks.iter().map(|m| m.id).collect::<Vec<_>>(), [logo.id]);
        // The stage screen not matched: no stage theme.
        assert!(looks[0].stage_screens.is_empty());
        // Matched to the server's stage screen: the stage theme ProPresenter showed there.
        let monitor = uuid::Uuid::new_v4();
        let with_stage = HashMap::from([(front.id.0, Some(here)), (stage.id.0, Some(monitor))]);
        let (looks, _) = server_documents(&b, &picked, &with_stage);
        assert_eq!(looks[0].stage_screens.len(), 1);
        assert_eq!(looks[0].stage_screens[0].screen.0, monitor);
        assert_eq!(
            looks[0].stage_layout_for(model::ScreenId(monitor)),
            Some(band.id)
        );
        // Two of its screens on one server screen: the first one keeps it.
        let both = HashMap::from([(front.id.0, Some(here)), (side.id.0, Some(here))]);
        let (looks, _) = server_documents(&b, &picked, &both);
        assert!(looks[0].screens[0].mask.is_some() && looks[0].screens.len() == 1);
        // A picked mask goes too.
        let (_, masks) = server_documents(&b, &HashSet::from([spare.id.0]), &matched);
        assert_eq!(masks.iter().map(|m| m.id).collect::<Vec<_>>(), [spare.id]);
        // The closure takes the look's theme and its stage theme (not the other stage layout).
        let docs = closure(&b, &picked);
        let kinds: Vec<DocumentKind> = docs.iter().map(|(k, _)| *k).collect();
        assert_eq!(kinds, [DocumentKind::Theme, DocumentKind::StageLayout]);
        assert_eq!(docs[1].1["id"], band.id.to_string());
    }

    #[test]
    fn macros_take_what_they_run() {
        let (mut b, ..) = bundle();
        let prop = model::Prop {
            name: "Logo".into(),
            ..Default::default()
        };
        let clear = model::ClearGroup::clear_all();
        let m: model::Macro = serde_json::from_value(serde_json::json!({
            "id": uuid::Uuid::new_v4(), "name": "Walk-in",
            "actions": [
                {"id": uuid::Uuid::new_v4(), "kind": {"type": "prop", "prop": {"id": prop.id}}},
                {"id": uuid::Uuid::new_v4(), "kind": {"type": "clearGroup", "group": {"id": clear.id}}},
                {"id": uuid::Uuid::new_v4(), "kind": {"type": "look", "look": {"id": uuid::Uuid::new_v4(), "name": "Full"}}}
            ]
        }))
        .unwrap();
        assert_eq!(m.actions.len(), 3);
        b.props = vec![prop.clone()];
        b.clear_groups = vec![clear.clone()];
        b.macros = vec![m.clone()];
        let kinds: Vec<DocumentKind> = closure(&b, &HashSet::from([m.id.0]))
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            kinds,
            [
                DocumentKind::Prop,
                DocumentKind::ClearGroup,
                DocumentKind::Macro
            ]
        );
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

//! The "Check Ready" check of a playlist (`POST /api/v1/playlists/{id}/ready-check`): what
//! would go wrong with it in a service, in plain sentences ([`protocol::ReadyCheck`]).
//!
//! It reads what the server knows already: the playlist's media
//! ([`crate::codex::mirror::playlist_media`], those still elsewhere asked for as opening the
//! playlist does), the fonts boxes lack ([`crate::fonts_missing`]), the live source list, the
//! screens' outputs and the display boxes as last read (the display program tells of sources and
//! outputs; while it is away that is said instead), the disk's free space, the scheduled
//! exports and the site's cloud copies. It shows nothing on a screen and opens no video source,
//! so it can run during a service.
//!
//! - **Only what is set up counts.** Areas not used here (no cameras in the playlist, no display
//!   boxes, no site) are left out; so are disabled items.
//! - **Bounded.** The parts run side by side, each at most [`PART_LIMIT`]; one that takes longer
//!   (a network folder that doesn't answer) is a warning that it couldn't be checked.
//! - **Any paired client may ask**, so nothing of the admins' (folders, storage locations, IDN's
//!   own error texts) is in a finding.

use crate::api::AppState;
use crate::codex::data::InputProblem;
use crate::codex::disk::DiskSpace;
use crate::codex::mirror::CloudFiles;
use crate::data::ShowData;
use crate::wire::{Ask, Sources};
use chrono::{DateTime, Utc};
use model::{ActionKind, FillKind, PlaylistItem, PlaylistItemId, PlaylistItemKind, SlideAction};
use protocol::{
    ApiError, CloudBackup, CodexExportStatus, DeviceHealth, ErrorCode, FontUse, LiveSource,
    LiveSourceStatus, MissingFonts, MosaicFeed, MosaicState, OutputStatus, PlaylistItemMedia,
    PlaylistMediaState, ReadyArea, ReadyCheck, ReadyFinding, ReadyPlace, ReadySeverity,
    ScreenState,
};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one part of the check may take.
const PART_LIMIT: Duration = Duration::from_millis(1500);
/// How long a source not listed is waited for while the source list only just started.
const SOURCES_WAIT: Duration = Duration::from_millis(1000);
/// The newest nightly backup is old after this long.
const BACKUP_OLD_H: i64 = 48;

fn finding(area: ReadyArea, severity: ReadySeverity, text: impl Into<String>) -> ReadyFinding {
    ReadyFinding {
        area,
        severity,
        text: text.into(),
        item: None,
        place: None,
    }
}

fn problem(area: ReadyArea, text: impl Into<String>) -> ReadyFinding {
    finding(area, ReadySeverity::Problem, text)
}

fn warning(area: ReadyArea, text: impl Into<String>) -> ReadyFinding {
    finding(area, ReadySeverity::Warning, text)
}

/// `found`, or one "fine" line when there is nothing to say.
fn or_ok(area: ReadyArea, fine: &str, found: Vec<ReadyFinding>) -> Vec<ReadyFinding> {
    if found.is_empty() {
        vec![finding(area, ReadySeverity::Ok, fine)]
    } else {
        found
    }
}

trait At: Sized {
    fn item(self, id: PlaylistItemId) -> Self;
    fn place(self, p: ReadyPlace) -> Self;
}

impl At for ReadyFinding {
    fn item(mut self, id: PlaylistItemId) -> Self {
        self.item = Some(id);
        self
    }
    fn place(mut self, p: ReadyPlace) -> Self {
        self.place = Some(p);
        self
    }
}

/// "“Song”", "“Song” and “Other”", "“Song” and 3 more".
fn names(list: &[&str]) -> String {
    match list {
        [] => String::new(),
        [a] => format!("“{a}”"),
        [a, b] => format!("“{a}” and “{b}”"),
        [a, rest @ ..] => format!("“{a}” and {} more", rest.len()),
    }
}

/// Checks playlist `id` of the shown collection.
pub async fn check(app: &AppState, id: model::PlaylistId) -> Result<ReadyCheck, ApiError> {
    let data = app.shared.data();
    let node = data.content.playlists.get(&id).ok_or_else(|| {
        ApiError::new(ErrorCode::NotFound, format!("playlist {} not found", id.0))
    })?;
    let model::PlaylistNodeKind::Playlist { items, .. } = &node.kind else {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("{} is a folder", id.0),
        ));
    };
    // (Disabled items are skipped in the service.)
    let items: Arc<Vec<PlaylistItem>> = Arc::new(
        items
            .iter()
            .filter(|i| i.enabled)
            .cloned()
            .collect::<Vec<_>>(),
    );

    let sh = app.shared.clone();
    let screens = app.show.snapshot().state.screens.clone();
    let (d, its) = (data.clone(), items.clone());
    let content = blocking(move || {
        let media = crate::codex::mirror::playlist_media(&d.content, &its);
        // What is still elsewhere is asked for, as opening the playlist does; the answer
        // doesn't wait for it.
        if media.iter().any(|m| m.state > PlaylistMediaState::Missing) {
            let (d, its) = (d.clone(), its.clone());
            std::thread::spawn(move || {
                crate::codex::mirror::playlist_media_first(&d.content, &its);
            });
        }
        let mut cloud = crate::codex::mirror::cloud_files(&d.content, &its);
        cloud.storage_silent = crate::codex::cloud_library::storage_answers(&*sh) == Some(false);
        let mut found = media_findings(&d, &its, &media, &cloud);
        found.extend(font_findings(&d, &its, |uses| {
            crate::fonts_missing::report(&sh, uses)
        }));
        found
    });
    let sh = app.shared.clone();
    let machine = blocking(move || {
        let mut found = if sh.display.is_there() {
            output_findings(&screens)
        } else if sh.display.is_off() {
            vec![problem(
                ReadyArea::Outputs,
                "Screens is turned off on this server: turn it on in Vesper Site Manager.",
            )]
        } else {
            // (What was last known of the outputs says nothing now.)
            vec![problem(
                ReadyArea::Outputs,
                "The server's screens aren't running now. They are started again by themselves: check again in a moment.",
            )]
        };
        found.extend(box_findings(&sh.mosaic.state()));
        found
    });
    let (root, opts) = (data.root.clone(), app.shared.uploads.options.clone());
    let disk = blocking(move || {
        crate::codex::disk::space(&root)
            .map(|s| disk_findings(&s, opts.keep_free_percent, opts.keep_free_bytes))
            .unwrap_or_else(|_| vec![unchecked(ReadyArea::Storage)])
    });
    let (content, inputs, machine, disk, backups) = tokio::join!(
        within(ReadyArea::Media, content),
        within(ReadyArea::Inputs, inputs(app, data.clone(), items.clone())),
        within(ReadyArea::Outputs, machine),
        within(ReadyArea::Storage, disk),
        within(ReadyArea::Backups, backups(app)),
    );
    let own = item_findings(&data, &items);
    let mut findings = [own, content, inputs, machine, disk, backups].concat();
    // (Stable: within an area the playlist's own order stays.)
    findings.sort_by_key(|f| (f.severity, f.area));
    Ok(ReadyCheck {
        playlist: id,
        name: node.name.clone(),
        checked_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        findings,
    })
}

/// Runs `f` on a blocking thread (`None`: it panicked).
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// A part's findings, or that it couldn't be checked in time.
async fn within(
    area: ReadyArea,
    part: impl Future<Output = Option<Vec<ReadyFinding>>>,
) -> Vec<ReadyFinding> {
    match tokio::time::timeout(PART_LIMIT, part).await {
        Ok(Some(found)) => found,
        _ => vec![unchecked(area)],
    }
}

fn unchecked(area: ReadyArea) -> ReadyFinding {
    let what = match area {
        ReadyArea::Items | ReadyArea::Media | ReadyArea::Fonts => "The playlist's media and fonts",
        ReadyArea::Inputs => "The cameras",
        ReadyArea::Outputs | ReadyArea::Displays => "The screens",
        ReadyArea::Storage => "The free disk space",
        ReadyArea::Backups => "The backups",
    };
    warning(
        area,
        format!("{what} couldn't be checked just now. Try again in a moment."),
    )
}

// ---- the playlist's items ------------------------------------------------------------------------

fn item_findings(d: &ShowData, items: &[PlaylistItem]) -> Vec<ReadyFinding> {
    use ReadyArea::Items;
    if items
        .iter()
        .all(|i| matches!(i.kind, PlaylistItemKind::Header { .. }))
    {
        return vec![warning(Items, "There is nothing in this playlist to show.")];
    }
    let found = items
        .iter()
        .filter_map(|it| {
            let name = crate::api::item_name(d, it);
            let f = match &it.kind {
                PlaylistItemKind::Presentation { presentation, .. }
                    if d.content.presentation(presentation.id).is_none() =>
                {
                    problem(Items, format!("“{name}” isn't in the library any more."))
                }
                PlaylistItemKind::Placeholder => warning(
                    Items,
                    if it.name.as_deref().is_some_and(|n| !n.is_empty()) {
                        format!("“{name}” is still a placeholder.")
                    } else {
                        "A placeholder still needs to be filled in.".into()
                    },
                ),
                PlaylistItemKind::Unsupported { .. } | PlaylistItemKind::Unknown => {
                    warning(Items, format!("Vesper can't show “{name}”."))
                }
                _ => return None,
            };
            Some(f.item(it.id))
        })
        .collect();
    or_ok(Items, "Every item in the playlist can be shown.", found)
}

fn media_findings(
    d: &ShowData,
    items: &[PlaylistItem],
    media: &[PlaylistItemMedia],
    cloud: &CloudFiles,
) -> Vec<ReadyFinding> {
    use ReadyArea::Media;
    if media.is_empty() {
        return Vec::new();
    }
    let name = |id: PlaylistItemId| {
        items
            .iter()
            .find(|i| i.id == id)
            .map(|i| crate::api::item_name(d, i))
            .unwrap_or_default()
    };
    let mut found: Vec<ReadyFinding> = media
        .iter()
        .filter(|m| m.missing > 0)
        .map(|m| {
            let what = match (m.missing, m.files) {
                (_, 1) => "The media file".to_string(),
                (1, _) => "A media file".to_string(),
                (n, _) => format!("{n} media files"),
            };
            problem(Media, format!("{what} of “{}” can't be found.", name(m.id))).item(m.id)
        })
        .collect();
    let from_cloud = cloud.words();
    if let Some(files) = &from_cloud {
        let one = cloud.files() == 1;
        let (is, them) = if one { ("is", "it") } else { ("are", "them") };
        found.push(if cloud.storage_silent {
            problem(
                Media,
                format!("{files} {is} only in the cloud, and the storage there doesn't answer. Vesper gets {them} as soon as it does."),
            )
        } else {
            warning(
                Media,
                format!("{files} {is} still coming from the cloud."),
            )
        });
    } else if cloud.storage_silent {
        found.push(warning(
            Media,
            "The cloud storage of the media library doesn't answer. This playlist doesn't need it.",
        ));
    }
    let coming: Vec<&PlaylistItemMedia> = media
        .iter()
        .filter(|m| from_cloud.is_none() && m.state > PlaylistMediaState::Missing)
        .collect();
    if let Some(first) = coming.first() {
        let list: Vec<String> = coming.iter().map(|m| name(m.id)).collect();
        let list: Vec<&str> = list.iter().map(String::as_str).collect();
        found.push(
            warning(
                Media,
                format!(
                    "The media of {} {} still being copied to this server.",
                    names(&list),
                    if list.len() == 1 { "is" } else { "are" }
                ),
            )
            .item(first.id),
        );
    }
    or_ok(Media, "All its media are on this server.", found)
}

fn font_findings(
    d: &ShowData,
    items: &[PlaylistItem],
    report: impl Fn(&BTreeSet<FontUse>) -> MissingFonts,
) -> Vec<ReadyFinding> {
    let mut all = BTreeSet::new();
    let mut by_item = Vec::new();
    let mut seen = HashSet::new();
    for it in items {
        if let PlaylistItemKind::Presentation { presentation, .. } = &it.kind
            && seen.insert(presentation.id)
            && let Some(p) = d.content.presentation(presentation.id)
        {
            let mut uses = BTreeSet::new();
            crate::fonts_missing::presentation_fonts(p, &mut uses);
            all.extend(uses.iter().cloned());
            by_item.push((it, uses));
        }
    }
    if all.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for b in report(&all).boxes {
        for font in &b.missing {
            let users: Vec<&PlaylistItem> = by_item
                .iter()
                .filter(|(_, u)| u.contains(font))
                .map(|(i, _)| *i)
                .collect();
            let Some(first) = users.first() else { continue };
            let list: Vec<String> = users.iter().map(|i| crate::api::item_name(d, i)).collect();
            let list: Vec<&str> = list.iter().map(String::as_str).collect();
            let place = if b.this_box {
                "this server".to_string()
            } else {
                format!("“{}”", b.name)
            };
            found.push(
                warning(
                    ReadyArea::Fonts,
                    format!(
                        "The font {} isn't on {place}, so {} will look different.",
                        font_name(font),
                        names(&list)
                    ),
                )
                .item(first.id),
            );
        }
    }
    or_ok(ReadyArea::Fonts, "Every font it uses is installed.", found)
}

/// A face in words, as Oriel says it: "Made-up Serif Bold Italic".
fn font_name(f: &FontUse) -> String {
    let weight = match f.weight {
        0..=149 => " Thin",
        150..=249 => " Extra Light",
        250..=349 => " Light",
        350..=449 => "",
        450..=549 => " Medium",
        550..=649 => " Semibold",
        650..=749 => " Bold",
        750..=849 => " Extra Bold",
        _ => " Black",
    };
    format!(
        "{}{weight}{}",
        f.family,
        if f.italic { " Italic" } else { "" }
    )
}

// ---- live inputs ---------------------------------------------------------------------------------

/// A live source the playlist shows.
#[derive(Clone, Debug, PartialEq)]
struct LiveUse {
    /// What people call it.
    name: String,
    /// The item that shows it first.
    item: PlaylistItemId,
    /// Its key in the source list, or why it has none.
    source: Result<String, InputProblem>,
}

/// The live sources the playlist's items show: video input items, the slides' video input
/// actions (also in the macros they run), and camera boxes on slides. Each once.
fn live_uses(d: &ShowData, items: &[PlaylistItem]) -> Vec<LiveUse> {
    let mut out = Vec::new();
    for it in items {
        match &it.kind {
            PlaylistItemKind::VideoInput(t) => add_input(d, it.id, &t.input, &mut out),
            PlaylistItemKind::Presentation { presentation, .. } => {
                let Some(p) = d.content.presentation(presentation.id) else {
                    continue;
                };
                let slides = p.sections.iter().flat_map(|s| &s.slides);
                for slide in slides.filter(|s| s.enabled) {
                    actions(d, it.id, &slide.actions, &mut HashSet::new(), &mut out);
                    for e in slide.elements.iter().filter(|e| !e.hidden) {
                        if let FillKind::LiveSource { source, input, .. } = &e.fill.kind
                            && e.fill.enabled
                        {
                            fill(d, it.id, source.trim(), *input, &mut out);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn actions(
    d: &ShowData,
    item: PlaylistItemId,
    list: &[SlideAction],
    macros: &mut HashSet<model::MacroId>,
    out: &mut Vec<LiveUse>,
) {
    for a in list.iter().filter(|a| a.enabled) {
        match &a.kind {
            ActionKind::VideoInput(t) => add_input(d, item, &t.input, out),
            ActionKind::Macro { target } if macros.insert(target.id) => {
                if let Some(m) = d.content.macros.iter().find(|m| m.id == target.id) {
                    actions(d, item, &m.actions, macros, out);
                }
            }
            _ => {}
        }
    }
}

fn add(out: &mut Vec<LiveUse>, u: LiveUse) {
    let same = |x: &LiveUse| match (&x.source, &u.source) {
        (Ok(a), Ok(b)) => a == b,
        (Err(_), Err(_)) => x.name == u.name,
        _ => false,
    };
    if !out.iter().any(same) {
        out.push(u);
    }
}

fn add_input(
    d: &ShowData,
    item: PlaylistItemId,
    input: &model::Link<model::VideoInputId>,
    out: &mut Vec<LiveUse>,
) {
    let name = d
        .video_inputs
        .iter()
        .find(|v| v.id == input.id)
        .map(|v| v.name.clone())
        .or_else(|| input.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Video input".into());
    let source = d.input_source(input.id);
    add(out, LiveUse { name, item, source });
}

/// A camera box: its input's source, else its own (as [`crate::live_sources::live_fills`]).
fn fill(
    d: &ShowData,
    item: PlaylistItemId,
    source: &str,
    input: Option<model::VideoInputId>,
    out: &mut Vec<LiveUse>,
) {
    match input {
        Some(i) if source.is_empty() || d.input_source(i).is_ok() => {
            add_input(d, item, &model::Link::to(i), out);
        }
        _ if source.is_empty() => {} // Nothing chosen: it draws nothing.
        _ => add(
            out,
            LiveUse {
                name: source.strip_prefix("omt:").unwrap_or(source).to_string(),
                item,
                source: Ok(source.to_string()),
            },
        ),
    }
}

/// The part of the check about live inputs.
async fn inputs(
    app: &AppState,
    d: Arc<ShowData>,
    items: Arc<Vec<PlaylistItem>>,
) -> Option<Vec<ReadyFinding>> {
    let uses = blocking(move || live_uses(&d, &items)).await?;
    if uses.is_empty() {
        return Some(Vec::new());
    }
    let until = Instant::now() + SOURCES_WAIT;
    loop {
        // (The display knows them; while it is away they can't be checked.)
        let now = app.shared.display.ask::<Sources>(Ask::Sources).await;
        let Sources { list, settling } = now.ok()?;
        let all = uses
            .iter()
            .filter_map(|u| u.source.as_ref().ok())
            .all(|s| !by_name(s) || listed(&list, s).is_some());
        if all || !settling || Instant::now() >= until {
            return Some(input_findings(&uses, &list, settling));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn listed<'a>(list: &'a [LiveSource], source: &str) -> Option<&'a LiveSource> {
    list.iter().find(|s| s.name.eq_ignore_ascii_case(source))
}

/// `source` is a full name (`HOST (name)`), which the network announces; not an address.
fn by_name(source: &str) -> bool {
    source.contains('(')
}

/// `settling`: the list only just started, so a source missing from it says little.
fn input_findings(uses: &[LiveUse], list: &[LiveSource], settling: bool) -> Vec<ReadyFinding> {
    use ReadyArea::Inputs;
    let found = uses
        .iter()
        .filter_map(|u| {
            let name = &u.name;
            let source = match &u.source {
                Ok(s) => s,
                Err(e) => {
                    let text = match e {
                        InputProblem::Missing => {
                            format!("The video input “{name}” doesn't exist any more.")
                        }
                        InputProblem::Unbound => {
                            format!("No camera is chosen for the video input “{name}”.")
                        }
                        InputProblem::Unsupported(what) => {
                            format!("“{name}” is {what}, which this server can't show.")
                        }
                    };
                    return Some(problem(Inputs, text).item(u.item));
                }
            };
            let seen = listed(list, source);
            let f = match seen.map(|s| (s.status, s.listed)) {
                Some((LiveSourceStatus::Live | LiveSourceStatus::Connecting, _)) => return None,
                Some((LiveSourceStatus::Lost, _)) => {
                    problem(Inputs, format!("“{name}” sends no picture."))
                }
                Some((LiveSourceStatus::Unsupported, _)) => problem(
                    Inputs,
                    format!("“{name}” sends a kind of video this server can't show."),
                ),
                Some((LiveSourceStatus::Idle, true)) => return None,
                _ if !by_name(source) => warning(
                    Inputs,
                    format!("“{name}” can't be checked from here: look at its picture yourself."),
                ),
                _ if settling => warning(
                    Inputs,
                    format!(
                        "“{name}” hasn't been found on the network yet. Check again in a moment."
                    ),
                ),
                _ => problem(
                    Inputs,
                    format!("“{name}” isn't on the network. Is it switched on?"),
                ),
            };
            Some(f.item(u.item))
        })
        .map(|f| f.place(ReadyPlace::VideoInputs))
        .collect();
    or_ok(Inputs, "The cameras it uses are on the network.", found)
}

// ---- outputs and display boxes -------------------------------------------------------------------

fn output_findings(screens: &[ScreenState]) -> Vec<ReadyFinding> {
    use ReadyArea::Outputs;
    let mut any = false;
    let mut found = Vec::new();
    for s in screens {
        for o in &s.outputs {
            // (A placeholder is a slot whose hardware is still to come.)
            if o.kind == "placeholder" {
                continue;
            }
            any = true;
            if o.status == OutputStatus::Ok {
                continue;
            }
            let what = o.name.split_once(": ").map_or(o.name.as_str(), |(_, n)| n);
            let text = if o.kind == "display" {
                format!(
                    "The screen “{}” doesn't reach its display ({what}). Is it plugged in and switched on?",
                    s.name
                )
            } else {
                format!("The screen “{}” isn't being sent out ({what}).", s.name)
            };
            // Signage runs in the lobby: the service goes on without it.
            let f = if s.signage.is_some() {
                warning(Outputs, text)
            } else {
                problem(Outputs, text)
            };
            found.push(f.place(ReadyPlace::Screens));
        }
    }
    if any {
        or_ok(Outputs, "Every screen is being sent out.", found)
    } else {
        Vec::new()
    }
}

fn box_findings(m: &MosaicState) -> Vec<ReadyFinding> {
    use ReadyArea::Displays;
    if !m.managed {
        return Vec::new();
    }
    let mut any = false;
    let mut found = Vec::new();
    for b in &m.boxes {
        let used: Vec<_> = b
            .screens
            .iter()
            .filter(|s| s.feed != MosaicFeed::None || s.wall.is_some() || !s.showing.is_empty())
            .collect();
        // (A box that isn't given anything to show isn't missed.)
        if used.is_empty() || b.health == DeviceHealth::Removed {
            continue;
        }
        any = true;
        if matches!(b.health, DeviceHealth::Restarting | DeviceHealth::Updating) {
            found.push(warning(
                Displays,
                format!("The display box “{}” is restarting or updating.", b.name),
            ));
            continue;
        }
        if !b.reachable {
            found.push(problem(
                Displays,
                format!(
                    "The display box “{}” doesn't answer. Is it switched on?",
                    b.name
                ),
            ));
            continue;
        }
        for s in used {
            // (Switched off by its schedule or by hand: nothing is wrong with it.)
            if s.power.as_ref().is_some_and(|p| !p.on) {
                continue;
            }
            let which = if b.screens.len() == 1 || s.name.is_empty() {
                format!("“{}”", b.name)
            } else {
                format!("“{}” ({})", b.name, s.name)
            };
            use protocol::MosaicScreenStatus as S;
            if s.connected == Some(false) {
                found.push(problem(
                    Displays,
                    format!("The display on {which} is unplugged or switched off."),
                ));
            } else if s.status == S::Error {
                found.push(problem(
                    Displays,
                    format!("The display box {which} has a problem with its display."),
                ));
            } else if matches!(s.status, S::Lost | S::Fallback) {
                found.push(warning(
                    Displays,
                    format!("The display box {which} isn't getting its picture."),
                ));
            }
        }
    }
    if !any {
        return Vec::new();
    }
    let found = found
        .into_iter()
        .map(|f| f.place(ReadyPlace::Displays))
        .collect();
    or_ok(Displays, "Every display box answers.", found)
}

// ---- the server ----------------------------------------------------------------------------------

/// Low when the server refuses new media (the Codex's reserve), a problem once only its fixed
/// part (2 GiB) is left.
fn disk_findings(s: &DiskSpace, keep_percent: f64, keep_bytes: u64) -> Vec<ReadyFinding> {
    use ReadyArea::Storage;
    let free = format!("{:.1} GB", s.available as f64 / 1e9);
    let found = if s.available < keep_bytes {
        Some(problem(
            Storage,
            format!("The server's disk is almost full: {free} left."),
        ))
    } else if s.available < s.reserve(keep_percent, keep_bytes) {
        Some(warning(
            Storage,
            format!("The server's disk is getting full: {free} left, so new media can't be added."),
        ))
    } else {
        None
    };
    or_ok(
        Storage,
        &format!("The server has enough disk space: {free} free."),
        found
            .into_iter()
            .map(|f| f.place(ReadyPlace::Storage))
            .collect(),
    )
}

/// The part of the check about backups.
async fn backups(app: &AppState) -> Option<Vec<ReadyFinding>> {
    let site = app.shared.site.clone();
    let (nightly, stand) = tokio::join!(
        // (A show box has none of its own: its Codex's server makes them.)
        async { app.shared.exports.status(&app.codex).await.ok() },
        blocking(move || site.backups_stand()),
    );
    Some(backup_findings(
        nightly.as_ref(),
        stand?.as_ref(),
        Utc::now(),
    ))
}

fn backup_findings(
    nightly: Option<&CodexExportStatus>,
    site: Option<&CloudBackup>,
    now: DateTime<Utc>,
) -> Vec<ReadyFinding> {
    use ReadyArea::Backups;
    let mut used = false;
    let mut found = Vec::new();
    // (Turned off is the church's choice: not a word about it.)
    if let Some(n) = nightly.filter(|n| n.active) {
        used = true;
        let text = if n.problem.is_some() {
            Some("The last nightly backup failed.".to_string())
        } else {
            match &n.last {
                None => Some("No nightly backup has been made yet.".to_string()),
                Some(l) => DateTime::parse_from_rfc3339(&l.created_at)
                    .ok()
                    .map(|t| (now - t.with_timezone(&Utc)).num_hours())
                    .filter(|h| *h >= BACKUP_OLD_H)
                    .map(|h| format!("The last nightly backup is {} days old.", h / 24)),
            }
        };
        found.extend(text.map(|t| warning(Backups, t).place(ReadyPlace::Backups)));
    }
    if let Some(c) = site {
        let s = &c.site_backups;
        if s.on {
            used = true;
            let old = s.last_at.is_some_and(|t| {
                let hours = (now.timestamp() - t as i64) / 3600;
                hours >= BACKUP_OLD_H.max(2 * i64::from(s.every_hours))
            });
            if s.last_error.is_some() || old {
                let text = if s.last_error.is_some() {
                    "The last backup of the site's settings failed."
                } else {
                    "The backup of the site's settings is old."
                };
                found.push(warning(Backups, text).place(ReadyPlace::CloudBackup));
            }
        }
        if c.settings.on {
            used = true;
            // (The same copies Site ▸ Cloud backup marks: one running now is left to finish.)
            let jobs = || {
                c.machines
                    .iter()
                    .flat_map(|m| &m.jobs)
                    .filter(|j| !j.running)
            };
            let text = if c.location_error.is_some()
                || c.machines.iter().any(|m| m.plan_error.is_some())
                || jobs().any(|j| j.failing)
            {
                Some("The cloud backup isn't working: its last copy failed.")
            } else if jobs().any(|j| j.overdue) {
                Some("The cloud backup is late: it hasn't finished a copy for days.")
            } else {
                None
            };
            found.extend(text.map(|t| warning(Backups, t).place(ReadyPlace::CloudBackup)));
        }
    }
    if used {
        or_ok(Backups, "The backups are up to date.", found)
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests;

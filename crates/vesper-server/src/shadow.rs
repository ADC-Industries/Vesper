//! Experiment (lane P3, `docs/PROGRAMS-PLAN.md`, display): would a display program that holds
//! only the documents the show state refers to draw what today's server draws?
//!
//! With `VESPER_SHADOW=<file>` set, every published state also makes the messages a separate
//! display program would get (state and documents, as JSON and read back), at three levels:
//! - [`Level::Design`]: the documents the design's §2.2 lists, read literally;
//! - [`Level::Fixed`]: the same with what was found missing;
//! - [`Level::Whole`]: every document of the collection (the fallback, and the control: any
//!   difference here comes from the cut or from JSON, not from a missing document).
//!
//! Each time the render thread plans its screens, every screen is planned from each level too
//! and compared, fact by fact ([`Facts`]). Differences are appended to the file, one JSON line
//! each (once per server, level and fact), and one line per pass.

use crate::data::ShowData;
use crate::lock;
use crate::show::{LiveMedia, PlannedSlide, ScreenPlan, SentCursor, ShowState, plan_screen};
use crate::timers::Clock;
use model::{
    AudioDeviceConfig, AudioInput, AudioInputBinding, InputBinding, Look, Mask, MediaAsset,
    MediaAssetId, Message, OutputBinding, PlaylistNode, PlaylistNodeKind, Presentation,
    PresentationId, Prop, Screen, ShowSettings, Slide, StageLayout, Theme, ThemeId, Timer,
    VideoInput,
};
use render::live::DataContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Which documents go along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// The design's list, literally.
    Design,
    /// With what was missing.
    Fixed,
    /// The whole collection.
    Whole,
}

/// Every level, in the order they are compared.
pub const LEVELS: [Level; 3] = [Level::Design, Level::Fixed, Level::Whole];

/// The documents, as sent.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Docs {
    generation: u64,
    presentations: Vec<Presentation>,
    themes: Vec<Theme>,
    assets: Vec<MediaAsset>,
    paths: Vec<(MediaAssetId, Result<PathBuf, String>)>,
    playlists: Vec<PlaylistNode>,
    timers: Vec<Timer>,
    props: Vec<Prop>,
    messages: Vec<Message>,
    stage_layouts: Vec<StageLayout>,
    screens: Vec<Screen>,
    looks: Vec<Look>,
    masks: Vec<Mask>,
    outputs: Vec<OutputBinding>,
    audio_device: AudioDeviceConfig,
    video_inputs: Vec<VideoInput>,
    input_bindings: Vec<InputBinding>,
    audio_inputs: Vec<AudioInput>,
    audio_input_bindings: Vec<AudioInputBinding>,
    settings: Option<ShowSettings>,
}

/// Every asset a JSON document names (`asset`, `artwork`).
fn assets_in(v: &Value, out: &mut BTreeSet<uuid::Uuid>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if matches!(k.as_str(), "asset" | "artwork")
                    && let Some(id) = v.as_str().and_then(|s| s.parse().ok())
                {
                    out.insert(id);
                } else {
                    assets_in(v, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| assets_in(v, out)),
        _ => {}
    }
}

/// A playlist with only the rows around the cursor (`Design`): from the one before the live
/// item to the one after the item the next slide is in.
fn rows_around(
    n: &PlaylistNode,
    item: model::PlaylistItemId,
    next: Option<model::PlaylistItemId>,
) -> PlaylistNode {
    let mut n = n.clone();
    if let PlaylistNodeKind::Playlist { items, .. } = &mut n.kind {
        let at = |id| items.iter().position(|i| i.id == id);
        if let Some(a) = at(item) {
            let b = next.and_then(at).unwrap_or(a);
            let (lo, hi) = (a.min(b).saturating_sub(1), (a.max(b) + 2).min(items.len()));
            *items = items[lo..hi].to_vec();
        }
    }
    n
}

/// A playlist with every row named (the names come from presentations and media that are not
/// sent).
fn named_rows(data: &ShowData, n: &PlaylistNode) -> PlaylistNode {
    let mut n = n.clone();
    if let PlaylistNodeKind::Playlist { items, .. } = &mut n.kind {
        for it in items.iter_mut() {
            let name = crate::live::item_name(data, it);
            it.name = (!name.is_empty()).then_some(name);
        }
    }
    n
}

/// The documents `state` refers to, at a level. `signage`: what its playlists use.
pub fn select(
    data: &ShowData,
    state: &ShowState,
    next: Option<crate::show::LiveSlide>,
    signage: &(Vec<PresentationId>, Vec<MediaAssetId>),
    level: Level,
) -> Docs {
    let c = &data.content;
    let whole = level == Level::Whole;
    let live = [state.slide, state.announcements, state.position, next];
    let mut ids: Vec<PresentationId> = live.iter().flatten().map(|l| l.presentation).collect();
    ids.extend(&signage.0);
    let mut seen = HashSet::new();
    let presentations: Vec<Presentation> = if whole {
        c.presentations.iter().map(|p| (**p).clone()).collect()
    } else {
        ids.into_iter()
            .filter(|id| seen.insert(*id))
            .filter_map(|id| c.presentation(id).cloned())
            .collect()
    };
    let playlists: Vec<PlaylistNode> = match level {
        Level::Whole => c.playlists.values().cloned().collect(),
        Level::Fixed => {
            let used: BTreeSet<uuid::Uuid> = live
                .iter()
                .flatten()
                .filter_map(|l| l.playlist)
                .map(|p| p.playlist.0)
                .collect();
            used.into_iter()
                .filter_map(|id| c.playlists.get(&id.into()))
                .map(|n| named_rows(data, n))
                .collect()
        }
        Level::Design => state
            .position
            .and_then(|p| p.playlist)
            .and_then(|p| {
                let n = c.playlists.get(&p.playlist)?;
                let next = next
                    .and_then(|n| n.playlist)
                    .filter(|n| n.playlist == p.playlist)
                    .map(|n| n.item);
                Some(rows_around(n, p.item, next))
            })
            .into_iter()
            .collect(),
    };
    let props: Vec<Prop> = c
        .props
        .iter()
        .filter(|p| whole || state.props.contains(&p.id))
        .cloned()
        .collect();
    let messages: Vec<Message> = c
        .messages
        .iter()
        .filter(|m| whole || state.messages.iter().any(|a| a.message == m.id))
        .cloned()
        .collect();
    // Themes: the live look's template overrides, the showing messages' templates; and (easily
    // missed) the ones the slides were styled from, for the second language's style.
    let mut themes: HashSet<ThemeId> = HashSet::new();
    if let Some(l) = state
        .look
        .and_then(|id| data.looks.iter().find(|l| l.id == id))
    {
        let ov = l
            .screens
            .iter()
            .filter_map(|s| s.template_override.as_ref());
        themes.extend(ov.map(|t| t.theme.id));
    }
    themes.extend(
        messages
            .iter()
            .filter_map(|m| m.template.as_ref())
            .map(|t| t.theme.id),
    );
    if level == Level::Fixed {
        for p in &presentations {
            themes.extend(p.template_origin.iter().map(|t| t.theme.id));
            let own = p.slides().filter_map(|s| s.template_origin.as_ref());
            themes.extend(own.map(|t| t.theme.id));
        }
    }
    let themes: Vec<Theme> = c
        .themes
        .values()
        .filter(|t| whole || themes.contains(&t.id))
        .cloned()
        .collect();
    let mut docs = Docs {
        generation: data.content_generation,
        presentations,
        themes,
        playlists,
        timers: c.timers.to_vec(),
        props,
        messages,
        stage_layouts: c.stage_layouts.to_vec(),
        screens: data.screens.clone(),
        looks: data.looks.clone(),
        masks: data.masks.clone(),
        outputs: data.outputs.clone(),
        audio_device: data.audio_device.clone(),
        video_inputs: data.video_inputs.clone(),
        input_bindings: data.input_bindings.clone(),
        audio_inputs: data.audio_inputs.clone(),
        audio_input_bindings: data.audio_input_bindings.clone(),
        settings: (level != Level::Design).then(|| (*data.settings).clone()),
        ..Docs::default()
    };
    let mut used = BTreeSet::new();
    if whole {
        used.extend(c.assets.keys().map(|a| a.0));
    } else {
        assets_in(&serde_json::to_value(&docs).unwrap_or_default(), &mut used);
        assets_in(&serde_json::to_value(state).unwrap_or_default(), &mut used);
        used.extend(signage.1.iter().map(|a| a.0));
    }
    for id in used {
        let id = MediaAssetId::from(id);
        if let Some(a) = c.assets.get(&id) {
            docs.paths.push((id, c.asset_path(id)));
            docs.assets.push(a.clone());
        }
    }
    docs
}

/// The documents a display program would build from what it was sent. Everything else of a
/// [`ShowData`] is empty, and its folder does not exist.
pub fn show_data(d: Docs) -> ShowData {
    let none = PathBuf::from("/nonexistent/vesper-display");
    let mut data = empty();
    let index = |i: (usize, &Arc<Presentation>)| (i.1.id, i.0);
    let c = Arc::make_mut(&mut data.content);
    let presentations: Vec<Arc<Presentation>> = d.presentations.into_iter().map(Arc::new).collect();
    c.root = none.clone();
    c.media_dir = none.clone();
    c.library = crate::codex::library::MediaLibrary::detached();
    c.presentation_index = Arc::new(presentations.iter().enumerate().map(index).collect());
    c.presentations = Arc::new(presentations);
    c.themes = Arc::new(d.themes.into_iter().map(|t| (t.id, t)).collect());
    c.assets = Arc::new(d.assets.into_iter().map(|a| (a.id, a)).collect());
    c.paths = Some(Arc::new(d.paths.into_iter().collect()));
    c.playlists = Arc::new(d.playlists.into_iter().map(|p| (p.id, p)).collect());
    c.timers = Arc::new(d.timers);
    c.props = Arc::new(d.props);
    c.messages = Arc::new(d.messages);
    c.stage_layouts = Arc::new(d.stage_layouts);
    data.root = none;
    data.content_generation = d.generation;
    data.screens = d.screens;
    data.looks = d.looks;
    data.masks = d.masks;
    data.outputs = d.outputs;
    data.audio_device = d.audio_device;
    data.video_inputs = d.video_inputs;
    data.input_bindings = d.input_bindings;
    data.audio_inputs = d.audio_inputs;
    data.audio_input_bindings = d.audio_input_bindings;
    data.settings = Arc::new(d.settings.unwrap_or_default());
    data
}

/// A data folder with nothing in it, loaded once.
fn empty() -> ShowData {
    static EMPTY: OnceLock<ShowData> = OnceLock::new();
    EMPTY
        .get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("shadow-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("portable")).expect("a temporary folder");
            let d = ShowData::load(&dir).expect("an empty data folder");
            let _ = std::fs::remove_dir_all(&dir);
            d
        })
        .clone()
}

/// What a display program would hold after one message.
pub struct Received {
    /// Which documents it was sent.
    pub level: Level,
    /// Its documents.
    pub data: ShowData,
    /// Its state.
    pub state: ShowState,
    /// JSON bytes of the state, and of the documents.
    pub bytes: (usize, usize),
}

/// Sends `state` and its documents through JSON, at `level`.
pub fn send(
    data: &ShowData,
    state: &ShowState,
    signage: &(Vec<PresentationId>, Vec<MediaAssetId>),
    level: Level,
) -> Result<Received, String> {
    let mut out = state.clone();
    out.sent = None;
    let next = out.cursor(data);
    out.sent = Some(SentCursor { next });
    let docs = select(data, state, next, signage, level);
    let s = serde_json::to_vec(&out).map_err(|e| format!("state: {e}"))?;
    let d = serde_json::to_vec(&docs).map_err(|e| format!("documents: {e}"))?;
    let bytes = (s.len(), d.len());
    let got: ShowState = serde_json::from_slice(&s).map_err(|e| format!("state back: {e}"))?;
    let docs: Docs = serde_json::from_slice(&d).map_err(|e| format!("documents back: {e}"))?;
    if got != out {
        return Err("the state is not the same after JSON".into());
    }
    Ok(Received {
        level,
        data: show_data(docs),
        state: got,
        bytes,
    })
}

/// What a set of documents draws, by name.
pub type Facts = BTreeMap<String, String>;

/// JSON without IDs (built-in slides get new ones each time they are made).
fn json<T: Serialize>(v: &T) -> String {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(m) => {
                m.remove("id");
                m.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).unwrap_or_default();
    strip(&mut v);
    v.to_string()
}

/// A slide as drawn: itself, the files of every asset it names, its video elements and its
/// live sources (what the render thread looks up in the documents after planning).
fn slide_facts(f: &mut Facts, name: &str, s: &Slide, canvas: model::Size, data: &ShowData) {
    f.insert(name.into(), format!("{canvas:?} {}", json(s)));
    let mut used = BTreeSet::new();
    assets_in(&serde_json::to_value(s).unwrap_or_default(), &mut used);
    for a in used {
        let p = data.content.asset_path(a.into());
        f.insert(format!("{name}/file"), format!("{a} {p:?}"));
    }
    let v = crate::element_video::video_elements(s, &data.content.assets);
    if !v.is_empty() {
        f.insert(format!("{name}/videos"), format!("{v:?}"));
    }
    if crate::live_sources::has_live_fills(s) {
        let l: Vec<_> = crate::live_sources::live_fills(s, data)
            .iter()
            .map(|l| (l.element, l.source.clone(), l.alpha))
            .collect();
        f.insert(format!("{name}/sources"), format!("{l:?}"));
    }
}

fn plan_facts(f: &mut Facts, at: &str, plan: &ScreenPlan<'_>, data: &ShowData) {
    f.insert(format!("{at}/blank"), plan.blank.to_string());
    f.insert(format!("{at}/stage"), plan.stage.to_string());
    f.insert(format!("{at}/notes"), format!("{:?}", plan.notes));
    f.insert(format!("{at}/live"), format!("{:?}", plan.live));
    f.insert(
        format!("{at}/videoInput"),
        format!("{:?}", plan.video_input),
    );
    f.insert(format!("{at}/media"), format!("{:?}", plan.media));
    f.insert(format!("{at}/foreground"), format!("{:?}", plan.foreground));
    f.insert(format!("{at}/builds"), format!("{:?}", plan.builds));
    f.insert(format!("{at}/fingerprint"), plan.fingerprint.to_string());
    let one = |f: &mut Facts, name: String, p: &PlannedSlide<'_>| {
        slide_facts(f, &name, &p.slide, p.canvas, data);
    };
    f.insert(format!("{at}/slides"), plan.slides.len().to_string());
    for p in &plan.slides {
        one(f, format!("{at}/slide:{:?}", p.layer), p);
    }
    for (i, (id, p)) in plan.props.iter().enumerate() {
        f.insert(format!("{at}/prop{i}:id"), id.to_string());
        one(f, format!("{at}/prop{i}"), p);
    }
    for (name, p) in [("message", &plan.message), ("captions", &plan.captions)] {
        f.insert(format!("{at}/{name}?"), p.is_some().to_string());
        if let Some(p) = p {
            one(f, format!("{at}/{name}"), p);
        }
    }
    for (i, (_, p)) in plan.pictures.iter().enumerate() {
        f.insert(format!("{at}/picture{i}?"), p.is_some().to_string());
        if let Some((s, c)) = p {
            slide_facts(f, &format!("{at}/picture{i}"), s, *c, data);
        }
    }
}

/// Everything drawn for `state` from `data`, on `screens`, with the live values `ctx`.
pub fn facts(
    data: &ShowData,
    state: &ShowState,
    screens: &[Screen],
    ctx: &DataContext,
    clock: Clock,
) -> Facts {
    let mut f = Facts::new();
    // Every field, so a new one can't be left out.
    let DataContext {
        timers,
        last_started,
        wall: _,
        current,
        next,
        next_section,
        slide_count,
        playlist,
        message,
        stage_flash,
        video_remaining,
        announcement_video_remaining,
        audio_remaining,
        video_inputs,
        clock: box_clock,
        presentation_name,
        announcement_name,
        presentation_notes,
        ccli,
        artwork,
        song_key,
        song_transpose,
        chord_view,
        messages,
        layers,
        video,
        audio,
    } = ctx;
    let timers: BTreeMap<_, _> = timers
        .iter()
        .map(|(k, v)| (k.0, format!("{v:?}")))
        .collect();
    let mut put = |k: &str, v: String| f.insert(format!("ctx/{k}"), v);
    put("timers", format!("{timers:?} {last_started:?}"));
    put("current", format!("{current:?}"));
    put("next", format!("{next:?}"));
    put("nextSection", format!("{next_section:?}"));
    put("slideCount", format!("{slide_count:?}"));
    put("playlist.current", format!("{:?}", playlist.current));
    put("playlist.next", format!("{:?}", playlist.next));
    put("playlist.header", format!("{:?}", playlist.current_header));
    put("playlist.nextHeader", format!("{:?}", playlist.next_header));
    put("playlist.name", format!("{:?}", playlist.playlist));
    put("message", format!("{message:?} {stage_flash} {messages:?}"));
    put(
        "media",
        format!(
            "{video_remaining:?} {announcement_video_remaining:?} {audio_remaining:?} {video:?} \
             {audio:?}"
        ),
    );
    put("inputs", format!("{video_inputs:?}"));
    put("clock", format!("{box_clock:?}"));
    put(
        "names",
        format!("{presentation_name:?} {announcement_name:?} {presentation_notes:?}"),
    );
    put("ccli", format!("{ccli:?}"));
    let art = artwork.map(|a| data.content.asset_path(a));
    put("artwork", format!("{artwork:?} {art:?}"));
    put(
        "chords",
        format!("{song_key:?} {song_transpose} {chord_view:?}"),
    );
    put("layers", format!("{layers:?}"));
    put(
        "nextTimerChange",
        format!(
            "{:?}",
            state.timers.next_change(&data.content.timers, clock)
        ),
    );
    // What is played: its file, its name (for notices), the asset's own range, the fades.
    let play = |m: &LiveMedia| {
        let pb = data
            .content
            .assets
            .get(&m.asset)
            .map(|a| a.trimmed(&m.playback));
        format!(
            "{:?} {} {pb:?} fade {}",
            data.content.asset_path(m.asset),
            data.content.asset_name(m.asset),
            data.settings.default_media_fade
        )
    };
    for (n, m) in [
        ("media", &state.media),
        ("slideMedia", &state.slide_media),
        ("audio", &state.audio),
    ] {
        if let Some(m) = m {
            f.insert(format!("play/{n}"), play(m));
        }
    }
    f.insert(
        "sound/drawnAsAuthored".into(),
        crate::element_video::drawn_as_authored(data, state).to_string(),
    );
    // The images decoded ahead for the next slide.
    let mut next = state.clone();
    next.probe = true;
    let ahead = matches!(next.step(data, 1), Ok(true));
    f.insert("ahead?".into(), ahead.to_string());
    for (i, s) in screens.iter().enumerate() {
        if matches!(s.kind, model::ScreenKind::Signage { .. }) {
            continue;
        }
        plan_facts(
            &mut f,
            &format!("screen{i}"),
            &plan_screen(data, state, s, Some(ctx)),
            data,
        );
        if ahead {
            // Play IDs count up with each look ahead: images are compared through the plan's
            // slides and the media's file.
            let p = plan_screen(data, &next, s, None);
            for ps in &p.slides {
                let n = format!("ahead{i}/slide:{:?}", ps.layer);
                slide_facts(&mut f, &n, &ps.slide, ps.canvas, data);
            }
            if let Some(m) = &next.media {
                f.insert(format!("ahead{i}/media"), play(m));
            }
        }
        // As `engine::mask_picture` finds it.
        let mask = match s.kind {
            model::ScreenKind::Audience => state
                .look
                .and_then(|id| data.looks.iter().find(|l| l.id == id))
                .and_then(|l| l.for_screen(s.id).mask),
            _ => s.mask,
        }
        .and_then(|id| data.masks.iter().find(|m| m.id == id));
        f.insert(format!("screen{i}/mask?"), mask.is_some().to_string());
        if let Some(m) = mask {
            slide_facts(&mut f, &format!("screen{i}/mask"), &m.slide, m.size, data);
        }
    }
    f
}

/// The facts that differ: name, from the full documents, from the partial ones.
pub fn differences(full: &Facts, part: &Facts) -> Vec<(String, String, String)> {
    let keys: BTreeSet<&String> = full.keys().chain(part.keys()).collect();
    let get = |f: &Facts, k: &String| f.get(k).cloned().unwrap_or_else(|| "(nothing)".into());
    keys.into_iter()
        .filter(|k| full.get(*k) != part.get(*k))
        .map(|k| (k.clone(), get(full, k), get(part, k)))
        .collect()
}

/// The first stretch where two texts differ.
pub fn excerpt(a: &str, b: &str) -> (String, String) {
    let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let cut = |s: &str| {
        let mut i = at.saturating_sub(50).min(s.len());
        while !s.is_char_boundary(i) {
            i -= 1;
        }
        s[i..].chars().take(240).collect::<String>()
    };
    (cut(a), cut(b))
}

/// The last message to the display program.
struct LastMessage {
    from: Arc<ShowData>,
    state: ShowState,
    got: Vec<Received>,
}

/// The experiment's part of [`crate::Shared`].
#[derive(Default)]
pub struct Shadow {
    last: Mutex<Option<Arc<LastMessage>>>,
    told: Mutex<HashSet<(Level, String, bool)>>,
}

fn file() -> Option<&'static Mutex<std::fs::File>> {
    static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    FILE.get_or_init(|| {
        let p = std::env::var_os("VESPER_SHADOW")?;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p);
        f.ok().map(Mutex::new)
    })
    .as_ref()
}

fn line(v: Value) {
    if let Some(f) = file() {
        let _ = lock(f).write_all(format!("{v}\n").as_bytes());
    }
}

fn who(data: &ShowData) -> String {
    let n = data.root.file_name().unwrap_or_default().to_string_lossy();
    n.trim_start_matches("server-").to_string()
}

impl Shadow {
    /// A state goes out: what a display program would have after it.
    pub fn take(&self, data: &Arc<ShowData>, state: &ShowState, signage: &crate::signage::Signage) {
        if file().is_none() {
            return;
        }
        let used = signage.shadow_uses();
        let mut got = Vec::new();
        for level in LEVELS {
            match send(data, state, &used, level) {
                Ok(r) => got.push(r),
                Err(e) => line(serde_json::json!({
                    "server": who(data), "level": format!("{level:?}"), "error": e
                })),
            }
        }
        *lock(&self.last) = Some(Arc::new(LastMessage {
            from: data.clone(),
            state: state.clone(),
            got,
        }));
    }

    /// The render thread planned `screens` for `state` from `data`: the same from each level.
    pub fn check(
        &self,
        shared: &crate::Shared,
        data: &Arc<ShowData>,
        state: &ShowState,
        screens: &[Screen],
        clock: Clock,
    ) {
        if file().is_none() {
            return;
        }
        let Some(m) = lock(&self.last).clone() else {
            line(serde_json::json!({"server": who(data), "pass": "nothing sent yet"}));
            return;
        };
        if m.state != *state {
            line(serde_json::json!({"server": who(data), "pass": "between states"}));
            return;
        }
        // The documents were swapped and no state followed (yet).
        let stale = !Arc::ptr_eq(&m.from, data);
        let of = |d: &ShowData, s: &ShowState, sig: bool| {
            let mut ctx = crate::engine::live_context(shared, d, s, clock);
            ctx.wall = None;
            let mut f = facts(d, s, screens, &ctx, clock);
            let (w, _) = crate::element_video::sounding(shared, d, s, None, clock.now);
            f.insert("sound/elements".into(), format!("{w:?}"));
            if sig {
                f.extend(shared.signage.shadow_facts(d));
            }
            f
        };
        let t = Instant::now();
        let full = of(data, state, true);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let mut sizes = Vec::new();
        for r in &m.got {
            let part = of(&r.data, &r.state, true);
            let mut diff = differences(&full, &part);
            let mut unsteady = 0;
            if !diff.is_empty() {
                // Again: what moves by itself (a player that just started) is no difference.
                let (f2, p2) = (of(data, state, true), of(&r.data, &r.state, true));
                let n = diff.len();
                diff.retain(|(k, a, b)| {
                    f2.get(k).is_none_or(|x| x == a)
                        && p2.get(k).is_none_or(|x| x == b)
                        && f2.get(k) != p2.get(k)
                });
                unsteady = n - diff.len();
            }
            sizes.push(serde_json::json!([
                format!("{:?}", r.level),
                r.bytes.0,
                r.bytes.1,
                diff.len(),
                unsteady
            ]));
            for (k, a, b) in diff {
                if lock(&self.told).insert((r.level, k.clone(), stale)) {
                    let (a, b) = excerpt(&a, &b);
                    line(serde_json::json!({
                        "server": who(data), "level": format!("{:?}", r.level), "stale": stale,
                        "fact": k, "full": a, "part": b,
                    }));
                }
            }
        }
        line(serde_json::json!({
            "server": who(data), "pass": "ok", "stale": stale, "screens": screens.len(),
            "facts": full.len(), "ms": ms, "levels": sizes,
        }));
    }
}

#[cfg(test)]
mod tests;

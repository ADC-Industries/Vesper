//! The bundle: everything a program needs to draw the show, without the collection.
//!
//! The screens are to be drawn by a program of their own (`docs/DISPLAY-PROGRAM-DESIGN.md`),
//! which reads no documents: it gets the show state and the documents that state refers to.
//! This module makes that set, says it in as few words as possible, and puts it together
//! again:
//!
//! - [`Builder::build`] makes a [`Bundle`] of a state and the documents: the state, and a
//!   [`DocRef`] (kind, ID, fingerprint) for each document it needs, in their order. Songs the
//!   show has nothing to do with aren't in it. The media files are looked up here, where the
//!   library is, and go along as a table of paths.
//! - [`Sender::docs`] gives the documents a bundle names and the last one didn't: they go
//!   first. After a change of slides there are none.
//! - [`Holder`] is the other end: it takes documents and bundles, and gives a [`ShowData`]
//!   whose collection is just those documents and which finds files in the table only.
//!   Everything that plans a screen works on it unchanged.
//!
//! **What must be in a bundle** is whatever planning looks up. That isn't written down in one
//! place, so it is checked: in debug builds and tests every plan is made from the bundle too
//! and compared ([`crate::shadow`]). A document that is missing shows up there; add it here.
//! What isn't obvious:
//! - the playlist of the live slide, the one of the position and the one the next slide is in
//!   may be three, and each goes whole: headers and "next item" look far;
//! - a playlist's rows are named after songs and media that aren't in the bundle, so their
//!   names are filled in ([`crate::live::item_name`]);
//! - `next` steps over songs that aren't in the bundle, so the slide it leads to goes with the
//!   state ([`crate::show::ShowState::sent`]);
//! - a slide's second language is styled by the theme the slide came from
//!   (`templateOrigin`), whether or not the look has a theme;
//! - the show settings (CCLI line, default fade, canvas size);
//! - [`ShowData::content_generation`]: plans have it in their fingerprints.

use crate::data::{CollectionContent, DocHashes, ShowData, doc_hash};
use crate::show::{LiveSlide, SentCursor, ShowState};
use model::{
    AudioDeviceConfig, AudioInput, AudioInputBinding, Document, DocumentKind,
    FontSubstitutionTable, InputBinding, Look, Mask, MediaAsset, MediaAssetId, Message,
    OutputBinding, PlaylistNode, PlaylistNodeKind, Presentation, PresentationId, Prop, Screen,
    ShowSettings, StageLayout, Theme, ThemeId, Timer, VideoInput,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;

/// One document in one version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocRef {
    /// Its kind.
    pub kind: DocumentKind,
    /// Its ID.
    pub id: Uuid,
    /// Its fingerprint ([`doc_hash`]).
    pub hash: u64,
}

/// A document, as sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    /// Which.
    pub doc: DocRef,
    /// Itself, as JSON.
    pub body: Value,
}

/// The media files on this machine: where each is, or why it can't be shown.
pub type Paths = BTreeMap<MediaAssetId, Result<PathBuf, String>>;

/// A show state and what it needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    /// What is live.
    pub state: ShowState,
    /// [`ShowData::content_generation`].
    pub generation: u64,
    /// The documents, each kind in its order.
    pub docs: Vec<DocRef>,
    /// The files of the media among them.
    pub paths: Paths,
}

/// What the signage channels use besides the show: they play while anything is live.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Uses {
    /// Presentations.
    pub presentations: Vec<PresentationId>,
    /// Media.
    pub assets: Vec<MediaAssetId>,
}

/// Every asset a JSON document names (`asset`, `artwork`).
pub fn assets_in(v: &Value, out: &mut BTreeSet<MediaAssetId>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if matches!(k.as_str(), "asset" | "artwork")
                    && let Some(id) = v.as_str().and_then(|s| s.parse::<Uuid>().ok())
                {
                    out.insert(id.into());
                } else {
                    assets_in(v, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| assets_in(v, out)),
        _ => {}
    }
}

fn json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or_default()
}

/// A playlist with every row named.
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

/// Makes bundles; keeps what it found out about documents that stay the same.
#[derive(Default)]
pub struct Builder {
    /// The media each document names, for the documents of the last bundle.
    media: HashMap<DocRef, Arc<BTreeSet<MediaAssetId>>>,
}

/// A bundle under way.
struct Making<'a> {
    known: [&'a DocHashes; 2],
    before: HashMap<DocRef, Arc<BTreeSet<MediaAssetId>>>,
    media: HashMap<DocRef, Arc<BTreeSet<MediaAssetId>>>,
    docs: Vec<DocRef>,
    assets: BTreeSet<MediaAssetId>,
}

impl Making<'_> {
    /// Adds a document as it is in the documents.
    fn add<T: Document>(&mut self, d: &T) {
        let key = (T::KIND, d.id());
        let hash = self.known.iter().find_map(|h| h.get(&key).copied());
        self.add_as(d, hash.unwrap_or_else(|| doc_hash(d)));
    }

    fn add_as<T: Document>(&mut self, d: &T, hash: u64) {
        let r = DocRef {
            kind: T::KIND,
            id: d.id(),
            hash,
        };
        let media = self.before.remove(&r).unwrap_or_else(|| {
            let mut m = BTreeSet::new();
            assets_in(&json(d), &mut m);
            Arc::new(m)
        });
        self.assets.extend(media.iter().copied());
        self.media.insert(r, media);
        self.docs.push(r);
    }

    fn all<'t, T: Document + 't>(&mut self, list: impl IntoIterator<Item = &'t T>) {
        list.into_iter().for_each(|d| self.add(d));
    }
}

impl Builder {
    /// Whether a file of the last bundle came, went or moved since ([`Bundle::paths`]).
    pub fn paths_changed(&self, data: &ShowData, sent: &Paths) -> bool {
        (sent.iter()).any(|(id, was)| {
            data.content.assets.contains_key(id) && data.content.asset_path(*id) != *was
        })
    }

    /// `state` with the documents it refers to; `signage`: what its channels use.
    pub fn build(&mut self, data: &ShowData, state: &ShowState, signage: &Uses) -> Bundle {
        let c = &data.content;
        let mut state = state.clone();
        // (Looked for in the documents, whatever came with the state.)
        state.sent = None;
        let next = state.cursor(data);
        state.sent = Some(SentCursor { next });
        let live = [state.slide, state.announcements, state.position, next];
        let live = || live.iter().flatten();

        let mut m = Making {
            known: [&c.hashes, &data.hashes],
            before: std::mem::take(&mut self.media),
            media: HashMap::new(),
            docs: Vec::new(),
            assets: BTreeSet::new(),
        };
        let mut themes: BTreeSet<ThemeId> = BTreeSet::new();
        let ids = live().map(|l| l.presentation);
        let mut seen = HashSet::new();
        for id in ids.chain(signage.presentations.iter().copied()) {
            if !seen.insert(id) {
                continue;
            }
            let Some(p) = c.presentation(id) else {
                continue;
            };
            m.add(p);
            themes.extend(p.template_origin.iter().map(|t| t.theme.id));
            let own = p.slides().filter_map(|s| s.template_origin.as_ref());
            themes.extend(own.map(|t| t.theme.id));
        }
        let held = [&state.held_slide, &state.held_announcement];
        let held = held.into_iter().flatten();
        themes.extend(held.filter_map(|h| Some(h.slide.template_origin.as_ref()?.theme.id)));
        let playlists: BTreeSet<_> = live()
            .filter_map(|l: &LiveSlide| l.playlist)
            .map(|p| p.playlist)
            .collect();
        for n in playlists.iter().filter_map(|id| c.playlists.get(id)) {
            let n = named_rows(data, n);
            m.add_as(&n, doc_hash(&n));
        }
        m.all(c.props.iter().filter(|p| state.props.contains(&p.id)));
        let shown: Vec<&Message> = (c.messages.iter())
            .filter(|d| state.messages.iter().any(|a| a.message == d.id))
            .collect();
        themes.extend((shown.iter().filter_map(|d| d.template.as_ref())).map(|t| t.theme.id));
        m.all(shown);
        let look = state
            .look
            .and_then(|id| data.looks.iter().find(|l| l.id == id));
        let templates = look.iter().flat_map(|l| &l.screens);
        themes.extend(
            templates
                .filter_map(|s| s.template_override.as_ref())
                .map(|t| t.theme.id),
        );
        m.all(themes.iter().filter_map(|id| c.themes.get(id)));
        m.all(c.timers.iter());
        m.all(c.stage_layouts.iter());
        m.all(&data.screens);
        m.all(&data.looks);
        m.all(&data.masks);
        m.all(&data.outputs);
        m.all(&data.video_inputs);
        m.all(&data.input_bindings);
        m.all(&data.audio_inputs);
        m.all(&data.audio_input_bindings);
        m.add(&data.font_substitutions);
        m.add(&data.audio_device);
        m.add(&*data.settings);
        // Last, now that every document that may name one is in.
        let mut assets = std::mem::take(&mut m.assets);
        assets_in(&json(&state), &mut assets);
        assets.extend(&signage.assets);
        let mut paths = Paths::new();
        for id in assets {
            if let Some(a) = c.assets.get(&id) {
                m.add(a);
                paths.insert(id, c.asset_path(id));
            }
        }
        self.media = m.media;
        Bundle {
            state,
            generation: data.content_generation,
            docs: m.docs,
            paths,
        }
    }
}

/// Document `r` of a bundle made from `data` (`None`: it isn't there, or no longer in that
/// version: `data` is not what the bundle was made from).
fn body(data: &ShowData, r: DocRef) -> Option<Value> {
    use DocumentKind as K;
    fn of<T: Document>(list: &[T], id: Uuid) -> Option<Value> {
        list.iter().find(|d| d.id() == id).map(json)
    }
    let (c, id) = (&data.content, r.id);
    Some(match r.kind {
        K::Presentation => json(c.presentation(id.into())?),
        K::PlaylistNode => json(&named_rows(data, c.playlists.get(&id.into())?)),
        K::Prop => of(&c.props, id)?,
        K::Message => of(&c.messages, id)?,
        K::Theme => json(c.themes.get(&id.into())?),
        K::Timer => of(&c.timers, id)?,
        K::StageLayout => of(&c.stage_layouts, id)?,
        K::Screen => of(&data.screens, id)?,
        K::Look => of(&data.looks, id)?,
        K::Mask => of(&data.masks, id)?,
        K::OutputBinding => of(&data.outputs, id)?,
        K::VideoInput => of(&data.video_inputs, id)?,
        K::InputBinding => of(&data.input_bindings, id)?,
        K::AudioInput => of(&data.audio_inputs, id)?,
        K::AudioInputBinding => of(&data.audio_input_bindings, id)?,
        K::FontSubstitutionTable => json(&data.font_substitutions),
        K::AudioDeviceConfig => json(&data.audio_device),
        K::ShowSettings => json(&*data.settings),
        K::MediaAsset => json(c.assets.get(&id.into())?),
        _ => return None,
    })
}

/// The sending end: knows what the other end holds. A new one for every new connection.
#[derive(Default)]
pub struct Sender {
    there: HashSet<DocRef>,
}

impl Sender {
    /// The documents to send before `bundle`, which was made from `data`.
    pub fn docs(&mut self, data: &ShowData, bundle: &Bundle) -> Vec<Doc> {
        let new = (bundle.docs.iter())
            .filter(|r| !self.there.contains(r))
            .filter_map(|r| {
                Some(Doc {
                    doc: *r,
                    body: body(data, *r)?,
                })
            })
            .collect();
        self.there = bundle.docs.iter().copied().collect();
        new
    }
}

/// Why a [`Holder`] couldn't take something: the other end starts over ([`Sender`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The bundle names documents that never came.
    Missing(Vec<DocRef>),
    /// This document can't be read.
    Unreadable(DocRef, String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Missing(m) => write!(f, "{} documents never came: {m:?}", m.len()),
            Refused::Unreadable(d, e) => write!(f, "{d:?} can't be read: {e}"),
        }
    }
}

/// The documents of one kind.
struct Kept<T>(HashMap<(Uuid, u64), Arc<T>>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept(HashMap::new())
    }
}

impl<T: Document + Clone> Kept<T> {
    fn take(&mut self, d: Doc) -> Result<(), Refused> {
        let v = serde_json::from_value(d.body)
            .map_err(|e| Refused::Unreadable(d.doc, e.to_string()))?;
        self.0.insert((d.doc.id, d.doc.hash), Arc::new(v));
        Ok(())
    }

    /// Those `b` names, in its order; the others go. Every one is there ([`Holder::missing`]).
    fn of(&mut self, b: &Bundle) -> Vec<Arc<T>> {
        let named: Vec<_> = (b.docs.iter().filter(|r| r.kind == T::KIND))
            .map(|r| (r.id, r.hash))
            .collect();
        let keep: HashSet<_> = named.iter().collect();
        self.0.retain(|k, _| keep.contains(k));
        named
            .iter()
            .filter_map(|k| self.0.get(k).cloned())
            .collect()
    }

    fn list(&mut self, b: &Bundle) -> Vec<T> {
        self.of(b).iter().map(|d| (**d).clone()).collect()
    }

    fn one(&mut self, b: &Bundle) -> T
    where
        T: Default,
    {
        self.list(b).pop().unwrap_or_default()
    }
}

/// The receiving end.
#[derive(Default)]
pub struct Holder {
    here: HashSet<DocRef>,
    presentations: Kept<Presentation>,
    playlists: Kept<PlaylistNode>,
    props: Kept<Prop>,
    messages: Kept<Message>,
    themes: Kept<Theme>,
    timers: Kept<Timer>,
    stage_layouts: Kept<StageLayout>,
    screens: Kept<Screen>,
    looks: Kept<Look>,
    masks: Kept<Mask>,
    outputs: Kept<OutputBinding>,
    video_inputs: Kept<VideoInput>,
    input_bindings: Kept<InputBinding>,
    audio_inputs: Kept<AudioInput>,
    audio_input_bindings: Kept<AudioInputBinding>,
    font_substitutions: Kept<FontSubstitutionTable>,
    audio_device: Kept<AudioDeviceConfig>,
    settings: Kept<ShowSettings>,
    assets: Kept<MediaAsset>,
}

impl Holder {
    /// Keeps a document for the bundles that name it.
    pub fn take(&mut self, d: Doc) -> Result<(), Refused> {
        use DocumentKind as K;
        let doc = d.doc;
        match doc.kind {
            K::Presentation => self.presentations.take(d),
            K::PlaylistNode => self.playlists.take(d),
            K::Prop => self.props.take(d),
            K::Message => self.messages.take(d),
            K::Theme => self.themes.take(d),
            K::Timer => self.timers.take(d),
            K::StageLayout => self.stage_layouts.take(d),
            K::Screen => self.screens.take(d),
            K::Look => self.looks.take(d),
            K::Mask => self.masks.take(d),
            K::OutputBinding => self.outputs.take(d),
            K::VideoInput => self.video_inputs.take(d),
            K::InputBinding => self.input_bindings.take(d),
            K::AudioInput => self.audio_inputs.take(d),
            K::AudioInputBinding => self.audio_input_bindings.take(d),
            K::FontSubstitutionTable => self.font_substitutions.take(d),
            K::AudioDeviceConfig => self.audio_device.take(d),
            K::ShowSettings => self.settings.take(d),
            K::MediaAsset => self.assets.take(d),
            _ => Err(Refused::Unreadable(doc, "not a kind a bundle has".into())),
        }?;
        self.here.insert(doc);
        Ok(())
    }

    /// No documents.
    pub fn nothing(&mut self) -> ShowData {
        let empty = Bundle {
            state: ShowState::default(),
            generation: 0,
            docs: Vec::new(),
            paths: Paths::new(),
        };
        self.documents(&empty)
    }

    /// The documents and the state of `b`; documents it doesn't name are forgotten.
    pub fn apply(&mut self, b: &Bundle) -> Result<(ShowData, ShowState), Refused> {
        let missing: Vec<DocRef> = (b.docs.iter())
            .filter(|r| !self.here.contains(r))
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(Refused::Missing(missing));
        }
        self.here = b.docs.iter().copied().collect();
        Ok((self.documents(b), b.state.clone()))
    }

    fn documents(&mut self, b: &Bundle) -> ShowData {
        // Nothing is read from a folder: these name none.
        let none = PathBuf::from("/nonexistent/vesper-bundle");
        let presentations = self.presentations.of(b);
        let index = presentations.iter().enumerate().map(|(i, p)| (p.id, i));
        // (Every field by name: a new one is decided on here.)
        let content = CollectionContent {
            root: none.clone(),
            media_dir: none.clone(),
            library: vesper_codex::library::MediaLibrary::detached(),
            paths: Some(Arc::new(b.paths.clone().into_iter().collect())),
            presentation_index: Arc::new(index.collect()),
            presentations: Arc::new(presentations),
            themes: Arc::new(
                (self.themes.list(b).into_iter())
                    .map(|t| (t.id, t))
                    .collect(),
            ),
            assets: Arc::new(
                (self.assets.list(b).into_iter())
                    .map(|a| (a.id, a))
                    .collect(),
            ),
            playlists: Arc::new(
                (self.playlists.list(b).into_iter())
                    .map(|p| (p.id, p))
                    .collect(),
            ),
            timers: Arc::new(self.timers.list(b)),
            props: Arc::new(self.props.list(b)),
            messages: Arc::new(self.messages.list(b)),
            stage_layouts: Arc::new(self.stage_layouts.list(b)),
            // Nothing a screen shows depends on these.
            libraries: Default::default(),
            media_roots: Default::default(),
            clear_groups: Default::default(),
            macros: Default::default(),
            media_bins: Default::default(),
            global_groups: Default::default(),
            transept_scenes: Default::default(),
            transept_titles: Default::default(),
            hashes: Default::default(),
            report: Default::default(),
        };
        ShowData {
            root: none,
            content_generation: b.generation,
            content: Arc::new(content),
            screens: self.screens.list(b),
            looks: self.looks.list(b),
            masks: self.masks.list(b),
            outputs: self.outputs.list(b),
            font_substitutions: self.font_substitutions.one(b),
            audio_device: self.audio_device.one(b),
            video_inputs: self.video_inputs.list(b),
            input_bindings: self.input_bindings.list(b),
            audio_inputs: self.audio_inputs.list(b),
            audio_input_bindings: self.audio_input_bindings.list(b),
            settings: self.settings.of(b).pop().unwrap_or_default(),
            hashes: Default::default(),
            report: Default::default(),
        }
    }
}

/// `new` with the slides, media, themes and playlists only `old` has: for as long as a layer
/// still shows something the new state doesn't name.
pub fn joined(new: &ShowData, old: &ShowData) -> ShowData {
    let (n, o) = (&new.content, &old.content);
    let mut c = (**n).clone();
    let mut list = (*n.presentations).clone();
    let gone = (o.presentations.iter()).filter(|p| n.presentation(p.id).is_none());
    list.extend(gone.cloned());
    c.presentation_index = Arc::new(list.iter().enumerate().map(|(i, p)| (p.id, i)).collect());
    c.presentations = Arc::new(list);
    fn all<K: Copy + Eq + std::hash::Hash, V: Clone>(
        n: &Arc<HashMap<K, V>>,
        o: &Arc<HashMap<K, V>>,
    ) -> Arc<HashMap<K, V>> {
        let mut m = (**n).clone();
        for (k, v) in o.iter() {
            m.entry(*k).or_insert_with(|| v.clone());
        }
        Arc::new(m)
    }
    c.themes = all(&n.themes, &o.themes);
    c.assets = all(&n.assets, &o.assets);
    c.playlists = all(&n.playlists, &o.playlists);
    if let (Some(a), Some(b)) = (&n.paths, &o.paths) {
        c.paths = Some(all(a, b));
    }
    ShowData {
        content: Arc::new(c),
        ..new.clone()
    }
}

/// `v` written down and read back, as it would arrive.
pub fn sent<T: Serialize + serde::de::DeserializeOwned>(v: &T) -> Result<(T, usize), String> {
    let b = serde_json::to_vec(v).map_err(|e| format!("can't be written: {e}"))?;
    let back = serde_json::from_slice(&b).map_err(|e| format!("can't be read back: {e}"))?;
    Ok((back, b.len()))
}

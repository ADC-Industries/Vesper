//! A collection's content on the media library's sets (the richer-sets plan, owner
//! 2026-12-17): the model and the library-facing layer, which the publish pass
//! ([`super::content_publish`]) uses.
//!
//! **Shape.** A collection's top-level set (the one [`super::bin_sets`] keeps, the synced
//! unit between campuses, [`super::campuses`]) gets two child sets, Presentations and
//! Themes; its Playlists are a top-level set of their own, `<collection's set> · Playlists`
//! ([`playlists_set_name`]), so they have their own sharing switch (owner Q2, stage 6). These
//! three are its **parts** ([`Part`]). Each part set holds one marker entry of kind
//! [`PART_KIND`] (data `{"part", "v": 1}`, the playlists' with `"top"`: the collection's
//! set, [`Part::marker_data`]), which is how a part set is told from a bin's set and found
//! again, here and at every other campus (its name is only a name). A Playlists part under
//! the top (where stage 2 put it) gives way to the top-level one: [`find_or_make_parts`]
//! answers it as a duplicate, which the publish pass empties into the new one.
//! Each part has IDN's own limits (50 000 entries and items, 2 000 folders) and its own
//! layout. Bin sets stay where they are. The media content travels with are two more
//! marked sets ([`MEDIA_MARKER_KEY`], not parts): "Document media" under the collection's
//! top-level set and "Playlist media" under the playlists' own set
//! ([`find_or_make_media_set`], [`find_or_make_playlist_media_set`]).
//!
//! **Entries** ([`EntryKind`]): a `presentation`, `playlist` or `theme` is an entry whose
//! item is its content file ([`super::content_file`]) and whose data is
//! [`EntryData`]; a `library` (a shelf of presentations) is an entry with no item, its data
//! `{id, defaultTemplate}`. Content files live in the library under
//! `<collection folder>/Vesper/<Part>/` ([`Part::library_folder`]).
//!
//! **No order for library content** (owner, 2026-12-17): presentations in a library, themes
//! (and media in a bin) are sorted and searched by each operator; this layer never sends an
//! order or a place (`at`, `set_layout`) and readers ignore one that arrives. A playlist's
//! item order lives inside its content file.
//!
//! **Calls** (IDN Beta72, through `LibraryServer::local` as holder [`HOLDER`]):
//! [`find_or_make_parts`], [`list_entries`] (`set_entries {set, kinds}`), [`entries_by_id`]
//! (`set_entries {ids}`, in pages of IDN's [`MAX_SET_ENTRIES_ASKED`]), [`make_entry`] and
//! [`change_entry`] (the entry and its file in one call: `set_entry_make` / `set_entry_change`
//! with `content`, or the host's `set_entry_make_from` / `set_entry_change_from` past IDN's
//! inline limit), [`replace_content`] (an item's new bytes, its id kept: `replace`, or the
//! host's `replace_from` past IDN's inline limit), [`delete_entries`] (`everywhere` per
//! delete), and for reading back [`SetEvent`] (a tolerant reader of `set_changed`: `added`
//! and `conflicts` may be bare ids or objects), [`Pending`] (what the events ask to read) and
//! [`catch_up`] (`set_changes {since, set?}`). A change made against a stale revision is
//! [`ContentSetError::ChangedElsewhere`], with the thing as it is now.
//!
//! What plugs in later: stage 2's publish pass builds a [`ContentWrite`] per document and
//! calls [`make_entry`] / [`change_entry`]; stage 3's read-back folds events into
//! [`Pending`] and reads [`entries_by_id`].

use crate::content_file::{ContentFile, ContentFileError, ContentFormat, EntryData, file_name};
use crate::library::{HOLDER, LibraryRefusal, MediaLibrary};
use base64::Engine;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The kind of a part set's marker entry.
pub const PART_KIND: &str = "vesper-part";
/// The marker's data version (`"v"`).
pub const PART_DATA_VERSION: u64 = 1;
/// The folder under a collection's library folder that content files go in.
pub const VESPER_FOLDER: &str = "Vesper";
/// At most this many entries asked for by id in one request (IDN's).
pub const MAX_SET_ENTRIES_ASKED: usize = idn_library::index::MAX_SET_ENTRIES_ASKED;
/// A content file sent inline at most this big (IDN's); a bigger one goes from a file on the
/// host (`LibraryServer::set_entry_make_from` / `set_entry_change_from` for an entry and its
/// file in one call, `replace_from` for an item's bytes: [`make_entry`], [`change_entry`],
/// [`replace_content`]).
pub const MAX_INLINE_BYTES: usize = idn_library::index::MAX_INLINE_BYTES;

/// A part of a collection's content: one child set of its top-level set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Presentations,
    Themes,
    Playlists,
}

impl Part {
    /// Every part, in the order their sets are made.
    pub const ALL: [Part; 3] = [Part::Presentations, Part::Themes, Part::Playlists];

    /// Its key in the marker's data (`presentations`).
    pub fn key(self) -> &'static str {
        match self {
            Part::Presentations => "presentations",
            Part::Themes => "themes",
            Part::Playlists => "playlists",
        }
    }

    /// The part a marker's key names.
    pub fn parse_key(s: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.key() == s)
    }

    /// Its set's name (and its folder's in the library): `Presentations`.
    pub fn set_name(self) -> &'static str {
        match self {
            Part::Presentations => "Presentations",
            Part::Themes => "Themes",
            Part::Playlists => "Playlists",
        }
    }

    /// The entry kinds its set holds (never the marker's).
    pub fn kinds(self) -> &'static [EntryKind] {
        match self {
            Part::Presentations => &[EntryKind::Presentation, EntryKind::Library],
            Part::Themes => &[EntryKind::Theme],
            Part::Playlists => &[EntryKind::Playlist],
        }
    }

    /// Its marker entry's data: `{"part", "v": 1}`; the playlists' (a top-level set of its
    /// own) also name their collection's top-level set: `{"part", "v": 1, "top"}`.
    pub fn marker_data(self, top: &str) -> Value {
        let mut v = json!({"part": self.key(), "v": PART_DATA_VERSION});
        if self == Part::Playlists {
            v["top"] = json!(top);
        }
        v
    }

    /// The library folder its content files go in: `<collection folder>/Vesper/<Part>`
    /// (`collection_folder`: [`super::library::folder_for`]'s).
    pub fn library_folder(self, collection_folder: &str) -> String {
        format!("{collection_folder}/{VESPER_FOLDER}/{}", self.set_name())
    }
}

/// Whether library path `path` (`/` between folders) is a content file's: a `.json` file in
/// `<collection folder>/Vesper/<Part>` ([`Part::library_folder`]) or
/// `<collection folder>/Vesper/Bins` ([`BINS_FOLDER`]), at this campus or another.
/// Content files are no one's media: kept out of media counts and lists.
pub fn is_content_path(path: &str) -> bool {
    let mut up = path.rsplit('/');
    let (Some(file), Some(part), Some(vesper), Some(_)) =
        (up.next(), up.next(), up.next(), up.next())
    else {
        return false;
    };
    file.ends_with(".json")
        && vesper == VESPER_FOLDER
        && (part == BINS_FOLDER || Part::ALL.iter().any(|p| p.set_name() == part))
}

/// The folder under a collection's `Vesper` folder that bins' settings files go in
/// ([`super::bin_sets`]).
pub const BINS_FOLDER: &str = "Bins";

/// The playlists' own top-level set is named `<the collection's set's name> · Playlists`
/// (owner, 2026-12-17: playlists have their own sharing switch).
pub const PLAYLISTS_SUFFIX: &str = " · Playlists";

/// The playlists' set's name for a collection whose top-level set is named `top_name`
/// (within IDN's set names).
pub fn playlists_set_name(top_name: &str) -> String {
    let room = idn_library::sets::MAX_SET_NAME - PLAYLISTS_SUFFIX.chars().count();
    let base: String = top_name.trim().chars().take(room).collect();
    format!("{base}{PLAYLISTS_SUFFIX}")
}

/// What a content entry is (IDN's entry `kind`, Vesper's word).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKind {
    /// A presentation: its item the content file.
    Presentation,
    /// A library (a shelf of presentations): no item, data `{id, defaultTemplate}`.
    Library,
    /// A playlist: its item the content file (its items' order inside).
    Playlist,
    /// A theme: its item the content file.
    Theme,
}

impl EntryKind {
    /// Every kind.
    pub const ALL: [EntryKind; 4] = [
        EntryKind::Presentation,
        EntryKind::Library,
        EntryKind::Playlist,
        EntryKind::Theme,
    ];

    /// IDN's entry kind (`presentation`).
    pub fn as_str(self) -> &'static str {
        match self {
            EntryKind::Presentation => "presentation",
            EntryKind::Library => "library",
            EntryKind::Playlist => "playlist",
            EntryKind::Theme => "theme",
        }
    }

    /// The kind an entry's `kind` names (`None`: not a content kind, the marker included).
    pub fn parse(s: &str) -> Option<EntryKind> {
        EntryKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The part whose set holds it.
    pub fn part(self) -> Part {
        match self {
            EntryKind::Presentation | EntryKind::Library => Part::Presentations,
            EntryKind::Playlist => Part::Playlists,
            EntryKind::Theme => Part::Themes,
        }
    }

    /// Its content file's format (`None`: a library, which has no file).
    pub fn format(self) -> Option<ContentFormat> {
        match self {
            EntryKind::Presentation => Some(ContentFormat::Presentation),
            EntryKind::Playlist => Some(ContentFormat::Playlist),
            EntryKind::Theme => Some(ContentFormat::Theme),
            EntryKind::Library => None,
        }
    }
}

impl EntryKind {
    /// The kind whose content file is of `format` (`None`: a bin's settings, not a part's).
    pub fn of_format(f: ContentFormat) -> Option<EntryKind> {
        match f {
            ContentFormat::Presentation => Some(EntryKind::Presentation),
            ContentFormat::Playlist => Some(EntryKind::Playlist),
            ContentFormat::Theme => Some(EntryKind::Theme),
            ContentFormat::MediaBin => None,
        }
    }
}

/// Why a call of this layer didn't happen.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentSetError {
    /// Made against a revision the entry (or item) no longer has (IDN's
    /// `changed_elsewhere`): the thing as it is now, in the library's form.
    ChangedElsewhere(Value),
    /// The file, its name or its data refused.
    File(ContentFileError),
    /// Any other refusal, in IDN's words (or this box has no library open).
    Refused(String),
}

impl ContentSetError {
    /// The entry as it is now, for a change refused as changed elsewhere.
    pub fn entry_now(&self) -> Option<ContentEntry> {
        match self {
            ContentSetError::ChangedElsewhere(v) => ContentEntry::from_json(v),
            _ => None,
        }
    }
}

impl From<LibraryRefusal> for ContentSetError {
    fn from(r: LibraryRefusal) -> ContentSetError {
        match r {
            LibraryRefusal::ChangedElsewhere(v) => ContentSetError::ChangedElsewhere(v),
            LibraryRefusal::Refused(e) => ContentSetError::Refused(e),
        }
    }
}

impl From<ContentFileError> for ContentSetError {
    fn from(e: ContentFileError) -> ContentSetError {
        ContentSetError::File(e)
    }
}

impl std::fmt::Display for ContentSetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContentSetError::ChangedElsewhere(_) => {
                f.write_str("it was changed elsewhere meanwhile")
            }
            ContentSetError::File(e) => write!(f, "{e}"),
            ContentSetError::Refused(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for ContentSetError {}

fn unreadable() -> ContentSetError {
    ContentSetError::Refused("the media library's answer can't be read".into())
}

/// A set as IDN's brief list answers it (`sets {"brief": true}`): without what it holds,
/// with how much it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct BriefSet {
    /// The set (its `items`, `entries`, `folders` and `layout` empty).
    pub set: idn_library::Set,
    /// Its media items and entries (`None`: not said).
    pub items: Option<u64>,
    pub entries: Option<u64>,
    /// Its entries by kind.
    pub kinds: BTreeMap<String, u64>,
}

impl BriefSet {
    /// One set of the brief list (`None`: not a set).
    pub fn from_json(v: &Value) -> Option<BriefSet> {
        let set = idn_library::Set::from_json(v)?;
        let counts = &v["counts"];
        Some(BriefSet {
            set,
            items: counts["items"].as_u64(),
            entries: counts["entries"].as_u64(),
            kinds: counts["kinds"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, n)| Some((k.clone(), n.as_u64()?)))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    /// Whether it is a part set: it holds a [`PART_KIND`] marker.
    pub fn is_part(&self) -> bool {
        self.kinds.get(PART_KIND).is_some_and(|n| *n > 0)
    }
}

/// Every set the library shows the Codex, briefly, by id (IDN's `sets {"brief": true}`).
/// Blocking.
pub fn sets_brief(lib: &MediaLibrary) -> Result<BTreeMap<String, BriefSet>, ContentSetError> {
    let v = lib.local_request(json!({"op": "sets", "brief": true}))?;
    Ok(v["sets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(BriefSet::from_json)
                .map(|b| (b.set.id.clone(), b))
                .collect()
        })
        .unwrap_or_default())
}

/// Set `id` whole, its entries only of `kinds` (IDN's `sets {"id", "kinds"}`; `kinds`
/// empty: every entry). Blocking.
pub fn read_set(
    lib: &MediaLibrary,
    id: &str,
    kinds: &[&str],
) -> Result<idn_library::Set, ContentSetError> {
    let mut v = json!({"op": "sets", "id": id});
    if !kinds.is_empty() {
        v["kinds"] = json!(kinds);
    }
    let v = lib.local_request(v)?;
    idn_library::Set::from_json(&v).ok_or_else(unreadable)
}

/// The sets under `top` (and `top` itself, `with_top`) in `brief`, each once.
pub fn subtree(brief: &BTreeMap<String, BriefSet>, top: &str, with_top: bool) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![top.to_string()];
    while let Some(id) = stack.pop() {
        let Some(b) = brief.get(&id) else { continue };
        if !seen.insert(id.clone()) {
            continue;
        }
        stack.extend(b.set.children.iter().cloned());
    }
    if !with_top {
        seen.remove(top);
    }
    seen
}

/// The part sets in `brief` and every set under them (none should be: a part holds
/// entries, not sets), so a reader of bins' sets can leave them alone.
pub fn part_sets(brief: &BTreeMap<String, BriefSet>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (id, b) in brief {
        if b.is_part() {
            out.extend(subtree(brief, id, true));
        }
    }
    out
}

/// A collection's part sets.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PartSets {
    /// The collection's top-level set.
    pub top: String,
    pub presentations: String,
    pub themes: String,
    pub playlists: String,
}

impl PartSets {
    /// Part `p`'s set.
    pub fn of(&self, p: Part) -> &str {
        match p {
            Part::Presentations => &self.presentations,
            Part::Themes => &self.themes,
            Part::Playlists => &self.playlists,
        }
    }

    /// The part whose set `set` is.
    pub fn part_of(&self, set: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| self.of(*p) == set)
    }
}

/// What [`find_or_make_parts`] found and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartsFound {
    pub parts: PartSets,
    /// Writes made (part sets and markers).
    pub made: usize,
    /// The part sets this call made (the library's answer to its own `set_make`): only these
    /// are this Codex's. A set found, or one named as a part and given its marker (made just
    /// before a stop, or not: it can't be told), is not.
    pub made_sets: Vec<String>,
    /// Other sets under the top marked as a part already found (two campuses made one each
    /// before they synced): the part's set is the one with the lowest id, the same at every
    /// campus; these are left as they are, for the publish pass to empty into it.
    pub duplicates: Vec<(Part, String)>,
}

/// The part a marker entry (`kind` [`PART_KIND`]) names by its data.
pub fn part_of_marker(e: &ContentEntry) -> Option<Part> {
    if e.kind != PART_KIND {
        return None;
    }
    Part::parse_key(e.data.as_ref()?.get("part")?.as_str()?)
}

/// The collection's top-level set a playlists' marker names.
fn marker_top(e: &ContentEntry) -> Option<&str> {
    e.data.as_ref()?.get("top")?.as_str()
}

/// The part sets of the collection whose top-level set is `top`, found, or made (as holder
/// [`HOLDER`], each with its marker; the playlists' at the top level, its marker naming
/// `top`). A part set is found by its marker; where two sets carry one part's marker, the
/// lowest id is the part's ([`PartsFound::duplicates`]; a Playlists part under `top`, from
/// before the playlists had their own set, is always one). A set named as a part, owned by the Codex, holding nothing and not one of `exclude` (the sets
/// the bins' record knows: a bin may have that name) is one made just before a crash, before
/// its marker: it gets its marker, so a run cut off part way never makes a part twice.
/// Blocking.
pub fn find_or_make_parts(
    lib: &MediaLibrary,
    top: &str,
    exclude: &BTreeSet<String>,
) -> Result<PartsFound, ContentSetError> {
    let brief = sets_brief(lib)?;
    let Some(t) = brief.get(top) else {
        return Err(ContentSetError::Refused(format!(
            "the collection's set {top} is not in the media library"
        )));
    };
    let playlists_name = playlists_set_name(&t.set.name);
    let children: Vec<&BriefSet> = t.set.children.iter().filter_map(|c| brief.get(c)).collect();
    let mut found: BTreeMap<Part, Vec<String>> = BTreeMap::new();
    let mut duplicates = Vec::new();
    for c in children.iter().filter(|c| c.is_part()) {
        for e in list_raw(lib, &c.set.id, &[PART_KIND], None)? {
            match part_of_marker(&e) {
                // (Where the playlists were before they had their own top-level set: it
                // gives way to that one, its content published there again.)
                Some(Part::Playlists) => duplicates.push((Part::Playlists, c.set.id.clone())),
                Some(p) => found.entry(p).or_default().push(c.set.id.clone()),
                None => {}
            }
        }
    }
    // The playlists' own: a top-level part set whose marker names this collection's set.
    let top_level: Vec<&BriefSet> = brief
        .values()
        .filter(|b| b.set.parent.is_none() && b.set.id != top)
        .collect();
    for b in top_level.iter().filter(|b| b.is_part()) {
        for e in list_raw(lib, &b.set.id, &[PART_KIND], None)? {
            if part_of_marker(&e) == Some(Part::Playlists) && marker_top(&e) == Some(top) {
                found
                    .entry(Part::Playlists)
                    .or_default()
                    .push(b.set.id.clone());
            }
        }
    }
    let mut made = 0usize;
    let mut made_sets = Vec::new();
    let mut ids: BTreeMap<Part, String> = BTreeMap::new();
    for p in Part::ALL {
        if let Some(mut sets) = found.remove(&p) {
            sets.sort();
            sets.dedup();
            let first = sets.remove(0);
            duplicates.extend(sets.into_iter().map(|s| (p, s)));
            ids.insert(p, first);
            continue;
        }
        let own = p == Part::Playlists;
        let (name, candidates) = if own {
            (playlists_name.clone(), &top_level)
        } else {
            (p.set_name().to_string(), &children)
        };
        let half_made = candidates.iter().find(|c| {
            c.set.name == name
                && c.set.holder.as_deref() == Some(HOLDER)
                && c.set.children.is_empty()
                && c.items == Some(0)
                && c.entries == Some(0)
                && !exclude.contains(&c.set.id)
                && !ids.values().any(|s| *s == c.set.id)
        });
        let set = match half_made {
            Some(c) => c.set.id.clone(),
            None => {
                let mut make = json!({"op": "set_make", "name": name, "holder": HOLDER});
                if !own {
                    make["parent"] = json!(top);
                }
                let v = lib.local_request(make)?;
                made += 1;
                let id = v["id"].as_str().ok_or_else(unreadable)?.to_string();
                made_sets.push(id.clone());
                id
            }
        };
        lib.local_request(json!({
            "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": PART_KIND,
            "name": p.set_name(), "data": p.marker_data(top),
        }))?;
        made += 1;
        ids.insert(p, set);
    }
    let get = |p: Part| ids.get(&p).cloned().unwrap_or_default();
    Ok(PartsFound {
        parts: PartSets {
            top: top.to_string(),
            presentations: get(Part::Presentations),
            themes: get(Part::Themes),
            playlists: get(Part::Playlists),
        },
        made,
        made_sets,
        duplicates,
    })
}

/// The kind of a **playlists link**: an entry naming the playlists' own set a campus uses
/// for a collection (data `{"playlists", "top", "seen", "v": 1}`, no item), made both in the
/// collection's Presentations part (it travels with the collection's own set while that is
/// shared) and in the playlists' set itself (it travels with the playlists). Each campus
/// learns from them which playlists' sets belong to the collection; a campus whose playlists
/// alone are shared takes only such a set ([`super::campuses`]), never another collection's
/// set that has the same name (the name is for display only: the place lists sets by id,
/// name and campuses, and a set's marker can't be read before it is synced). `seen`: the
/// other playlists' sets linked for the collection when the link was made (never changed
/// after): a set linked later than another gives way to it, so two campuses settle on one
/// even when only one of them has learnt the other's link ([`PlaylistsLink::earliest`]).
pub const LINK_KIND: &str = "vesper-link";

/// A playlists link ([`LINK_KIND`]) as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistsLink {
    pub playlists: String,
    /// The other playlists' sets linked for the collection when it was made.
    pub seen: Vec<String>,
}

impl PlaylistsLink {
    /// Of `candidates`, the one every campus settles on: one whose link doesn't say it came
    /// after another candidate's (`links`; a candidate without a link came after nothing), the
    /// lowest id of those (none such, a loop: the lowest id of all).
    pub fn earliest(candidates: &BTreeSet<String>, links: &[PlaylistsLink]) -> Option<String> {
        let later = |c: &String| {
            links
                .iter()
                .filter(|l| l.playlists == *c)
                .any(|l| l.seen.iter().any(|s| s != c && candidates.contains(s)))
        };
        candidates
            .iter()
            .find(|c| !later(c))
            .or_else(|| candidates.iter().next())
            .cloned()
    }
}

/// The playlists links in set `set` (the Presentations part, or a playlists' set) for the
/// collection whose top-level set is `top` (links naming another top-level set, from before
/// the collection took another campus's set, are left out), sorted by the set they name.
/// Blocking.
pub fn playlists_links(
    lib: &MediaLibrary,
    set: &str,
    top: &str,
) -> Result<Vec<PlaylistsLink>, ContentSetError> {
    let mut out: Vec<PlaylistsLink> = list_raw(lib, set, &[LINK_KIND], None)?
        .into_iter()
        .filter_map(|e| {
            let d = e.data?;
            if d.get("top")?.as_str()? != top {
                return None;
            }
            Some(PlaylistsLink {
                playlists: d.get("playlists")?.as_str()?.to_string(),
                seen: d
                    .get("seen")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.playlists.cmp(&b.playlists).then(a.seen.cmp(&b.seen)));
    out.dedup();
    Ok(out)
}

/// A link naming playlists' set `playlists` for the collection whose top-level set is `top`,
/// having `seen` the other sets linked then, made in set `set` ([`LINK_KIND`]). Blocking.
pub fn make_playlists_link(
    lib: &MediaLibrary,
    set: &str,
    top: &str,
    playlists: &str,
    seen: &[String],
) -> Result<(), ContentSetError> {
    lib.local_request(json!({
        "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": LINK_KIND,
        "name": Part::Playlists.set_name(),
        "data": {"playlists": playlists, "top": top, "seen": seen, "v": PART_DATA_VERSION},
    }))?;
    Ok(())
}

/// The marker key (`{"part": "media", "v": 1}`) of a set of media that content travels
/// with: the collection's set of its documents' media (a child of its top-level set,
/// [`MEDIA_SET_NAME`]) and its set of its playlists' media (a child of the playlists' own
/// top-level set, [`PLAYLIST_MEDIA_SET_NAME`]). Never a bin's and never pinned for the
/// content (their items follow the collection's "keep ready" and the on-demand rules).
pub const MEDIA_MARKER_KEY: &str = "media";
/// The documents' media set's name.
pub const MEDIA_SET_NAME: &str = "Document media";
/// The playlists' media set's name (owner, 2026-12-19: the media a collection's playlists
/// use travel with the playlists when only they are shared).
pub const PLAYLIST_MEDIA_SET_NAME: &str = "Playlist media";

/// The set of the documents' media of the collection whose top-level set is `top`
/// ([`find_or_make_media_set_in`] with [`MEDIA_SET_NAME`]). Blocking.
pub fn find_or_make_media_set(
    lib: &MediaLibrary,
    top: &str,
    exclude: &BTreeSet<String>,
) -> Result<MediaSetFound, ContentSetError> {
    find_or_make_media_set_in(lib, top, MEDIA_SET_NAME, exclude)
}

/// The set of the playlists' media of the collection whose playlists' own set is `playlists`
/// ([`find_or_make_media_set_in`] with [`PLAYLIST_MEDIA_SET_NAME`]): under that set, so it is
/// synced (and stops being synced) with the playlists. Blocking.
pub fn find_or_make_playlist_media_set(
    lib: &MediaLibrary,
    playlists: &str,
    exclude: &BTreeSet<String>,
) -> Result<MediaSetFound, ContentSetError> {
    find_or_make_media_set_in(lib, playlists, PLAYLIST_MEDIA_SET_NAME, exclude)
}

/// The marker key (`{"part": "copies", "v": 1}`) of the set of the presentations (and the
/// themes they use) that a collection's published playlists name, a child of the playlists'
/// own set ([`PLAYLIST_COPIES_SET_NAME`]): they travel with the playlists, so a campus whose
/// playlists alone are shared makes its own copy of each (owner, 2026-12-19;
/// [`super::content_copies`]). Pinned by entry kind, never whole.
pub const COPIES_MARKER_KEY: &str = "copies";
/// The playlists' presentations set's name.
pub const PLAYLIST_COPIES_SET_NAME: &str = "Playlist presentations";

/// The set of the presentations the playlists name, under the playlists' own set `playlists`
/// ([`COPIES_MARKER_KEY`]; found or made as a media set is). Blocking.
pub fn find_or_make_copies_set(
    lib: &MediaLibrary,
    playlists: &str,
    exclude: &BTreeSet<String>,
) -> Result<MediaSetFound, ContentSetError> {
    find_or_make_child_set(
        lib,
        playlists,
        PLAYLIST_COPIES_SET_NAME,
        COPIES_MARKER_KEY,
        exclude,
    )
}

/// The sets under `parent` whose marker is `key`, sorted (the first is the one every campus
/// keeps). Blocking.
pub fn marked_children(
    lib: &MediaLibrary,
    brief: &BTreeMap<String, BriefSet>,
    parent: &str,
    key: &str,
) -> Result<Vec<String>, ContentSetError> {
    let Some(t) = brief.get(parent) else {
        return Ok(Vec::new());
    };
    let mut found: Vec<String> = Vec::new();
    for c in t
        .set
        .children
        .iter()
        .filter_map(|c| brief.get(c))
        .filter(|c| c.is_part())
    {
        for e in list_raw(lib, &c.set.id, &[PART_KIND], None)? {
            let k = e
                .data
                .as_ref()
                .and_then(|d| d.get("part"))
                .and_then(Value::as_str);
            if k == Some(key) && !found.contains(&c.set.id) {
                found.push(c.set.id.clone());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// A media set found or made ([`find_or_make_media_set_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaSetFound {
    pub set: String,
    /// Writes it took.
    pub writes: usize,
    /// This call made it (the library's answer to its `set_make`): this Codex's own.
    pub made: bool,
}

/// A media set ([`MEDIA_MARKER_KEY`]) under `parent`, found by its marker (two: the lowest
/// id), else one named `name`, owned by the Codex, empty and not one of `exclude` (made just
/// before a stop: given its marker, not counted as made here), else made under `parent`.
/// Blocking.
pub fn find_or_make_media_set_in(
    lib: &MediaLibrary,
    parent: &str,
    name: &str,
    exclude: &BTreeSet<String>,
) -> Result<MediaSetFound, ContentSetError> {
    find_or_make_child_set(lib, parent, name, MEDIA_MARKER_KEY, exclude)
}

/// A set under `parent` marked `key` (`{"part": key, "v": 1}`), found by its marker (two: the
/// lowest id), else one named `name`, owned by the Codex, empty and not one of `exclude` (made
/// just before a stop: given its marker, not counted as made here), else made under `parent`.
/// Blocking.
pub fn find_or_make_child_set(
    lib: &MediaLibrary,
    parent: &str,
    name: &str,
    key: &str,
    exclude: &BTreeSet<String>,
) -> Result<MediaSetFound, ContentSetError> {
    let top = parent;
    let brief = sets_brief(lib)?;
    let Some(t) = brief.get(top) else {
        return Err(ContentSetError::Refused(format!(
            "the set {top} is not in the media library"
        )));
    };
    let children: Vec<&BriefSet> = t.set.children.iter().filter_map(|c| brief.get(c)).collect();
    let mut found: Vec<String> = Vec::new();
    for c in children.iter().filter(|c| c.is_part()) {
        for e in list_raw(lib, &c.set.id, &[PART_KIND], None)? {
            let marker = e
                .data
                .as_ref()
                .and_then(|d| d.get("part"))
                .and_then(Value::as_str);
            if marker == Some(key) {
                found.push(c.set.id.clone());
            }
        }
    }
    if let Some(first) = found.into_iter().min() {
        return Ok(MediaSetFound {
            set: first,
            writes: 0,
            made: false,
        });
    }
    let half_made = children.iter().find(|c| {
        c.set.name == name
            && c.set.holder.as_deref() == Some(HOLDER)
            && c.set.children.is_empty()
            && c.items == Some(0)
            && c.entries == Some(0)
            && !exclude.contains(&c.set.id)
    });
    let mut made = false;
    let set = match half_made {
        Some(c) => c.set.id.clone(),
        None => {
            let v = lib.local_request(
                json!({"op": "set_make", "name": name, "holder": HOLDER, "parent": top}),
            )?;
            made = true;
            v["id"].as_str().ok_or_else(unreadable)?.to_string()
        }
    };
    lib.local_request(json!({
        "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": PART_KIND,
        "name": name, "data": {"part": key, "v": PART_DATA_VERSION},
    }))?;
    Ok(MediaSetFound {
        set,
        writes: usize::from(made) + 1,
        made,
    })
}

/// Who (which campus) a thing is from, as IDN answers it: `{"campus", "name", "at"}` (`name`
/// `null` until that campus has said it; `at`, when that campus made the change, Unix ms,
/// when the answer says).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CampusRef {
    pub campus: String,
    pub name: Option<String>,
    pub at: Option<u64>,
}

impl CampusRef {
    /// From `{"campus", "name"?, "at"?}` (more fields ignored), or a bare campus id.
    pub fn from_json(v: &Value) -> Option<CampusRef> {
        if let Some(c) = v.as_str() {
            return Some(CampusRef {
                campus: c.to_string(),
                ..CampusRef::default()
            });
        }
        Some(CampusRef {
            campus: v.get("campus")?.as_str()?.to_string(),
            name: v.get("name").and_then(Value::as_str).map(str::to_string),
            at: v.get("at").and_then(Value::as_u64),
        })
    }
}

/// An entry of a set as the library answers it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContentEntry {
    pub id: String,
    /// Its set, when the answer says (`set_entries {ids}`).
    pub set: Option<String>,
    /// IDN's entry kind ([`EntryKind`], or [`PART_KIND`]).
    pub kind: String,
    pub name: String,
    /// Its content item.
    pub item: Option<String>,
    /// The Codex's data on it.
    pub data: Option<Value>,
    pub rev: u64,
    /// The set folder it is in (`None`: the set's top).
    pub folder: Option<String>,
    /// Its item is in the library's trash or gone.
    pub missing: bool,
    /// Kept twice (changed at two campuses at once): the first of the pair, and the campus
    /// whose change this second holds.
    pub conflict_of: Option<String>,
    pub conflict_by: Option<CampusRef>,
    /// When it was last changed, at whichever campus (Unix ms; `None`: not since IDN said).
    pub changed: Option<u64>,
}

impl ContentEntry {
    /// From the library's answer (`None`: no id).
    pub fn from_json(v: &Value) -> Option<ContentEntry> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Some(ContentEntry {
            id: s("id").filter(|i| !i.is_empty())?,
            set: s("set"),
            kind: s("kind").unwrap_or_default(),
            name: s("name").unwrap_or_default(),
            item: s("item"),
            data: v.get("data").filter(|d| !d.is_null()).cloned(),
            rev: v.get("rev").and_then(Value::as_u64).unwrap_or(0),
            folder: s("folder").filter(|f| !f.is_empty()),
            missing: v.get("missing") == Some(&Value::Bool(true)),
            conflict_of: s("conflict_of"),
            conflict_by: v.get("conflict_by").and_then(CampusRef::from_json),
            changed: v.get("changed").and_then(Value::as_u64),
        })
    }

    /// Its content kind (`None`: the marker, or a kind this Codex doesn't know).
    pub fn entry_kind(&self) -> Option<EntryKind> {
        EntryKind::parse(&self.kind)
    }

    /// Its data as a content entry's ([`EntryData`]; `None`: none, or not one).
    pub fn content_data(&self) -> Option<EntryData> {
        EntryData::from_value(self.data.as_ref()?)
    }
}

fn entries_of(v: &Value) -> Vec<ContentEntry> {
    v["entries"]
        .as_array()
        .map(|a| a.iter().filter_map(ContentEntry::from_json).collect())
        .unwrap_or_default()
}

/// Set `set`'s entries of `kinds` (IDN's words, the marker's included), as [`list_entries`].
pub fn list_raw(
    lib: &MediaLibrary,
    set: &str,
    kinds: &[&str],
    folder: Option<&str>,
) -> Result<Vec<ContentEntry>, ContentSetError> {
    let mut v = json!({"op": "set_entries", "set": set, "kinds": kinds, "holder": HOLDER});
    if let Some(f) = folder {
        v["folder"] = json!(f);
    }
    Ok(entries_of(&lib.local_request(v)?))
}

/// Set `set`'s entries of `kinds` (at least one: the marker is never listed), in the
/// library's layout order (which means nothing for library content); `folder`: only those
/// directly in it (`""` the set's top). IDN's `set_entries {set, kinds, folder?}`: the whole
/// list in one answer (IDN measured 115 ms for 50 000 entries). Blocking.
pub fn list_entries(
    lib: &MediaLibrary,
    set: &str,
    kinds: &[EntryKind],
    folder: Option<&str>,
) -> Result<Vec<ContentEntry>, ContentSetError> {
    if kinds.is_empty() {
        return Err(ContentSetError::Refused(
            "which kinds of entries to list was not said".into(),
        ));
    }
    let kinds: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
    list_raw(lib, set, &kinds, folder)
}

/// Part `part`'s entries (every kind it holds, never its marker). Blocking.
pub fn list_part(
    lib: &MediaLibrary,
    parts: &PartSets,
    part: Part,
) -> Result<Vec<ContentEntry>, ContentSetError> {
    list_entries(lib, parts.of(part), part.kinds(), None)
}

/// `ids` in pages of at most `n` (each id once, in the order given).
pub fn pages(ids: &[String], n: usize) -> Vec<Vec<String>> {
    let mut seen = BTreeSet::new();
    let once: Vec<String> = ids
        .iter()
        .filter(|i| seen.insert(i.as_str()))
        .cloned()
        .collect();
    once.chunks(n.max(1)).map(<[String]>::to_vec).collect()
}

/// Entries read by id: those found (each with its set) and the ids that are no entry the
/// Codex may see.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ById {
    pub entries: Vec<ContentEntry>,
    pub missing: Vec<String>,
}

/// Entries `ids` of any sets (IDN's `set_entries {ids}`, in pages of
/// [`MAX_SET_ENTRIES_ASKED`]). Blocking.
pub fn entries_by_id(lib: &MediaLibrary, ids: &[String]) -> Result<ById, ContentSetError> {
    let mut out = ById::default();
    for page in pages(ids, MAX_SET_ENTRIES_ASKED) {
        let v = lib.local_request(json!({"op": "set_entries", "ids": page}))?;
        out.entries.extend(entries_of(&v));
        out.missing.extend(
            v["missing"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
    }
    Ok(out)
}

/// An entry with its content file, ready to make or change ([`make_entry`],
/// [`change_entry`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ContentWrite {
    /// IDN's entry kind ([`EntryKind::as_str`], or [`super::bin_sets::BIN_ENTRY_KIND`]).
    pub kind: &'static str,
    /// The entry's name (the document's).
    pub name: String,
    /// The entry's data ([`EntryData::to_value`]).
    pub data: Value,
    /// The content file's bytes.
    pub bytes: Vec<u8>,
    /// The file's name and library folder, for an item made of it.
    pub file_name: String,
    pub library_folder: String,
    /// The set folder it goes in when made (`None`: the set's top).
    pub folder: Option<String>,
}

impl ContentWrite {
    /// Content file `file` of a collection whose library folder is `collection_folder`, the
    /// document's revision `rev` (Vesper's), into set folder `folder`. Refused for a document
    /// without an id or a name, or data past its most.
    pub fn of(
        file: &ContentFile,
        rev: &str,
        collection_folder: &str,
        folder: Option<String>,
    ) -> Result<ContentWrite, ContentSetError> {
        ContentWrite::named(file, file.name(), rev, collection_folder, folder)
    }

    /// [`of`](Self::of), the entry (and its file) named `name` rather than the document's
    /// own name (a document Vesper still lets be nameless, or named past an entry's most).
    pub fn named(
        file: &ContentFile,
        name: &str,
        rev: &str,
        collection_folder: &str,
        folder: Option<String>,
    ) -> Result<ContentWrite, ContentSetError> {
        let id = file
            .id()
            .filter(|i| !i.is_empty())
            .ok_or_else(|| ContentSetError::Refused("the document has no id".into()))?;
        // (A bin's settings go in the collection's `Vesper/Bins` folder.)
        let (kind, library_folder) = match EntryKind::of_format(file.format) {
            Some(k) => (k.as_str(), k.part().library_folder(collection_folder)),
            None => (
                super::bin_sets::BIN_ENTRY_KIND,
                format!("{collection_folder}/{VESPER_FOLDER}/{BINS_FOLDER}"),
            ),
        };
        let name = name.to_string();
        let file_name = file_name(file.format, &name, id)?;
        let bytes = file.encode();
        let data = EntryData::for_file(file, &bytes, rev).to_value()?;
        Ok(ContentWrite {
            kind,
            name,
            data,
            bytes,
            library_folder,
            file_name,
            folder,
        })
    }

    /// Its file is past what goes inline: made and changed from a file on the host
    /// ([`make_entry`], [`change_entry`]).
    pub fn is_big(&self) -> bool {
        self.bytes.len() > MAX_INLINE_BYTES
    }

    /// Its file's SHA-256 (as its data says).
    pub fn sha256(&self) -> &str {
        self.data["sha256"].as_str().unwrap_or_default()
    }

    fn content(&self) -> Value {
        json!({
            "name": self.file_name,
            "folder": self.library_folder,
            "base64": base64::engine::general_purpose::STANDARD.encode(&self.bytes),
        })
    }

    /// The request that makes it in set `set` with its file inline: never a place (`at`):
    /// library content has no order, a new entry goes at its list's end.
    pub fn make_request(&self, set: &str) -> Value {
        let mut v = json!({
            "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": self.kind,
            "name": self.name, "data": self.data, "content": self.content(),
        });
        if let Some(f) = &self.folder {
            v["folder"] = json!(f);
        }
        v
    }

    /// The request that changes entry `id` of set `set` with its file inline, made against
    /// its `rev` as last seen (`overwrite`: over a change made elsewhere since, which IDN
    /// keeps as a version): its name, data and file (the entry's item gets the new bytes,
    /// its id kept). Never its folder or place.
    pub fn change_request(&self, set: &str, id: &str, rev: u64, overwrite: bool) -> Value {
        let mut v = json!({
            "op": "set_entry_change", "set": set, "holder": HOLDER, "id": id, "rev": rev,
            "name": self.name, "data": self.data, "content": self.content(),
        });
        if overwrite {
            v["overwrite"] = json!(true);
        }
        v
    }

    /// Request `v` ([`make_request`](Self::make_request) or
    /// [`change_request`](Self::change_request)) for the host's call with the file at a
    /// path: its `content` names the item's file and library folder, never its bytes.
    fn by_path(&self, mut v: Value) -> Value {
        v["content"] = json!({"name": self.file_name, "folder": self.library_folder});
        v
    }
}

fn entry_answer(v: &Value) -> Result<ContentEntry, ContentSetError> {
    ContentEntry::from_json(v).ok_or_else(unreadable)
}

/// `bytes` as a file named `name` in a folder of its own, for the library to copy in; the
/// folder is removed when the guard goes.
struct TempFile(std::path::PathBuf);

impl TempFile {
    fn new(name: &str, bytes: &[u8]) -> Result<TempFile, ContentSetError> {
        let dir = std::env::temp_dir().join(format!("vesper-content-{}", uuid::Uuid::new_v4()));
        let made =
            std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join(name), bytes));
        let t = TempFile(dir);
        made.map_err(|e| ContentSetError::Refused(format!("writing the content file: {e}")))?;
        Ok(t)
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Makes an entry with its content file in set `set`, the item (in the write's library
/// folder) and the entry written together (IDN: one journal record): inline, or past IDN's
/// inline limit from a file on the host (`LibraryServer::set_entry_make_from`). The entry.
/// Blocking.
pub fn make_entry(
    lib: &MediaLibrary,
    set: &str,
    w: &ContentWrite,
) -> Result<ContentEntry, ContentSetError> {
    let v = w.make_request(set);
    if !w.is_big() {
        return entry_answer(&lib.local_request(v)?);
    }
    let tmp = TempFile::new(&w.file_name, &w.bytes)?;
    entry_answer(&lib.local_entry_from(w.by_path(v), &tmp.path(&w.file_name), false)?)
}

/// Makes an entry in set `set` whose content is item `item`, there already (one an entry of
/// another set holds): the write's name, data and folder, never its bytes. The entry.
/// Blocking.
pub fn make_entry_naming(
    lib: &MediaLibrary,
    set: &str,
    w: &ContentWrite,
    item: &str,
) -> Result<ContentEntry, ContentSetError> {
    let mut v = json!({
        "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": w.kind,
        "name": w.name, "data": w.data, "item": item,
    });
    if let Some(f) = &w.folder {
        v["folder"] = json!(f);
    }
    entry_answer(&lib.local_request(v)?)
}

/// Makes an entry of kind `kind` in set `set` naming item `item`, there already, with
/// `name` and `data` (no bytes written). The entry. Blocking.
pub fn make_entry_of_item(
    lib: &MediaLibrary,
    set: &str,
    kind: &str,
    name: &str,
    data: Value,
    item: &str,
) -> Result<ContentEntry, ContentSetError> {
    entry_answer(&lib.local_request(json!({
        "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": kind,
        "name": name, "data": data, "item": item,
    }))?)
}

/// Changes entry `id` of set `set` with its content file, against its `rev` as last seen: a
/// change made elsewhere since is [`ContentSetError::ChangedElsewhere`] with the entry as it
/// is now ([`ContentSetError::entry_now`]), unless `overwrite`. The entry's item gets the
/// new bytes, its id kept (an entry without an item gets one); inline, or past IDN's inline
/// limit from a file on the host (`LibraryServer::set_entry_change_from`), one call either
/// way. The entry now. Blocking.
pub fn change_entry(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    rev: u64,
    overwrite: bool,
    w: &ContentWrite,
) -> Result<ContentEntry, ContentSetError> {
    let v = w.change_request(set, id, rev, overwrite);
    if !w.is_big() {
        return entry_answer(&lib.local_request(v)?);
    }
    let tmp = TempFile::new(&w.file_name, &w.bytes)?;
    entry_answer(&lib.local_entry_from(w.by_path(v), &tmp.path(&w.file_name), true)?)
}

/// Changes entry `id` of set `set` by `fields` (`name`, `kind`, `item`, `data`, `folder`;
/// `item` or `data` `null` takes it away), against its `rev` as last seen (`None`: not
/// checked). The entry now. Blocking.
pub fn change_fields(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    rev: Option<u64>,
    fields: Value,
) -> Result<ContentEntry, ContentSetError> {
    let mut v = json!({"op": "set_entry_change", "set": set, "holder": HOLDER, "id": id});
    if let Some(r) = rev {
        v["rev"] = json!(r);
    }
    if let Value::Object(f) = fields {
        for (k, x) in f {
            v[k] = x;
        }
    }
    entry_answer(&lib.local_request(v)?)
}

/// Moves entry `id` of set `set` into set folder `folder` (`None`: the set's top), at its
/// end (no place: library content has no order; a move alone doesn't raise its `rev`).
/// Blocking.
pub fn move_entry(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    folder: Option<&str>,
) -> Result<ContentEntry, ContentSetError> {
    change_fields(lib, set, id, None, json!({"folder": folder.unwrap_or("")}))
}

/// Makes an entry without a file (a `library`: a shelf's own record) in set `set`, in set
/// folder `folder`. The entry. Blocking.
pub fn make_plain_entry(
    lib: &MediaLibrary,
    set: &str,
    kind: EntryKind,
    name: &str,
    data: &Value,
    folder: Option<&str>,
) -> Result<ContentEntry, ContentSetError> {
    let mut v = json!({
        "op": "set_entry_make", "set": set, "holder": HOLDER, "kind": kind.as_str(),
        "name": name, "data": data,
    });
    if let Some(f) = folder {
        v["folder"] = json!(f);
    }
    entry_answer(&lib.local_request(v)?)
}

/// Item `id`'s file replaced by `bytes`, its id kept (and its name, place, sets and
/// entries), against the item's `rev` as last seen (`None`: not checked): a change made
/// elsewhere since is [`ContentSetError::ChangedElsewhere`] with the item as it is now,
/// unless `overwrite`. The bytes it had stay a version for the trash's days. Inline up to
/// [`MAX_INLINE_BYTES`] (IDN's `replace`), else through a file the library copies in (the
/// host's `LibraryServer::replace_from`). The item now. Blocking.
pub fn replace_content(
    lib: &MediaLibrary,
    id: &str,
    bytes: &[u8],
    rev: Option<u64>,
    overwrite: bool,
) -> Result<idn_library::Item, ContentSetError> {
    let item = if bytes.len() <= MAX_INLINE_BYTES {
        let mut v = json!({
            "op": "replace", "id": id, "holder": HOLDER,
            "content": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        if let Some(r) = rev {
            v["rev"] = json!(r);
        }
        if overwrite {
            v["overwrite"] = json!(true);
        }
        idn_library::Item::from_json(&lib.local_request(v)?).ok_or_else(unreadable)?
    } else {
        let server = lib.server().ok_or_else(|| {
            ContentSetError::Refused(
                lib.problem()
                    .unwrap_or_else(|| "this box has no media library".into()),
            )
        })?;
        let tmp =
            std::env::temp_dir().join(format!("vesper-content-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&tmp, bytes)
            .map_err(|e| ContentSetError::Refused(format!("writing the content file: {e}")))?;
        let r = server.replace_from(id, &tmp, idn_library::Rev { rev, overwrite }, HOLDER);
        std::fs::remove_file(&tmp).ok();
        r.map_err(LibraryRefusal::of)?
    };
    lib.note_item(&item);
    Ok(item)
}

/// What [`delete_entries`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deleted {
    pub deleted: Vec<String>,
    /// Content items put into the library's trash (no entry or set held them then).
    pub trashed: Vec<String>,
}

/// Deletes entries `ids` of set `set` (`with_items`: their content items too, where nothing
/// else holds them). `everywhere`: at every campus the set syncs with, whatever its deletes
/// setting (the per-delete choice; by default a delete stays here). Blocking.
pub fn delete_entries(
    lib: &MediaLibrary,
    set: &str,
    ids: &[String],
    with_items: bool,
    everywhere: bool,
) -> Result<Deleted, ContentSetError> {
    let mut v = json!({"op": "set_entry_delete", "set": set, "ids": ids, "holder": HOLDER});
    if with_items {
        v["with_items"] = json!(true);
    }
    if everywhere {
        v["everywhere"] = json!(true);
    }
    let r = lib.local_request(v)?;
    let ids_of = |k: &str| -> Vec<String> {
        r[k].as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    };
    Ok(Deleted {
        deleted: ids_of("deleted"),
        trashed: ids_of("trashed"),
    })
}

/// Makes a folder named `name` in set `set` (in folder `parent`; `None`: the set's top),
/// with the Codex's `data`: its id. Never a place (`at`). Blocking.
pub fn make_folder(
    lib: &MediaLibrary,
    set: &str,
    name: &str,
    parent: Option<&str>,
    data: Option<Value>,
) -> Result<String, ContentSetError> {
    let mut v = json!({"op": "set_folder_make", "set": set, "name": name, "holder": HOLDER});
    if let Some(p) = parent {
        v["parent"] = json!(p);
    }
    if let Some(d) = data {
        v["data"] = d;
    }
    let r = lib.local_request(v)?;
    r["id"].as_str().map(str::to_string).ok_or_else(unreadable)
}

/// Renames folder `id` of set `set` and gives it `data` (`None`: as it is). Blocking.
pub fn change_folder(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    name: &str,
    data: Option<Value>,
) -> Result<(), ContentSetError> {
    let mut v = json!({"op": "set_folder_change", "set": set, "id": id, "name": name,
                       "holder": HOLDER});
    if let Some(d) = data {
        v["data"] = d;
    }
    lib.local_request(v)?;
    Ok(())
}

/// Moves folder `id` of set `set` into folder `to` (`None`: the set's top), at its end (IDN's
/// `set_layout {move}`: a move, never an order). Blocking.
pub fn move_folder(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    to: Option<&str>,
) -> Result<(), ContentSetError> {
    lib.local_request(json!({"op": "set_layout", "set": set, "holder": HOLDER,
                             "move": [id], "to": to.unwrap_or("")}))?;
    Ok(())
}

/// Deletes folder `id` of set `set`: what is in it moves up a level. `everywhere`: at every
/// campus the set syncs with, else here only. Blocking.
pub fn delete_folder(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    everywhere: bool,
) -> Result<(), ContentSetError> {
    let mut v = json!({"op": "set_folder_delete", "set": set, "id": id, "holder": HOLDER});
    if everywhere {
        v["everywhere"] = json!(true);
    }
    lib.local_request(v)?;
    Ok(())
}

/// Settles a pair of entries kept twice (`id` either of the two): `first` takes the first's
/// content (the campus with the lower id's change), else the second's (the change of the
/// campus its `conflict_by` names). The content taken stays under the first's id, the
/// second goes, the other content is kept as a version of the entry (IDN's `replaced`).
/// Blocking.
pub fn choose_entry(
    lib: &MediaLibrary,
    set: &str,
    id: &str,
    first: bool,
) -> Result<(), ContentSetError> {
    lib.local_request(json!({"op": "set_entry_choose", "set": set, "id": id,
                             "take": if first { "first" } else { "second" },
                             "holder": HOLDER}))?;
    Ok(())
}

/// Deletes set `id` (its items stay in the library; `with_children`: the sets under it too);
/// `everywhere`: at every campus that syncs it, else here only. The sets deleted. Blocking.
pub fn delete_set(
    lib: &MediaLibrary,
    id: &str,
    with_children: bool,
    everywhere: bool,
) -> Result<Vec<String>, ContentSetError> {
    let mut v = json!({"op": "set_delete", "id": id, "holder": HOLDER,
                       "with_children": with_children});
    if everywhere {
        v["everywhere"] = json!(true);
    }
    let r = lib.local_request(v)?;
    Ok(r["deleted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect())
}

/// An entry an event names: its id, and its revision when the event says it (IDN Beta70
/// sent bare ids for an entry arriving by sync).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRev {
    pub id: String,
    pub rev: Option<u64>,
}

/// The second of two entries kept twice, as an event names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub id: String,
    /// The first of the pair (`None`: a bare id; the entry itself says it).
    pub conflict_of: Option<String>,
    pub conflict_by: Option<CampusRef>,
}

/// A list's order dropped for a newer one (IDN's layout `replaced`). Vesper sends no order
/// for library content, so this is only read.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutReplaced {
    pub at: Option<u64>,
    pub folder: Option<String>,
    /// `{"holder"?, "user"?}` at this campus, `{"campus", "name"}` from another.
    pub by: Value,
}

/// What a set's event says changed.
#[derive(Clone, Debug, PartialEq)]
pub enum SetChange {
    /// Entries added, changed, removed; the seconds of pairs kept twice; the entry a
    /// choice settled.
    Entries {
        added: Vec<EntryRev>,
        changed: Vec<EntryRev>,
        removed: Vec<String>,
        conflicts: Vec<Conflict>,
        chosen: Vec<String>,
    },
    /// The layout: things moved to another list, lists ordered, folders.
    Layout {
        moved: Vec<String>,
        ordered: Vec<String>,
        folders_added: Vec<String>,
        folders_changed: Vec<String>,
        folders_removed: Vec<String>,
        replaced: Option<LayoutReplaced>,
    },
    /// Another campus's changes to it are in (their entries and layout told before it).
    Synced,
    /// New here (read it whole).
    Made,
    /// Deleted.
    Deleted,
    /// Things of it deleted by a delete from another campus (`ids`: its entries or
    /// folders; empty: the set itself).
    DeletedElsewhere {
        ids: Vec<String>,
        by: Option<CampusRef>,
    },
    /// Anything else (`renamed`, `moved`, `items`, `order`…): its `what`.
    Other(String),
}

/// One event of a set (from the feed's `set_changed`, or `set_changes`).
#[derive(Clone, Debug, PartialEq)]
pub struct SetEvent {
    pub set: String,
    pub rev: Option<u64>,
    pub seq: Option<u64>,
    /// More events of this one change follow (one names at most 1 000 ids).
    pub more: bool,
    pub change: SetChange,
}

fn ids_in(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            x.as_str()
                .or_else(|| x.get("id").and_then(Value::as_str))
                .map(str::to_string)
        })
        .collect()
}

fn entry_revs(v: &Value) -> Vec<EntryRev> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| match x {
            Value::String(id) => Some(EntryRev {
                id: id.clone(),
                rev: None,
            }),
            _ => Some(EntryRev {
                id: x.get("id")?.as_str()?.to_string(),
                rev: x.get("rev").and_then(Value::as_u64),
            }),
        })
        .collect()
}

fn conflicts(v: &Value) -> Vec<Conflict> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| match x {
            Value::String(id) => Some(Conflict {
                id: id.clone(),
                conflict_of: None,
                conflict_by: None,
            }),
            _ => Some(Conflict {
                id: x.get("id")?.as_str()?.to_string(),
                conflict_of: x
                    .get("conflict_of")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                conflict_by: x.get("conflict_by").and_then(CampusRef::from_json),
            }),
        })
        .collect()
}

impl SetEvent {
    /// A feed event of kind `kind` about `id` with its other fields `detail` (IDN's
    /// `Change`): `set_changed` (`what`, `rev`, …) or `deleted_elsewhere`. `None`: another
    /// kind, or no set named.
    pub fn from_change(kind: &str, id: &str, detail: Option<&Value>) -> Option<SetEvent> {
        let null = Value::Null;
        let d = detail.unwrap_or(&null);
        let set = d
            .get("set")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        if set.is_empty() {
            return None;
        }
        let rev = d.get("rev").and_then(Value::as_u64);
        let seq = d.get("seq").and_then(Value::as_u64);
        let more = d.get("more") == Some(&Value::Bool(true));
        let change = match kind {
            "set_changed" => match d.get("what").and_then(Value::as_str).unwrap_or_default() {
                "entries" => SetChange::Entries {
                    added: entry_revs(&d["added"]),
                    changed: entry_revs(&d["changed"]),
                    removed: ids_in(&d["removed"]),
                    conflicts: conflicts(&d["conflicts"]),
                    chosen: match &d["chosen"] {
                        Value::String(s) => vec![s.clone()],
                        Value::Object(o) => o
                            .get("id")
                            .and_then(Value::as_str)
                            .map(|s| vec![s.to_string()])
                            .unwrap_or_default(),
                        other => ids_in(other),
                    },
                },
                "layout" => SetChange::Layout {
                    moved: ids_in(&d["moved"]),
                    ordered: ids_in(&d["ordered"]),
                    folders_added: ids_in(&d["folders"]["added"]),
                    folders_changed: ids_in(&d["folders"]["changed"]),
                    folders_removed: ids_in(&d["folders"]["removed"]),
                    replaced: d
                        .get("replaced")
                        .filter(|r| r.is_object())
                        .map(|r| LayoutReplaced {
                            at: r.get("at").and_then(Value::as_u64),
                            folder: r.get("folder").and_then(Value::as_str).map(str::to_string),
                            by: r.get("by").cloned().unwrap_or(Value::Null),
                        }),
                },
                "synced" => SetChange::Synced,
                "made" => SetChange::Made,
                "deleted" => SetChange::Deleted,
                other => SetChange::Other(other.to_string()),
            },
            "deleted_elsewhere" => SetChange::DeletedElsewhere {
                ids: ids_in(&d["ids"]),
                by: d.get("by").and_then(CampusRef::from_json),
            },
            _ => return None,
        };
        Some(SetEvent {
            set,
            rev,
            seq,
            more,
            change,
        })
    }

    /// An event as the feed or `set_changes` sends it: `{"seq", "kind", "id", …}` (or
    /// without `kind`: a set's event, `{"set", "what", …}`).
    pub fn from_json(v: &Value) -> Option<SetEvent> {
        let kind = v
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("set_changed");
        let id = v
            .get("id")
            .or_else(|| v.get("set"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        SetEvent::from_change(kind, id, Some(v))
    }
}

/// What the events of the sets asked for read back, gathered: entries to read
/// ([`entries_by_id`]), entries removed, sets to read whole, the pairs kept twice. Fed
/// event by event ([`Pending::take`]); emptied by the reader.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pending {
    /// Entries added or changed (by id; the newest revision told, when told).
    pub fetch: BTreeMap<String, Option<u64>>,
    /// Entries removed (by id), with their set.
    pub removed: BTreeMap<String, String>,
    /// Sets to read whole (new here, deleted elsewhere as a set, or a catch-up reset).
    pub reread: BTreeSet<String>,
    /// Seconds of pairs kept twice, by id.
    pub conflicts: BTreeMap<String, Conflict>,
    /// Sets whose layout (folders) changed.
    pub layout: BTreeSet<String>,
    /// Sets deleted.
    pub deleted: BTreeSet<String>,
    /// The newest place (`seq`) told.
    pub seq: Option<u64>,
}

impl Pending {
    /// Takes event `e` in.
    pub fn take(&mut self, e: &SetEvent) {
        if let Some(s) = e.seq {
            self.seq = Some(self.seq.map_or(s, |n| n.max(s)));
        }
        match &e.change {
            SetChange::Entries {
                added,
                changed,
                removed,
                conflicts,
                chosen,
            } => {
                for r in added.iter().chain(changed) {
                    self.removed.remove(&r.id);
                    let slot = self.fetch.entry(r.id.clone()).or_insert(None);
                    *slot = match (*slot, r.rev) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                }
                for c in conflicts {
                    self.fetch.entry(c.id.clone()).or_insert(None);
                    if let Some(first) = &c.conflict_of {
                        self.fetch.entry(first.clone()).or_insert(None);
                    }
                    self.conflicts.insert(c.id.clone(), c.clone());
                }
                for id in chosen {
                    self.fetch.entry(id.clone()).or_insert(None);
                }
                for id in removed {
                    self.fetch.remove(id);
                    self.conflicts.remove(id);
                    self.removed.insert(id.clone(), e.set.clone());
                }
            }
            SetChange::Layout { .. } => {
                self.layout.insert(e.set.clone());
            }
            SetChange::Made => {
                self.reread.insert(e.set.clone());
            }
            SetChange::Deleted => {
                self.deleted.insert(e.set.clone());
            }
            SetChange::DeletedElsewhere { ids, .. } => {
                if ids.is_empty() {
                    self.reread.insert(e.set.clone());
                }
                for id in ids {
                    self.fetch.remove(id);
                    self.removed.insert(id.clone(), e.set.clone());
                }
            }
            SetChange::Synced | SetChange::Other(_) => {}
        }
    }

    /// Whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.fetch.is_empty()
            && self.removed.is_empty()
            && self.reread.is_empty()
            && self.conflicts.is_empty()
            && self.layout.is_empty()
            && self.deleted.is_empty()
    }
}

/// What [`catch_up`] found.
#[derive(Clone, Debug, PartialEq)]
pub enum CatchUp {
    /// The sets' events since the place asked, and the place now.
    Events { events: Vec<SetEvent>, seq: u64 },
    /// Some since the place asked are no longer kept (IDN keeps the last 20 000, not
    /// through a restart): read the sets again; the place now.
    Reset { seq: u64 },
}

/// The answer to `set_changes` read ([`catch_up`]).
pub fn read_catch_up(v: &Value) -> Result<CatchUp, ContentSetError> {
    let seq = v["seq"].as_u64().ok_or_else(unreadable)?;
    if v["reset"] == true {
        return Ok(CatchUp::Reset { seq });
    }
    Ok(CatchUp::Events {
        events: v["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(SetEvent::from_json)
            .collect(),
        seq,
    })
}

/// The sets' events after place `since` (of set `set` only, when given): IDN's
/// `set_changes {since, set?}`, for catching up after a restart or a missed feed. Blocking.
pub fn catch_up(
    lib: &MediaLibrary,
    since: u64,
    set: Option<&str>,
) -> Result<CatchUp, ContentSetError> {
    let mut v = json!({"op": "set_changes", "since": since});
    if let Some(s) = set {
        v["set"] = json!(s);
    }
    read_catch_up(&lib.local_request(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_file::{AssetRef, sha256_hex};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn library() -> (PathBuf, Arc<MediaLibrary>) {
        let dir =
            std::env::temp_dir().join(format!("vesper-content-sets-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = MediaLibrary::new();
        lib.ensure_open(&dir);
        assert!(lib.server().is_some(), "{:?}", lib.problem());
        (dir, lib)
    }

    fn top(lib: &MediaLibrary, name: &str) -> String {
        lib.local_request(json!({"op": "set_make", "name": name, "holder": HOLDER}))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn presentation(id: &str, name: &str) -> ContentFile {
        ContentFile::of(
            ContentFormat::Presentation,
            &json!({"schemaVersion": 2, "id": id, "name": name, "category": "Example",
                    "sections": [{"slides": [{"text": "an invented line"}]}]}),
            BTreeMap::<String, AssetRef>::new(),
        )
        .unwrap()
    }

    const P1: &str = "11111111-2222-4333-8444-555555555555";
    const P2: &str = "66666666-7777-4888-9999-aaaaaaaaaaaa";

    /// Content files are told by their place, whichever campus's collection folder holds
    /// them; a person's media in a folder of the same name elsewhere aren't.
    #[test]
    fn content_files_are_told_by_their_place() {
        for p in Part::ALL {
            let folder = p.library_folder("Example Collection");
            assert!(is_content_path(&format!(
                "{folder}/Example (1234abcd).json"
            )));
        }
        assert!(!is_content_path(
            "Example Collection/Vesper/Presentations/Intro.mp4"
        ));
        assert!(!is_content_path(
            "Vesper/Presentations/Example (1234abcd).json"
        ));
        assert!(!is_content_path(
            "Example Collection/Vesper/Stills/Example.json"
        ));
        assert!(!is_content_path("Example Collection/Example.json"));
    }

    #[test]
    fn parts_are_made_once_and_found_again_by_their_markers() {
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let f = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        assert_eq!(f.made, 6, "three sets, three markers: {f:?}");
        assert!(f.duplicates.is_empty());
        let brief = sets_brief(&lib).unwrap();
        for p in Part::ALL {
            let b = &brief[f.parts.of(p)];
            if p == Part::Playlists {
                // Their own top-level set, named after the collection's.
                assert_eq!(b.set.name, "Example Collection · Playlists");
                assert_eq!(b.set.parent, None);
            } else {
                assert_eq!(b.set.name, p.set_name());
                assert_eq!(b.set.parent.as_deref(), Some(t.as_str()));
            }
            assert!(b.is_part(), "{b:?}");
            assert_eq!(f.parts.part_of(f.parts.of(p)), Some(p));
        }
        assert_eq!(part_sets(&brief).len(), 3);
        // Again: the same sets, nothing made.
        let g = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        assert_eq!((g.parts.clone(), g.made), (f.parts.clone(), 0));
        // The marker is never listed as content.
        assert!(list_part(&lib, &f.parts, Part::Themes).unwrap().is_empty());
        // A top that isn't there: refused.
        assert!(find_or_make_parts(&lib, "0000000000000000", &BTreeSet::new()).is_err());
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Stage 2's Playlists part under the top gives way to the playlists' own top-level set
    /// (a duplicate, emptied by the publish pass); another collection's playlists' set is
    /// never taken for this one's.
    #[test]
    fn the_playlists_get_their_own_top_level_set() {
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let other = top(&lib, "Other Collection");
        let o = find_or_make_parts(&lib, &other, &BTreeSet::new()).unwrap();
        let old = lib
            .local_request(
                json!({"op": "set_make", "name": "Playlists", "parent": t, "holder": HOLDER}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        lib.local_request(json!({"op": "set_entry_make", "set": old, "holder": HOLDER,
                                 "kind": PART_KIND, "name": "Playlists",
                                 "data": {"part": "playlists", "v": 1}}))
            .unwrap();
        let f = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        assert_ne!(f.parts.playlists, old);
        assert_ne!(f.parts.playlists, o.parts.playlists);
        assert_eq!(f.duplicates, vec![(Part::Playlists, old)]);
        let brief = sets_brief(&lib).unwrap();
        assert_eq!(brief[&f.parts.playlists].set.parent, None);
        let marker = list_raw(&lib, &f.parts.playlists, &[PART_KIND], None).unwrap();
        assert_eq!(marker_top(&marker[0]), Some(t.as_str()));
        // Found again by its marker.
        let g = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        assert_eq!(g.parts.playlists, f.parts.playlists);
        assert_eq!(g.made, 0);
        assert_eq!(
            playlists_set_name(&"x".repeat(300)).chars().count(),
            idn_library::sets::MAX_SET_NAME
        );
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_part_set_made_before_a_crash_is_found_again_but_never_a_bins_set() {
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let mk = |name: &str| -> String {
            lib.local_request(
                json!({"op": "set_make", "name": name, "parent": t, "holder": HOLDER}),
            )
            .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        // "Themes" made, its marker not (a crash); "Presentations" is a bin's set (the bins'
        // record knows it).
        let themes = mk("Themes");
        let bin = mk("Presentations");
        let exclude: BTreeSet<String> = [bin.clone()].into_iter().collect();
        let f = find_or_make_parts(&lib, &t, &exclude).unwrap();
        assert_eq!(f.parts.themes, themes);
        assert_ne!(f.parts.presentations, bin);
        assert!(!sets_brief(&lib).unwrap()[&bin].is_part());
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn two_sets_marked_as_one_part_settle_on_the_lowest_id() {
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let f = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        // Another campus made its own "Themes" before the two synced.
        let other = lib
            .local_request(
                json!({"op": "set_make", "name": "Themes", "parent": t, "holder": HOLDER}),
            )
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        lib.local_request(
            json!({"op": "set_entry_make", "set": other, "holder": HOLDER,
                                 "kind": PART_KIND, "name": "Themes",
                                 "data": Part::Themes.marker_data("")}),
        )
        .unwrap();
        let g = find_or_make_parts(&lib, &t, &BTreeSet::new()).unwrap();
        let low = std::cmp::min(f.parts.themes.clone(), other.clone());
        let high = std::cmp::max(f.parts.themes.clone(), other);
        assert_eq!(g.parts.themes, low);
        assert_eq!(g.duplicates, vec![(Part::Themes, high)]);
        assert_eq!(g.made, 0);
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_entry_and_its_file_are_made_changed_and_replaced_in_one_call_each() {
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let parts = find_or_make_parts(&lib, &t, &BTreeSet::new())
            .unwrap()
            .parts;
        let set = parts.of(Part::Presentations).to_string();
        let file = presentation(P1, "Invented Song");
        let w = ContentWrite::of(&file, "0011223344556677", "Example Collection", None).unwrap();
        assert_eq!(w.file_name, "Invented Song (11111111).json");
        assert_eq!(w.library_folder, "Example Collection/Vesper/Presentations");
        let e = make_entry(&lib, &set, &w).unwrap();
        assert_eq!(e.entry_kind(), Some(EntryKind::Presentation));
        assert_eq!(e.name, "Invented Song");
        let item = e.item.clone().expect("the entry names its content item");
        let d = e.content_data().unwrap();
        assert_eq!((d.id.as_str(), d.rev.as_str()), (P1, "0011223344556677"));
        // The item holds the file's bytes.
        let srv = lib.server().unwrap();
        let it = srv.item(&item).unwrap();
        assert_eq!(it.sha256.as_deref(), Some(d.sha256.as_str()));
        assert_eq!(std::fs::read(srv.path_of(&item).unwrap()).unwrap(), w.bytes);
        // Listed (never the marker).
        let listed = list_part(&lib, &parts, Part::Presentations).unwrap();
        assert_eq!(
            listed.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            vec![e.id.as_str()]
        );
        // Changed against its revision: the same item, new bytes.
        let renamed = presentation(P1, "Invented Song (Second Draft)");
        let w2 =
            ContentWrite::of(&renamed, "8899aabbccddeeff", "Example Collection", None).unwrap();
        let e2 = change_entry(&lib, &set, &e.id, e.rev, false, &w2).unwrap();
        assert_eq!(e2.item.as_deref(), Some(item.as_str()));
        assert!(e2.rev > e.rev);
        assert_eq!(e2.name, "Invented Song (Second Draft)");
        assert_eq!(
            std::fs::read(srv.path_of(&item).unwrap()).unwrap(),
            w2.bytes
        );
        // Against the old revision: changed elsewhere, with the entry as it is now.
        let stale = change_entry(&lib, &set, &e.id, e.rev, false, &w).unwrap_err();
        assert!(
            matches!(stale, ContentSetError::ChangedElsewhere(_)),
            "{stale:?}"
        );
        assert_eq!(stale.entry_now().map(|x| x.rev), Some(e2.rev));
        // Overwrite: taken.
        assert!(change_entry(&lib, &set, &e.id, e.rev, true, &w).is_ok());
        // The item's bytes replaced, its id kept; a stale item revision refused.
        let before = srv.item(&item).unwrap();
        let third = presentation(P1, "Invented Song").encode();
        let mut third = third;
        third.extend_from_slice(b" ");
        let now = replace_content(&lib, &item, &third, Some(before.rev), false).unwrap();
        assert_eq!(now.id, item);
        assert!(now.rev > before.rev);
        let stale = replace_content(&lib, &item, &w.bytes, Some(before.rev), false).unwrap_err();
        assert!(
            matches!(stale, ContentSetError::ChangedElsewhere(_)),
            "{stale:?}"
        );
        // By id, with one that isn't an entry.
        let by = entries_by_id(&lib, &[e.id.clone(), "0123456789abcdef".into()]).unwrap();
        assert_eq!(by.entries.len(), 1);
        assert_eq!(by.entries[0].set.as_deref(), Some(set.as_str()));
        assert_eq!(by.missing, vec!["0123456789abcdef".to_string()]);
        // Deleted here only.
        let gone = delete_entries(&lib, &set, std::slice::from_ref(&e.id), false, false).unwrap();
        assert_eq!(gone.deleted, vec![e.id.clone()]);
        assert!(
            list_part(&lib, &parts, Part::Presentations)
                .unwrap()
                .is_empty()
        );
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn library_content_is_written_without_an_order_or_a_place() {
        let w = ContentWrite::of(
            &presentation(P2, "Ordered Nowhere"),
            "0",
            "C",
            Some("f1".into()),
        )
        .unwrap();
        let make = w.make_request("s1");
        let change = w.change_request("s1", "e1", 3, false);
        for v in [&make, &change] {
            assert!(v.get("at").is_none() && v.get("order").is_none(), "{v}");
            assert_eq!(v["holder"], HOLDER);
        }
        assert_eq!(make["folder"], "f1");
        assert!(change.get("folder").is_none(), "a change never moves it");
        assert_eq!(change["rev"], 3);
        let b64 = make["content"]["base64"].as_str().unwrap();
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap(),
            w.bytes
        );
    }

    #[test]
    fn big_content_goes_from_a_file_and_documents_without_names_are_refused() {
        let big = ContentFile::of(
            ContentFormat::Theme,
            &json!({"id": P1, "name": "Huge Example", "pad": "x".repeat(MAX_INLINE_BYTES)}),
            BTreeMap::new(),
        )
        .unwrap();
        let w = ContentWrite::of(&big, "0", "C", None).unwrap();
        assert!(w.is_big(), "past what goes inline: from a file on the host");
        let unnamed = ContentFile::of(
            ContentFormat::Playlist,
            &json!({"id": P1, "name": ""}),
            BTreeMap::new(),
        )
        .unwrap();
        assert!(matches!(
            ContentWrite::of(&unnamed, "0", "C", None),
            Err(ContentSetError::File(ContentFileError::Name(_)))
        ));
        let no_id = ContentFile::of(
            ContentFormat::Playlist,
            &json!({"name": "No Id"}),
            BTreeMap::new(),
        )
        .unwrap();
        assert!(ContentWrite::of(&no_id, "0", "C", None).is_err());
    }

    /// A big content file: the entry and its item in one call from a file on the host; a
    /// change keeps the item's id (its bytes replaced).
    #[test]
    fn a_big_content_file_is_made_and_changed_through_its_item() {
        let (dir, lib) = library();
        let set = top(&lib, "Big Example");
        let file = |pad: &str| {
            ContentFile::of(
                ContentFormat::Theme,
                &json!({"id": P1, "name": "Huge Example", "pad": pad.repeat(MAX_INLINE_BYTES)}),
                BTreeMap::new(),
            )
            .unwrap()
        };
        let w = ContentWrite::of(&file("x"), "1", "C", None).unwrap();
        assert!(w.is_big());
        let e = make_entry(&lib, &set, &w).unwrap();
        let item = e.item.clone().unwrap();
        let srv = lib.server().unwrap();
        let bytes = std::fs::read(srv.path_of(&item).unwrap()).unwrap();
        assert_eq!(sha256_hex(&bytes), w.sha256());
        let w2 = ContentWrite::of(&file("y"), "2", "C", None).unwrap();
        let e2 = change_entry(&lib, &set, &e.id, e.rev, false, &w2).unwrap();
        assert_eq!(
            e2.item.as_deref(),
            Some(item.as_str()),
            "the item keeps its id"
        );
        let bytes = std::fs::read(srv.path_of(&item).unwrap()).unwrap();
        assert_eq!(sha256_hex(&bytes), w2.sha256());
        // Against a revision it no longer has: changed elsewhere.
        assert!(matches!(
            change_entry(&lib, &set, &e.id, e.rev, false, &w),
            Err(ContentSetError::ChangedElsewhere(_))
        ));
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn entry_ids_go_in_pages_each_once() {
        let ids: Vec<String> = (0..7).map(|n| format!("{n:016x}")).collect();
        let mut twice = ids.clone();
        twice.extend(ids.iter().take(2).cloned());
        let p = pages(&twice, 3);
        assert_eq!(p.iter().map(Vec::len).collect::<Vec<_>>(), vec![3, 3, 1]);
        assert_eq!(p.concat(), ids);
        assert!(pages(&[], 3).is_empty());
    }

    #[test]
    fn set_events_are_read_with_bare_ids_or_objects() {
        // Beta71's shape.
        let e = SetEvent::from_json(&json!({
            "seq": 41, "kind": "set_changed", "id": "aaaaaaaaaaaaaaaa", "set": "aaaaaaaaaaaaaaaa",
            "what": "entries", "rev": 9,
            "added": [{"id": "e1", "rev": 1}], "changed": [{"id": "e2", "rev": 4}],
            "removed": ["e3"],
            "conflicts": [{"id": "e4", "conflict_of": "e2", "conflict_by": {"campus": "c2", "name": "North"}}]
        }))
        .unwrap();
        assert_eq!(
            (e.set.as_str(), e.rev, e.seq, e.more),
            ("aaaaaaaaaaaaaaaa", Some(9), Some(41), false)
        );
        let SetChange::Entries {
            added,
            changed,
            removed,
            conflicts,
            ..
        } = &e.change
        else {
            panic!("{e:?}")
        };
        assert_eq!(
            added,
            &vec![EntryRev {
                id: "e1".into(),
                rev: Some(1)
            }]
        );
        assert_eq!(changed[0].rev, Some(4));
        assert_eq!(removed, &vec!["e3".to_string()]);
        assert_eq!(conflicts[0].conflict_of.as_deref(), Some("e2"));
        assert_eq!(
            conflicts[0].conflict_by,
            Some(CampusRef {
                campus: "c2".into(),
                name: Some("North".into()),
                at: None,
            })
        );
        // Beta70's miss: bare ids in added and conflicts; split over several events.
        let e = SetEvent::from_change(
            "set_changed",
            "bbbbbbbbbbbbbbbb",
            Some(&json!({"what": "entries", "rev": 3, "added": ["e5"], "conflicts": ["e6"], "more": true})),
        )
        .unwrap();
        assert!(e.more);
        let SetChange::Entries {
            added, conflicts, ..
        } = &e.change
        else {
            panic!()
        };
        assert_eq!(
            added,
            &vec![EntryRev {
                id: "e5".into(),
                rev: None
            }]
        );
        assert_eq!(
            conflicts[0],
            Conflict {
                id: "e6".into(),
                conflict_of: None,
                conflict_by: None
            }
        );
        // Layout, with an order replaced from another campus.
        let e = SetEvent::from_change(
            "set_changed",
            "cccccccccccccccc",
            Some(&json!({"what": "layout", "rev": 5, "moved": ["e1"],
                         "folders": {"added": ["f1"], "removed": ["f2"]},
                         "replaced": {"at": 7, "by": {"campus": "c2", "name": null}, "folder": ""}})),
        )
        .unwrap();
        let SetChange::Layout {
            moved,
            folders_added,
            folders_removed,
            replaced,
            ..
        } = &e.change
        else {
            panic!()
        };
        assert_eq!(
            (moved.len(), folders_added.len(), folders_removed.len()),
            (1, 1, 1)
        );
        assert_eq!(replaced.as_ref().unwrap().at, Some(7));
        // The rest.
        for (what, want) in [
            ("synced", SetChange::Synced),
            ("made", SetChange::Made),
            ("deleted", SetChange::Deleted),
            ("renamed", SetChange::Other("renamed".into())),
        ] {
            let e = SetEvent::from_change(
                "set_changed",
                "dddddddddddddddd",
                Some(&json!({"what": what})),
            )
            .unwrap();
            assert_eq!(e.change, want);
        }
        let e = SetEvent::from_change(
            "deleted_elsewhere",
            "eeeeeeeeeeeeeeee",
            Some(&json!({"ids": ["e7"], "by": {"campus": "c3", "name": "East"}})),
        )
        .unwrap();
        assert!(
            matches!(&e.change, SetChange::DeletedElsewhere { ids, by: Some(_) } if ids == &vec!["e7".to_string()])
        );
        // Not a set's event.
        assert!(SetEvent::from_change("added", "0123456789abcdef", None).is_none());
    }

    #[test]
    fn pending_gathers_what_to_read_back() {
        let ev = |d: Value| SetEvent::from_change("set_changed", "s1", Some(&d)).unwrap();
        let mut p = Pending::default();
        assert!(p.is_empty());
        p.take(&ev(
            json!({"what": "entries", "seq": 1, "added": [{"id": "e1", "rev": 1}]}),
        ));
        p.take(&ev(json!({"what": "entries", "seq": 3, "changed": [{"id": "e1", "rev": 2}], "conflicts": [{"id": "e2", "conflict_of": "e9"}]})));
        p.take(&ev(json!({"what": "entries", "seq": 2, "removed": ["e3"]})));
        p.take(&ev(json!({"what": "layout", "seq": 4, "moved": ["e1"]})));
        assert_eq!(p.fetch.get("e1"), Some(&Some(2)));
        assert!(p.fetch.contains_key("e2") && p.fetch.contains_key("e9"));
        assert_eq!(p.removed.get("e3").map(String::as_str), Some("s1"));
        assert!(p.conflicts.contains_key("e2"));
        assert!(p.layout.contains("s1"));
        assert_eq!(p.seq, Some(4));
        // Removed after: not fetched; added again after a removal: fetched.
        p.take(&ev(json!({"what": "entries", "removed": ["e1"]})));
        assert!(!p.fetch.contains_key("e1") && p.removed.contains_key("e1"));
        p.take(&ev(json!({"what": "entries", "added": ["e1"]})));
        assert!(p.fetch.contains_key("e1") && !p.removed.contains_key("e1"));
        p.take(&ev(json!({"what": "made"})));
        assert!(p.reread.contains("s1"));
    }

    #[test]
    fn catching_up_reads_events_or_a_reset() {
        assert_eq!(
            read_catch_up(&json!({"reset": true, "seq": 12})).unwrap(),
            CatchUp::Reset { seq: 12 }
        );
        let c = read_catch_up(&json!({"seq": 5, "events": [
            {"seq": 5, "kind": "set_changed", "id": "s1", "set": "s1", "what": "entries", "rev": 2, "added": ["e1"]}
        ]}))
        .unwrap();
        let CatchUp::Events { events, seq } = c else {
            panic!()
        };
        assert_eq!((events.len(), seq), (1, 5));
        assert!(read_catch_up(&json!({})).is_err());
        // Against a library: an entry made shows in the catch-up of its set.
        let (dir, lib) = library();
        let t = top(&lib, "Example Collection");
        let parts = find_or_make_parts(&lib, &t, &BTreeSet::new())
            .unwrap()
            .parts;
        let set = parts.of(Part::Themes).to_string();
        let theme = ContentFile::of(
            ContentFormat::Theme,
            &json!({"id": P2, "name": "Plain Example", "slides": []}),
            BTreeMap::new(),
        )
        .unwrap();
        let e = make_entry(
            &lib,
            &set,
            &ContentWrite::of(&theme, "0", "Example Collection", None).unwrap(),
        )
        .unwrap();
        let CatchUp::Events { events, .. } = catch_up(&lib, 0, Some(&set)).unwrap() else {
            panic!("no reset expected")
        };
        let mut p = Pending::default();
        for ev in &events {
            assert_eq!(ev.set, set);
            p.take(ev);
        }
        assert!(p.fetch.contains_key(&e.id), "{events:?}");
        lib.stop();
        std::fs::remove_dir_all(&dir).ok();
    }
}

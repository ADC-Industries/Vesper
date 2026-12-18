//! Editing timers, messages, props, stage layouts, clear groups and macros (`/api/v1/timers`,
//! `/messages`, `/props`, `/stage-layouts`, `/clear-groups`, `/macros`).
//!
//! The same rules as screens ([`crate::config`]): every change is **planned** against the
//! current data without side effects, `If-Match` revisions are content hashes, a mismatch is
//! `409` with the current entry, validation errors are `400` with a field, writes are atomic
//! and never replace a document from a newer schema. The Codex writer ([`crate::codex::writer`])
//! persists the plan, has the show actor swap in the new data
//! ([`ShowData::with_show_docs`](crate::data::ShowData::with_show_docs)) and drop what was
//! deleted from the show state (a running timer, a prop or message on screen), and sends
//! `documentChanged`.
//!
//! - **Create** (`POST`) takes a partial document: the ID, a name ("Timer 3"), a sort key
//!   (last) and defaults are filled in. A new timer without a kind counts down 5 minutes. A new
//!   prop takes `fromSlide: {presentation, slide}` to copy that slide's elements (fresh IDs,
//!   no actions) on its presentation's canvas size; otherwise it is blank, on the show's
//!   default canvas size.
//! - **Props in the Edit view:** a prop is edited like a one-slide presentation. Its
//!   **document** ([`prop_document`]) wraps it: a presentation with the prop's ID, name and
//!   canvas size, one section (the prop's ID) holding the prop's slide. Presentation edit ops
//!   apply to that wrapper ([`DocOp::EditProp`]); ops that add, delete, move or split slides
//!   and sections, arrangements and slide actions are refused (`400`).
//! - **Stage layouts** are edited the same way ([`stage_layout_document`],
//!   [`DocOp::EditStageLayout`]). A new layout takes `template` (`currentNext`,
//!   `lyricsClockTimer`, `notes`, `musician`; see [`crate::stage::Template`]) to start from a built-in
//!   template; otherwise it is blank, 1920 × 1080. Deleting a layout that a screen shows makes
//!   the screen fall back to its default (see [`crate::stage`]).
//! - **Clear groups** ("Clear All"): a name, what each clears in order (`targets`), an icon
//!   name and a tint. A new one without targets clears everything; a group slide actions name
//!   that is deleted leaves those actions doing nothing.
//! - **Macros**: a name, a colour, an icon name, the macro collections it is in (names), its
//!   actions in order ([`check_action`], as slide actions), whether it runs at start. A new one
//!   has no actions; a macro that actions name and that is deleted leaves those actions doing
//!   nothing.
//! - **Transept's scenes and titles** (`/transept-scenes`, `/transept-titles`): documents of
//!   the collection that every box's Transept shows ([`crate::transept`]). Checked as
//!   documents only ([`crate::transept::check_scene_doc`]): a layer may name a camera or an
//!   input this box doesn't have (it shows "input missing" until one exists). Transept's own
//!   routes (`/transept/scenes`, `/transept/inputs`) check them against the box first and
//!   write them through here.

use crate::config::{
    ConfigError, body_object, check_name, check_revision, decode, not_found, put, revision,
};
use crate::data::CollectionContent;
#[cfg(test)]
use crate::data::ShowData;
use crate::store::DocWrite;
use model::{
    ActionKind, ClearGroup, ClearLayer, Document, DocumentKind, Macro, Message, MessageTokenKind,
    Presentation, PresentationId, Prop, PropId, Section, SectionId, Size, Slide, StageLayout,
    StageLayoutId, Timer, TimerKind, sort_key_between,
};
use protocol::{
    ApiError, ClearGroupEntry, DocumentChange, EditConflict, ErrorCode, MacroEntry, MessageEntry,
    PresentationEdit, PresentationEditResult, PresentationOp, PropEntry, SlideRef,
    StageLayoutEntry, TimerEntry, TranseptSceneDoc, TranseptSceneEntry, TranseptTitleDoc,
    TranseptTitleEntry,
};
use serde_json::Value;

/// The kind of show document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    /// Timers.
    Timer,
    /// Messages.
    Message,
    /// Props.
    Prop,
    /// Stage layouts.
    StageLayout,
    /// Clear groups.
    ClearGroup,
    /// Macros.
    Macro,
    /// Transept's scenes.
    TranseptScene,
    /// Transept's titles.
    TranseptTitle,
}

impl DocKind {
    fn label(self) -> &'static str {
        match self {
            DocKind::Timer => "timer",
            DocKind::Message => "message",
            DocKind::Prop => "prop",
            DocKind::StageLayout => "stage layout",
            DocKind::ClearGroup => "clear group",
            DocKind::Macro => "macro",
            DocKind::TranseptScene => "Transept scene",
            DocKind::TranseptTitle => "Transept title",
        }
    }

    /// The document kind.
    pub fn kind(self) -> DocumentKind {
        match self {
            DocKind::Timer => DocumentKind::Timer,
            DocKind::Message => DocumentKind::Message,
            DocKind::Prop => DocumentKind::Prop,
            DocKind::StageLayout => DocumentKind::StageLayout,
            DocKind::ClearGroup => DocumentKind::ClearGroup,
            DocKind::Macro => DocumentKind::Macro,
            DocKind::TranseptScene => DocumentKind::TranseptScene,
            DocKind::TranseptTitle => DocumentKind::TranseptTitle,
        }
    }
}

/// A change.
#[derive(Clone, Debug)]
pub enum DocOp {
    /// `POST /<kind>s` (partial JSON).
    Create(DocKind, Value),
    /// `PUT /<kind>s/{id}` (full JSON).
    Update {
        /// Kind.
        kind: DocKind,
        /// Document.
        id: uuid::Uuid,
        /// Body.
        body: Value,
        /// `If-Match`.
        if_match: Option<String>,
    },
    /// `DELETE /<kind>s/{id}`.
    Delete {
        /// Kind.
        kind: DocKind,
        /// Document.
        id: uuid::Uuid,
        /// `If-Match`.
        if_match: Option<String>,
    },
    /// `POST /props/{id}/edits`.
    EditProp(PropId, PresentationEdit),
    /// `POST /stage-layouts/{id}/edits`.
    EditStageLayout(StageLayoutId, PresentationEdit),
}

/// What a change answers.
#[derive(Clone, Debug)]
pub enum DocResult {
    /// A created / updated timer.
    Timer(TimerEntry),
    /// A created / updated message.
    Message(MessageEntry),
    /// A created / updated prop.
    Prop(Box<PropEntry>),
    /// A prop or stage layout edit.
    PropEdit(PresentationEditResult),
    /// A created / updated stage layout.
    StageLayout(Box<StageLayoutEntry>),
    /// A created / updated clear group.
    ClearGroup(Box<ClearGroupEntry>),
    /// A created / updated macro.
    Macro(Box<MacroEntry>),
    /// A created / updated Transept scene.
    TranseptScene(Box<TranseptSceneEntry>),
    /// A created / updated Transept title.
    TranseptTitle(Box<TranseptTitleEntry>),
    /// Deleted.
    Deleted,
}

/// A validated change.
#[derive(Debug)]
pub struct DocPlan {
    /// New timer list (when it changed).
    pub timers: Option<Vec<Timer>>,
    /// New prop list.
    pub props: Option<Vec<Prop>>,
    /// New message list.
    pub messages: Option<Vec<Message>>,
    /// New stage layout list.
    pub stage_layouts: Option<Vec<StageLayout>>,
    /// New clear group list.
    pub clear_groups: Option<Vec<ClearGroup>>,
    /// New macro list.
    pub macros: Option<Vec<Macro>>,
    /// New list of Transept's scenes.
    pub transept_scenes: Option<Vec<TranseptSceneDoc>>,
    /// New list of Transept's titles.
    pub transept_titles: Option<Vec<TranseptTitleDoc>>,
    /// Writes.
    pub writes: Vec<DocWrite>,
    /// `documentChanged` events: kind, ID, change, new revision.
    pub changes: Vec<(DocumentKind, uuid::Uuid, DocumentChange, Option<String>)>,
    /// `ops` for prop edits.
    pub ops: Option<Vec<PresentationOp>>,
    /// The answer.
    pub result: DocResult,
}

fn entry_value<T: serde::Serialize>(doc: &T) -> Value {
    let mut v = serde_json::to_value(doc).unwrap_or_default();
    if let Value::Object(m) = &mut v {
        m.insert("revision".into(), Value::String(revision(doc)));
    }
    v
}

/// A timer with its revision.
pub fn timer_entry(t: &Timer) -> TimerEntry {
    TimerEntry {
        revision: revision(t),
        timer: t.clone(),
    }
}

/// A message with its revision.
pub fn message_entry(m: &Message) -> MessageEntry {
    MessageEntry {
        revision: revision(m),
        message: m.clone(),
    }
}

/// Now, as the documents' times (RFC 3339 UTC).
fn now() -> String {
    crate::auth::rfc3339(std::time::SystemTime::now(), true)
}

/// A prop with its revision.
pub fn prop_entry(p: &Prop) -> PropEntry {
    PropEntry {
        revision: revision(p),
        prop: p.clone(),
    }
}

/// A stage layout with its revision.
pub fn stage_layout_entry(l: &StageLayout) -> StageLayoutEntry {
    StageLayoutEntry {
        revision: revision(l),
        layout: l.clone(),
    }
}

/// A clear group with its revision.
pub fn clear_group_entry(g: &ClearGroup) -> ClearGroupEntry {
    ClearGroupEntry {
        revision: revision(g),
        group: g.clone(),
    }
}

/// Macros in their list order (`GET /macros`, startup macros): sort key, then name ignoring
/// case, then ID.
pub fn macro_order(macros: &mut [&Macro]) {
    macros.sort_by_cached_key(|m| (m.sort_key.clone(), m.name.to_lowercase(), m.id.0));
}

/// A macro with its revision.
pub fn macro_entry(m: &Macro) -> MacroEntry {
    MacroEntry {
        revision: revision(m),
        r#macro: m.clone(),
    }
}

/// A Transept scene with its revision.
pub fn transept_scene_entry(s: &TranseptSceneDoc) -> TranseptSceneEntry {
    TranseptSceneEntry {
        revision: revision(s),
        scene: s.clone(),
    }
}

/// A Transept title with its revision.
pub fn transept_title_entry(t: &TranseptTitleDoc) -> TranseptTitleEntry {
    TranseptTitleEntry {
        revision: revision(t),
        title: t.clone(),
    }
}

/// What the plan needs of Transept's two document kinds.
trait TranseptDoc:
    Document + Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned
{
    const WHAT: &'static str;
    const BASE: &'static str;
    fn name(&self) -> &str;
    fn sort_key(&self) -> &str;
    fn set_id(&mut self, id: uuid::Uuid);
    fn set_sort_key(&mut self, key: String);
    fn check(&mut self) -> Result<(), ApiError>;
}

impl TranseptDoc for TranseptSceneDoc {
    const WHAT: &'static str = "Transept scene";
    const BASE: &'static str = "Scene";
    fn name(&self) -> &str {
        &self.name
    }
    fn sort_key(&self) -> &str {
        &self.sort_key
    }
    fn set_id(&mut self, id: uuid::Uuid) {
        self.id = id.to_string();
    }
    fn set_sort_key(&mut self, key: String) {
        self.sort_key = key;
    }
    fn check(&mut self) -> Result<(), ApiError> {
        crate::transept::check_scene_doc(self)
    }
}

impl TranseptDoc for TranseptTitleDoc {
    const WHAT: &'static str = "Transept title";
    const BASE: &'static str = "Title";
    fn name(&self) -> &str {
        &self.name
    }
    fn sort_key(&self) -> &str {
        &self.sort_key
    }
    fn set_id(&mut self, id: uuid::Uuid) {
        self.id = id.to_string();
    }
    fn set_sort_key(&mut self, key: String) {
        self.sort_key = key;
    }
    fn check(&mut self) -> Result<(), ApiError> {
        crate::transept::check_title_doc(self)
    }
}

/// A new Transept document in `list` (a name and the last place filled in).
fn create_transept<T: TranseptDoc>(
    list: &mut Vec<T>,
    mut m: serde_json::Map<String, Value>,
    writes: &mut Vec<DocWrite>,
    changes: &mut Vec<(DocumentKind, uuid::Uuid, DocumentChange, Option<String>)>,
) -> Result<T, ConfigError> {
    let id = new_id(&m, |id| list.iter().any(|x| x.id() == id), T::WHAT)?;
    if !m.contains_key("name") {
        m.insert("name".into(), next_name(list, |x| x.name(), T::BASE).into());
    }
    let mut x: T = decode(m, id, T::WHAT)?;
    x.set_id(id);
    if x.sort_key().is_empty() {
        x.set_sort_key(last_key(list.iter().map(|x| x.sort_key())));
    }
    x.check()?;
    writes.push(put(&x)?);
    changes.push((T::KIND, id, DocumentChange::Added, Some(revision(&x))));
    list.push(x.clone());
    Ok(x)
}

/// A Transept document replaced whole (`If-Match` checked; its place kept unless given).
/// `None` when nothing changed.
fn update_transept<T: TranseptDoc>(
    list: &mut [T],
    id: uuid::Uuid,
    body: Value,
    if_match: &Option<String>,
    writes: &mut Vec<DocWrite>,
    changes: &mut Vec<(DocumentKind, uuid::Uuid, DocumentChange, Option<String>)>,
) -> Result<(T, bool), ConfigError> {
    let i = list.iter().position(|x| x.id() == id);
    let what = format!("this {}", T::WHAT);
    check_revision(i.map(|i| &list[i]), entry_value, if_match, &what)?;
    let i = i.ok_or_else(|| not_found(T::WHAT, id))?;
    let mut x: T = decode(body_object(body)?, id, T::WHAT)?;
    x.set_id(id);
    if x.sort_key().is_empty() {
        x.set_sort_key(list[i].sort_key().to_string());
    }
    x.check()?;
    if x == list[i] {
        return Ok((x, false));
    }
    writes.push(put(&x)?);
    changes.push((T::KIND, id, DocumentChange::Changed, Some(revision(&x))));
    list[i] = x.clone();
    Ok((x, true))
}

/// A Transept document deleted (`If-Match` checked).
fn delete_transept<T: TranseptDoc>(
    list: &mut Vec<T>,
    id: uuid::Uuid,
    if_match: &Option<String>,
    writes: &mut Vec<DocWrite>,
) -> Result<(), ConfigError> {
    let cur = list.iter().find(|x| x.id() == id);
    check_revision(cur, entry_value, if_match, &format!("this {}", T::WHAT))?;
    cur.ok_or_else(|| not_found(T::WHAT, id))?;
    writes.push(DocWrite::delete::<T>(id));
    list.retain(|x| x.id() != id);
    Ok(())
}

fn next_name<T>(list: &[T], name: impl Fn(&T) -> &str, base: &str) -> String {
    (1..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !list.iter().any(|x| name(x).eq_ignore_ascii_case(n)))
        .expect("a free name")
}

fn bad_field(field: &str, msg: impl Into<String>) -> ConfigError {
    ApiError::invalid(field, msg).into()
}

/// Longest timer duration / start value, seconds (99 hours).
pub const MAX_TIMER_SECONDS: f64 = 99.0 * 3600.0;

fn validate_timer(t: &Timer) -> Result<(), ConfigError> {
    check_name(&t.name, "timer")?;
    let ok = |v: f64| v.is_finite() && (0.0..=MAX_TIMER_SECONDS).contains(&v);
    match t.kind {
        TimerKind::Countdown { seconds } if !ok(seconds) => Err(bad_field(
            "kind.seconds",
            "a countdown runs 0 seconds to 99 hours",
        )),
        TimerKind::CountdownToTime {
            seconds_after_midnight,
            ..
        } if !(seconds_after_midnight.is_finite()
            && (0.0..crate::timers::DAY).contains(&seconds_after_midnight)) =>
        {
            Err(bad_field(
                "kind.secondsAfterMidnight",
                "the time of day must be 0 – 86399 seconds after midnight",
            ))
        }
        TimerKind::Elapsed { start, end } => {
            if start.is_some_and(|s| !ok(s)) {
                return Err(bad_field("kind.start", "start must be 0 to 99 hours"));
            }
            if let Some(e) = end
                && (!ok(e) || e < start.unwrap_or(0.0))
            {
                return Err(bad_field(
                    "kind.end",
                    "the end must be after the start (at most 99 hours)",
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn validate_message(m: &Message) -> Result<(), ConfigError> {
    check_name(&m.name, "message")?;
    for (i, t) in m.tokens.iter().enumerate() {
        // Names may have inner spaces (`Child Number`): the importer keeps them as written and
        // the live replacement matches `${name}` literally. Oriel declares them the same way.
        let n = t.name.as_str();
        if n.is_empty() || n.trim() != n || n.contains(['{', '}', '$']) {
            return Err(bad_field(
                "tokens",
                format!(
                    "token names can't be empty, start or end with a space, or use {{, }} or $ ({:?})",
                    t.name
                ),
            ));
        }
        if m.tokens[..i].iter().any(|o| o.name == t.name) {
            return Err(bad_field(
                "tokens",
                format!("token {:?} is listed twice", t.name),
            ));
        }
        if matches!(t.kind, MessageTokenKind::Unknown) {
            return Err(bad_field("tokens", "unknown token kind"));
        }
    }
    Ok(())
}

fn validate_prop(p: &Prop) -> Result<(), ConfigError> {
    check_name(&p.name, "prop")?;
    crate::config::check_size(p.size.width, p.size.height, "size")?;
    Ok(())
}

fn validate_stage_layout(l: &StageLayout) -> Result<(), ConfigError> {
    check_name(&l.name, "stage layout")?;
    crate::config::check_size(l.size.width, l.size.height, "size")?;
    Ok(())
}

/// Most targets of a clear group.
pub const MAX_CLEAR_TARGETS: usize = 32;

fn validate_clear_group(g: &ClearGroup) -> Result<(), ConfigError> {
    check_name(&g.name, "clear group")?;
    if g.targets.len() > MAX_CLEAR_TARGETS {
        return Err(bad_field(
            "targets",
            format!("a clear group clears at most {MAX_CLEAR_TARGETS} things"),
        ));
    }
    if g.targets.iter().any(|t| t.layer == ClearLayer::Unknown) {
        return Err(bad_field("targets", "unknown layer"));
    }
    for (i, t) in g.targets.iter().enumerate() {
        if g.targets[..i].contains(t) {
            return Err(bad_field("targets", "a target is listed twice"));
        }
    }
    if let Some(icon) = &g.icon
        && (icon.trim().is_empty() || icon.len() > 40)
    {
        return Err(bad_field("icon", "an icon name is 1–40 characters"));
    }
    if let Some(c) = g.tint
        && [c.r, c.g, c.b, c.a]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err(bad_field(
            "tint",
            "colour components must be between 0 and 1",
        ));
    }
    Ok(())
}

/// Most actions of a macro.
pub const MAX_MACRO_ACTIONS: usize = 64;
/// Most collections a macro is in.
pub const MAX_MACRO_COLLECTIONS: usize = 32;

fn check_color(c: Option<model::Color>, field: &str) -> Result<(), ConfigError> {
    if let Some(c) = c
        && [c.r, c.g, c.b, c.a]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err(bad_field(
            field,
            "colour components must be between 0 and 1",
        ));
    }
    Ok(())
}

/// Earlier stored copies of a document, by kind and ID (JSON, as stored), newest first: the
/// Codex's kept history versions and trash entries of that document ([`Stored`]). Lazy: a
/// copy is read only when the iterator gets to it, and only when an action fails a check.
pub type Earlier<'a> = &'a dyn Fn(DocumentKind, uuid::Uuid) -> Copies<'a>;

/// A document's earlier stored copies, read one by one ([`Earlier`]).
pub type Copies<'a> = Box<dyn Iterator<Item = Value> + 'a>;

/// No earlier copies (every action that isn't in the document now is new).
pub fn no_earlier<'a>(_: DocumentKind, _: uuid::Uuid) -> Copies<'a> {
    Box::new(std::iter::empty())
}

/// The actions a stored document (JSON) holds: a presentation's slides', a macro's.
pub fn actions_of(kind: DocumentKind, v: &Value) -> Vec<model::SlideAction> {
    let read = |list: Option<&Value>| -> Vec<model::SlideAction> {
        list.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| serde_json::from_value(a.clone()).ok())
            .collect()
    };
    match kind {
        DocumentKind::Macro => read(v.get("actions")),
        DocumentKind::Presentation => v
            .get("sections")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|s| s.get("slides").and_then(Value::as_array))
            .flatten()
            .flat_map(|s| read(s.get("actions")))
            .collect(),
        _ => Vec::new(),
    }
}

/// The same action, its ID aside (a duplicated slide's actions get new IDs).
pub fn same_action(a: &model::SlideAction, b: &model::SlideAction) -> bool {
    a.enabled == b.enabled
        && a.name == b.name
        && a.delay.to_bits() == b.delay.to_bits()
        && a.kind == b.kind
        && a.import == b.import
}

/// What a document being written already stores, for the rule on its actions: **only an
/// action that is new or changed is checked** ([`check_action`]). An action the document
/// stores as it is (its ID aside: a duplicated slide's actions get new IDs) is kept, even one
/// that fails a check added later (an address of this machine, a delay out of range from an
/// older import): editing, duplicating, theming or moving a slide never refuses what was
/// already there. "Stored" is the document's own current copy (`now`), or else one of its
/// earlier stored copies (`earlier`, read once, only when an action fails a check: the Codex's
/// kept history versions and trash entries of the same document), so a document or slide
/// recreated as it was (a trash restore, an undo of a delete) comes back. Nothing is shared
/// between documents: a copy in another document doesn't count. Sending checks every address
/// again.
pub struct Stored<'a> {
    now: Vec<model::SlideAction>,
    /// Earlier copies' actions not read yet, one copy at a time.
    earlier: std::cell::RefCell<Box<dyn Iterator<Item = Vec<model::SlideAction>> + 'a>>,
    /// Earlier copies' actions read so far.
    read: std::cell::RefCell<Vec<model::SlideAction>>,
}

impl<'a> Stored<'a> {
    /// The document stores `now`; `earlier` gives its earlier copies' actions, one copy at a
    /// time (read only as far as needed: to the first copy holding the action asked about).
    pub fn new<'b>(
        now: impl IntoIterator<Item = &'b model::SlideAction>,
        earlier: impl Iterator<Item = Vec<model::SlideAction>> + 'a,
    ) -> Self {
        Stored {
            now: now.into_iter().cloned().collect(),
            earlier: std::cell::RefCell::new(Box::new(earlier)),
            read: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// The document `id` of `kind`, storing `now`, with its earlier copies from `earlier`.
    pub fn of<'b>(
        now: impl IntoIterator<Item = &'b model::SlideAction>,
        kind: DocumentKind,
        id: uuid::Uuid,
        earlier: Earlier<'a>,
    ) -> Self {
        let mut copies: Option<Copies<'a>> = None;
        Stored::new(
            now,
            std::iter::from_fn(move || {
                let v = copies.get_or_insert_with(|| earlier(kind, id)).next()?;
                Some(actions_of(kind, &v))
            }),
        )
    }

    /// Nothing stored: every action is checked.
    pub fn nothing() -> Stored<'static> {
        Stored::new([], std::iter::empty())
    }

    fn holds(&self, a: &model::SlideAction) -> bool {
        if self.now.iter().any(|b| same_action(a, b))
            || self.read.borrow().iter().any(|b| same_action(a, b))
        {
            return true;
        }
        let mut earlier = self.earlier.borrow_mut();
        for copy in earlier.by_ref() {
            let found = copy.iter().any(|b| same_action(a, b));
            self.read.borrow_mut().extend(copy);
            if found {
                return true;
            }
        }
        false
    }

    /// [`check_action`] for an action to store, unless it is stored as it is.
    pub fn check(&self, a: &model::SlideAction) -> Result<(), String> {
        check_action(a).or_else(|e| if self.holds(a) { Ok(()) } else { Err(e) })
    }

    /// [`Stored::check`] for every action of a slide.
    pub fn check_slide(&self, s: &model::Slide) -> Result<(), String> {
        s.actions.iter().try_for_each(|a| self.check(a))
    }
}

/// An action as an import stores it: a delay out of 0–3600 s is clamped; a UDP / TCP
/// address that can't be read as `host:port` (one an older version saved, a leftover URL) is
/// cleared, the action and its message kept (it is skipped until an address is filled in); so
/// is an HTTP address that isn't an `http://` or `https://` URL
/// ([`crate::communication::check_http_scheme`]); an action that still fails [`check_action`] (an address of this machine, an HTTP address that
/// can't be read one way, a capture operation this version doesn't know, a message too long)
/// is left out. `None`: left out. The note says what changed (no address shown beyond
/// `host:port`, [`crate::communication::shown`]).
pub fn tidy_action(a: &model::SlideAction) -> (Option<model::SlideAction>, Option<String>) {
    let Err(_) = check_action(a) else {
        return (Some(a.clone()), None);
    };
    let mut fixed = a.clone();
    let mut notes = Vec::new();
    if !fixed.delay.is_finite() || !(0.0..=3600.0).contains(&fixed.delay) {
        fixed.delay = if fixed.delay.is_finite() {
            fixed.delay.clamp(0.0, 3600.0)
        } else {
            0.0
        };
        notes.push(format!(
            "an action's delay of {} s was set to {} s",
            a.delay, fixed.delay
        ));
    }
    if let ActionKind::Communication {
        protocol: protocol @ (model::CommProtocol::Tcp | model::CommProtocol::Udp),
        address,
        ..
    } = &mut fixed.kind
        && !crate::communication::unfinished(*protocol, address)
        && let Err(e) = crate::communication::check_socket_form(address)
    {
        address.clear();
        notes.push(format!("an action's address was cleared ({e})"));
    }
    if let ActionKind::Communication {
        protocol: model::CommProtocol::Http,
        address,
        ..
    } = &mut fixed.kind
        && !address.trim().is_empty()
        && let Err(e) = crate::communication::check_http_scheme(address)
    {
        address.clear();
        notes.push(format!("an action's address was cleared ({e})"));
    }
    match check_action(&fixed) {
        Ok(()) => (Some(fixed), (!notes.is_empty()).then(|| notes.join("; "))),
        Err(e) => (None, Some(format!("an action was left out: {e}"))),
    }
}

/// Checks an action (a macro's, or a slide's in an edit): its delay, the sizes of what it
/// sends, a communication action's address (never this machine, read one way only), a capture
/// action's operation. Its targets may be missing (it is skipped then). Writes check only new
/// or changed actions ([`Stored`]).
pub fn check_action(a: &model::SlideAction) -> Result<(), String> {
    if !a.delay.is_finite() || a.delay < 0.0 || a.delay > 3600.0 {
        return Err("an action's delay is 0 to 3600 seconds".into());
    }
    match &a.kind {
        ActionKind::Communication {
            protocol,
            address,
            message,
            ..
        } => {
            if address.len() > 2048 {
                return Err("a communication address is at most 2048 characters".into());
            }
            if message.len() > crate::communication::MAX_MESSAGE {
                return Err(format!(
                    "a communication message is at most {} bytes",
                    crate::communication::MAX_MESSAGE
                ));
            }
            crate::communication::check_message(*protocol, message)?;
            crate::communication::check_address(*protocol, address)?;
        }
        ActionKind::Capture {
            operation: model::CaptureOperation::Unknown,
        } => return Err("a capture action needs its operation".into()),
        ActionKind::Capture {
            operation:
                model::CaptureOperation::StartStream { target: Some(t) }
                | model::CaptureOperation::StopStream { target: Some(t) },
        } if t.is_empty() || t.len() > 128 => {
            return Err("a stream target ID is 1–128 characters".into());
        }
        ActionKind::CantorTrack { track, .. } if !track.is_empty() => {
            crate::cantor::tracks::check_folder(track).map_err(|e| e.message)?;
        }
        _ => {}
    }
    Ok(())
}

fn validate_macro(m: &Macro, stored: &Stored) -> Result<(), ConfigError> {
    check_name(&m.name, "macro")?;
    if let Some(icon) = &m.icon
        && (icon.trim().is_empty() || icon.len() > 40)
    {
        return Err(bad_field("icon", "an icon name is 1–40 characters"));
    }
    check_color(m.color, "color")?;
    if m.collections.len() > MAX_MACRO_COLLECTIONS {
        return Err(bad_field(
            "collections",
            format!("a macro is in at most {MAX_MACRO_COLLECTIONS} collections"),
        ));
    }
    for (i, c) in m.collections.iter().enumerate() {
        if c.trim().is_empty() || c.trim() != c || c.chars().count() > 64 {
            return Err(bad_field(
                "collections",
                "a collection name is 1–64 characters, without spaces around it",
            ));
        }
        if m.collections[..i].iter().any(|x| x.eq_ignore_ascii_case(c)) {
            return Err(bad_field("collections", "a collection is listed twice"));
        }
    }
    if m.actions.len() > MAX_MACRO_ACTIONS {
        return Err(bad_field(
            "actions",
            format!("a macro has at most {MAX_MACRO_ACTIONS} actions"),
        ));
    }
    for (i, a) in m.actions.iter().enumerate() {
        if m.actions[..i].iter().any(|x| x.id == a.id) {
            return Err(bad_field("actions", "an action ID is listed twice"));
        }
        stored.check(a).map_err(|e| bad_field("actions", e))?;
    }
    Ok(())
}

/// A macro as saved: its name and collection names trimmed.
fn tidy_macro(m: &mut Macro) {
    m.name = m.name.trim().to_string();
    for c in &mut m.collections {
        *c = c.trim().to_string();
    }
}

/// Checks a stored timer, message, prop, stage layout, clear group, macro or presentation
/// from elsewhere (a package's, before its import) as its create or update does: it must read
/// as its kind and pass that kind's checks. A macro's or presentation's actions are tidied
/// first rather than refused ([`tidy_action`]): new or changed ones only, compared with
/// `existing` (the collection's own copy it replaces, [`Stored`]). Returns what was changed.
pub fn check_document(
    kind: DocumentKind,
    v: &mut Value,
    existing: Option<&Value>,
) -> Result<Vec<String>, ConfigError> {
    fn read<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, ConfigError> {
        serde_json::from_value(v.clone())
            .map_err(|e| ApiError::invalid("document", format!("it can't be read: {e}")).into())
    }
    let stored = Stored::new(
        &existing.map(|e| actions_of(kind, e)).unwrap_or_default(),
        std::iter::empty(),
    );
    let mut notes = Vec::new();
    let mut tidy = |list: Option<&mut Value>| {
        let Some(list) = list.and_then(Value::as_array_mut) else {
            return;
        };
        list.retain_mut(|a| {
            let Ok(action) = serde_json::from_value::<model::SlideAction>(a.clone()) else {
                return true;
            };
            if stored.check(&action).is_ok() {
                return true;
            }
            let (fixed, note) = tidy_action(&action);
            notes.extend(note);
            match fixed.and_then(|f| serde_json::to_value(f).ok()) {
                Some(f) => {
                    *a = f;
                    true
                }
                None => false,
            }
        });
    };
    match kind {
        DocumentKind::Macro => tidy(v.get_mut("actions")),
        DocumentKind::Presentation => {
            for s in v
                .get_mut("sections")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                for slide in s
                    .get_mut("slides")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    tidy(slide.get_mut("actions"));
                }
            }
        }
        _ => {}
    }
    match kind {
        DocumentKind::Timer => validate_timer(&read(v)?),
        DocumentKind::Message => validate_message(&read(v)?),
        DocumentKind::Prop => validate_prop(&read(v)?),
        DocumentKind::StageLayout => validate_stage_layout(&read(v)?),
        DocumentKind::ClearGroup => validate_clear_group(&read(v)?),
        DocumentKind::Macro => validate_macro(&read(v)?, &stored),
        // Checked (and tidied: names trimmed, layers numbered) as documents, written back.
        DocumentKind::TranseptScene => {
            let mut d: TranseptSceneDoc = read(v)?;
            crate::transept::check_scene_doc(&mut d)?;
            *v = serde_json::to_value(&d).unwrap_or_default();
            Ok(())
        }
        DocumentKind::TranseptTitle => {
            let mut d: TranseptTitleDoc = read(v)?;
            crate::transept::check_title_doc(&mut d)?;
            *v = serde_json::to_value(&d).unwrap_or_default();
            Ok(())
        }
        DocumentKind::Presentation => {
            let p: Presentation = read(v)?;
            p.slides()
                .try_for_each(|s| stored.check_slide(s))
                .map_err(|e| bad_field("actions", e))
        }
        other => Err(ApiError::invalid("kind", format!("{other:?} is not a show document")).into()),
    }?;
    Ok(notes)
}

/// The ID of a create body (given or new); `409` when it exists.
fn new_id(
    m: &serde_json::Map<String, Value>,
    exists: impl Fn(uuid::Uuid) -> bool,
    what: &str,
) -> Result<uuid::Uuid, ConfigError> {
    let id = match m.get("id").and_then(Value::as_str) {
        Some(s) => s
            .parse::<uuid::Uuid>()
            .map_err(|_| ApiError::invalid("id", "id must be a UUID"))?,
        None => uuid::Uuid::new_v4(),
    };
    if exists(id) {
        return Err(
            ApiError::new(ErrorCode::Conflict, format!("{what} {id} already exists")).into(),
        );
    }
    Ok(id)
}

fn last_key<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    sort_key_between(keys.max(), None)
}

/// A one-slide presentation wrapping a prop or stage layout (see the module docs).
fn one_slide_document(id: uuid::Uuid, name: &str, size: Size, slide: &Slide) -> Presentation {
    let mut doc = Presentation::new_blank(name);
    doc.id = PresentationId::from(id);
    doc.canvas_size = size;
    doc.sections = vec![Section {
        id: SectionId::from(id),
        name: name.to_string(),
        slides: vec![slide.clone()],
        ..Section::new(name)
    }];
    doc.modified_at = None;
    doc.created_at = None;
    doc
}

/// The presentation wrapper a prop is edited through (see the module docs).
pub fn prop_document(p: &Prop) -> Presentation {
    one_slide_document(p.id.0, &p.name, p.size, &p.slide)
}

/// The presentation wrapper a stage layout is edited through (as a prop).
pub fn stage_layout_document(l: &StageLayout) -> Presentation {
    one_slide_document(l.id.0, &l.name, l.size, &l.slide)
}

/// Applies presentation edit ops to a one-slide document; returns its new name, size and
/// slide, and the edit result.
fn edit_one_slide(
    what: &str,
    rev: String,
    mut doc: Presentation,
    edit: &PresentationEdit,
) -> Result<
    (
        String,
        Size,
        Option<Slide>,
        crate::edit::Applied<PresentationOp>,
    ),
    ConfigError,
> {
    if let Some((k, op)) = edit
        .ops
        .iter()
        .enumerate()
        .find(|(_, o)| !prop_op_allowed(o))
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "edit refused (op {k}, {}): a {what} has exactly one slide and no actions",
                op.name()
            ),
        )
        .into());
    }
    let applied =
        crate::edit::apply_presentation(&mut doc, &edit.ops).map_err(|f| ConfigError {
            error: ApiError::new(f.code, f.message),
            current: serde_json::to_value(EditConflict {
                revision: Some(rev),
                op_index: f.op_index,
                slide: f.slide,
                element: f.element,
                text: f.text,
            })
            .ok(),
        })?;
    let slide = doc.sections.first().and_then(|s| s.slides.first()).cloned();
    Ok((doc.name, doc.canvas_size, slide, applied))
}

fn prop_op_allowed(op: &PresentationOp) -> bool {
    !matches!(
        op,
        PresentationOp::AddSection { .. }
            | PresentationOp::DeleteSection { .. }
            | PresentationOp::MoveSection { .. }
            | PresentationOp::AddSlide { .. }
            | PresentationOp::DeleteSlide { .. }
            | PresentationOp::MoveSlide { .. }
            | PresentationOp::DuplicateSlide { .. }
            | PresentationOp::SplitSlide { .. }
            | PresentationOp::MergeSlides { .. }
            | PresentationOp::SetArrangements { .. }
            | PresentationOp::AddSlideAction { .. }
            | PresentationOp::RemoveSlideAction { .. }
            | PresentationOp::MoveSlideAction { .. }
            | PresentationOp::SetSlideAction { .. }
    )
}

/// Plans a change of the collection `data` (no side effects). A new blank prop gets
/// `default_canvas_size` (the show settings'). `earlier` reads a macro's earlier stored copies
/// (its trash entries) for the rule on its actions ([`Stored`]).
pub fn plan(
    data: &CollectionContent,
    default_canvas_size: model::Size,
    op: DocOp,
    earlier: Earlier,
) -> Result<DocPlan, ConfigError> {
    let mut timers = (*data.timers).clone();
    let mut props = (*data.props).clone();
    let mut messages = (*data.messages).clone();
    let mut layouts = (*data.stage_layouts).clone();
    let mut groups = (*data.clear_groups).clone();
    let mut macros = (*data.macros).clone();
    let mut mc_changed = false;
    let mut tscenes = (*data.transept_scenes).clone();
    let mut ttitles = (*data.transept_titles).clone();
    let (mut ts_changed, mut tt_changed) = (false, false);
    let mut writes = Vec::new();
    let mut changes = Vec::new();
    let mut ops = None;
    let (mut t_changed, mut p_changed, mut m_changed) = (false, false, false);
    let (mut l_changed, mut g_changed) = (false, false);
    let result = match op {
        DocOp::Create(kind, body) => {
            let mut m = body_object(body)?;
            m.remove("import");
            match kind {
                DocKind::Timer => {
                    let id = new_id(&m, |id| timers.iter().any(|t| t.id.0 == id), "timer")?;
                    if !m.contains_key("name") {
                        m.insert(
                            "name".into(),
                            next_name(&timers, |t| &t.name, "Timer").into(),
                        );
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(timers.iter().map(|t| t.sort_key.as_str())).into(),
                        );
                    }
                    if !m.contains_key("kind") {
                        m.insert(
                            "kind".into(),
                            serde_json::json!({"type": "countdown", "seconds": 300.0}),
                        );
                    }
                    let mut t: Timer = decode(m, id, "timer")?;
                    t.name = t.name.trim().to_string();
                    validate_timer(&t)?;
                    writes.push(put(&t)?);
                    changes.push((
                        DocumentKind::Timer,
                        id,
                        DocumentChange::Added,
                        Some(revision(&t)),
                    ));
                    timers.push(t.clone());
                    t_changed = true;
                    DocResult::Timer(timer_entry(&t))
                }
                DocKind::Message => {
                    let id = new_id(&m, |id| messages.iter().any(|x| x.id.0 == id), "message")?;
                    if !m.contains_key("name") {
                        m.insert(
                            "name".into(),
                            next_name(&messages, |x| &x.name, "Message").into(),
                        );
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(messages.iter().map(|x| x.sort_key.as_str())).into(),
                        );
                    }
                    let mut msg: Message = decode(m, id, "message")?;
                    msg.name = msg.name.trim().to_string();
                    validate_message(&msg)?;
                    writes.push(put(&msg)?);
                    changes.push((
                        DocumentKind::Message,
                        id,
                        DocumentChange::Added,
                        Some(revision(&msg)),
                    ));
                    messages.push(msg.clone());
                    m_changed = true;
                    DocResult::Message(message_entry(&msg))
                }
                DocKind::Prop => {
                    let id = new_id(&m, |id| props.iter().any(|x| x.id.0 == id), "prop")?;
                    let from: Option<SlideRef> = match m.remove("fromSlide") {
                        None | Some(Value::Null) => None,
                        Some(v) => Some(
                            serde_json::from_value(v)
                                .map_err(|e| bad_field("fromSlide", format!("fromSlide: {e}")))?,
                        ),
                    };
                    if !m.contains_key("name") {
                        m.insert("name".into(), next_name(&props, |x| &x.name, "Prop").into());
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(props.iter().map(|x| x.sort_key.as_str())).into(),
                        );
                    }
                    let mut size = default_canvas_size;
                    let slide = match from {
                        Some(r) => {
                            let p = data.presentation(r.presentation).ok_or_else(|| {
                                ConfigError::from(ApiError::new(
                                    ErrorCode::NotFound,
                                    format!("presentation {} not found", r.presentation.0),
                                ))
                            })?;
                            let s = p.slides().find(|s| s.id == r.slide).ok_or_else(|| {
                                ConfigError::from(ApiError::new(
                                    ErrorCode::NotFound,
                                    format!("slide {} not in presentation", r.slide.0),
                                ))
                            })?;
                            size = p.canvas_size;
                            let mut copy = s.duplicate();
                            copy.actions.clear();
                            copy.label = None;
                            copy.hotkey = None;
                            copy.notes = Default::default();
                            copy.transition = None;
                            copy.import = None;
                            copy
                        }
                        None => Slide::new(),
                    };
                    if !m.contains_key("slide") {
                        m.insert(
                            "slide".into(),
                            serde_json::to_value(&slide).unwrap_or_default(),
                        );
                    }
                    if !m.contains_key("size") {
                        m.insert(
                            "size".into(),
                            serde_json::to_value(size).unwrap_or_default(),
                        );
                    }
                    let mut p: Prop = decode(m, id, "prop")?;
                    p.name = p.name.trim().to_string();
                    // A new prop is made now; one back from the trash (an undo) keeps its times.
                    if p.created_at.is_none() {
                        p.created_at = Some(now());
                    }
                    if p.modified_at.is_none() {
                        p.modified_at = p.created_at.clone();
                    }
                    validate_prop(&p)?;
                    writes.push(put(&p)?);
                    changes.push((
                        DocumentKind::Prop,
                        id,
                        DocumentChange::Added,
                        Some(revision(&p)),
                    ));
                    props.push(p.clone());
                    p_changed = true;
                    DocResult::Prop(Box::new(prop_entry(&p)))
                }
                DocKind::StageLayout => {
                    let id = new_id(
                        &m,
                        |id| layouts.iter().any(|x| x.id.0 == id),
                        "stage layout",
                    )?;
                    let template = match m.remove("template") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(t)) => Some(
                            crate::stage::Template::from_id(&t).ok_or_else(|| {
                                bad_field(
                                    "template",
                                    format!(
                                        "unknown template {t:?} (currentNext, lyricsClockTimer, notes, musician)"
                                    ),
                                )
                            })?,
                        ),
                        Some(_) => return Err(bad_field("template", "template must be a string")),
                    };
                    let base = template.map(|t| t.layout()).unwrap_or_else(|| StageLayout {
                        size: crate::stage::TEMPLATE_CANVAS,
                        ..StageLayout::default()
                    });
                    if !m.contains_key("name") {
                        let name = match template {
                            Some(t)
                                if !layouts
                                    .iter()
                                    .any(|x| x.name.eq_ignore_ascii_case(t.name())) =>
                            {
                                t.name().to_string()
                            }
                            _ => next_name(&layouts, |x| &x.name, "Layout"),
                        };
                        m.insert("name".into(), name.into());
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(layouts.iter().map(|x| x.sort_key.as_str())).into(),
                        );
                    }
                    if !m.contains_key("slide") {
                        m.insert(
                            "slide".into(),
                            serde_json::to_value(&base.slide).unwrap_or_default(),
                        );
                    }
                    if !m.contains_key("size") {
                        m.insert(
                            "size".into(),
                            serde_json::to_value(base.size).unwrap_or_default(),
                        );
                    }
                    let mut l: StageLayout = decode(m, id, "stage layout")?;
                    l.name = l.name.trim().to_string();
                    validate_stage_layout(&l)?;
                    writes.push(put(&l)?);
                    changes.push((
                        DocumentKind::StageLayout,
                        id,
                        DocumentChange::Added,
                        Some(revision(&l)),
                    ));
                    layouts.push(l.clone());
                    l_changed = true;
                    DocResult::StageLayout(Box::new(stage_layout_entry(&l)))
                }
                DocKind::ClearGroup => {
                    let id = new_id(&m, |id| groups.iter().any(|x| x.id.0 == id), "clear group")?;
                    if !m.contains_key("name") {
                        m.insert(
                            "name".into(),
                            next_name(&groups, |x| &x.name, "Clear group").into(),
                        );
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(groups.iter().map(|x| x.sort_key.as_str())).into(),
                        );
                    }
                    if !m.contains_key("targets") {
                        m.insert("targets".into(), serde_json::json!([{"layer": "all"}]));
                    }
                    let mut g: ClearGroup = decode(m, id, "clear group")?;
                    g.name = g.name.trim().to_string();
                    validate_clear_group(&g)?;
                    writes.push(put(&g)?);
                    changes.push((
                        DocumentKind::ClearGroup,
                        id,
                        DocumentChange::Added,
                        Some(revision(&g)),
                    ));
                    groups.push(g.clone());
                    g_changed = true;
                    DocResult::ClearGroup(Box::new(clear_group_entry(&g)))
                }
                DocKind::Macro => {
                    let id = new_id(&m, |id| macros.iter().any(|x| x.id.0 == id), "macro")?;
                    if !m.contains_key("name") {
                        m.insert(
                            "name".into(),
                            next_name(&macros, |x| &x.name, "Macro").into(),
                        );
                    }
                    if !m.contains_key("sortKey") {
                        m.insert(
                            "sortKey".into(),
                            last_key(macros.iter().map(|x| x.sort_key.as_str())).into(),
                        );
                    }
                    let mut x: Macro = decode(m, id, "macro")?;
                    tidy_macro(&mut x);
                    // A macro recreated with its ID (an undo of its delete) keeps its actions.
                    validate_macro(&x, &Stored::of([], DocumentKind::Macro, id, earlier))?;
                    writes.push(put(&x)?);
                    changes.push((
                        DocumentKind::Macro,
                        id,
                        DocumentChange::Added,
                        Some(revision(&x)),
                    ));
                    macros.push(x.clone());
                    mc_changed = true;
                    DocResult::Macro(Box::new(macro_entry(&x)))
                }
                DocKind::TranseptScene => {
                    let x = create_transept(&mut tscenes, m, &mut writes, &mut changes)?;
                    ts_changed = true;
                    DocResult::TranseptScene(Box::new(transept_scene_entry(&x)))
                }
                DocKind::TranseptTitle => {
                    let x = create_transept(&mut ttitles, m, &mut writes, &mut changes)?;
                    tt_changed = true;
                    DocResult::TranseptTitle(Box::new(transept_title_entry(&x)))
                }
            }
        }
        DocOp::Update {
            kind,
            id,
            body,
            if_match,
        } => {
            let what = format!("this {}", kind.label());
            match kind {
                DocKind::Timer => {
                    let i = timers.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &timers[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("timer", id))?;
                    let mut t: Timer = decode(body_object(body)?, id, "timer")?;
                    t.name = t.name.trim().to_string();
                    validate_timer(&t)?;
                    if t != timers[i] {
                        writes.push(put(&t)?);
                        changes.push((
                            DocumentKind::Timer,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&t)),
                        ));
                        timers[i] = t.clone();
                        t_changed = true;
                    }
                    DocResult::Timer(timer_entry(&t))
                }
                DocKind::Message => {
                    let i = messages.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &messages[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("message", id))?;
                    let mut msg: Message = decode(body_object(body)?, id, "message")?;
                    msg.name = msg.name.trim().to_string();
                    validate_message(&msg)?;
                    if msg != messages[i] {
                        writes.push(put(&msg)?);
                        changes.push((
                            DocumentKind::Message,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&msg)),
                        ));
                        messages[i] = msg.clone();
                        m_changed = true;
                    }
                    DocResult::Message(message_entry(&msg))
                }
                DocKind::Prop => {
                    let i = props.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &props[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("prop", id))?;
                    let mut m = body_object(body)?;
                    m.remove("fromSlide");
                    let mut p: Prop = decode(m, id, "prop")?;
                    p.name = p.name.trim().to_string();
                    // Its times are the server's: kept, and changed now when it changes.
                    p.created_at = props[i].created_at.clone();
                    p.modified_at = props[i].modified_at.clone();
                    validate_prop(&p)?;
                    if p != props[i] {
                        p.modified_at = Some(now());
                        writes.push(put(&p)?);
                        changes.push((
                            DocumentKind::Prop,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&p)),
                        ));
                        props[i] = p.clone();
                        p_changed = true;
                    }
                    DocResult::Prop(Box::new(prop_entry(&p)))
                }
                DocKind::StageLayout => {
                    let i = layouts.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &layouts[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("stage layout", id))?;
                    let mut m = body_object(body)?;
                    m.remove("template");
                    let mut l: StageLayout = decode(m, id, "stage layout")?;
                    l.name = l.name.trim().to_string();
                    validate_stage_layout(&l)?;
                    if l != layouts[i] {
                        writes.push(put(&l)?);
                        changes.push((
                            DocumentKind::StageLayout,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&l)),
                        ));
                        layouts[i] = l.clone();
                        l_changed = true;
                    }
                    DocResult::StageLayout(Box::new(stage_layout_entry(&l)))
                }
                DocKind::ClearGroup => {
                    let i = groups.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &groups[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("clear group", id))?;
                    let mut g: ClearGroup = decode(body_object(body)?, id, "clear group")?;
                    g.name = g.name.trim().to_string();
                    if g.sort_key.is_empty() {
                        g.sort_key = groups[i].sort_key.clone();
                    }
                    validate_clear_group(&g)?;
                    if g != groups[i] {
                        writes.push(put(&g)?);
                        changes.push((
                            DocumentKind::ClearGroup,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&g)),
                        ));
                        groups[i] = g.clone();
                        g_changed = true;
                    }
                    DocResult::ClearGroup(Box::new(clear_group_entry(&g)))
                }
                DocKind::Macro => {
                    let i = macros.iter().position(|t| t.id.0 == id);
                    check_revision(i.map(|i| &macros[i]), entry_value, &if_match, &what)?;
                    let i = i.ok_or_else(|| not_found("macro", id))?;
                    let mut x: Macro = decode(body_object(body)?, id, "macro")?;
                    tidy_macro(&mut x);
                    if x.sort_key.is_empty() {
                        x.sort_key = macros[i].sort_key.clone();
                    }
                    validate_macro(
                        &x,
                        &Stored::of(&macros[i].actions, DocumentKind::Macro, id, earlier),
                    )?;
                    if x != macros[i] {
                        writes.push(put(&x)?);
                        changes.push((
                            DocumentKind::Macro,
                            id,
                            DocumentChange::Changed,
                            Some(revision(&x)),
                        ));
                        macros[i] = x.clone();
                        mc_changed = true;
                    }
                    DocResult::Macro(Box::new(macro_entry(&x)))
                }
                DocKind::TranseptScene => {
                    let (x, changed) = update_transept(
                        &mut tscenes,
                        id,
                        body,
                        &if_match,
                        &mut writes,
                        &mut changes,
                    )?;
                    ts_changed |= changed;
                    DocResult::TranseptScene(Box::new(transept_scene_entry(&x)))
                }
                DocKind::TranseptTitle => {
                    let (x, changed) = update_transept(
                        &mut ttitles,
                        id,
                        body,
                        &if_match,
                        &mut writes,
                        &mut changes,
                    )?;
                    tt_changed |= changed;
                    DocResult::TranseptTitle(Box::new(transept_title_entry(&x)))
                }
            }
        }
        DocOp::Delete { kind, id, if_match } => {
            let what = format!("this {}", kind.label());
            match kind {
                DocKind::Timer => {
                    let cur = timers.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("timer", id))?;
                    writes.push(DocWrite::delete::<Timer>(id));
                    timers.retain(|t| t.id.0 != id);
                    t_changed = true;
                }
                DocKind::Message => {
                    let cur = messages.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("message", id))?;
                    writes.push(DocWrite::delete::<Message>(id));
                    messages.retain(|t| t.id.0 != id);
                    m_changed = true;
                }
                DocKind::Prop => {
                    let cur = props.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("prop", id))?;
                    writes.push(DocWrite::delete::<Prop>(id));
                    props.retain(|t| t.id.0 != id);
                    p_changed = true;
                }
                DocKind::StageLayout => {
                    let cur = layouts.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("stage layout", id))?;
                    writes.push(DocWrite::delete::<StageLayout>(id));
                    layouts.retain(|t| t.id.0 != id);
                    l_changed = true;
                }
                DocKind::ClearGroup => {
                    let cur = groups.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("clear group", id))?;
                    writes.push(DocWrite::delete::<ClearGroup>(id));
                    groups.retain(|t| t.id.0 != id);
                    g_changed = true;
                }
                DocKind::Macro => {
                    let cur = macros.iter().find(|t| t.id.0 == id);
                    check_revision(cur, entry_value, &if_match, &what)?;
                    cur.ok_or_else(|| not_found("macro", id))?;
                    writes.push(DocWrite::delete::<Macro>(id));
                    macros.retain(|t| t.id.0 != id);
                    mc_changed = true;
                }
                DocKind::TranseptScene => {
                    delete_transept(&mut tscenes, id, &if_match, &mut writes)?;
                    ts_changed = true;
                }
                DocKind::TranseptTitle => {
                    delete_transept(&mut ttitles, id, &if_match, &mut writes)?;
                    tt_changed = true;
                }
            }
            changes.push((kind.kind(), id, DocumentChange::Removed, None));
            DocResult::Deleted
        }
        DocOp::EditProp(id, edit) => {
            let i = props
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| not_found("prop", id.0))?;
            let cur = props[i].clone();
            let (name, size, slide, applied) =
                edit_one_slide("prop", revision(&cur), prop_document(&cur), &edit)?;
            let mut p = cur.clone();
            p.name = name;
            p.size = size;
            if let Some(s) = slide {
                p.slide = s;
            }
            validate_prop(&p)?;
            if p != cur {
                p.modified_at = Some(now());
                writes.push(put(&p)?);
                changes.push((
                    DocumentKind::Prop,
                    id.0,
                    DocumentChange::Changed,
                    Some(revision(&p)),
                ));
                props[i] = p.clone();
                p_changed = true;
                ops = Some(applied.applied.clone());
            }
            DocResult::PropEdit(PresentationEditResult {
                revision: revision(&p),
                applied: applied.applied,
                inverse: applied.inverse,
            })
        }
        DocOp::EditStageLayout(id, edit) => {
            let i = layouts
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| not_found("stage layout", id.0))?;
            let cur = layouts[i].clone();
            let (name, size, slide, applied) = edit_one_slide(
                "stage layout",
                revision(&cur),
                stage_layout_document(&cur),
                &edit,
            )?;
            let mut l = cur.clone();
            l.name = name;
            l.size = size;
            if let Some(s) = slide {
                l.slide = s;
            }
            validate_stage_layout(&l)?;
            if l != cur {
                writes.push(put(&l)?);
                changes.push((
                    DocumentKind::StageLayout,
                    id.0,
                    DocumentChange::Changed,
                    Some(revision(&l)),
                ));
                layouts[i] = l.clone();
                l_changed = true;
                ops = Some(applied.applied.clone());
            }
            DocResult::PropEdit(PresentationEditResult {
                revision: revision(&l),
                applied: applied.applied,
                inverse: applied.inverse,
            })
        }
    };
    Ok(DocPlan {
        timers: t_changed.then_some(timers),
        props: p_changed.then_some(props),
        messages: m_changed.then_some(messages),
        stage_layouts: l_changed.then_some(layouts),
        clear_groups: g_changed.then_some(groups),
        macros: mc_changed.then_some(macros),
        transept_scenes: ts_changed.then_some(tscenes),
        transept_titles: tt_changed.then_some(ttitles),
        writes,
        changes,
        ops,
        result,
    })
}

/// The kind's document as stored, by ID (for `GET /<kind>s/{id}`).
pub fn find<T: Document + Clone>(list: &[T], id: uuid::Uuid) -> Option<T> {
    list.iter().find(|d| d.id() == id).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// [`super::plan`] against a show's active collection and settings.
    fn plan(d: &ShowData, op: DocOp) -> Result<DocPlan, ConfigError> {
        super::plan(&d.content, d.settings.default_canvas_size, op, &no_earlier)
    }

    fn data() -> ShowData {
        let dir = std::env::temp_dir().join(format!("showdocs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("portable")).unwrap();
        let d = ShowData::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        d
    }

    #[test]
    fn create_update_delete_with_if_match() {
        let d = data();
        let p = plan(&d, DocOp::Create(DocKind::Timer, json!({}))).unwrap();
        let DocResult::Timer(e) = p.result else {
            panic!()
        };
        assert_eq!(e.timer.name, "Timer 1");
        assert_eq!(e.timer.kind, TimerKind::Countdown { seconds: 300.0 });
        let d = d.with_show_docs(p.timers, None, None, None);
        // Update with the right revision.
        let mut body = serde_json::to_value(&e.timer).unwrap();
        body["name"] = json!("Walk-in");
        let up = plan(
            &d,
            DocOp::Update {
                kind: DocKind::Timer,
                id: e.timer.id.0,
                body: body.clone(),
                if_match: Some(e.revision.clone()),
            },
        )
        .unwrap();
        let DocResult::Timer(e2) = up.result else {
            panic!()
        };
        assert_eq!(e2.timer.name, "Walk-in");
        let d2 = d.with_show_docs(up.timers, None, None, None);
        // A stale revision conflicts with the current entry.
        let err = plan(
            &d2,
            DocOp::Update {
                kind: DocKind::Timer,
                id: e.timer.id.0,
                body,
                if_match: Some(e.revision.clone()),
            },
        )
        .unwrap_err();
        assert_eq!(err.error.code, ErrorCode::Conflict);
        assert_eq!(err.current.as_ref().unwrap()["name"], json!("Walk-in"));
        assert_eq!(err.current.unwrap()["revision"], json!(e2.revision));
        // Validation.
        let err = plan(
            &d2,
            DocOp::Create(
                DocKind::Timer,
                json!({"kind": {"type": "countdown", "seconds": -1}}),
            ),
        )
        .unwrap_err();
        assert_eq!(err.error.field.as_deref(), Some("kind.seconds"));
        // Delete with a stale revision conflicts; with the current one it goes.
        let del = |rev: &str| {
            plan(
                &d2,
                DocOp::Delete {
                    kind: DocKind::Timer,
                    id: e.timer.id.0,
                    if_match: Some(rev.into()),
                },
            )
        };
        assert_eq!(
            del(&e.revision).unwrap_err().error.code,
            ErrorCode::Conflict
        );
        let ok = del(&e2.revision).unwrap();
        assert_eq!(ok.timers.unwrap().len(), 0);
        assert_eq!(ok.changes[0].2, DocumentChange::Removed);
    }

    #[test]
    fn messages_validate_tokens_and_props_copy_slides() {
        let d = data();
        let err = plan(
            &d,
            DocOp::Create(
                DocKind::Message,
                json!({"text": "${a}", "tokens": [{"name": "a"}, {"name": "a"}]}),
            ),
        )
        .unwrap_err();
        assert_eq!(err.error.field.as_deref(), Some("tokens"));
        let ok = plan(
            &d,
            DocOp::Create(
                DocKind::Message,
                json!({"text": "Parent of ${child}", "tokens": [{"name": "child"}]}),
            ),
        )
        .unwrap();
        let DocResult::Message(m) = ok.result else {
            panic!()
        };
        assert_eq!(m.message.name, "Message 1");
        // A prop from a missing slide is 404; a blank one gets the default canvas.
        let err = plan(
            &d,
            DocOp::Create(
                DocKind::Prop,
                json!({"fromSlide": {"presentation": uuid::Uuid::new_v4(), "slide": uuid::Uuid::new_v4()}}),
            ),
        )
        .unwrap_err();
        assert_eq!(err.error.code, ErrorCode::NotFound);
        let ok = plan(&d, DocOp::Create(DocKind::Prop, json!({"name": "Logo"}))).unwrap();
        let DocResult::Prop(p) = ok.result else {
            panic!()
        };
        assert_eq!(p.prop.size, model::Size::HD);
        // A new prop is made now (the lists' date sorts).
        assert!(p.prop.created_at.is_some());
        assert_eq!(p.prop.modified_at, p.prop.created_at);
        // Prop edits go through the one-slide wrapper; slide ops are refused.
        let d = d.with_show_docs(None, ok.props, None, None);
        let slide = p.prop.slide.id;
        let el = model::Element::text(
            model::Rect::new(0.0, 0.0, 100.0, 50.0),
            model::TextBox::plain("Hi"),
        );
        let ok = plan(
            &d,
            DocOp::EditProp(
                p.prop.id,
                PresentationEdit {
                    ops: vec![
                        PresentationOp::AddElement {
                            slide,
                            element: el,
                            index: None,
                        },
                        PresentationOp::SetPresentation {
                            name: Some("Logo 2".into()),
                            song_info: None,
                            scripture: None,
                            transition: None,
                            canvas_size: None,
                            notes: None,
                            category: None,
                            language: None,
                        },
                    ],
                    client_id: None,
                    base_revision: None,
                },
            ),
        )
        .unwrap();
        let new = &ok.props.as_ref().unwrap()[0];
        assert_eq!(new.name, "Logo 2");
        assert_eq!(new.slide.elements.len(), 1);
        // An edit changes it now, and keeps when it was made.
        assert_eq!(new.created_at, p.prop.created_at);
        assert!(new.modified_at.is_some());
        let DocResult::PropEdit(r) = ok.result else {
            panic!()
        };
        assert_eq!(r.inverse.len(), 2);
        let err = plan(
            &d,
            DocOp::EditProp(
                p.prop.id,
                PresentationEdit {
                    ops: vec![PresentationOp::DeleteSlide { slide }],
                    client_id: None,
                    base_revision: None,
                },
            ),
        )
        .unwrap_err();
        assert_eq!(err.error.code, ErrorCode::BadRequest);
    }
}

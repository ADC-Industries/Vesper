//! Transept's **rundowns**: a service's items in order, each with the scene it uses, its notes,
//! its planned length and, optionally, its own transition.
//!
//! - **Kept** in `machine/transept.json` with the rest ([`super::SETTINGS_FILE`]), so the
//!   settings backups carry them. Admins make, change (whole), duplicate and remove them and
//!   put a rundown's items in a new order.
//! - **The active rundown** and where the show is in it ([`RundownLive`]) are the server's
//!   memory, not kept: operators pick the rundown and go to an item, or step to the next or
//!   previous one. Going to an item puts its scene on **preview** (never straight to program);
//!   Take stays the operator's. An item with its own transition makes it the next transition;
//!   going to an item without one puts back the transition from before (unless the operator
//!   changed it meanwhile).
//! - **On air:** the item gone to (`cued`) goes on air when its scene goes to program: the
//!   program bus changing to it (the watcher's read, [`program_changed`]), or a cut, take or
//!   completed T-bar while its scene is on preview or already on program
//!   ([`Transept::rundown_took`], for two items in a row on the same scene, where the program
//!   bus doesn't change). Program leaving the on-air item's scene holds the rundown (`held`)
//!   until an item's scene goes to program again.
//! - **In use:** a scene a rundown item uses isn't removed (`409` naming the rundown), nor a
//!   camera whose own scene one uses, nor an input an item's luma wipe uses
//!   ([`users_of_scene`], [`users_of_pattern`], called from the library's in-use check).

use super::*;
use protocol::{
    PutTranseptRundown, RundownItem, RundownState, TRANSEPT_MAX_ITEM_SECONDS,
    TRANSEPT_MAX_RUNDOWN_ITEMS, TRANSEPT_MAX_RUNDOWNS, TranseptRundown,
};

/// Where the show is in the active rundown (in memory only).
#[derive(Clone, Debug, Default)]
pub(super) struct RundownLive {
    rundown: Option<String>,
    cued: Option<String>,
    on_air: Option<String>,
    on_air_since: Option<u64>,
    held: bool,
    /// The transition from before an item's own, and the item's as set: put back at an item
    /// without one while the switcher still has the item's.
    saved_transition: Option<(TranseptTransition, TranseptTransition)>,
}

impl Transept {
    /// One rundown.
    pub fn rundown(&self, id: &str) -> Result<TranseptRundown, ApiError> {
        let inner = lock(&self.inner);
        find_rundown(&inner.doc, id).cloned()
    }

    /// Makes a rundown under `id` (a new UUID made by the caller; blocking).
    pub fn add_rundown(
        &self,
        id: &str,
        put: PutTranseptRundown,
    ) -> Result<TranseptRundown, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.rundowns.len() >= TRANSEPT_MAX_RUNDOWNS {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("at most {TRANSEPT_MAX_RUNDOWNS} rundowns"),
            ));
        }
        if find_rundown(&doc, id).is_ok() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("there is a rundown {id} already"),
            ));
        }
        let r = checked_rundown(&doc, id, put, &[])?;
        doc.rundowns.push(r.clone());
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(r)
    }

    /// Changes a rundown, whole (blocking). Where the show is stays (an item gone from it is
    /// no longer cued or on air).
    pub fn update_rundown(
        &self,
        id: &str,
        put: PutTranseptRundown,
    ) -> Result<TranseptRundown, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = rundown_index(&doc, id)?;
        let r = checked_rundown(&doc, id, put, &doc.rundowns[i].items)?;
        doc.rundowns[i] = r.clone();
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(r)
    }

    /// Removes a rundown (blocking); the active one is no longer active.
    pub fn remove_rundown(&self, id: &str) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = rundown_index(&doc, id)?;
        doc.rundowns.remove(i);
        self.save(&doc)?;
        {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            if inner.rundown.rundown.as_deref() == Some(id) {
                inner.rundown = RundownLive::default();
            }
        }
        self.publish();
        Ok(())
    }

    /// Copies a rundown under `new_id`, named "<name> copy", its items with new IDs (blocking).
    pub fn duplicate_rundown(&self, id: &str, new_id: &str) -> Result<TranseptRundown, ApiError> {
        let put = {
            let inner = lock(&self.inner);
            let r = find_rundown(&inner.doc, id)?;
            let name: String = format!("{} copy", r.name).chars().take(64).collect();
            PutTranseptRundown {
                name,
                date: r.date.clone(),
                items: r
                    .items
                    .iter()
                    .map(|i| RundownItem {
                        id: String::new(),
                        ..i.clone()
                    })
                    .collect(),
            }
        };
        self.add_rundown(new_id, put)
    }

    /// Puts a rundown's items in a new order (blocking): `400` unless it lists every item once.
    pub fn order_rundown_items(
        &self,
        id: &str,
        order: &[String],
    ) -> Result<TranseptRundown, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = rundown_index(&doc, id)?;
        let items = std::mem::take(&mut doc.rundowns[i].items);
        doc.rundowns[i].items = reordered(items, order)?;
        self.save(&doc)?;
        let r = doc.rundowns[i].clone();
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(r)
    }

    /// Where the show is in the active rundown.
    pub fn rundown_state(&self) -> RundownState {
        state_of(&lock(&self.inner))
    }

    /// Makes `rundown` the active one (`None`: none; operators): `404` no such rundown. The
    /// same rundown again keeps where the show is; another starts at its top, nothing cued.
    pub fn set_active_rundown(&self, rundown: Option<&str>) -> Result<RundownState, ApiError> {
        {
            let mut inner = lock(&self.inner);
            if let Some(id) = rundown {
                find_rundown(&inner.doc, id)?;
            }
            if inner.rundown.rundown.as_deref() != rundown {
                // The transition put back once the rundown is let go of.
                let saved = inner.rundown.saved_transition.take();
                inner.rundown = RundownLive {
                    rundown: rundown.map(str::to_string),
                    saved_transition: saved,
                    ..RundownLive::default()
                };
            }
        }
        self.publish();
        Ok(self.rundown_state())
    }

    /// Goes to an item of the active rundown (operators; blocking): its scene on preview, its
    /// transition set. `409` no rundown active or Transept off, `404` no such item.
    pub fn go_to_item(&self, item: &str) -> Result<RundownState, ApiError> {
        let it = {
            let inner = lock(&self.inner);
            let r = active(&inner)?;
            r.items
                .iter()
                .find(|i| i.id == item)
                .cloned()
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no item {item}")))?
        };
        self.cue(&it)
    }

    /// Steps to the next item of the active rundown (`forward`) or the previous one, from the
    /// item gone to last (else the one on air; with neither, the next step is the first item):
    /// as [`Transept::go_to_item`]; `409` at the end (or the start).
    pub fn step_rundown(&self, forward: bool) -> Result<RundownState, ApiError> {
        let it = {
            let inner = lock(&self.inner);
            let r = active(&inner)?;
            let target = step_target(r, &inner.rundown, forward).ok_or_else(|| {
                ApiError::new(
                    ErrorCode::Conflict,
                    if forward {
                        "that was the last item of the rundown"
                    } else {
                        "this is the first item of the rundown"
                    },
                )
            })?;
            r.items[target].clone()
        };
        self.cue(&it)
    }

    /// After a cut, a take or a completed T-bar (before its state is read): the item gone to
    /// goes on air if its scene was on preview or already on program.
    pub(super) fn rundown_took(&self) {
        let mut inner = lock(&self.inner);
        let Inner {
            doc,
            rundown: live,
            buses,
            ..
        } = &mut *inner;
        let Some(r) = live
            .rundown
            .as_deref()
            .and_then(|id| doc.rundowns.iter().find(|r| r.id == id))
        else {
            return;
        };
        let Some(cued) = live.cued.clone() else {
            return;
        };
        if live.on_air.as_deref() == Some(cued.as_str()) {
            return;
        }
        let Some(scene) = r.items.iter().find(|i| i.id == cued).map(|i| &i.scene) else {
            return;
        };
        if buses.preview.as_ref() == Some(scene) || buses.program.as_ref() == Some(scene) {
            live.on_air = Some(cued);
            live.on_air_since = Some(now_ms());
            live.held = false;
        }
    }

    /// Puts `it`'s scene on preview, marks it gone to, and sets its transition (or puts back
    /// the one from before).
    fn cue(&self, it: &RundownItem) -> Result<RundownState, ApiError> {
        self.set_preview(&it.scene)?;
        let restore = {
            let mut inner = lock(&self.inner);
            inner.rundown.cued = Some(it.id.clone());
            let now = inner.doc.transition.clone();
            match &it.transition {
                Some(_) => None,
                None => match inner.rundown.saved_transition.take() {
                    // Put back only while the switcher still has the item's.
                    Some((before, set)) if set == now => Some(before),
                    _ => None,
                },
            }
        };
        let t = match &it.transition {
            Some(t) => Some(t.clone()),
            None => restore,
        };
        if let Some(t) = t {
            let before = lock(&self.inner).doc.transition.clone();
            match self.set_transition(t) {
                Ok(set) if it.transition.is_some() => {
                    let mut inner = lock(&self.inner);
                    let keep = inner
                        .rundown
                        .saved_transition
                        .take()
                        .map_or(before, |(b, _)| b);
                    inner.rundown.saved_transition = Some((keep, set));
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(
                    "Transept: rundown item {:?}'s transition: {}",
                    it.title,
                    e.message
                ),
            }
        }
        self.publish();
        Ok(self.rundown_state())
    }
}

/// The program bus changed (from the engine's state, the status lock held): the item gone to
/// goes on air when its scene is now on program; otherwise the on-air item is held while
/// program shows another scene.
pub(super) fn program_changed(inner: &mut Inner) {
    let Inner {
        doc,
        rundown: live,
        buses,
        ..
    } = inner;
    let Some(r) = live
        .rundown
        .as_deref()
        .and_then(|id| doc.rundowns.iter().find(|r| r.id == id))
    else {
        return;
    };
    follow_program(live, r, buses.program.as_deref(), now_ms());
}

/// [`program_changed`]'s rule, at `now` (ms).
fn follow_program(live: &mut RundownLive, r: &TranseptRundown, program: Option<&str>, now: u64) {
    let scene_of = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| r.items.iter().find(|i| i.id == id))
            .map(|i| i.scene.as_str())
    };
    if live.cued.is_some() && live.cued != live.on_air && scene_of(&live.cued) == program {
        live.on_air = live.cued.clone();
        live.on_air_since = Some(now);
        live.held = false;
    } else if live.on_air.is_some() {
        live.held = scene_of(&live.on_air) != program;
    }
}

/// The item a step goes to: after (or before) the cued item, else the on-air one; with
/// neither, the first item going forward.
fn step_target(r: &TranseptRundown, live: &RundownLive, forward: bool) -> Option<usize> {
    let at = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| r.items.iter().position(|i| i.id == id))
    };
    let from = at(&live.cued).or_else(|| at(&live.on_air));
    let target = match (from, forward) {
        (Some(i), true) => i + 1,
        (Some(i), false) => i.checked_sub(1)?,
        (None, true) => 0,
        (None, false) => return None,
    };
    (target < r.items.len()).then_some(target)
}

/// The status's [`RundownState`]: items gone from the rundown are dropped.
pub(super) fn state_of(inner: &Inner) -> RundownState {
    let live = &inner.rundown;
    let Some(r) = live
        .rundown
        .as_deref()
        .and_then(|id| inner.doc.rundowns.iter().find(|r| r.id == id))
    else {
        return RundownState::default();
    };
    let has = |id: &Option<String>| id.clone().filter(|id| r.items.iter().any(|i| &i.id == id));
    let on_air = has(&live.on_air);
    RundownState {
        rundown: Some(r.id.clone()),
        cued: has(&live.cued),
        on_air_since: on_air.as_ref().and(live.on_air_since),
        held: on_air.is_some() && live.held,
        on_air,
        next: step_target(r, live, true).map(|i| r.items[i].id.clone()),
    }
}

/// The rundowns with an item showing scene `id` (for the in-use check).
pub(super) fn users_of_scene(doc: &Doc, id: &str) -> Vec<String> {
    doc.rundowns
        .iter()
        .filter(|r| r.items.iter().any(|i| i.scene == id))
        .map(|r| format!("rundown {:?}", r.name))
        .collect()
}

/// The rundowns with an item whose luma wipe uses input `id` as its pattern.
pub(super) fn users_of_pattern(doc: &Doc, id: &str) -> Vec<String> {
    doc.rundowns
        .iter()
        .filter(|r| {
            r.items.iter().any(|i| {
                i.transition
                    .as_ref()
                    .is_some_and(|t| t.pattern.as_deref() == Some(id))
            })
        })
        .map(|r| format!("rundown {:?}", r.name))
        .collect()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The active rundown (`409` none active, or it was removed).
fn active(inner: &Inner) -> Result<&TranseptRundown, ApiError> {
    inner
        .rundown
        .rundown
        .as_deref()
        .and_then(|id| inner.doc.rundowns.iter().find(|r| r.id == id))
        .ok_or_else(|| ApiError::new(ErrorCode::Conflict, "no rundown is active: pick one first"))
}

fn find_rundown<'a>(doc: &'a Doc, id: &str) -> Result<&'a TranseptRundown, ApiError> {
    doc.rundowns
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no rundown {id}")))
}

fn rundown_index(doc: &Doc, id: &str) -> Result<usize, ApiError> {
    doc.rundowns
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no rundown {id}")))
}

/// `items` in `order` (`400` unless it lists every item's ID once).
fn reordered(mut items: Vec<RundownItem>, order: &[String]) -> Result<Vec<RundownItem>, ApiError> {
    let mut seen = std::collections::HashSet::new();
    let complete = order.len() == items.len()
        && order
            .iter()
            .all(|id| seen.insert(id.as_str()) && items.iter().any(|i| &i.id == id));
    if !complete {
        return Err(ApiError::invalid(
            "items",
            "list every item's ID once, in the new order",
        ));
    }
    Ok(order
        .iter()
        .filter_map(|id| {
            let i = items.iter().position(|it| &it.id == id)?;
            Some(items.swap_remove(i))
        })
        .collect())
}

/// A rundown from a request, checked (`400` with the field); `old`: its items before (their
/// IDs kept; any other ID, or one given twice, is a new item).
fn checked_rundown(
    doc: &Doc,
    id: &str,
    put: PutTranseptRundown,
    old: &[RundownItem],
) -> Result<TranseptRundown, ApiError> {
    let name = put.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::invalid(
            "name",
            "a rundown's name is 1–64 characters",
        ));
    }
    let date = put
        .date
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty());
    if let Some(d) = &date
        && chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()
    {
        return Err(ApiError::invalid("date", "a date is YYYY-MM-DD"));
    }
    if put.items.len() > TRANSEPT_MAX_RUNDOWN_ITEMS {
        return Err(ApiError::invalid(
            "items",
            format!("a rundown has at most {TRANSEPT_MAX_RUNDOWN_ITEMS} items"),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::with_capacity(put.items.len());
    for (n, mut it) in put.items.into_iter().enumerate() {
        let field = |f: &str| format!("items[{n}].{f}");
        it.title = it.title.trim().to_string();
        if it.title.is_empty() || it.title.chars().count() > 100 {
            return Err(ApiError::invalid(
                field("title"),
                "an item's title is 1–100 characters",
            ));
        }
        if !doc.scenes.iter().any(|s| s.id == it.scene) {
            return Err(ApiError::invalid(field("scene"), "pick one of the scenes"));
        }
        if it.notes.chars().count() > 2000 {
            return Err(ApiError::invalid(
                field("notes"),
                "notes are at most 2000 characters",
            ));
        }
        if let Some(l) = it.length
            && !(1..=TRANSEPT_MAX_ITEM_SECONDS).contains(&l)
        {
            return Err(ApiError::invalid(
                field("length"),
                format!("a length is 1–{TRANSEPT_MAX_ITEM_SECONDS} seconds"),
            ));
        }
        if let Some(t) = &mut it.transition {
            check_transition(doc, t, &field("transition"))?;
        }
        let kept =
            !it.id.is_empty() && old.iter().any(|o| o.id == it.id) && seen.insert(it.id.clone());
        if !kept {
            it.id = uuid::Uuid::new_v4().to_string();
            seen.insert(it.id.clone());
        }
        items.push(it);
    }
    Ok(TranseptRundown {
        id: id.to_string(),
        name,
        date,
        items,
    })
}

/// An item's transition, checked as `PUT /transept/transition` checks one (`400` with
/// `<prefix>.<field>`).
fn check_transition(doc: &Doc, t: &mut TranseptTransition, prefix: &str) -> Result<(), ApiError> {
    let (lo, hi) = TRANSEPT_TRANSITION_RANGE_MS;
    if !(lo..=hi).contains(&t.duration_ms) {
        return Err(ApiError::invalid(
            format!("{prefix}.durationMs"),
            format!("a transition takes {lo}–{hi} ms"),
        ));
    }
    let luma = t.kind == TransitionKind::Luma;
    let soft_max = if luma { 1.0 } else { TRANSEPT_WIPE_SOFT_MAX };
    if let Some(soft) = t.soft
        && !(soft.is_finite() && (0.0..=soft_max).contains(&soft))
    {
        return Err(ApiError::invalid(
            format!("{prefix}.soft"),
            format!("the soft edge is 0–{soft_max}"),
        ));
    }
    if luma {
        let ok = t
            .pattern
            .as_deref()
            .is_some_and(|p| doc.inputs.iter().any(|i| i.id == p));
        if !ok {
            return Err(ApiError::invalid(
                format!("{prefix}.pattern"),
                "a luma wipe needs its pattern: an input's ID (a greyscale still)",
            ));
        }
    } else {
        t.pattern = None;
        t.invert = false;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, scene: &str) -> RundownItem {
        RundownItem {
            id: id.into(),
            title: format!("Item {id}"),
            scene: scene.into(),
            notes: String::new(),
            length: None,
            transition: None,
        }
    }

    fn rundown() -> TranseptRundown {
        TranseptRundown {
            id: "r".into(),
            name: "Morning".into(),
            date: None,
            items: vec![
                item("a", "s1"),
                item("b", "s2"),
                item("c", "s2"),
                item("d", "s3"),
            ],
        }
    }

    fn live(cued: Option<&str>, on_air: Option<&str>) -> RundownLive {
        RundownLive {
            rundown: Some("r".into()),
            cued: cued.map(str::to_string),
            on_air: on_air.map(str::to_string),
            ..RundownLive::default()
        }
    }

    #[test]
    fn steps_go_from_the_cued_item_else_the_on_air_one() {
        let r = rundown();
        assert_eq!(step_target(&r, &live(None, None), true), Some(0));
        assert_eq!(step_target(&r, &live(None, None), false), None);
        assert_eq!(step_target(&r, &live(Some("b"), Some("a")), true), Some(2));
        assert_eq!(step_target(&r, &live(Some("b"), Some("a")), false), Some(0));
        assert_eq!(step_target(&r, &live(None, Some("c")), true), Some(3));
        assert_eq!(step_target(&r, &live(Some("d"), None), true), None);
        assert_eq!(step_target(&r, &live(Some("a"), None), false), None);
        // An item gone from the rundown counts as none.
        assert_eq!(step_target(&r, &live(Some("x"), None), true), Some(0));
    }

    #[test]
    fn the_cued_item_goes_on_air_with_its_scene_and_program_elsewhere_holds_it() {
        let r = rundown();
        let mut l = live(Some("a"), None);
        follow_program(&mut l, &r, Some("s9"), 1);
        assert_eq!(l.on_air, None, "another scene on program");
        follow_program(&mut l, &r, Some("s1"), 2);
        assert_eq!(
            (l.on_air.as_deref(), l.on_air_since, l.held),
            (Some("a"), Some(2), false)
        );
        // A scene picked by hand: held, the time kept.
        follow_program(&mut l, &r, Some("s9"), 3);
        assert_eq!(
            (l.on_air.as_deref(), l.on_air_since, l.held),
            (Some("a"), Some(2), true)
        );
        follow_program(&mut l, &r, Some("s1"), 4);
        assert_eq!(
            (l.on_air_since, l.held),
            (Some(2), false),
            "back: not a new start"
        );
        // The next item.
        l.cued = Some("b".into());
        follow_program(&mut l, &r, Some("s2"), 5);
        assert_eq!((l.on_air.as_deref(), l.on_air_since), (Some("b"), Some(5)));
    }

    #[test]
    fn rundowns_are_checked_and_item_ids_kept() {
        let mut doc = Doc::default();
        doc.scenes.push(TranseptScene {
            id: "s1".into(),
            name: "Wide".into(),
            camera: None,
            layers: vec![],
            vertical: None,
            problem: None,
        });
        let put = |items: Vec<RundownItem>| PutTranseptRundown {
            name: " Morning ".into(),
            date: Some("2026-12-06".into()),
            items,
        };
        let r = checked_rundown(&doc, "r", put(vec![item("", "s1"), item("", "s1")]), &[]).unwrap();
        assert_eq!(r.name, "Morning");
        assert!(r.items.iter().all(|i| !i.id.is_empty()));
        assert_ne!(r.items[0].id, r.items[1].id);
        // Kept IDs stay; a repeated or unknown one is a new item.
        let old = r.items.clone();
        let again = vec![
            item(&old[1].id, "s1"),
            item(&old[1].id, "s1"),
            item("zz", "s1"),
        ];
        let r2 = checked_rundown(&doc, "r", put(again), &old).unwrap();
        assert_eq!(r2.items[0].id, old[1].id);
        assert_ne!(r2.items[1].id, old[1].id);
        assert_ne!(r2.items[2].id, "zz");

        let field = |p: PutTranseptRundown| checked_rundown(&doc, "r", p, &[]).unwrap_err().field;
        assert_eq!(
            field(PutTranseptRundown {
                name: " ".into(),
                ..put(vec![])
            }),
            Some("name".into())
        );
        assert_eq!(
            field(PutTranseptRundown {
                date: Some("06/12/2026".into()),
                ..put(vec![])
            }),
            Some("date".into())
        );
        assert_eq!(
            field(put(vec![item("", "nope")])),
            Some("items[0].scene".into())
        );
        let mut long = item("", "s1");
        long.length = Some(0);
        assert_eq!(
            field(put(vec![item("", "s1"), long])),
            Some("items[1].length".into())
        );
        let mut luma = item("", "s1");
        luma.transition = Some(TranseptTransition {
            kind: TransitionKind::Luma,
            ..TranseptTransition::default()
        });
        assert_eq!(
            field(put(vec![luma])),
            Some("items[0].transition.pattern".into())
        );
        assert!(
            checked_rundown(
                &doc,
                "r",
                PutTranseptRundown {
                    date: Some(String::new()),
                    ..put(vec![])
                },
                &[]
            )
            .unwrap()
            .date
            .is_none()
        );
    }

    #[test]
    fn items_reorder_only_with_every_id_once() {
        let r = rundown();
        let ids = |v: &[RundownItem]| v.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
        let order: Vec<String> = ["d", "a", "c", "b"].map(String::from).to_vec();
        assert_eq!(ids(&reordered(r.items.clone(), &order).unwrap()), order);
        assert!(reordered(r.items.clone(), &order[..3]).is_err());
        let twice: Vec<String> = ["a", "a", "c", "b"].map(String::from).to_vec();
        assert!(reordered(r.items, &twice).is_err());
    }

    #[test]
    fn the_state_drops_items_gone_and_names_the_next() {
        let mut inner = Inner::default();
        inner.doc.rundowns.push(rundown());
        assert_eq!(state_of(&inner), RundownState::default());
        inner.rundown = live(Some("b"), Some("gone"));
        inner.rundown.on_air_since = Some(9);
        inner.rundown.held = true;
        let s = state_of(&inner);
        assert_eq!(s.rundown.as_deref(), Some("r"));
        assert_eq!(s.cued.as_deref(), Some("b"));
        assert_eq!((s.on_air, s.on_air_since, s.held), (None, None, false));
        assert_eq!(s.next.as_deref(), Some("c"));
    }

    #[test]
    fn what_a_rundown_uses_is_named() {
        let mut doc = Doc::default();
        let mut r = rundown();
        r.items[3].transition = Some(TranseptTransition {
            kind: TransitionKind::Luma,
            pattern: Some("p".into()),
            ..TranseptTransition::default()
        });
        doc.rundowns.push(r);
        assert_eq!(
            users_of_scene(&doc, "s2"),
            vec!["rundown \"Morning\"".to_string()]
        );
        assert!(users_of_scene(&doc, "s9").is_empty());
        assert_eq!(users_of_pattern(&doc, "p").len(), 1);
    }
}

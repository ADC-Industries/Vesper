//! Looks and masks from another program onto this server (`POST /api/v1/looks/import`, a
//! preview; `POST /api/v1/looks/import/apply`). Import ▸ ProPresenter Library… sends them here:
//! looks are per server (each one's columns are its own screens), so the user picks the server
//! and matches the program's screens to this one's first; the looks arrive naming this
//! server's screens.
//!
//! **Prepared** ([`prepare`]) as this server would store them, each change noted: a screen
//! entry for a screen that isn't one of this server's audience screens is left out; a theme
//! row (template override) whose theme or template slide isn't in the active collection is
//! left empty; a stage theme (`stageScreens`) for a screen that isn't one of this server's
//! stage screens, or naming a stage layout the active collection has neither by ID nor by
//! name, is left out; a mask that is neither imported nor here is left out; entries that change
//! nothing go (as any look's save does).
//!
//! **Compared** with the server's own looks and masks by the collision model of every import
//! ([`vesper_codex::collision`] over [`BoxDocuments`]): `new`, `identical`, `conflict` (same
//! ID, other content) and `sameName` (another ID, the same name), with the same per-item and
//! bulk choices (Replace, Keep existing, Keep both). IDs stay the program's (a macro's look
//! link keeps working here); where one changes (a kept-both conflict's copy, a same-name one
//! that went into the server's document), [`LooksImported::remapped`] says so, and the looks
//! follow their masks.
//!
//! **Written** in one configuration change ([`crate::config::ConfigOp::ImportLooks`]): the
//! masks first, then the looks, each checked as its create or update is; one that fails is
//! skipped with the reason. A replaced document keeps its place in the list; new ones go
//! last, in the program's order.

use crate::config::{ConfigError, put, validate_look, validate_mask};
use crate::data::ShowData;
use crate::store::DocWrite;
use model::{DocumentKind, Look, Mask, ScreenKind, sort_key_between};
use protocol::{
    DocumentChange, ImportedId, LookImport, LookImportPreview, LooksImported, PackageExisting,
    PackageOrigin, PackagePreviewItem, PackageSkipped,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use vesper_codex::collision::{self, BoxDocuments, Decisions, Existing};

fn to_value<T: serde::Serialize>(d: &T) -> Value {
    serde_json::to_value(d).unwrap_or(Value::Null)
}

/// The import's documents as this server would store them (masks first, then looks), with
/// what was changed on the way in.
pub fn prepare(data: &ShowData, req: &LookImport) -> (Vec<(DocumentKind, Value)>, Vec<String>) {
    let mut notes = Vec::new();
    let mut docs = Vec::new();
    let mut mask_ids: HashSet<model::MaskId> = data.masks.iter().map(|m| m.id).collect();
    for m in &req.masks {
        let mut m = m.clone();
        m.name = m.name.trim().to_string();
        mask_ids.insert(m.id);
        docs.push((DocumentKind::Mask, to_value(&m)));
    }
    let audience: HashMap<model::ScreenId, &str> = data
        .screens
        .iter()
        .filter(|s| matches!(s.kind, ScreenKind::Audience))
        .map(|s| (s.id, s.name.as_str()))
        .collect();
    let stage: HashMap<model::ScreenId, &str> = data
        .screens
        .iter()
        .filter(|s| matches!(s.kind, ScreenKind::Stage))
        .map(|s| (s.id, s.name.as_str()))
        .collect();
    for l in &req.looks {
        let mut l: Look = l.clone();
        l.name = l.name.trim().to_string();
        let name = if l.name.is_empty() {
            "(unnamed)".to_string()
        } else {
            l.name.clone()
        };
        let before = l.screens.len();
        l.screens.retain(|s| audience.contains_key(&s.screen));
        if l.screens.len() < before {
            notes.push(format!(
                "Look “{name}”: {} screen column(s) left out: not an audience screen of this server",
                before - l.screens.len()
            ));
        }
        for sl in &mut l.screens {
            let screen = audience.get(&sl.screen).copied().unwrap_or_default();
            if let Some(t) = &sl.template_override {
                let found = data
                    .content
                    .themes
                    .get(&t.theme.id)
                    .map(|th| th.slides.iter().any(|ts| ts.id == t.slide));
                let theme = t
                    .theme
                    .name
                    .clone()
                    .unwrap_or_else(|| t.theme.id.0.to_string());
                match found {
                    Some(true) => {}
                    Some(false) => {
                        notes.push(format!(
                            "Look “{name}”, screen “{screen}”: the Theme row was left empty: theme “{theme}” has no such template slide here"
                        ));
                        sl.template_override = None;
                    }
                    None => {
                        notes.push(format!(
                            "Look “{name}”, screen “{screen}”: the Theme row was left empty: theme “{theme}” isn't in this server's collection"
                        ));
                        sl.template_override = None;
                    }
                }
            }
            if let Some(m) = sl.mask
                && !mask_ids.contains(&m)
            {
                notes.push(format!(
                    "Look “{name}”, screen “{screen}”: its mask isn't on this server and wasn't imported"
                ));
                sl.mask = None;
            }
        }
        l.screens.retain(|sl| {
            sl.layers != model::LayerVisibility::ALL
                || sl.template_override.is_some()
                || sl.mask.is_some()
                || sl.language != model::LanguageDisplay::Auto
        });
        stage_themes(data, &stage, &name, &mut l, &mut notes);
        docs.push((DocumentKind::Look, to_value(&l)));
    }
    (docs, notes)
}

/// A look's stage themes as this server keeps them: an entry for a screen that isn't one of
/// its stage screens (or a second one for a screen) is left out; one whose stage layout isn't
/// in the active collection under its ID takes the collection's stage layout of that name
/// (the package that brought it may have merged it into one of the same name), else it is
/// left out. Each change noted.
fn stage_themes(
    data: &ShowData,
    stage: &HashMap<model::ScreenId, &str>,
    name: &str,
    l: &mut Look,
    notes: &mut Vec<String>,
) {
    let layouts = &data.content.stage_layouts;
    let before = l.stage_screens.len();
    let mut seen = HashSet::new();
    l.stage_screens
        .retain(|st| stage.contains_key(&st.screen) && seen.insert(st.screen));
    if l.stage_screens.len() < before {
        notes.push(format!(
            "Look “{name}”: {} stage theme(s) left out: not a stage screen of this server, or one listed twice",
            before - l.stage_screens.len()
        ));
    }
    l.stage_screens.retain_mut(|st| {
        let screen = stage.get(&st.screen).copied().unwrap_or_default();
        let wanted = st.layout.name.as_deref().map(str::trim).unwrap_or_default();
        let found = layouts.iter().find(|x| x.id == st.layout.id).or_else(|| {
            (!wanted.is_empty())
                .then(|| {
                    layouts
                        .iter()
                        .find(|x| x.name.trim().eq_ignore_ascii_case(wanted))
                })
                .flatten()
        });
        match found {
            Some(x) => {
                st.layout = model::Link::named(x.id, x.name.clone());
                true
            }
            None => {
                let theme = if wanted.is_empty() {
                    st.layout.id.0.to_string()
                } else {
                    wanted.to_string()
                };
                notes.push(format!(
                    "Look “{name}”, stage screen “{screen}”: no stage theme set: stage theme “{theme}” isn't in this server's collection"
                ));
                false
            }
        }
    });
}

fn target(data: &ShowData) -> BoxDocuments<'_> {
    BoxDocuments {
        looks: &data.looks,
        masks: &data.masks,
    }
}

/// `POST /looks/import`: each document compared with this server's.
pub fn preview(data: &ShowData, req: &LookImport) -> LookImportPreview {
    let (docs, _) = prepare(data, req);
    let t = target(data);
    let classes = collision::classify(Some(&t as &dyn Existing), &docs, &HashMap::new());
    LookImportPreview {
        items: classes
            .iter()
            .map(|c| PackagePreviewItem {
                kind: c.kind,
                id: c.id.to_string(),
                name: c.name.clone(),
                class: c.class,
                existing: c.existing.as_ref().map(|(id, name)| PackageExisting {
                    id: id.to_string(),
                    name: name.clone(),
                }),
                default_choice: c.default_choice(),
            })
            .collect(),
    }
}

/// What an apply changes.
pub struct Applied {
    /// Looks after it.
    pub looks: Vec<Look>,
    /// Masks after it.
    pub masks: Vec<Mask>,
    /// Files to write.
    pub writes: Vec<DocWrite>,
    /// `documentChanged` events.
    pub changes: Vec<(DocumentKind, uuid::Uuid, DocumentChange)>,
    /// The answer.
    pub result: LooksImported,
}

/// `POST /looks/import/apply`: planned against `data` (no side effects).
pub fn apply(data: &ShowData, req: &LookImport) -> Result<Applied, ConfigError> {
    let (docs, notes) = prepare(data, req);
    let t = target(data);
    let classes = collision::classify(Some(&t as &dyn Existing), &docs, &HashMap::new());
    let decisions = Decisions::from_wire(&req.decisions, req.conflicts, req.same_name, &docs)?;
    let origin = req.program.map(|program| PackageOrigin {
        program,
        library: String::new(),
        name: String::new(),
    });
    let plan = collision::resolve(
        docs,
        &classes,
        &decisions,
        Some(&t as &dyn Existing),
        &collision::suffix_for(origin.as_ref()),
    );
    let mut result = LooksImported {
        same: plan.identical,
        kept: plan.kept,
        notes,
        ..Default::default()
    };
    let mut remapped: Vec<ImportedId> = plan
        .remap
        .iter()
        .map(|(from, to)| ImportedId {
            from: from.to_string(),
            to: to.to_string(),
        })
        .collect();
    remapped.sort_by(|a, b| a.from.cmp(&b.from));
    result.remapped = remapped;
    let kept_both: HashSet<(DocumentKind, uuid::Uuid)> = plan.kept_both.iter().copied().collect();

    // Checked against the server as the documents before them left it.
    let mut d = data.clone();
    let (mut writes, mut changes) = (Vec::new(), Vec::new());
    let skip = |kind: DocumentKind, v: &Value, reason: String, out: &mut LooksImported| {
        out.skipped.push(PackageSkipped {
            kind,
            id: v
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            name: v
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            reason,
        })
    };
    for (kind, v) in &plan.docs {
        match kind {
            DocumentKind::Mask => {
                let mut m: Mask = match serde_json::from_value(v.clone()) {
                    Ok(m) => m,
                    Err(e) => {
                        skip(*kind, v, format!("it can't be read: {e}"), &mut result);
                        continue;
                    }
                };
                let old = d.masks.iter().position(|x| x.id == m.id);
                m.sort_key = match old {
                    Some(i) => d.masks[i].sort_key.clone(),
                    None => {
                        sort_key_between(d.masks.iter().map(|x| x.sort_key.as_str()).max(), None)
                    }
                };
                let prev = old.map(|i| d.masks[i].clone());
                if let Err(e) = validate_mask(&mut m, &d, prev.as_ref()) {
                    skip(*kind, v, e.message, &mut result);
                    continue;
                }
                match old {
                    Some(i) if d.masks[i] == m => result.same += 1,
                    Some(i) => {
                        writes.push(put(&m)?);
                        changes.push((DocumentKind::Mask, m.id.0, DocumentChange::Changed));
                        d.masks[i] = m;
                        result.replaced += 1;
                    }
                    None => {
                        writes.push(put(&m)?);
                        changes.push((DocumentKind::Mask, m.id.0, DocumentChange::Added));
                        if kept_both.contains(&(*kind, m.id.0)) {
                            result.kept_both += 1;
                        } else {
                            result.added += 1;
                        }
                        d.masks.push(m);
                    }
                }
            }
            DocumentKind::Look => {
                let mut l: Look = match serde_json::from_value(v.clone()) {
                    Ok(l) => l,
                    Err(e) => {
                        skip(*kind, v, format!("it can't be read: {e}"), &mut result);
                        continue;
                    }
                };
                let old = d.looks.iter().position(|x| x.id == l.id);
                l.sort_key = match old {
                    Some(i) => d.looks[i].sort_key.clone(),
                    None => {
                        sort_key_between(d.looks.iter().map(|x| x.sort_key.as_str()).max(), None)
                    }
                };
                let prev = old.map(|i| d.looks[i].clone());
                if let Err(e) = validate_look(&mut l, &d, prev.as_ref()) {
                    skip(*kind, v, e.message, &mut result);
                    continue;
                }
                match old {
                    Some(i) if d.looks[i] == l => result.same += 1,
                    Some(i) => {
                        writes.push(put(&l)?);
                        changes.push((DocumentKind::Look, l.id.0, DocumentChange::Changed));
                        d.looks[i] = l;
                        result.replaced += 1;
                    }
                    None => {
                        writes.push(put(&l)?);
                        changes.push((DocumentKind::Look, l.id.0, DocumentChange::Added));
                        if kept_both.contains(&(*kind, l.id.0)) {
                            result.kept_both += 1;
                        } else {
                            result.added += 1;
                        }
                        d.looks.push(l);
                    }
                }
            }
            other => skip(
                *other,
                v,
                "only looks and masks go to a server".into(),
                &mut result,
            ),
        }
    }
    let mut looks = d.looks;
    let mut masks = d.masks;
    looks.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.0.cmp(&b.id.0)));
    masks.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.0.cmp(&b.id.0)));
    Ok(Applied {
        looks,
        masks,
        writes,
        changes,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{CollisionChoice, ImportProgram, PackageDecision, PackageItemClass as C};

    fn data() -> ShowData {
        data_with(&[])
    }

    /// With these stage layouts in the collection.
    fn data_with(layouts: &[&model::StageLayout]) -> ShowData {
        let dir = std::env::temp_dir().join(format!("look-import-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("portable/stageLayout")).unwrap();
        for l in layouts {
            std::fs::write(
                dir.join(format!("portable/stageLayout/{}.json", l.id.0)),
                serde_json::to_vec(l).unwrap(),
            )
            .unwrap();
        }
        let mut d = ShowData::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        d.screens = vec![
            model::Screen {
                name: "Front".into(),
                ..Default::default()
            },
            model::Screen {
                name: "Stage".into(),
                kind: ScreenKind::Stage,
                ..Default::default()
            },
        ];
        d
    }

    fn look(name: &str, screen: model::ScreenId, mask: Option<model::MaskId>) -> Look {
        Look {
            name: name.into(),
            screens: vec![model::ScreenLook {
                screen,
                layers: model::LayerVisibility {
                    media: false,
                    ..model::LayerVisibility::ALL
                },
                mask,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn looks_and_masks_are_compared_and_written_with_the_choices() {
        let mut d = data();
        let front = d.screens[0].id;
        let stage = d.screens[1].id;
        // The server has a look called "Lyrics" and a mask "Logo" of its own.
        let own_look = look("Lyrics", front, None);
        let own_mask = Mask {
            name: "Logo".into(),
            ..Default::default()
        };
        d.looks = vec![own_look.clone()];
        d.masks = vec![own_mask.clone()];
        let logo = Mask {
            name: "Logo".into(),
            sort_key: "zz".into(),
            ..Default::default()
        };
        let mut lyrics = look("Lyrics", front, Some(logo.id));
        lyrics.screens.push(model::ScreenLook {
            screen: stage,
            ..Default::default()
        });
        let fresh = look("Key feed", front, None);
        let req = LookImport {
            looks: vec![lyrics.clone(), fresh.clone()],
            masks: vec![logo.clone()],
            program: Some(ImportProgram::ProPresenter),
            ..Default::default()
        };
        let p = preview(&d, &req);
        let class = |id: uuid::Uuid| p.items.iter().find(|i| i.id == id.to_string()).unwrap();
        assert_eq!(class(logo.id.0).class, C::SameName);
        assert_eq!(class(lyrics.id.0).class, C::SameName);
        assert_eq!(class(fresh.id.0).class, C::New);
        assert_eq!(p.items[0].kind, DocumentKind::Mask);

        // Defaults: same names kept both, with the program's suffix; the stage column dropped.
        let a = apply(&d, &req).unwrap();
        assert_eq!((a.result.added, a.result.kept_both), (1, 2));
        assert!(
            a.result
                .notes
                .iter()
                .any(|n| n.contains("not an audience screen"))
        );
        let copy = a.looks.iter().find(|l| l.id == lyrics.id).unwrap();
        assert_eq!(copy.name, "Lyrics (ProPresenter)");
        assert_eq!(copy.screens.len(), 1);
        assert!(a.masks.iter().any(|m| m.name == "Logo (ProPresenter)"));
        assert_eq!(a.looks.len(), 3);
        assert!(a.result.remapped.is_empty());

        // Replace: the incoming look and mask take the server's IDs; the look follows the mask.
        let req2 = LookImport {
            same_name: Some(CollisionChoice::Replace),
            ..req.clone()
        };
        let a = apply(&d, &req2).unwrap();
        assert_eq!(a.result.replaced, 2);
        let l = a.looks.iter().find(|l| l.id == own_look.id).unwrap();
        assert_eq!(l.screens[0].mask, Some(own_mask.id));
        assert_eq!(a.result.remapped.len(), 2);
        assert!(
            a.result
                .remapped
                .iter()
                .any(|r| r.from == lyrics.id.to_string() && r.to == own_look.id.to_string())
        );

        // Keep existing for one item; a second import of the same documents is identical.
        let req3 = LookImport {
            decisions: vec![PackageDecision {
                kind: DocumentKind::Look,
                id: lyrics.id.to_string(),
                choice: CollisionChoice::KeepExisting,
            }],
            ..req.clone()
        };
        let a = apply(&d, &req3).unwrap();
        assert_eq!(a.result.kept, 1);
        assert!(!a.looks.iter().any(|l| l.id == lyrics.id));
        d.looks = a.looks.clone();
        d.masks = a.masks.clone();
        let p = preview(&d, &req3);
        assert_eq!(class2(&p, fresh.id.0), C::Identical);
    }

    fn class2(p: &LookImportPreview, id: uuid::Uuid) -> C {
        p.items
            .iter()
            .find(|i| i.id == id.to_string())
            .unwrap()
            .class
    }

    #[test]
    fn a_theme_row_without_its_theme_here_is_left_empty() {
        let d = data();
        let front = d.screens[0].id;
        let mut l = look("Lower third", front, None);
        l.screens[0].template_override = Some(model::TemplateOverride {
            theme: model::Link::named(model::ThemeId::new(), "Made-up Theme"),
            slide: model::TemplateSlideId::new(),
            mapping: Default::default(),
            keep_inline_formatting: true,
            hide_when_empty: true,
        });
        let req = LookImport {
            looks: vec![l.clone()],
            ..Default::default()
        };
        let a = apply(&d, &req).unwrap();
        assert_eq!(a.result.added, 1);
        assert!(a.result.notes[0].contains("Made-up Theme"));
        let got = a.looks.iter().find(|x| x.id == l.id).unwrap();
        assert!(got.screens[0].template_override.is_none());
        assert_eq!(a.writes.len(), 1);
    }

    #[test]
    fn stage_themes_are_kept_for_stage_screens_with_their_layouts_here() {
        let band = model::StageLayout {
            name: "Band".into(),
            ..crate::stage::Template::Notes.layout()
        };
        let speaker = model::StageLayout {
            name: "Speaker".into(),
            ..crate::stage::Template::CurrentNext.layout()
        };
        let d = data_with(&[&band, &speaker]);
        let (front, stage) = (d.screens[0].id, d.screens[1].id);
        let entry = |screen, id, name: &str| model::StageScreenLook {
            screen,
            layout: model::Link::named(id, name),
        };
        // By ID; by name (the package merged it into the collection's "Speaker"); a layout
        // the collection hasn't; an audience screen; a stage screen twice.
        let mut by_id = look("By ID", front, None);
        by_id.stage_screens = vec![
            entry(stage, band.id, "Band"),
            entry(stage, speaker.id, "Speaker"),
        ];
        let mut by_name = look("By name", front, None);
        by_name.stage_screens = vec![entry(stage, model::StageLayoutId::new(), "speaker")];
        let mut gone = look("Gone", front, None);
        gone.stage_screens = vec![entry(stage, model::StageLayoutId::new(), "Made-up Monitor")];
        let mut wrong = look("Wrong", front, None);
        wrong.stage_screens = vec![entry(front, band.id, "Band")];
        let req = LookImport {
            looks: vec![by_id.clone(), by_name.clone(), gone.clone(), wrong.clone()],
            ..Default::default()
        };
        let a = apply(&d, &req).unwrap();
        assert_eq!(a.result.added, 4, "{:?}", a.result);
        let got = |id: model::LookId| a.looks.iter().find(|l| l.id == id).unwrap();
        assert_eq!(got(by_id.id).stage_layout_for(stage), Some(band.id));
        assert_eq!(got(by_id.id).stage_screens.len(), 1);
        assert_eq!(got(by_name.id).stage_layout_for(stage), Some(speaker.id));
        assert_eq!(
            got(by_name.id).stage_screens[0].layout.name.as_deref(),
            Some("Speaker")
        );
        assert!(got(gone.id).stage_screens.is_empty());
        assert!(got(wrong.id).stage_screens.is_empty());
        let notes = &a.result.notes;
        assert!(
            notes
                .iter()
                .any(|n| n.contains("Made-up Monitor") && n.contains("“Gone”")),
            "{notes:?}"
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("“Wrong”") && n.contains("not a stage screen")),
            "{notes:?}"
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("“By ID”") && n.contains("not a stage screen")),
            "{notes:?}"
        );
        assert_eq!(notes.len(), 3, "{notes:?}");
    }
}

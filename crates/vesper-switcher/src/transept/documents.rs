//! Transept's scenes made here and its titles as **Vesper documents** of the collection this
//! box shows (kinds `transeptScene` and `transeptTitle`, see `protocol::TranseptSceneDoc`), so
//! the Codex carries them like every other collection document: Send to and Open from between
//! Codexes, two-way sync per collection, packages, the trash and a collection's export. The
//! cameras, their own scenes, the other inputs, the global layers, the rundowns and the rest
//! stay the box's (`machine/transept.json`): they are its hardware and its show.
//!
//! - **One view:** the library works on one document ([`Doc`]) as before; its made scenes
//!   come from the collection's scene documents and its title inputs from the title
//!   documents ([`compose`]). The settings file keeps the rest ([`machine_part`]).
//! - **Writes:** a change saved here ([`Transept::save`]) writes the scenes and titles it
//!   changed into the collection first (through the Codex writer; a show box forwards them to
//!   its Codex), then the settings file. Nothing is kept when the Codex refuses (a show box
//!   whose Codex can't be reached answers `503`).
//! - **Changes from anywhere** (an edit here or on another box, a sync, a package, a switch of
//!   collection) reach the running engine ([`Transept::take_documents`], called whenever the
//!   server's documents change): titles set again, scenes added, renamed, removed and their
//!   layers sent again.
//! - **The box's own show-time state** is never a Codex write: layers an operator showed or
//!   hid and a title's live text ([`Doc::shown`], [`Doc::title_text`], kept where they differ
//!   from the documents), and the order of the scenes ([`Doc::scene_order`]; new scenes from
//!   the collection go last, by their sort key).
//! - **Moved, once:** scenes and titles a settings file from before still holds (an older
//!   server, a settings backup restored) are written into the collection at the next start or
//!   restore and leave the file; while the collection can't take them they stay in the file
//!   and the library works from it as before.
//! - **Input missing:** a scene naming a camera, input or scene this box doesn't have is kept;
//!   the layer shows nothing and the scene's `problem` says so ([`super::library`]).

use super::*;
use protocol::{TranseptInputSource, TranseptSceneDoc, TranseptTitleDoc};

/// Transept's documents in a collection (sorted by sort key, as the collection keeps them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Documents {
    /// Scenes made in the library.
    pub scenes: Arc<Vec<TranseptSceneDoc>>,
    /// Titles.
    pub titles: Arc<Vec<TranseptTitleDoc>>,
}

/// A document to write (`Some`) or remove (`None`), by ID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DocChange {
    /// A scene.
    Scene(String, Option<TranseptSceneDoc>),
    /// A title.
    Title(String, Option<TranseptTitleDoc>),
}

fn is_title(i: &TranseptInput) -> bool {
    matches!(i.source, TranseptInputSource::Title { .. })
}

/// A scene made here as its document: with the names of the cameras and inputs it shows (as
/// `view` has them, else as `before` had them). A layer showing a camera's own scene is
/// written as a layer of that camera (the same picture: a camera's scene is its camera, full
/// frame), since a camera's scene is the box's own and its ID differs on every box (and when
/// the camera is added again); the camera's name finds it anywhere.
fn scene_doc(
    s: &TranseptScene,
    sort_key: String,
    view: &Doc,
    before: Option<&TranseptSceneDoc>,
) -> TranseptSceneDoc {
    let mut layers = s.layers.clone();
    for l in &mut layers {
        if let LayerSource::Scene { scene } = &l.source
            && let Some(camera) = view
                .scenes
                .iter()
                .find(|x| &x.id == scene)
                .and_then(|x| x.camera.clone())
        {
            l.source = LayerSource::Camera { camera };
        }
    }
    let mut names = std::collections::BTreeMap::new();
    for l in &layers {
        let (id, here) = match &l.source {
            LayerSource::Camera { camera } => (
                camera,
                view.cameras
                    .iter()
                    .find(|c| &c.id == camera)
                    .map(|c| c.name.clone()),
            ),
            LayerSource::Input { input } => (
                input,
                view.inputs
                    .iter()
                    .find(|i| &i.id == input)
                    .map(|i| i.name.clone()),
            ),
            _ => continue,
        };
        if let Some(name) = here.or_else(|| before.and_then(|b| b.names.get(id).cloned())) {
            names.insert(id.clone(), name);
        }
    }
    TranseptSceneDoc {
        schema_version: model::SCHEMA_VERSION,
        id: s.id.clone(),
        name: s.name.clone(),
        sort_key,
        layers,
        vertical: s.vertical.clone(),
        names,
    }
}

/// Points `s`'s layers showing a camera or input `view` doesn't have at the one there of the
/// name `names` gives it (ignoring case); `true` when any changed.
fn resolve(
    s: &mut TranseptScene,
    view: &Doc,
    names: &std::collections::BTreeMap<String, String>,
) -> bool {
    let mut changed = false;
    for l in &mut s.layers {
        if library::source_exists(view, &l.source) {
            continue;
        }
        let found = match &l.source {
            LayerSource::Camera { camera } => names.get(camera).and_then(|n| {
                view.cameras
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(n))
                    .map(|c| LayerSource::Camera {
                        camera: c.id.clone(),
                    })
            }),
            LayerSource::Input { input } => names.get(input).and_then(|n| {
                view.inputs
                    .iter()
                    .find(|i| i.name.eq_ignore_ascii_case(n))
                    .map(|i| LayerSource::Input {
                        input: i.id.clone(),
                    })
            }),
            _ => None,
        };
        if let Some(f) = found {
            l.source = f;
            changed = true;
        }
    }
    changed
}

/// The scenes of `doc` from the collection whose layers show a camera or input it doesn't
/// have, pointed at the one of the same name it has now (a camera or input added or
/// renamed); `true` when any changed (they are then saved as documents).
pub(super) fn relink(doc: &mut Doc, known: &Documents) -> bool {
    let view = doc.clone();
    let mut changed = false;
    for s in doc.scenes.iter_mut().filter(|s| s.camera.is_none()) {
        if let Some(d) = known.scenes.iter().find(|d| d.id == s.id) {
            changed |= resolve(s, &view, &d.names);
        }
    }
    changed
}

/// A title input as its document (`None`: not a title).
fn title_doc(i: &TranseptInput, sort_key: String) -> Option<TranseptTitleDoc> {
    let TranseptInputSource::Title { title } = &i.source else {
        return None;
    };
    Some(TranseptTitleDoc {
        schema_version: model::SCHEMA_VERSION,
        id: i.id.clone(),
        name: i.name.clone(),
        sort_key,
        title: title.clone(),
    })
}

/// The box's own part of `doc`, for the settings file: the cameras' scenes, the inputs but
/// titles, the order of the scenes, and where the shown scenes' layers and the titles' text
/// differ from their documents in `known` (the box's show-time state).
pub(super) fn machine_part(doc: &Doc, known: &Documents) -> Doc {
    let mut out = doc.clone();
    out.scene_order = doc.scenes.iter().map(|s| s.id.clone()).collect();
    out.shown.clear();
    out.title_text.clear();
    for s in doc.scenes.iter().filter(|s| s.camera.is_none()) {
        let Some(d) = known.scenes.iter().find(|d| d.id == s.id) else {
            continue;
        };
        let differ: std::collections::BTreeMap<u32, bool> = s
            .layers
            .iter()
            .filter_map(|l| {
                let dl = d.layers.iter().find(|x| x.id == l.id)?;
                (dl.visible != l.visible).then_some((l.id, l.visible))
            })
            .collect();
        if !differ.is_empty() {
            out.shown.insert(s.id.clone(), differ);
        }
    }
    for i in &doc.inputs {
        let TranseptInputSource::Title { title } = &i.source else {
            continue;
        };
        let Some(d) = known.titles.iter().find(|d| d.id == i.id) else {
            continue;
        };
        if d.title.text != title.text || d.title.subtext != title.subtext {
            out.title_text
                .insert(i.id.clone(), [title.text.clone(), title.subtext.clone()]);
        }
    }
    out.scenes.retain(|s| s.camera.is_some());
    out.inputs.retain(|i| !is_title(i));
    out
}

/// Drops the box's show-time overrides in `part` ([`machine_part`]) of layers whose source
/// the documents changed from `before` to `after`: an edit elsewhere may give a layer's
/// number to another layer, which this box's shown or hidden must not land on.
pub(super) fn drop_moved_shown(part: &mut Doc, before: &Documents, after: &Documents) {
    let source = |docs: &Documents, scene: &str, layer: u32| {
        docs.scenes
            .iter()
            .find(|d| d.id == scene)
            .and_then(|d| d.layers.iter().find(|l| l.id == layer))
            .map(|l| l.source.clone())
    };
    part.shown.retain(|scene, layers| {
        layers.retain(|id, _| {
            let was = source(before, scene, *id);
            was.is_some() && was == source(after, scene, *id)
        });
        !layers.is_empty()
    });
}

/// `base` (the box's part, [`machine_part`]) with the scenes and titles of `known`: the
/// scenes in `order` (the ones it doesn't list last, cameras' first, then by sort key), the
/// titles after the other inputs; the box's show-time state applied.
pub(super) fn compose(base: &Doc, order: &[String], known: &Documents) -> Doc {
    let mut out = base.clone();
    let mut scenes: Vec<TranseptScene> = base
        .scenes
        .iter()
        .filter(|s| s.camera.is_some())
        .cloned()
        .collect();
    for d in known.scenes.iter() {
        let mut layers = d.layers.clone();
        if let Some(shown) = base.shown.get(&d.id) {
            for l in &mut layers {
                if let Some(v) = shown.get(&l.id) {
                    l.visible = *v;
                }
            }
        }
        scenes.push(TranseptScene {
            id: d.id.clone(),
            name: d.name.clone(),
            camera: None,
            layers,
            vertical: d.vertical.clone(),
            problem: None,
        });
    }
    let pos = |id: &str| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
    // (Stable: what `order` doesn't list keeps its place among itself.)
    scenes.sort_by_key(|s| pos(&s.id));
    out.scenes = scenes;
    let mut inputs: Vec<TranseptInput> = base
        .inputs
        .iter()
        .filter(|i| !is_title(i))
        .cloned()
        .collect();
    for d in known.titles.iter() {
        let mut title = d.title.clone();
        if let Some([text, subtext]) = base.title_text.get(&d.id) {
            title.text = text.clone();
            title.subtext = subtext.clone();
        }
        inputs.push(TranseptInput {
            id: d.id.clone(),
            name: d.name.clone(),
            source: TranseptInputSource::Title { title },
        });
    }
    out.inputs = inputs;
    // A camera or input named by a scene from another box: this box's of the same name.
    let view = out.clone();
    for s in out.scenes.iter_mut().filter(|s| s.camera.is_none()) {
        if let Some(d) = known.scenes.iter().find(|d| d.id == s.id) {
            resolve(s, &view, &d.names);
        }
    }
    // (The order and the show-time state are the view's own now; the settings file gets them
    // again from it, [`machine_part`].)
    out.scene_order.clear();
    out.shown.clear();
    out.title_text.clear();
    out
}

/// The documents a change from `old` to `new` writes: the scenes made here and the titles
/// that are new or changed (with their sort key in `known`, or after the last one), and
/// those gone.
pub(super) fn changes(old: &Doc, new: &Doc, known: &Documents) -> Vec<DocChange> {
    let mut out = Vec::new();
    let mut last = known.scenes.iter().map(|d| d.sort_key.clone()).max();
    for s in new.scenes.iter().filter(|s| s.camera.is_none()) {
        if old.scenes.iter().any(|o| o == s) {
            continue;
        }
        let before = known.scenes.iter().find(|d| d.id == s.id);
        let key = match before {
            Some(d) => d.sort_key.clone(),
            None => {
                let k = model::sort_key_between(last.as_deref(), None);
                last = Some(k.clone());
                k
            }
        };
        out.push(DocChange::Scene(
            s.id.clone(),
            Some(scene_doc(s, key, new, before)),
        ));
    }
    for s in old.scenes.iter().filter(|s| s.camera.is_none()) {
        if !new.scenes.iter().any(|n| n.id == s.id) {
            out.push(DocChange::Scene(s.id.clone(), None));
        }
    }
    let mut last = known.titles.iter().map(|d| d.sort_key.clone()).max();
    for i in new.inputs.iter().filter(|i| is_title(i)) {
        if old.inputs.iter().any(|o| o == i) {
            continue;
        }
        let key = match known.titles.iter().find(|d| d.id == i.id) {
            Some(d) => d.sort_key.clone(),
            None => {
                let k = model::sort_key_between(last.as_deref(), None);
                last = Some(k.clone());
                k
            }
        };
        out.extend(title_doc(i, key).map(|d| DocChange::Title(i.id.clone(), Some(d))));
    }
    for i in old.inputs.iter().filter(|i| is_title(i)) {
        if !new.inputs.iter().any(|n| n.id == i.id) {
            out.push(DocChange::Title(i.id.clone(), None));
        }
    }
    out
}

/// `known` with `changes` written.
pub(super) fn apply(known: &mut Documents, changes: &[DocChange]) {
    let mut scenes = (*known.scenes).clone();
    let mut titles = (*known.titles).clone();
    for c in changes {
        match c {
            DocChange::Scene(id, d) => {
                scenes.retain(|x| &x.id != id);
                scenes.extend(d.clone());
            }
            DocChange::Title(id, d) => {
                titles.retain(|x| &x.id != id);
                titles.extend(d.clone());
            }
        }
    }
    scenes.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
    titles.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
    known.scenes = Arc::new(scenes);
    known.titles = Arc::new(titles);
}

impl Transept {
    /// The library's documents in the collection this box shows (`None`: not on a server).
    fn documents_now(&self) -> Option<Documents> {
        self.host.get()?.documents()
    }

    /// `file` (the settings file as read) with the collection's scenes and titles, and the
    /// documents taken (`None`: the library works from the file alone: not on a server, or
    /// the scenes and titles it still holds couldn't be moved into the collection). Those it
    /// still holds are written as documents first (a document already there wins). The
    /// config lock held.
    pub(super) fn with_documents(&self, file: Doc) -> (Doc, Option<Documents>) {
        let Some(host) = self.host.get() else {
            return (file, None);
        };
        let Some(mut docs) = host.documents() else {
            return (file, None);
        };
        let order: Vec<String> = if file.scene_order.is_empty() {
            file.scenes.iter().map(|s| s.id.clone()).collect()
        } else {
            file.scene_order.clone()
        };
        let mut bare = file.clone();
        bare.scenes.retain(|s| s.camera.is_some());
        bare.inputs.retain(|i| !is_title(i));
        let mut moved = changes(&bare, &file, &docs);
        moved.retain(|c| match c {
            DocChange::Scene(id, _) => !docs.scenes.iter().any(|d| &d.id == id),
            DocChange::Title(id, _) => !docs.titles.iter().any(|d| &d.id == id),
        });
        if !moved.is_empty() {
            if let Err(e) = host.write_documents(moved.clone()) {
                tracing::warn!(
                    "Transept: the scenes and titles in the settings file stay there for now (the collection didn't take them: {})",
                    e.message
                );
                return (file, None);
            }
            tracing::info!(
                documents = moved.len(),
                "Transept: scenes and titles moved from the settings file into the collection"
            );
            apply(&mut docs, &moved);
        }
        // The file's own show-time state applies to the documents.
        let mut doc = compose(&file, &order, &docs);
        sync_scenes(&mut doc);
        (doc, Some(docs))
    }

    /// Takes the collection's scenes and titles as they are now (blocking; called whenever
    /// the server's documents changed: an edit here or elsewhere, a sync, a package, a switch
    /// of collection): the library and the running engine follow. Nothing before the
    /// library took them at its start, or once the server stopped.
    pub fn take_documents(&self) {
        let c = lock(&self.config);
        if c.stopped {
            return;
        }
        let Some(docs) = self.documents_now() else {
            return;
        };
        let (old, known) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.known.clone())
        };
        let Some(known) = known else { return };
        if known == docs {
            return;
        }
        let order: Vec<String> = old.scenes.iter().map(|s| s.id.clone()).collect();
        let mut part = machine_part(&old, &known);
        drop_moved_shown(&mut part, &known, &docs);
        let mut doc = compose(&part, &order, &docs);
        sync_scenes(&mut doc);
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc.clone();
            inner.known = Some(docs);
            for i in old.inputs.iter().filter(|i| is_title(i)) {
                if !doc.inputs.iter().any(|n| n.id == i.id) {
                    inner.input_problems.remove(&i.id);
                }
            }
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            self.follow_documents(&engine, &old, &doc);
        }
        if let Err(e) = self.save_file(&doc) {
            tracing::warn!("Transept: {}", e.message);
        }
        drop(c);
        self.publish_program_now();
        self.refresh_multiview();
        self.publish();
    }

    /// The running engine follows the library's change from `old` to `new` (scenes and
    /// titles from the collection).
    fn follow_documents(&self, engine: &Engine, old: &Doc, new: &Doc) {
        for i in old.inputs.iter().filter(|i| is_title(i)) {
            match new.inputs.iter().find(|n| n.id == i.id) {
                None => self.detach_input(engine, &i.id),
                Some(n) if n != i => {
                    let on = lock(&engine.extra).get(&i.id).copied();
                    match (on, &n.source) {
                        (Some(k), TranseptInputSource::Title { title }) => {
                            if let Err(e) = engine.sw.rename_input(k, &n.name) {
                                tracing::warn!(input = %n.name, "Transept: renaming the input: {e}");
                            }
                            self.set_problem(
                                &n.id,
                                engine.sw.set_title(k, library::title_of(title)).err(),
                            );
                        }
                        _ => {
                            self.detach_input(engine, &i.id);
                            self.attach_input(engine, n);
                        }
                    }
                }
                Some(_) => {}
            }
        }
        for n in new.inputs.iter().filter(|i| is_title(i)) {
            if !old.inputs.iter().any(|i| i.id == n.id) {
                self.attach_input(engine, n);
            }
        }
        for s in &old.scenes {
            if !new.scenes.iter().any(|n| n.id == s.id) {
                self.detach_scene_now(&s.id);
            }
        }
        for s in &new.scenes {
            let on = lock(&engine.scenes).get(&s.id).copied();
            match on {
                Some(input) => {
                    if old
                        .scenes
                        .iter()
                        .find(|o| o.id == s.id)
                        .is_some_and(|o| o.name != s.name)
                        && let Err(e) = engine.sw.rename_input(input, &s.name)
                    {
                        tracing::warn!(scene = %s.name, "Transept: renaming the scene: {e}");
                    }
                }
                None => match engine.sw.add_input(&s.name, Source::Scene) {
                    Ok(input) => {
                        lock(&engine.scenes).insert(s.id.clone(), input);
                    }
                    Err(e) => {
                        tracing::warn!(scene = %s.name, "Transept: the engine didn't take the scene: {e}")
                    }
                },
            }
        }
        // Every scene's layers (a scene may show one just added, or a title set up again).
        self.resend_all(engine);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{SceneLayer, TranseptTitle};

    fn scene(id: &str, name: &str, layers: Vec<SceneLayer>) -> TranseptScene {
        TranseptScene {
            id: id.into(),
            name: name.into(),
            camera: None,
            layers,
            vertical: None,
            problem: None,
        }
    }

    fn title(id: &str, text: &str) -> TranseptInput {
        TranseptInput {
            id: id.into(),
            name: format!("Title {id}"),
            source: TranseptInputSource::Title {
                title: TranseptTitle {
                    text: text.into(),
                    ..TranseptTitle::default()
                },
            },
        }
    }

    fn colour(id: u32) -> SceneLayer {
        SceneLayer::full(
            id,
            LayerSource::Colour {
                colour: "#102030".into(),
            },
        )
    }

    /// The scenes made here and the titles become documents; the file keeps the cameras'
    /// scenes, the other inputs and the box's show-time state; composing gives the same view
    /// back.
    #[test]
    fn documents_and_the_box_s_part_make_the_library_again() {
        let mut doc = Doc::default();
        doc.scenes.push(TranseptScene {
            camera: Some("cam".into()),
            ..scene("c", "Cam", vec![])
        });
        doc.scenes
            .push(scene("s1", "Wide", vec![colour(1), colour(2)]));
        doc.scenes.push(scene("s2", "Close", vec![colour(1)]));
        doc.inputs.push(TranseptInput {
            id: "net".into(),
            name: "Net".into(),
            source: TranseptInputSource::Network {
                source: "HOST (x)".into(),
            },
        });
        doc.inputs.push(title("t1", "Welcome"));
        let mut known = Documents::default();
        let written = changes(&Doc::default(), &doc, &known);
        assert_eq!(written.len(), 3, "two scenes and a title: {written:?}");
        apply(&mut known, &written);
        assert!(known.scenes[0].sort_key < known.scenes[1].sort_key);

        // Show-time state: a layer hidden, the title's text changed live.
        let mut live = doc.clone();
        live.scenes[1].layers[1].visible = false;
        if let TranseptInputSource::Title { title } = &mut live.inputs[1].source {
            title.text = "Pastor".into();
        }
        assert!(
            changes(&doc, &live, &known).len() == 2,
            "an admin's save writes them"
        );
        let file = machine_part(&live, &known);
        assert_eq!(file.scenes.len(), 1, "only the camera's scene");
        assert_eq!(file.inputs.len(), 1, "no titles");
        assert!(!file.shown["s1"][&2]);
        assert_eq!(file.title_text["t1"][0], "Pastor");
        let order = file.scene_order.clone();
        let back = compose(&file, &order, &known);
        assert_eq!(back.scenes, live.scenes);
        assert_eq!(back.inputs, live.inputs);
    }

    /// A scene new in the collection goes last; one gone leaves; the order kept on the box
    /// wins over the documents' sort keys.
    #[test]
    fn the_box_keeps_its_order_and_new_scenes_go_last() {
        let mut doc = Doc::default();
        doc.scenes.push(scene("s1", "A", vec![]));
        doc.scenes.push(scene("s2", "B", vec![]));
        let mut known = Documents::default();
        let written = changes(&Doc::default(), &doc, &known);
        apply(&mut known, &written);
        let mut more = known.clone();
        apply(
            &mut more,
            &[DocChange::Scene(
                "s0".into(),
                Some(TranseptSceneDoc {
                    schema_version: 2,
                    id: "s0".into(),
                    name: "First by key".into(),
                    sort_key: String::new(),
                    layers: vec![],
                    vertical: None,
                    names: Default::default(),
                }),
            )],
        );
        let order = vec!["s2".to_string(), "s1".to_string()];
        let back = compose(&machine_part(&doc, &known), &order, &more);
        let ids: Vec<&str> = back.scenes.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s2", "s1", "s0"]);
        apply(&mut more, &[DocChange::Scene("s1".into(), None)]);
        let back = compose(&machine_part(&doc, &known), &order, &more);
        let ids: Vec<&str> = back.scenes.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["s2", "s0"]);
    }

    /// A scene's document names the inputs it shows: on a box without that ID, the input of
    /// the same name there is shown (also once one is added).
    #[test]
    fn a_missing_input_is_found_by_its_name() {
        let mut here = Doc::default();
        here.inputs.push(TranseptInput {
            id: "logo-a".into(),
            name: "Logo".into(),
            source: TranseptInputSource::Colour {
                colour: "#ffffff".into(),
            },
        });
        here.scenes.push(scene(
            "s1",
            "Branded",
            vec![SceneLayer::full(
                1,
                LayerSource::Input {
                    input: "logo-a".into(),
                },
            )],
        ));
        let mut known = Documents::default();
        let written = changes(&Doc::default(), &here, &known);
        apply(&mut known, &written);
        assert_eq!(known.scenes[0].names["logo-a"], "Logo");

        // Another box: its logo has another ID.
        let mut there = Doc::default();
        let found = compose(&there, &[], &known);
        assert!(library::scene_problem(&found, &found.scenes[0], None).is_some());
        there.inputs.push(TranseptInput {
            id: "logo-b".into(),
            name: "LOGO".into(),
            source: TranseptInputSource::Colour {
                colour: "#ffffff".into(),
            },
        });
        let found = compose(&there, &[], &known);
        assert_eq!(
            found.scenes[0].layers[0].source,
            LayerSource::Input {
                input: "logo-b".into()
            }
        );
        // Added later: relinked.
        let mut later = compose(&Doc::default(), &[], &known);
        later.inputs.push(there.inputs[0].clone());
        assert!(relink(&mut later, &known));
        assert!(library::scene_problem(&later, &later.scenes[0], None).is_none());
    }

    /// A scene from elsewhere naming an input this box doesn't have says so, and is kept.
    #[test]
    fn a_missing_input_is_the_scene_s_problem() {
        let mut doc = Doc::default();
        let s = scene(
            "s1",
            "Wide",
            vec![SceneLayer::full(
                1,
                LayerSource::Input {
                    input: "elsewhere".into(),
                },
            )],
        );
        doc.scenes.push(s.clone());
        let p = library::scene_problem(&doc, &s, None).expect("a problem");
        assert!(p.starts_with("input missing"), "{p}");
        doc.inputs.push(TranseptInput {
            id: "elsewhere".into(),
            name: "Now here".into(),
            source: TranseptInputSource::Colour {
                colour: "#000000".into(),
            },
        });
        assert_eq!(library::scene_problem(&doc, &s, None), None);
    }
    fn camera_doc(cam: &str, name: &str, scene_id: &str) -> Doc {
        let mut d = Doc::default();
        d.cameras.push(TranseptCamera {
            id: cam.into(),
            name: name.into(),
            model: Default::default(),
            source: None,
            keep_connected: false,
            control: Default::default(),
            presets: Vec::new(),
        });
        d.scenes.push(TranseptScene {
            camera: Some(cam.into()),
            ..scene(
                scene_id,
                name,
                vec![SceneLayer::full(
                    1,
                    LayerSource::Camera { camera: cam.into() },
                )],
            )
        });
        d
    }

    /// A layer showing a camera's own scene (its ID is this box's alone, new when the camera
    /// is added again) is written as a layer of that camera, named: another box, or this one
    /// with the camera added again, shows its camera of that name.
    #[test]
    fn a_camera_s_scene_in_a_scene_is_its_camera_in_the_document() {
        let mut here = camera_doc("cam-a", "Wide", "cam-scene-a");
        let mut over = SceneLayer::full(
            1,
            LayerSource::Scene {
                scene: "cam-scene-a".into(),
            },
        );
        over.rect = [0.5, 0.5, 0.5, 0.5];
        here.scenes.push(scene("s1", "Talk", vec![over, colour(2)]));
        let mut known = Documents::default();
        let written = changes(&Doc::default(), &here, &known);
        apply(&mut known, &written);
        let d = &known.scenes[0];
        assert_eq!(
            d.layers[0].source,
            LayerSource::Camera {
                camera: "cam-a".into()
            }
        );
        assert_eq!(d.layers[0].rect, [0.5, 0.5, 0.5, 0.5], "placed the same");
        assert_eq!(d.names["cam-a"], "Wide");

        // Another box (or the camera added again): another ID, another scene ID.
        let there = camera_doc("cam-b", "WIDE", "cam-scene-b");
        let found = compose(&there, &[], &known);
        let s = found.scenes.iter().find(|s| s.id == "s1").unwrap();
        assert_eq!(
            s.layers[0].source,
            LayerSource::Camera {
                camera: "cam-b".into()
            }
        );
        assert_eq!(library::scene_problem(&found, s, None), None);
    }

    /// Scenes from documents that show each other in a loop (each checked alone as it came)
    /// say so; a missing camera is named by its document's name, not its ID.
    #[test]
    fn a_loop_from_documents_and_missing_names_are_the_scene_s_problem() {
        let show = |id: &str| SceneLayer::full(1, LayerSource::Scene { scene: id.into() });
        let mut known = Documents::default();
        let mut a = Doc::default();
        a.scenes.push(scene("s1", "A", vec![show("s2")]));
        a.scenes.push(scene("s2", "B", vec![show("s1")]));
        a.scenes.push(scene("s3", "C", vec![colour(1)]));
        let written = changes(&Doc::default(), &a, &known);
        apply(&mut known, &written);
        let doc = compose(&Doc::default(), &[], &known);
        for id in ["s1", "s2"] {
            let s = doc.scenes.iter().find(|s| s.id == id).unwrap();
            let p = library::scene_problem(&doc, s, None).expect("a loop");
            assert!(p.contains("itself"), "{p}");
        }
        let c = doc.scenes.iter().find(|s| s.id == "s3").unwrap();
        assert_eq!(library::scene_problem(&doc, c, None), None);

        let mut names = std::collections::BTreeMap::new();
        names.insert("cam-x".to_string(), "Pulpit".to_string());
        let s = scene(
            "s4",
            "D",
            vec![SceneLayer::full(
                1,
                LayerSource::Camera {
                    camera: "cam-x".into(),
                },
            )],
        );
        let p = library::scene_problem(&Doc::default(), &s, Some(&names)).unwrap();
        assert!(p.contains("\"Pulpit\""), "{p}");
        assert!(!p.contains("cam-x"), "{p}");
    }

    /// A layer hidden here, its number then given to another layer by an edit elsewhere: the
    /// other layer isn't hidden; a layer whose source stayed keeps the box's state.
    #[test]
    fn a_reused_layer_number_drops_the_box_s_shown_state() {
        let mut doc = Doc::default();
        doc.scenes
            .push(scene("s1", "A", vec![colour(1), colour(2)]));
        let mut known = Documents::default();
        let written = changes(&Doc::default(), &doc, &known);
        apply(&mut known, &written);
        let mut live = compose(&Doc::default(), &[], &known);
        live.scenes[0].layers[0].visible = false;
        live.scenes[0].layers[1].visible = false;
        // Elsewhere: layer 1 removed and its number reused for an input; layer 2 kept.
        let mut edited = known.clone();
        let mut d = edited.scenes[0].clone();
        d.layers[0].source = LayerSource::Input {
            input: "logo".into(),
        };
        apply(&mut edited, &[DocChange::Scene("s1".into(), Some(d))]);
        let mut part = machine_part(&live, &known);
        drop_moved_shown(&mut part, &known, &edited);
        let back = compose(&part, &[], &edited);
        assert!(back.scenes[0].layers[0].visible, "another layer now");
        assert!(!back.scenes[0].layers[1].visible, "the same layer: kept");
    }
}

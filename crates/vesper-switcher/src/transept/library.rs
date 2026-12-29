//! Transept's library: the **inputs** besides cameras (network sources, stills from Vesper's
//! media library, colours, Vesper's own screens, titles and camera presets), the **scenes**
//! made here (layers placed, cropped, faded; the cameras' automatic scenes stay as they are
//! and can be duplicated into editable ones), the **global layers** drawn over every scene,
//! and the **multiview's layout** for the app's thumbnails.
//!
//! - **Kept** in `machine/transept.json` with the rest ([`super::SETTINGS_FILE`]), except the
//!   scenes made here and the titles: those are documents of the collection the box shows
//!   ([`super::documents`]), so the Codex carries them. Put back at every engine start:
//!   inputs first (after the cameras), then every scene as an empty scene input, then the
//!   global layers' definitions, then each scene's layers (so a scene may show another,
//!   nested at most [`TRANSEPT_MAX_NESTING`] deep, never itself).
//! - **Input missing:** a scene from the Codex may name a camera, an input or a scene this box
//!   doesn't have: that layer shows nothing (transparent on the engine) and the scene's `problem`
//!   says so, until one with that ID exists here. The scene is kept and stays editable here
//!   (its missing layers kept as they are).
//! - **Layers** are the engine's `scene_items`, numbered by us (`SceneLayer::id`, kept by
//!   the engine as given), so an operator's show or hide (`scene_layer_visible`, with the
//!   layer's fade) names the same layer across restarts. A scene's layers are sent with a
//!   copy of each global layer on top (`global: Some(id)`, numbered
//!   [`GLOBAL_LAYER_BASE`] + the global layer's number), so a scene sent again keeps them.
//! - **Screens as inputs**: the display lends the screen's pictures, with their alpha, as an
//!   IDN source of this machine ([`Host::screen`]); the engine has it as a network input, kept
//!   connected. A thread per screen input gives the engine a new input in the old one's places
//!   when the source is somewhere else (the display started again). It ends with its engine or
//!   its input.
//! - **Stills** are read from the media library once, at attach (fitted within the
//!   program's size), and handed over as pictures (`Source::Still`): no encode or decode.
//! - **Titles** are drawn by the engine (`Source::Title`, `set_title`) from a text, a
//!   second line and a style; operators change the text live.
//! - **Camera presets** (`Source::Ptz`): the engine moves the camera to the preset when a
//!   scene showing the input goes to preview, or straight to program.
//! - **In use** (a layer, a global layer, a preset input, the luma wipe's pattern or a
//!   rundown item names it), a camera, an input or a scene isn't removed: `409` names what
//!   uses it.

use super::*;
use idn_switcher::frame::Sampling;
use idn_switcher::{Frame, title};
use protocol::{
    LayerSource, MultiviewTile, MultiviewTileKind, PutTitleText, PutTranseptInput,
    PutTranseptScene, TRANSEPT_MAX_FADE_S, TRANSEPT_MAX_GLOBAL_LAYERS, TRANSEPT_MAX_INPUTS,
    TRANSEPT_MAX_LAYERS, TRANSEPT_MAX_NESTING, TRANSEPT_MAX_SCENES, TitleStyle, TranseptInput,
    TranseptInputEntry, TranseptInputSource, TranseptTitle,
};

/// A global layer's copy in a scene is numbered this plus the global layer's number (a
/// scene's own layers stay below it).
pub const GLOBAL_LAYER_BASE: u32 = 0x1_0000;

/// A title (an operator's to change).
fn is_title(s: &TranseptInputSource) -> bool {
    matches!(s, TranseptInputSource::Title { .. })
}

/// `403`: an operator changes titles only.
fn only_titles() -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "only an admin changes inputs other than titles",
    )
}

/// What names a thing of the library (for "in use" checks).
#[derive(Clone, Copy)]
enum Ref<'a> {
    Camera(&'a str),
    Input(&'a str),
    Scene(&'a str),
}

impl Transept {
    /// Lends the library Vesper's screens and media library (the server's start).
    pub fn set_host(&self, host: Arc<dyn Host>) {
        let _ = self.host.set(host);
    }

    /// The server (`None`: there is none yet).
    pub(crate) fn host(&self) -> Option<&Arc<dyn Host>> {
        self.host.get()
    }

    /// What the server hands the engine at a start now (nothing without a server).
    pub fn discovery(&self) -> Discovery {
        self.host
            .get()
            .map_or_else(Discovery::default, |h| h.discovery())
    }

    /// The server's sound desk.
    pub fn desk(&self) -> Option<Arc<dyn crate::Desk>> {
        self.host.get()?.desk()
    }

    /// Vesper's program sound from now on.
    pub fn program_sound(&self) -> Option<Box<dyn vesper_core::sound::ProgramSound>> {
        self.host.get()?.program_sound()
    }

    /// One input with its problem.
    pub fn input(&self, id: &str) -> Result<TranseptInputEntry, ApiError> {
        let inner = lock(&self.inner);
        let i = find_input(&inner.doc, id)?;
        Ok(input_entry(&inner, i))
    }

    /// Adds an input under `id` (a new UUID made by the caller; blocking).
    pub fn add_input(
        &self,
        id: &str,
        put: PutTranseptInput,
    ) -> Result<TranseptInputEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.inputs.len() >= TRANSEPT_MAX_INPUTS {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("at most {TRANSEPT_MAX_INPUTS} inputs"),
            ));
        }
        if find_input(&doc, id).is_ok() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("there is an input {id} already"),
            ));
        }
        let input = self.checked_input(&doc, id, put)?;
        doc.inputs.push(input.clone());
        // Scenes from the collection naming an input of this name show it now.
        let relinked = self.relink(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        // Bound first: a guard in an `if let` scrutinee lives through its block, and the
        // engine calls below lock `inner` again (a deadlock: every change hung). So below.
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.attach_input(&engine, &input);
            if relinked {
                self.resend_all(&engine);
            }
        }
        self.refresh_multiview();
        self.publish();
        self.input(id)
    }

    /// Changes an input, whole (blocking): a title's text or a new name is changed in place;
    /// anything else sets the input up again in the engine, every scene and global layer
    /// showing it sent again. `titles_only` (an operator's change): `403` unless the input is
    /// a title and stays one (checked here, under the lock: it may have changed since the
    /// caller looked).
    pub fn update_input(
        &self,
        id: &str,
        put: PutTranseptInput,
        titles_only: bool,
    ) -> Result<TranseptInputEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = input_index(&doc, id)?;
        if titles_only && !(is_title(&doc.inputs[i].source) && is_title(&put.source)) {
            return Err(only_titles());
        }
        let before = doc.inputs[i].clone();
        let input = self.checked_input(&doc, id, put)?;
        doc.inputs[i] = input.clone();
        let relinked = self.relink(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = &engine
            && relinked
        {
            self.resend_all(engine);
        }
        if let Some(engine) = engine {
            let known = lock(&engine.extra).get(id).copied();
            match (&before.source, &input.source, known) {
                (a, b, Some(n)) if a == b => {
                    if let Err(e) = engine.sw.rename_input(n, &input.name) {
                        tracing::warn!(input = %input.name, "Transept: renaming the input: {e}");
                    }
                }
                (
                    TranseptInputSource::Title { .. },
                    TranseptInputSource::Title { title },
                    Some(n),
                ) => {
                    if let Err(e) = engine.sw.rename_input(n, &input.name) {
                        tracing::warn!(input = %input.name, "Transept: renaming the input: {e}");
                    }
                    self.set_problem(id, engine.sw.set_title(n, title_of(title)).err());
                }
                _ => {
                    self.detach_input(&engine, id);
                    self.attach_input(&engine, &input);
                    self.resend_all(&engine);
                }
            }
        }
        self.refresh_multiview();
        self.publish();
        self.input(id)
    }

    /// Removes an input (blocking); `409` while a layer, a global layer or the luma wipe
    /// uses it. `titles_only` (an operator's removal): `403` unless it is a title (checked
    /// under the lock, as [`Transept::update_input`]).
    pub fn remove_input(&self, id: &str, titles_only: bool) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = input_index(&doc, id)?;
        if titles_only && !is_title(&doc.inputs[i].source) {
            return Err(only_titles());
        }
        in_use(&doc, Ref::Input(id), &doc.inputs[i].name)?;
        doc.inputs.remove(i);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.detach_input(&engine, id);
        }
        lock(&self.inner).input_problems.remove(id);
        self.refresh_multiview();
        self.publish();
        Ok(())
    }

    /// A title's text, live (operators; blocking): `409` not a title.
    pub fn set_title_text(
        &self,
        id: &str,
        put: PutTitleText,
    ) -> Result<TranseptInputEntry, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = input_index(&doc, id)?;
        let TranseptInputSource::Title { title } = &mut doc.inputs[i].source else {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("{} isn't a title", doc.inputs[i].name),
            ));
        };
        title.text = title_line(&put.text, "text")?;
        if let Some(sub) = &put.subtext {
            title.subtext = title_line(sub, "subtext")?;
        }
        let title = title.clone();
        // The live text is the box's own (`super::documents`): never a Codex write.
        self.save_live(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            let known = lock(&engine.extra).get(id).copied();
            if let Some(n) = known {
                self.set_problem(id, engine.sw.set_title(n, title_of(&title)).err());
            }
        }
        self.publish();
        self.input(id)
    }

    /// Points the scenes from the collection at this box's camera or input of the name their
    /// documents give, where they show one it doesn't have (`true`: any changed).
    pub(super) fn relink(&self, doc: &mut Doc) -> bool {
        let known = lock(&self.inner).known.clone();
        known.is_some_and(|k| super::documents::relink(doc, &k))
    }

    /// The font families titles can use (`409` Transept off).
    pub fn fonts(&self) -> Result<Vec<String>, ApiError> {
        Ok(self.engine()?.sw.font_families())
    }

    /// Makes a scene under `id` (a new UUID made by the caller; blocking).
    pub fn add_scene(&self, id: &str, put: PutTranseptScene) -> Result<TranseptScene, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.scenes.iter().filter(|s| s.camera.is_none()).count() >= TRANSEPT_MAX_SCENES {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("at most {TRANSEPT_MAX_SCENES} scenes besides the cameras'"),
            ));
        }
        if find_scene(&doc, id).is_ok() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("there is a scene {id} already"),
            ));
        }
        let scene = checked_scene(&doc, id, put, &[])?;
        doc.scenes.push(scene.clone());
        check_nesting(&doc)?;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.attach_scene_now(&scene);
        self.publish_program_now();
        self.refresh_multiview();
        self.publish();
        Ok(scene)
    }

    /// Changes a scene made here, whole (blocking): `409` a camera's scene.
    pub fn update_scene(&self, id: &str, put: PutTranseptScene) -> Result<TranseptScene, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = scene_index(&doc, id)?;
        editable(&doc.scenes[i])?;
        let mut scene = checked_scene(&doc, id, put, &doc.scenes[i].layers)?;
        scene.vertical = vertical::kept_frames(&doc.scenes[i], &scene.layers);
        doc.scenes[i] = scene.clone();
        check_nesting(&doc)?;
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.attach_scene_now(&scene);
        self.refresh_multiview();
        self.publish();
        Ok(scene)
    }

    /// Removes a scene made here (blocking): `409` a camera's scene, or one another scene
    /// shows. Off the buses with it.
    pub fn remove_scene(&self, id: &str) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = scene_index(&doc, id)?;
        editable(&doc.scenes[i])?;
        in_use(&doc, Ref::Scene(id), &doc.scenes[i].name)?;
        doc.scenes.remove(i);
        sync_scenes(&mut doc);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        self.detach_scene_now(id);
        self.publish_program_now();
        self.refresh_multiview();
        self.publish();
        Ok(())
    }

    /// Copies a scene (a camera's too) into a new scene made here under `new_id`, named
    /// "<name> copy" (blocking).
    pub fn duplicate_scene(&self, id: &str, new_id: &str) -> Result<TranseptScene, ApiError> {
        let (name, layers) = {
            let inner = lock(&self.inner);
            let s = find_scene(&inner.doc, id)?;
            let mut name = format!("{} copy", s.name);
            let mut n = 2;
            while inner
                .doc
                .scenes
                .iter()
                .any(|s| s.name.to_lowercase() == name.to_lowercase())
            {
                name = format!("{} copy {n}", s.name);
                n += 1;
            }
            (name.chars().take(64).collect::<String>(), s.layers.clone())
        };
        self.add_scene(new_id, PutTranseptScene { name, layers })
    }

    /// Puts the scenes in a new order (blocking): `400` unless it lists every scene once.
    pub fn order_scenes(&self, order: &[String]) -> Result<Vec<TranseptScene>, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let mut seen = std::collections::HashSet::new();
        let complete = order.len() == doc.scenes.len()
            && order
                .iter()
                .all(|id| seen.insert(id.as_str()) && doc.scenes.iter().any(|s| &s.id == id));
        if !complete {
            return Err(ApiError::invalid(
                "scenes",
                "list every scene's ID once, in the new order",
            ));
        }
        let mut scenes = std::mem::take(&mut doc.scenes);
        doc.scenes = order
            .iter()
            .filter_map(|id| {
                let i = scenes.iter().position(|s| &s.id == id)?;
                Some(scenes.swap_remove(i))
            })
            .collect();
        self.save(&doc)?;
        lock(&self.inner).doc = doc.clone();
        // A layout of the scenes only follows their order.
        self.refresh_multiview();
        self.publish();
        Ok(doc.scenes)
    }

    /// Shows or hides a scene's layer (operators; blocking), fading over its `fade` on the
    /// running engine (`409` refused: nothing kept); kept, so the next start shows it so too.
    pub fn set_layer_visible(
        &self,
        scene: &str,
        layer: u32,
        on: bool,
    ) -> Result<TranseptScene, ApiError> {
        let _c = lock(&self.config);
        let (mut doc, engine) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.engine.clone())
        };
        let i = scene_index(&doc, scene)?;
        let Some(l) = doc.scenes[i].layers.iter_mut().find(|l| l.id == layer) else {
            return Err(ApiError::new(
                ErrorCode::NotFound,
                format!("no layer {layer} in that scene"),
            ));
        };
        let before = std::mem::replace(&mut l.visible, on);
        let s = doc.scenes[i].clone();
        // The engine first: a refusal keeps nothing.
        let show = |engine: &Engine, on: bool| -> Result<(), ApiError> {
            let input = lock(&engine.scenes).get(scene).copied();
            if let Some(input) = input {
                engine
                    .sw
                    .scene_layer_visible(input, layer, on)
                    .map_err(refused)?;
            }
            // Its vertical framing too.
            let vinput = lock(&engine.vscenes).get(scene).copied();
            if let Some(v) = vinput
                && let Err(e) = engine.sw.scene_layer_visible(v, layer, on)
            {
                tracing::warn!("Transept: a layer of a vertical scene: {e}");
            }
            Ok(())
        };
        if let Some(engine) = &engine {
            show(engine, on)?;
        }
        // The box's own show-time state: never a Codex write (`super::documents`).
        if let Err(e) = self.save_live(&doc) {
            // Not saved: the engine goes back to the stored visibility.
            if let Some(engine) = &engine {
                let _ = show(engine, before);
            }
            return Err(e);
        }
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(s)
    }

    /// Adds a global layer (blocking): drawn over every scene, on top of its own layers.
    /// `409` at most [`TRANSEPT_MAX_GLOBAL_LAYERS`], or a scene with no room left.
    pub fn add_global_layer(&self, put: SceneLayer) -> Result<SceneLayer, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.global_layers.len() >= TRANSEPT_MAX_GLOBAL_LAYERS {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("at most {TRANSEPT_MAX_GLOBAL_LAYERS} global layers"),
            ));
        }
        if let Some(s) = doc
            .scenes
            .iter()
            .find(|s| s.layers.len() + doc.global_layers.len() >= TRANSEPT_MAX_LAYERS)
        {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "{} has no room for another layer (at most {TRANSEPT_MAX_LAYERS}, the global \
                     layers counted)",
                    s.name
                ),
            ));
        }
        let id = doc.global_layers.iter().map(|g| g.id).max().unwrap_or(0) + 1;
        let layer = checked_layer(&doc, None, put, id, "layer")?;
        doc.global_layers.push(layer.clone());
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.resend_all(&engine);
        }
        self.publish();
        Ok(layer)
    }

    /// Changes a global layer, whole (blocking).
    pub fn update_global_layer(&self, id: u32, put: SceneLayer) -> Result<SceneLayer, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = global_index(&doc, id)?;
        let layer = checked_layer(&doc, None, put, id, "layer")?;
        doc.global_layers[i] = layer.clone();
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            self.resend_all(&engine);
        }
        self.publish();
        Ok(layer)
    }

    /// Removes a global layer from every scene (blocking).
    pub fn remove_global_layer(&self, id: u32) -> Result<(), ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = global_index(&doc, id)?;
        doc.global_layers.remove(i);
        self.save(&doc)?;
        lock(&self.inner).doc = doc;
        let engine = lock(&self.inner).engine.clone();
        if let Some(engine) = engine {
            if let Err(e) = engine.sw.remove_global_layer(id) {
                tracing::warn!("Transept: removing global layer {id}: {e}");
            }
            self.resend_all(&engine);
        }
        self.publish();
        Ok(())
    }

    /// Shows or hides a global layer in every scene (operators; blocking), each copy fading
    /// over the layer's `fade` (`409` refused: nothing kept); kept.
    pub fn set_global_visible(&self, id: u32, on: bool) -> Result<SceneLayer, ApiError> {
        let _c = lock(&self.config);
        let (mut doc, engine) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.engine.clone())
        };
        let i = global_index(&doc, id)?;
        let before = std::mem::replace(&mut doc.global_layers[i].visible, on);
        let layer = doc.global_layers[i].clone();
        // The engine first: a refusal keeps nothing.
        if let Some(engine) = &engine {
            engine.sw.global_layer_visible(id, on).map_err(refused)?;
        }
        if let Err(e) = self.save(&doc) {
            // Not saved: the engine goes back to the stored visibility.
            if let Some(engine) = &engine {
                let _ = engine.sw.global_layer_visible(id, before);
            }
            return Err(e);
        }
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(layer)
    }

    /// `409` naming what uses camera `id` (a scene made here, a global layer, a preset
    /// input), before it is removed.
    pub(super) fn camera_in_use(&self, doc: &Doc, id: &str, name: &str) -> Result<(), ApiError> {
        in_use(doc, Ref::Camera(id), name)
    }

    /// Puts every input, scene (layers last, so scenes may show scenes) and global layer of
    /// `doc` on a starting engine (its cameras already on it).
    pub(super) fn attach_library(&self, engine: &Engine, doc: &Doc) {
        lock(&self.inner).input_problems.clear();
        for i in &doc.inputs {
            self.attach_input(engine, i);
        }
        for s in &doc.scenes {
            match engine.sw.add_input(&s.name, Source::Scene) {
                Ok(input) => {
                    lock(&engine.scenes).insert(s.id.clone(), input);
                }
                Err(e) => {
                    tracing::warn!(scene = %s.name, "Transept: the engine didn't take the scene: {e}")
                }
            }
        }
        self.resend_all(engine);
    }

    /// Sends every global layer's definition, every scene's layers and the transition again
    /// (after an input was set up again, or the global layers changed).
    pub(super) fn resend_all(&self, engine: &Engine) {
        let doc = lock(&self.inner).doc.clone();
        for g in &doc.global_layers {
            let mut def = item_of(engine, g);
            // An input gone (a title deleted in the collection): nothing, never black.
            if !source_exists(&doc, &g.source) {
                def.opacity = 0.0;
            }
            if let Err(e) = engine.sw.set_global_layer(def, false) {
                tracing::warn!(layer = g.id, "Transept: the global layer: {e}");
            }
        }
        for s in &doc.scenes {
            let input = lock(&engine.scenes).get(&s.id).copied();
            if let Some(input) = input
                && let Err(e) = engine.sw.scene_items(input, self.items_for(engine, s))
            {
                tracing::warn!(scene = %s.name, "Transept: the scene's layers: {e}");
            }
        }
        self.apply_transition(engine, &doc.transition);
        self.sync_vertical(engine);
    }

    /// Hands the engine `t`, a luma wipe's pattern input looked up.
    pub(super) fn apply_transition(&self, engine: &Engine, t: &TranseptTransition) {
        let pattern = t
            .pattern
            .as_ref()
            .and_then(|p| lock(&engine.extra).get(p).copied());
        let (kind, secs) = engine_transition(t, pattern);
        if let Err(e) = engine.sw.transition(kind, secs) {
            tracing::warn!("Transept: the transition: {e}");
        }
    }

    /// A scene's layers for the engine: its own, then a copy of each global layer.
    pub(super) fn items_for(&self, engine: &Engine, s: &TranseptScene) -> Vec<scene::Item> {
        let (globals, missing, globals_missing) = {
            let inner = lock(&self.inner);
            let globals_missing: Vec<u32> = inner
                .doc
                .global_layers
                .iter()
                .filter(|g| !source_exists(&inner.doc, &g.source))
                .map(|g| g.id)
                .collect();
            let missing: Vec<u32> = s
                .layers
                .iter()
                .filter(|l| !source_exists(&inner.doc, &l.source))
                .map(|l| l.id)
                .collect();
            (inner.doc.global_layers.clone(), missing, globals_missing)
        };
        let mut items: Vec<scene::Item> = s
            .layers
            .iter()
            .map(|l| {
                let mut item = item_of(engine, l);
                // Input missing (a scene from the Codex): shows nothing, never black.
                if missing.contains(&l.id) {
                    item.opacity = 0.0;
                }
                item
            })
            .collect();
        for g in &globals {
            let base = item_of(engine, g);
            items.push(scene::Item {
                id: GLOBAL_LAYER_BASE + g.id,
                global: Some(g.id),
                visible: g.visible,
                opacity: if globals_missing.contains(&g.id) {
                    0.0
                } else {
                    base.opacity
                },
                ..base
            });
        }
        // Captions in the picture on top of everything (the room for them taken from the top
        // of a full scene).
        if let Some(c) = self.captions_item(engine) {
            items.truncate(TRANSEPT_MAX_LAYERS - 1);
            items.push(c);
        }
        items.truncate(TRANSEPT_MAX_LAYERS);
        items
    }

    /// Sets up the preset inputs of camera `camera` again (its input was replaced).
    pub(super) fn reattach_presets(&self, engine: &Engine, camera: &str) {
        let doc = lock(&self.inner).doc.clone();
        for i in doc.inputs.iter().filter(
            |i| matches!(&i.source, TranseptInputSource::Preset { camera: c, .. } if c == camera),
        ) {
            self.detach_input(engine, &i.id);
            self.attach_input(engine, i);
        }
    }

    /// Hands the engine the multiview's layout chosen ([`super::multiview`]) and reads the
    /// layout back into the status (after inputs or scenes changed, and at a start).
    pub(super) fn refresh_multiview(&self) {
        let Some(engine) = lock(&self.inner).engine.clone() else {
            return;
        };
        self.apply_multiview_layout(&engine);
        let tiles = engine.sw.multiview_layout();
        let cameras = lock(&engine.inputs).clone();
        let inputs = lock(&engine.extra).clone();
        let scenes = lock(&engine.scenes).clone();
        let name = |map: &HashMap<String, u32>, n: u32| {
            map.iter().find(|(_, v)| **v == n).map(|(k, _)| k.clone())
        };
        let out = tiles
            .iter()
            .map(|t| {
                use idn_switcher::multiview::TileKind as K;
                let (kind, id) = match t.kind {
                    K::Program => (MultiviewTileKind::Program, None),
                    K::Preview => (MultiviewTileKind::Preview, None),
                    K::Input(n) | K::Scene(n) => {
                        if let Some(id) = name(&scenes, n) {
                            (MultiviewTileKind::Scene, Some(id))
                        } else if let Some(id) = name(&cameras, n) {
                            (MultiviewTileKind::Camera, Some(id))
                        } else if let Some(id) = name(&inputs, n) {
                            (MultiviewTileKind::Input, Some(id))
                        } else {
                            (MultiviewTileKind::Other, None)
                        }
                    }
                    K::Mix(_) => (MultiviewTileKind::Other, None),
                };
                MultiviewTile {
                    kind,
                    id,
                    rect: [t.rect.0, t.rect.1, t.rect.2, t.rect.3],
                    label: t.label,
                }
            })
            .collect();
        let mut inner = lock(&self.inner);
        if inner
            .engine
            .as_ref()
            .is_some_and(|e| Arc::ptr_eq(e, &engine))
        {
            inner.multiview = out;
        }
    }

    /// Adds an input to the engine; what went wrong is its problem.
    pub(super) fn attach_input(&self, engine: &Engine, i: &TranseptInput) {
        let (w, h) = engine.format.resolution.size();
        let mut lent = None;
        let source = match &i.source {
            TranseptInputSource::Network { source } => Ok(Source::Network(source.clone())),
            TranseptInputSource::Colour { colour } => {
                Ok(Source::Colour(ycc(colour).unwrap_or(Ycc::BLACK)))
            }
            TranseptInputSource::Still { media } => self.still(media, w, h),
            TranseptInputSource::Screen { screen } => {
                match self.host.get().and_then(|h| h.screen(screen)) {
                    Some(place) => {
                        let port = first_port(&*place);
                        lent = Some((place, port));
                        // (Not there yet: nothing, until it is.)
                        Ok(port.map_or(Source::Feed, at_port))
                    }
                    None => Err("Vesper's screens aren't available here".to_string()),
                }
            }
            TranseptInputSource::Title { .. } => Ok(Source::Title),
            TranseptInputSource::Preset { camera, preset } => {
                let input = lock(&engine.inputs).get(camera).copied();
                match input {
                    Some(c) => Ok(Source::Ptz {
                        camera: c,
                        preset: *preset,
                    }),
                    None => Err("its camera isn't set up in the switcher engine".to_string()),
                }
            }
        };
        let r = source.and_then(|source| {
            engine
                .sw
                .add_input(&i.name, source)
                .map_err(|e| format!("the engine didn't take it: {e}"))
        });
        let problem = match r {
            Ok(n) => {
                lock(&engine.extra).insert(i.id.clone(), n);
                match &i.source {
                    TranseptInputSource::Title { title } => {
                        engine.sw.set_title(n, title_of(title)).err()
                    }
                    TranseptInputSource::Screen { .. } => {
                        lent.and_then(|(place, port)| self.follow_screen(engine, i, n, place, port))
                    }
                    _ => None,
                }
            }
            Err(e) => Some(e),
        };
        if let Some(e) = &problem {
            tracing::warn!(input = %i.name, "Transept: {e}");
        }
        self.set_problem(&i.id, problem);
    }

    /// Takes an input out of the engine (its feed stopped).
    pub(super) fn detach_input(&self, engine: &Engine, id: &str) {
        let feed = lock(&engine.feeds).remove(id);
        if let Some(feed) = feed {
            feed.end();
        }
        let input = lock(&engine.extra).remove(id);
        if let Some(n) = input
            && let Err(e) = engine.sw.remove_input(n)
        {
            tracing::warn!("Transept: removing input {n}: {e}");
        }
        lock(&self.inner).input_problems.remove(id);
    }

    pub(super) fn set_problem(&self, id: &str, problem: Option<String>) {
        let mut inner = lock(&self.inner);
        match problem {
            Some(p) => inner.input_problems.insert(id.to_string(), p),
            None => inner.input_problems.remove(id),
        };
    }

    /// A still from the media library, fitted within `w` × `h`.
    fn still(&self, media: &str, w: usize, h: usize) -> Result<Source, String> {
        let host = self
            .host
            .get()
            .ok_or("the media library isn't available here")?;
        let path = host.still_path(media)?;
        let img = image::ImageReader::open(&path)
            .and_then(|r| r.with_guessed_format())
            .map_err(|e| format!("the picture can't be read: {e}"))?
            .decode()
            .map_err(|e| format!("the picture can't be read: {e}"))?;
        let (iw, ih) = (img.width() as usize, img.height() as usize);
        let img = if iw > w || ih > h {
            img.resize(w as u32, h as u32, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        let frame = frame_from_rgba(
            rgba.width() as usize,
            rgba.height() as usize,
            rgba.as_raw(),
            false,
        );
        Ok(Source::Still {
            path: path.display().to_string(),
            frame: Arc::new(frame),
        })
    }

    /// Keeps input `i` of `engine`, now its input `n`, on the screen's pictures wherever they
    /// are. The engine is held only while it is given another input; the thread ends with its
    /// stop flag ([`shut`], [`Transept::detach_input`]) or when another engine runs.
    /// Its problem when it can't.
    fn follow_screen(
        &self,
        engine: &Engine,
        i: &TranseptInput,
        n: u32,
        place: Box<dyn ScreenPlace>,
        mut port: Option<u16>,
    ) -> Option<String> {
        if port.is_some()
            && let Err(e) = engine.sw.keep_active(n, true)
        {
            tracing::debug!(input = %i.name, "Transept: keeping the screen connected: {e}");
        }
        let stop = Arc::new(AtomicBool::new(false));
        let generation = engine.generation;
        let me = self.weak.get().cloned().unwrap_or_default();
        let (id, flag) = (i.id.clone(), stop.clone());
        let spawned = std::thread::Builder::new()
            .name("transept-screen".into())
            .spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(20));
                    let now = place.port();
                    if now.is_none() || now == port {
                        continue;
                    }
                    let Some(t) = me.upgrade() else { return };
                    // (Never waited for: whoever holds it may be waiting for this thread.)
                    let Ok(_c) = t.config.try_lock() else {
                        continue;
                    };
                    let (engine, input) = {
                        let inner = lock(&t.inner);
                        let input = inner.doc.inputs.iter().find(|i| i.id == id);
                        (inner.engine.clone(), input.cloned())
                    };
                    let Some(engine) = engine.filter(|e| e.generation == generation) else {
                        return;
                    };
                    let (Some(input), Some(p)) = (input, now) else {
                        return;
                    };
                    t.move_input(&engine, &input, at_port(p));
                    port = now;
                }
            });
        match spawned {
            Ok(handle) => {
                lock(&engine.feeds).insert(i.id.clone(), FeedThread { stop, handle });
                None
            }
            Err(e) => Some(format!("no thread for the screen: {e}")),
        }
    }

    /// Gives `i` another source on the engine: a new input takes the places of the one before.
    fn move_input(&self, engine: &Engine, i: &TranseptInput, source: Source) {
        let sw = &engine.sw;
        let new = match sw.add_input(&i.name, source) {
            Ok(n) => n,
            Err(e) => {
                let e = format!("the engine didn't take it: {e}");
                tracing::warn!(input = %i.name, "Transept: {e}");
                return self.set_problem(&i.id, Some(e));
            }
        };
        let old = lock(&engine.extra).insert(i.id.clone(), new);
        let done = sw.keep_active(new, true).and_then(|()| match old {
            Some(old) => (sw.remove_input(old)).and_then(|()| sw.remap_input(old, new)),
            None => Ok(()),
        });
        if let Err(e) = &done {
            tracing::warn!(input = %i.name, "Transept: the screen's new source: {e}");
        }
        self.set_problem(&i.id, done.err());
        self.refresh_multiview();
    }

    /// An input from a request, checked (`400` with the field, `409` a name taken).
    fn checked_input(
        &self,
        doc: &Doc,
        id: &str,
        put: PutTranseptInput,
    ) -> Result<TranseptInput, ApiError> {
        let name = check_name(&put.name, "an input's")?;
        if doc
            .inputs
            .iter()
            .any(|i| i.id != id && i.name.to_lowercase() == name.to_lowercase())
        {
            return Err(ApiError {
                field: Some("name".into()),
                ..ApiError::new(
                    ErrorCode::Conflict,
                    format!("there is an input named {name:?} already"),
                )
            });
        }
        let source = match put.source {
            TranseptInputSource::Network { source } => {
                let source = source.trim().to_string();
                if source.is_empty()
                    || source.chars().count() > 256
                    || source.chars().any(char::is_control)
                {
                    return Err(ApiError::invalid(
                        "source.source",
                        "a network source's name is 1–256 characters, without control characters",
                    ));
                }
                TranseptInputSource::Network { source }
            }
            TranseptInputSource::Colour { colour } => {
                ycc(&colour)
                    .ok_or_else(|| ApiError::invalid("source.colour", "a colour is #rrggbb"))?;
                TranseptInputSource::Colour {
                    colour: colour.to_lowercase(),
                }
            }
            TranseptInputSource::Still { media } => {
                let media = media.trim().to_string();
                if uuid::Uuid::parse_str(&media).is_err() {
                    return Err(ApiError::invalid(
                        "source.media",
                        "a still is a media asset's ID",
                    ));
                }
                if let Some(host) = self.host.get()
                    && let Err(e) = host.still_path(&media)
                {
                    return Err(ApiError::invalid("source.media", e));
                }
                TranseptInputSource::Still { media }
            }
            TranseptInputSource::Screen { screen } => {
                let screen = screen.trim().to_string();
                let known = match self.host.get() {
                    Some(host) => host.has_screen(&screen),
                    None => uuid::Uuid::parse_str(&screen).is_ok(),
                };
                if !known {
                    return Err(ApiError::invalid(
                        "source.screen",
                        "no such screen on this server",
                    ));
                }
                TranseptInputSource::Screen { screen }
            }
            TranseptInputSource::Title { title } => TranseptInputSource::Title {
                title: checked_title(title)?,
            },
            TranseptInputSource::Preset { camera, preset } => {
                find(doc, &camera).map_err(|_| {
                    ApiError::invalid("source.camera", format!("no camera {camera}"))
                })?;
                check_preset(preset).map_err(|e| ApiError {
                    field: Some("source.preset".into()),
                    ..e
                })?;
                TranseptInputSource::Preset { camera, preset }
            }
        };
        Ok(TranseptInput {
            id: id.to_string(),
            name,
            source,
        })
    }
}

/// An input with its problem (while the engine runs).
pub(super) fn input_entry(inner: &Inner, i: &TranseptInput) -> TranseptInputEntry {
    TranseptInputEntry {
        input: i.clone(),
        problem: inner
            .engine
            .as_ref()
            .and_then(|_| inner.input_problems.get(&i.id).cloned()),
    }
}

/// Gives every layer of every scene and every global layer a number (a scene kept before
/// layers had them); `true` when anything changed.
pub(super) fn number_layers(doc: &mut Doc) -> bool {
    let mut changed = false;
    for s in &mut doc.scenes {
        changed |= number(&mut s.layers, &[]);
    }
    changed |= number(&mut doc.global_layers, &[]);
    changed
}

/// Numbers `layers`: a layer keeps its number when it has one not taken by an earlier one;
/// the others get new ones above every number in `old` and `layers`. `true` when any
/// changed.
fn number(layers: &mut [SceneLayer], old: &[SceneLayer]) -> bool {
    let mut next = old
        .iter()
        .chain(layers.iter())
        .map(|l| l.id)
        .filter(|&id| id < GLOBAL_LAYER_BASE)
        .max()
        .unwrap_or(0)
        + 1;
    let mut taken = std::collections::HashSet::new();
    let mut changed = false;
    for l in layers.iter_mut() {
        if l.id == 0 || l.id >= GLOBAL_LAYER_BASE || !taken.insert(l.id) {
            l.id = next;
            taken.insert(next);
            next += 1;
            changed = true;
        }
    }
    changed
}

/// The source at `port` on this machine.
fn at_port(port: u16) -> Source {
    Source::Network(format!("127.0.0.1:{port}"))
}

/// Where a screen's pictures are, waited for a moment.
fn first_port(place: &dyn ScreenPlace) -> Option<u16> {
    let end = Instant::now() + Duration::from_millis(500);
    loop {
        let port = place.port();
        if port.is_some() || Instant::now() >= end {
            return port;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A screen input's thread ([`Transept::follow_screen`]).
pub(super) struct FeedThread {
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl FeedThread {
    /// Stops it and waits for it (a moment): it no longer holds the engine.
    pub(super) fn end(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.handle.join();
    }
}

/// A layer for the engine (what it shows not on the engine: black).
pub(super) fn item_of(engine: &Engine, l: &SceneLayer) -> scene::Item {
    let source = match &l.source {
        LayerSource::Camera { camera } => lock(&engine.inputs).get(camera).copied(),
        LayerSource::Input { input } => lock(&engine.extra).get(input).copied(),
        LayerSource::Scene { scene } => lock(&engine.scenes).get(scene).copied(),
        LayerSource::Colour { .. } => None,
    };
    let source = match (&l.source, source) {
        (_, Some(n)) => ItemSource::Input(n),
        (LayerSource::Colour { colour }, None) => {
            ItemSource::Colour(ycc(colour).unwrap_or(Ycc::BLACK))
        }
        _ => ItemSource::Colour(Ycc::BLACK),
    };
    let [x, y, w, h] = l.rect;
    let [x0, y0, x1, y1] = l.crop;
    scene::Item {
        id: l.id,
        name: l.name.clone(),
        fade: l.fade,
        source,
        rect: (x, y, w, h),
        crop: (x0, y0, x1, y1),
        rotation: 0.0,
        opacity: l.opacity,
        visible: l.visible,
        ..scene::Item::default()
    }
}

/// `#rrggbb` as the engine's colour.
fn ycc(s: &str) -> Option<Ycc> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Ycc::from_rgb(v(0)?, v(2)?, v(4)?))
}

/// A picture as the engine takes it (Y′CbCr 4:2:2, limited range, BT.709) from RGBA
/// (`premultiplied`: its colour already times its alpha, as Vesper's renderer gives it). The
/// alpha plane only where some pixel isn't opaque.
pub(super) fn frame_from_rgba(w: usize, h: usize, rgba: &[u8], premultiplied: bool) -> Frame {
    let cw = Frame::chroma_width(w);
    let mut y = vec![16u8; w * h];
    let mut cb = vec![128u8; cw * h];
    let mut cr = vec![128u8; cw * h];
    let mut a = vec![255u8; w * h];
    let mut any_alpha = false;
    let px = |i: usize| -> [u8; 4] {
        let p = &rgba[i * 4..i * 4 + 4];
        let al = p[3];
        if premultiplied && al < 255 {
            if al == 0 {
                return [0, 0, 0, 0];
            }
            let un =
                |c: u8| ((u32::from(c) * 255 + u32::from(al) / 2) / u32::from(al)).min(255) as u8;
            [un(p[0]), un(p[1]), un(p[2]), al]
        } else {
            [p[0], p[1], p[2], al]
        }
    };
    if rgba.len() < w * h * 4 {
        return Frame::black(w.max(2), h.max(2));
    }
    for row in 0..h {
        for cx in 0..cw {
            let i0 = row * w + cx * 2;
            let p0 = px(i0);
            let p1 = if cx * 2 + 1 < w { px(i0 + 1) } else { p0 };
            y[i0] = Ycc::from_rgb(p0[0], p0[1], p0[2]).0;
            a[i0] = p0[3];
            if cx * 2 + 1 < w {
                y[i0 + 1] = Ycc::from_rgb(p1[0], p1[1], p1[2]).0;
                a[i0 + 1] = p1[3];
            }
            any_alpha |= p0[3] < 255 || p1[3] < 255;
            let avg = |k: usize| (u16::from(p0[k]) + u16::from(p1[k])).div_ceil(2) as u8;
            let c = Ycc::from_rgb(avg(0), avg(1), avg(2));
            cb[row * cw + cx] = c.1;
            cr[row * cw + cx] = c.2;
        }
    }
    let mut frame = Frame::from_planes(w, h, Sampling::S422, y, cb, cr);
    frame.a = any_alpha.then_some(a);
    frame
}

/// A title for the engine from ours: a band and one or two lines, as the style lays them.
pub(super) fn title_of(t: &TranseptTitle) -> title::Title {
    let colour = t
        .colour
        .as_deref()
        .and_then(title::Rgba::parse)
        .unwrap_or(title::Rgba::WHITE);
    let band = t
        .background
        .as_deref()
        .and_then(title::Rgba::parse)
        .unwrap_or(title::Rgba(16, 18, 24, 190));
    let two = !t.subtext.trim().is_empty();
    // `{` starts a field's placeholder in the engine's text: written as a brace.
    let esc = |s: &str| s.replace('{', "{{");
    let text = |s: &str, size: f32, bold: bool, align: title::HAlign| {
        title::LayerKind::Text(title::Text {
            text: esc(s),
            font: t.font.clone(),
            size,
            bold,
            colour,
            align,
            valign: title::VAlign::Middle,
            wrap: true,
            ..title::Text::default()
        })
    };
    let layer = |rect: (f32, f32, f32, f32), kind: title::LayerKind| title::Layer {
        rect,
        kind,
        visible: true,
    };
    let boxed = |rect| {
        layer(
            rect,
            title::LayerKind::Box {
                colour: band,
                radius: 0.08,
            },
        )
    };
    let mut layers = Vec::new();
    match t.style {
        TitleStyle::LowerThird => {
            layers.push(boxed((0.05, 0.74, 0.55, if two { 0.17 } else { 0.11 })));
            layers.push(layer(
                (0.075, 0.75, 0.5, 0.09),
                text(&t.text, 0.055, true, title::HAlign::Left),
            ));
            if two {
                layers.push(layer(
                    (0.075, 0.835, 0.5, 0.065),
                    text(&t.subtext, 0.036, false, title::HAlign::Left),
                ));
            }
        }
        TitleStyle::Centre => {
            layers.push(boxed((0.12, 0.36, 0.76, if two { 0.28 } else { 0.18 })));
            layers.push(layer(
                (0.15, 0.37, 0.7, 0.16),
                text(&t.text, 0.08, true, title::HAlign::Centre),
            ));
            if two {
                layers.push(layer(
                    (0.15, 0.53, 0.7, 0.1),
                    text(&t.subtext, 0.045, false, title::HAlign::Centre),
                ));
            }
        }
        TitleStyle::Top => {
            layers.push(layer(
                (0.0, 0.0, 1.0, if two { 0.17 } else { 0.11 }),
                title::LayerKind::Box {
                    colour: band,
                    radius: 0.0,
                },
            ));
            layers.push(layer(
                (0.04, 0.015, 0.92, 0.08),
                text(&t.text, 0.05, true, title::HAlign::Left),
            ));
            if two {
                layers.push(layer(
                    (0.04, 0.095, 0.92, 0.06),
                    text(&t.subtext, 0.034, false, title::HAlign::Left),
                ));
            }
        }
    }
    title::Title {
        layers,
        ..title::Title::default()
    }
}

/// A name, trimmed: 1–64 characters, without control characters (`400` on `name`).
fn check_name(name: &str, whose: &str) -> Result<String, ApiError> {
    let name = name.trim().to_string();
    let len = name.chars().count();
    if len == 0 || len > 64 || name.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "name",
            format!("{whose} name is 1–64 characters, without control characters"),
        ));
    }
    Ok(name)
}

/// A title's line, trimmed: at most 200 characters, without control characters.
fn title_line(s: &str, field: &str) -> Result<String, ApiError> {
    let s = s.trim().to_string();
    if s.chars().count() > 200 || s.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            field,
            "a title's line is at most 200 characters, without control characters",
        ));
    }
    Ok(s)
}

fn checked_title(t: TranseptTitle) -> Result<TranseptTitle, ApiError> {
    let text = title_line(&t.text, "source.title.text")?;
    let subtext = title_line(&t.subtext, "source.title.subtext")?;
    let font = t.font.trim().to_string();
    if font.chars().count() > 128 || font.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "source.title.font",
            "a font's name is at most 128 characters",
        ));
    }
    if let Some(c) = &t.colour
        && ycc(c).is_none()
    {
        return Err(ApiError::invalid(
            "source.title.colour",
            "a colour is #rrggbb",
        ));
    }
    if let Some(c) = &t.background
        && title::Rgba::parse(c).is_none()
    {
        return Err(ApiError::invalid(
            "source.title.background",
            "a colour is #rrggbb or #rrggbbaa",
        ));
    }
    Ok(TranseptTitle {
        text,
        subtext,
        font,
        ..t
    })
}

/// A scene from a request (`400` with the field, `409` a name taken); `old`: the layers it
/// replaces (their numbers kept).
fn checked_scene(
    doc: &Doc,
    id: &str,
    put: PutTranseptScene,
    old: &[SceneLayer],
) -> Result<TranseptScene, ApiError> {
    let name = check_name(&put.name, "a scene's")?;
    if doc
        .scenes
        .iter()
        .any(|s| s.id != id && s.name.to_lowercase() == name.to_lowercase())
    {
        return Err(ApiError {
            field: Some("name".into()),
            ..ApiError::new(
                ErrorCode::Conflict,
                format!("there is a scene named {name:?} already"),
            )
        });
    }
    let room = TRANSEPT_MAX_LAYERS - doc.global_layers.len();
    if put.layers.len() > room {
        return Err(ApiError::invalid(
            "layers",
            format!(
                "a scene holds at most {TRANSEPT_MAX_LAYERS} layers, the {} global ones counted",
                doc.global_layers.len()
            ),
        ));
    }
    let mut layers = Vec::with_capacity(put.layers.len());
    for (n, l) in put.layers.into_iter().enumerate() {
        let id_given = l.id;
        // A source this box doesn't have that the scene already showed (a scene from the
        // Codex: "input missing") stays as it is.
        let kept = !source_exists(doc, &l.source) && old.iter().any(|o| o.source == l.source);
        layers.push(checked_layer_as(
            doc,
            Some(id),
            l,
            id_given,
            &format!("layers[{n}]"),
            !kept,
        )?);
    }
    number(&mut layers, old);
    Ok(TranseptScene {
        id: id.to_string(),
        name,
        camera: None,
        layers,
        vertical: None,
        problem: None,
    })
}

/// A layer from a request (`400` with `field`): `scene`, the scene it is in (`None`: a
/// global layer, which shows no scene).
fn checked_layer(
    doc: &Doc,
    scene: Option<&str>,
    l: SceneLayer,
    id: u32,
    field: &str,
) -> Result<SceneLayer, ApiError> {
    checked_layer_as(doc, scene, l, id, field, true)
}

/// [`checked_layer`]; `refs`: the camera, input or scene it shows must be on this box (not
/// for a document from anywhere, [`check_scene_doc`]).
fn checked_layer_as(
    doc: &Doc,
    scene: Option<&str>,
    l: SceneLayer,
    id: u32,
    field: &str,
    refs: bool,
) -> Result<SceneLayer, ApiError> {
    let bad = |what: &str, m: String| ApiError::invalid(format!("{field}.{what}"), m);
    let name = l.name.trim().to_string();
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(bad(
            "name",
            "a layer's name is at most 64 characters".into(),
        ));
    }
    match &l.source {
        LayerSource::Camera { camera } => {
            if refs {
                find(doc, camera).map_err(|_| bad("source", format!("no camera {camera}")))?;
            }
        }
        LayerSource::Input { input } => {
            if refs {
                find_input(doc, input).map_err(|_| bad("source", format!("no input {input}")))?;
            }
        }
        LayerSource::Scene { scene: s } => {
            let Some(me) = scene else {
                return Err(bad(
                    "source",
                    "a global layer shows a camera, an input or a colour, not a scene".into(),
                ));
            };
            if s == me {
                return Err(bad("source", "a scene doesn't show itself".into()));
            }
            if refs {
                find_scene(doc, s).map_err(|_| bad("source", format!("no scene {s}")))?;
            }
        }
        LayerSource::Colour { colour } => {
            ycc(colour).ok_or_else(|| bad("source", "a colour is #rrggbb".into()))?;
        }
    }
    let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
    let [_, _, w, h] = l.rect;
    if !finite(&l.rect)
        || !(w > 0.0 && h > 0.0 && w <= 4.0 && h <= 4.0)
        || l.rect[0].abs() > 4.0
        || l.rect[1].abs() > 4.0
    {
        return Err(bad(
            "rect",
            "x, y, width, height as fractions of the frame (width and height above 0)".into(),
        ));
    }
    let [x0, y0, x1, y1] = l.crop;
    if !finite(&l.crop)
        || !(0.0..1.0).contains(&x0)
        || !(0.0..1.0).contains(&y0)
        || !(x1 > x0 && x1 <= 1.0 && y1 > y0 && y1 <= 1.0)
    {
        return Err(bad(
            "crop",
            "x0, y0, x1, y1 as fractions of the source, x0 < x1 and y0 < y1".into(),
        ));
    }
    if !(l.opacity.is_finite() && (0.0..=1.0).contains(&l.opacity)) {
        return Err(bad("opacity", "opacity is 0–1".into()));
    }
    if !(l.fade.is_finite() && (0.0..=TRANSEPT_MAX_FADE_S).contains(&l.fade)) {
        return Err(bad(
            "fade",
            format!("a fade is 0–{TRANSEPT_MAX_FADE_S} seconds"),
        ));
    }
    Ok(SceneLayer { id, name, ..l })
}

/// The camera, input or scene `source` shows is on this box (a colour always is).
pub(super) fn source_exists(doc: &Doc, source: &LayerSource) -> bool {
    match source {
        LayerSource::Camera { camera } => doc.cameras.iter().any(|c| &c.id == camera),
        LayerSource::Input { input } => doc.inputs.iter().any(|i| &i.id == input),
        LayerSource::Scene { scene } => doc.scenes.iter().any(|s| &s.id == scene),
        LayerSource::Colour { .. } => true,
    }
}

/// Why some of a scene's layers show nothing on this box (`TranseptScene.problem`): the
/// cameras, inputs and scenes they name that aren't here (by the names its document gives
/// them, `names`, where it has one), and a scene that shows itself through other scenes or
/// nests too deep (scenes from documents arrive one by one, never checked together: the
/// engine draws nothing for them).
pub(super) fn scene_problem(
    doc: &Doc,
    s: &TranseptScene,
    names: Option<&std::collections::BTreeMap<String, String>>,
) -> Option<String> {
    let named = |id: &str| names.and_then(|n| n.get(id)).filter(|n| !n.is_empty());
    let missing: Vec<String> = s
        .layers
        .iter()
        .filter(|l| !source_exists(doc, &l.source))
        .map(|l| {
            let what = match &l.source {
                LayerSource::Camera { camera } => match named(camera) {
                    Some(n) => format!("camera {n:?}"),
                    None => "a camera not on this box".into(),
                },
                LayerSource::Input { input } => match named(input) {
                    Some(n) => format!("input {n:?}"),
                    None => "an input not on this box".into(),
                },
                LayerSource::Scene { .. } => "a scene not on this box".into(),
                LayerSource::Colour { .. } => String::new(),
            };
            if l.name.is_empty() {
                format!("layer {} ({what})", l.id)
            } else {
                format!("{:?} ({what})", l.name)
            }
        })
        .collect();
    let mut problems = Vec::new();
    if !missing.is_empty() {
        problems.push(format!("input missing: {}", missing.join(", ")));
    }
    if s.camera.is_none() {
        match nest_depth(doc, &s.id, &mut Vec::new()) {
            Err(e) => problems.push(format!("{e}: it shows nothing")),
            Ok(d) if d > TRANSEPT_MAX_NESTING => problems.push(format!(
                "scenes nest at most {TRANSEPT_MAX_NESTING} deep: it shows nothing"
            )),
            Ok(_) => {}
        }
    }
    (!problems.is_empty()).then(|| problems.join("; "))
}

/// Checks a Transept scene document from anywhere (`/transept-scenes`, a sync, a package),
/// as a document: its ID a UUID, its name, at most [`TRANSEPT_MAX_LAYERS`] layers each
/// within range (the cameras, inputs and scenes they show needn't be on this box: "input
/// missing"), never showing itself. Tidied: the name trimmed, layers numbered, vertical
/// frames of layers it doesn't have dropped.
pub fn check_scene_doc(d: &mut protocol::TranseptSceneDoc) -> Result<(), ApiError> {
    let id =
        d.id.parse::<uuid::Uuid>()
            .map_err(|_| ApiError::invalid("id", "id must be a UUID"))?;
    d.id = id.to_string();
    d.name = check_name(&d.name, "a scene's")?;
    if d.layers.len() > TRANSEPT_MAX_LAYERS {
        return Err(ApiError::invalid(
            "layers",
            format!("a scene holds at most {TRANSEPT_MAX_LAYERS} layers"),
        ));
    }
    let empty = Doc::default();
    let mut layers = Vec::with_capacity(d.layers.len());
    for (n, l) in std::mem::take(&mut d.layers).into_iter().enumerate() {
        let given = l.id;
        layers.push(checked_layer_as(
            &empty,
            Some(&d.id),
            l,
            given,
            &format!("layers[{n}]"),
            false,
        )?);
    }
    number(&mut layers, &[]);
    if let Some(v) = &mut d.vertical {
        v.retain(|f| layers.iter().any(|l| l.id == f.layer));
        if v.is_empty() {
            d.vertical = None;
        }
    }
    // The names of what its layers show, only those (trimmed, at most 64 characters).
    d.names.retain(|id, _| {
        layers.iter().any(|l| match &l.source {
            LayerSource::Camera { camera } => camera == id,
            LayerSource::Input { input } => input == id,
            _ => false,
        })
    });
    for n in d.names.values_mut() {
        *n = n.trim().chars().take(64).collect();
    }
    d.layers = layers;
    Ok(())
}

/// Checks a Transept title document from anywhere, as [`check_scene_doc`]: its ID, its name
/// and its text and style ([`TranseptInputSource::Title`]'s checks). Tidied: trimmed.
pub fn check_title_doc(d: &mut protocol::TranseptTitleDoc) -> Result<(), ApiError> {
    let id =
        d.id.parse::<uuid::Uuid>()
            .map_err(|_| ApiError::invalid("id", "id must be a UUID"))?;
    d.id = id.to_string();
    d.name = check_name(&d.name, "a title's")?;
    d.title = checked_title(std::mem::take(&mut d.title))?;
    Ok(())
}

/// No scene shows itself through others, and none nests deeper than
/// [`TRANSEPT_MAX_NESTING`] (`400` on `layers`).
fn check_nesting(doc: &Doc) -> Result<(), ApiError> {
    for s in &doc.scenes {
        let d =
            nest_depth(doc, &s.id, &mut Vec::new()).map_err(|e| ApiError::invalid("layers", e))?;
        if d > TRANSEPT_MAX_NESTING {
            return Err(ApiError::invalid(
                "layers",
                format!("scenes nest at most {TRANSEPT_MAX_NESTING} deep"),
            ));
        }
    }
    Ok(())
}

/// How deep scene `id` nests (1: it shows no scene); `Err` when it shows itself through
/// other scenes (`path`: the scenes above it).
fn nest_depth<'a>(doc: &'a Doc, id: &'a str, path: &mut Vec<&'a str>) -> Result<usize, String> {
    if path.contains(&id) {
        return Err("a scene would show itself through other scenes".into());
    }
    let Some(s) = doc.scenes.iter().find(|s| s.id == id) else {
        return Ok(0);
    };
    path.push(id);
    let mut d = 1;
    for l in &s.layers {
        if let LayerSource::Scene { scene } = &l.source {
            d = d.max(1 + nest_depth(doc, scene, path)?);
        }
    }
    path.pop();
    Ok(d)
}

/// `409` naming what uses `r` (called `name`).
fn in_use(doc: &Doc, r: Ref<'_>, name: &str) -> Result<(), ApiError> {
    // A camera's own scene, shown by another scene, goes with the camera too.
    let own_scene = |scene: &str| matches!(r, Ref::Camera(id) if doc.scenes.iter().any(|s| s.id == scene && s.camera.as_deref() == Some(id)));
    let shows = |l: &SceneLayer| match (&l.source, r) {
        (LayerSource::Camera { camera }, Ref::Camera(id)) => camera == id,
        (LayerSource::Input { input }, Ref::Input(id)) => input == id,
        (LayerSource::Scene { scene }, Ref::Scene(id)) => scene == id,
        (LayerSource::Scene { scene }, Ref::Camera(_)) => own_scene(scene),
        _ => false,
    };
    let mut users: Vec<String> = Vec::new();
    for s in &doc.scenes {
        // A camera's own scene goes with it.
        let own = matches!(r, Ref::Camera(id) if s.camera.as_deref() == Some(id));
        if !own && s.layers.iter().any(shows) {
            users.push(format!("scene {:?}", s.name));
        }
    }
    for g in doc.global_layers.iter().filter(|g| shows(g)) {
        users.push(if g.name.is_empty() {
            format!("global layer {}", g.id)
        } else {
            format!("global layer {:?}", g.name)
        });
    }
    if let Ref::Camera(id) = r {
        for i in &doc.inputs {
            if matches!(&i.source, TranseptInputSource::Preset { camera, .. } if camera == id) {
                users.push(format!("input {:?}", i.name));
            }
        }
    }
    if let Ref::Input(id) = r
        && doc.transition.pattern.as_deref() == Some(id)
    {
        users.push("the luma wipe".into());
    }
    if let Ref::Input(id) = r
        && doc.vertical.transition.pattern.as_deref() == Some(id)
    {
        users.push("the vertical version's luma wipe".into());
    }
    // The stream mix: a camera's or an input's sound.
    let sound = match r {
        Ref::Camera(id) => Some((protocol::TranseptSoundKind::Camera, id)),
        Ref::Input(id) => Some((protocol::TranseptSoundKind::Input, id)),
        Ref::Scene(_) => None,
    };
    if let Some((kind, id)) = sound
        && doc
            .stream_mix
            .sources
            .iter()
            .any(|s| s.kind == kind && s.target.as_deref() == Some(id))
    {
        users.push("the stream mix (Config ▸ Stream sound)".into());
    }
    // Rundown items: a scene they show (a camera's own scene too), a luma wipe's pattern.
    match r {
        Ref::Scene(id) => users.extend(super::rundowns::users_of_scene(doc, id)),
        Ref::Camera(id) => {
            for s in doc
                .scenes
                .iter()
                .filter(|s| s.camera.as_deref() == Some(id))
            {
                users.extend(super::rundowns::users_of_scene(doc, &s.id));
            }
        }
        Ref::Input(id) => users.extend(super::rundowns::users_of_pattern(doc, id)),
    }
    if users.is_empty() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Conflict,
            format!(
                "{name} is in use by {}: take it out there first",
                users.join(", ")
            ),
        ))
    }
}

/// `409` for a camera's own scene.
fn editable(s: &TranseptScene) -> Result<(), ApiError> {
    if s.camera.is_some() {
        Err(ApiError::new(
            ErrorCode::Conflict,
            format!(
                "{} is its camera's own scene: it follows the camera (duplicate it to edit it)",
                s.name
            ),
        ))
    } else {
        Ok(())
    }
}

pub(super) fn find_input<'a>(doc: &'a Doc, id: &str) -> Result<&'a TranseptInput, ApiError> {
    doc.inputs
        .iter()
        .find(|i| i.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no input {id}")))
}

fn input_index(doc: &Doc, id: &str) -> Result<usize, ApiError> {
    doc.inputs
        .iter()
        .position(|i| i.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no input {id}")))
}

fn scene_index(doc: &Doc, id: &str) -> Result<usize, ApiError> {
    doc.scenes
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no scene {id}")))
}

fn global_index(doc: &Doc, id: u32) -> Result<usize, ApiError> {
    doc.global_layers
        .iter()
        .position(|g| g.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no global layer {id}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(source: LayerSource) -> SceneLayer {
        SceneLayer::full(0, source)
    }

    fn doc_with_scenes(n: usize) -> Doc {
        let mut doc = Doc::default();
        for k in 0..n {
            doc.scenes.push(TranseptScene {
                id: format!("s{k}"),
                name: format!("Scene {k}"),
                camera: None,
                layers: Vec::new(),
                vertical: None,
                problem: None,
            });
        }
        doc
    }

    #[test]
    fn layers_are_numbered_and_keep_their_numbers() {
        let mut ls = vec![
            layer(LayerSource::Colour {
                colour: "#ff0000".into(),
            }),
            SceneLayer::full(
                7,
                LayerSource::Colour {
                    colour: "#00ff00".into(),
                },
            ),
            SceneLayer::full(
                7,
                LayerSource::Colour {
                    colour: "#0000ff".into(),
                },
            ),
        ];
        assert!(number(&mut ls, &[]));
        assert_eq!(ls[1].id, 7, "a number given is kept");
        assert!(ls[0].id != 0 && ls[0].id != 7 && ls[2].id != 7 && ls[0].id != ls[2].id);
        let before: Vec<u32> = ls.iter().map(|l| l.id).collect();
        assert!(!number(&mut ls, &[]), "numbered layers stay as they are");
        assert_eq!(before, ls.iter().map(|l| l.id).collect::<Vec<_>>());
        // A new layer gets a number above the old list's too (a removed one's isn't reused).
        let old = vec![SceneLayer::full(
            40,
            LayerSource::Colour {
                colour: "#000000".into(),
            },
        )];
        let mut new = vec![layer(LayerSource::Colour {
            colour: "#000000".into(),
        })];
        number(&mut new, &old);
        assert_eq!(new[0].id, 41);
    }

    #[test]
    fn scenes_never_show_themselves_and_nest_at_most_four_deep() {
        let mut doc = doc_with_scenes(6);
        let show = |s: &str| layer(LayerSource::Scene { scene: s.into() });
        // s0 → s1 → s2 → s3: four deep.
        doc.scenes[0].layers.push(show("s1"));
        doc.scenes[1].layers.push(show("s2"));
        doc.scenes[2].layers.push(show("s3"));
        assert!(check_nesting(&doc).is_ok());
        doc.scenes[3].layers.push(show("s4"));
        assert_eq!(
            check_nesting(&doc).unwrap_err().field.as_deref(),
            Some("layers")
        );
        doc.scenes[3].layers.clear();
        doc.scenes[3].layers.push(show("s0"));
        assert!(check_nesting(&doc).unwrap_err().message.contains("itself"));
        // A layer naming its own scene is refused when checked.
        let put = PutTranseptScene {
            name: "Five".into(),
            layers: vec![show("s5")],
        };
        let e = checked_scene(&doc, "s5", put, &[]).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("layers[0].source"));
    }

    #[test]
    fn layers_are_checked() {
        let doc = doc_with_scenes(1);
        let ok = layer(LayerSource::Colour {
            colour: "#123456".into(),
        });
        assert!(checked_layer(&doc, Some("s0"), ok.clone(), 1, "l").is_ok());
        for (bad, field) in [
            (
                SceneLayer {
                    rect: [0.0, 0.0, 0.0, 1.0],
                    ..ok.clone()
                },
                "l.rect",
            ),
            (
                SceneLayer {
                    crop: [0.5, 0.0, 0.4, 1.0],
                    ..ok.clone()
                },
                "l.crop",
            ),
            (
                SceneLayer {
                    opacity: 1.5,
                    ..ok.clone()
                },
                "l.opacity",
            ),
            (
                SceneLayer {
                    fade: 11.0,
                    ..ok.clone()
                },
                "l.fade",
            ),
            (
                SceneLayer {
                    source: LayerSource::Input { input: "x".into() },
                    ..ok.clone()
                },
                "l.source",
            ),
            (
                SceneLayer {
                    source: LayerSource::Colour {
                        colour: "red".into(),
                    },
                    ..ok.clone()
                },
                "l.source",
            ),
        ] {
            let e = checked_layer(&doc, Some("s0"), bad, 1, "l").unwrap_err();
            assert_eq!(e.field.as_deref(), Some(field), "{e:?}");
        }
        // A global layer shows no scene.
        let e = checked_layer(
            &doc,
            None,
            layer(LayerSource::Scene { scene: "s0".into() }),
            1,
            "layer",
        )
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("layer.source"));
    }

    #[test]
    fn what_is_in_use_is_named() {
        let mut doc = doc_with_scenes(1);
        doc.inputs.push(TranseptInput {
            id: "i".into(),
            name: "Logo".into(),
            source: TranseptInputSource::Colour {
                colour: "#ffffff".into(),
            },
        });
        assert!(in_use(&doc, Ref::Input("i"), "Logo").is_ok());
        doc.global_layers.push(SceneLayer::full(
            1,
            LayerSource::Input { input: "i".into() },
        ));
        let e = in_use(&doc, Ref::Input("i"), "Logo").unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains("global layer"), "{}", e.message);
        doc.global_layers.clear();
        doc.transition.kind = TransitionKind::Luma;
        doc.transition.pattern = Some("i".into());
        assert!(
            in_use(&doc, Ref::Input("i"), "Logo")
                .unwrap_err()
                .message
                .contains("luma")
        );
        // The input's sound in the stream mix.
        doc.transition = TranseptTransition::default();
        assert!(in_use(&doc, Ref::Input("i"), "Logo").is_ok());
        doc.stream_mix.sources.push(protocol::TranseptSoundSource {
            id: "input:i".into(),
            kind: protocol::TranseptSoundKind::Input,
            target: Some("i".into()),
            ..doc.stream_mix.sources[0].clone()
        });
        assert!(
            in_use(&doc, Ref::Input("i"), "Logo")
                .unwrap_err()
                .message
                .contains("stream mix")
        );
    }

    /// A camera's own scene shown by another scene: the camera is in use there.
    #[test]
    fn a_camera_whose_scene_another_scene_shows_is_in_use() {
        let mut doc = doc_with_scenes(1);
        doc.scenes.push(TranseptScene {
            id: "cam-scene".into(),
            name: "Wide".into(),
            camera: Some("cam".into()),
            layers: vec![SceneLayer::full(
                1,
                LayerSource::Camera {
                    camera: "cam".into(),
                },
            )],
            vertical: None,
            problem: None,
        });
        assert!(
            in_use(&doc, Ref::Camera("cam"), "Wide").is_ok(),
            "its own scene goes with it"
        );
        doc.scenes[0].layers.push(layer(LayerSource::Scene {
            scene: "cam-scene".into(),
        }));
        let e = in_use(&doc, Ref::Camera("cam"), "Wide").unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        assert!(e.message.contains("Scene 0"), "{}", e.message);
    }

    /// An operator's change or removal of an input is checked under the lock: a title only.
    #[test]
    fn operators_change_titles_only_checked_under_the_lock() {
        let dir = std::env::temp_dir().join(format!("transept-roles-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(SETTINGS_FILE).parent().unwrap()).unwrap();
        let (tx, _) = broadcast::channel(16);
        let t = Arc::new(Transept::load(&dir, tx));
        let colour = |c: &str| TranseptInputSource::Colour { colour: c.into() };
        let id = uuid::Uuid::new_v4().to_string();
        t.add_input(
            &id,
            PutTranseptInput {
                name: "Backdrop".into(),
                source: colour("#102030"),
            },
        )
        .unwrap();
        let title = PutTranseptInput {
            name: "Backdrop".into(),
            source: TranseptInputSource::Title {
                title: protocol::TranseptTitle {
                    text: "Welcome".into(),
                    ..protocol::TranseptTitle::default()
                },
            },
        };
        // (Asked as a title's change, but the input is a colour now.)
        let e = t.update_input(&id, title.clone(), true).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        let e = t.remove_input(&id, true).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        // An admin's: done.
        t.update_input(&id, title, false).unwrap();
        // A title now: an operator may change it, not into something else.
        let e = t
            .update_input(
                &id,
                PutTranseptInput {
                    name: "Backdrop".into(),
                    source: colour("#000000"),
                },
                true,
            )
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        t.remove_input(&id, true).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pictures_convert_with_their_alpha() {
        // White opaque, then red at half alpha premultiplied (128, 0, 0, 128).
        let rgba = [255, 255, 255, 255, 128, 0, 0, 128];
        let f = frame_from_rgba(2, 1, &rgba, true);
        assert_eq!((f.width, f.height), (2, 1));
        assert_eq!(f.y()[0], Ycc::WHITE.0);
        let red = Ycc::from_rgb(255, 0, 0);
        assert!(
            (i16::from(f.y()[1]) - i16::from(red.0)).abs() <= 1,
            "{}",
            f.y()[1]
        );
        assert_eq!(f.a.as_deref(), Some(&[255u8, 128][..]));
        // Opaque: no alpha plane.
        let f = frame_from_rgba(2, 1, &[0, 0, 0, 255, 0, 0, 0, 255], false);
        assert!(f.a.is_none());
        assert_eq!(f.y(), [16, 16]);
    }

    #[test]
    fn titles_lay_out_by_style() {
        let t = TranseptTitle {
            text: "Speaker {name}".into(),
            subtext: "Role".into(),
            ..TranseptTitle::default()
        };
        let lt = title_of(&t);
        assert_eq!(lt.layers.len(), 3, "a band and two lines");
        let title::LayerKind::Text(main) = &lt.layers[1].kind else {
            panic!("the main line is text");
        };
        assert_eq!(main.text, "Speaker {{name}", "a brace is written as one");
        let one = title_of(&TranseptTitle {
            subtext: String::new(),
            style: TitleStyle::Top,
            ..t
        });
        assert_eq!(one.layers.len(), 2);
    }

    /// A fake host: one screen; one still (a PNG written here).
    struct FakeHost {
        screen: String,
        port: Arc<std::sync::atomic::AtomicU16>,
        still: PathBuf,
    }

    struct FakePlace(Arc<std::sync::atomic::AtomicU16>);

    impl ScreenPlace for FakePlace {
        fn port(&self) -> Option<u16> {
            Some(self.0.load(Ordering::Relaxed)).filter(|p| *p != 0)
        }
    }

    /// A source of this machine showing one colour, until dropped.
    struct Shown(Arc<AtomicBool>, u16);

    impl Shown {
        fn new(rgba: [u8; 4]) -> Shown {
            use output::{Frame, FrameSink, IdnSenderConfig, IdnSink};
            let mut sink = IdnSink::new(IdnSenderConfig {
                private: true,
                ..IdnSenderConfig::new("Test screen")
            })
            .unwrap();
            let (stop, port) = (Arc::new(AtomicBool::new(false)), sink.port());
            let s = stop.clone();
            std::thread::spawn(move || {
                let (width, height) = (64, 36);
                let pixels = rgba.repeat((width * height) as usize);
                while !s.load(Ordering::Relaxed) {
                    let _ = sink.send(&Frame {
                        width,
                        height,
                        pixels: &pixels,
                        alpha: model::AlphaMode::Opaque,
                        frame_rate: model::FrameRate::FPS30,
                        timecode: 0,
                    });
                    std::thread::sleep(Duration::from_millis(33));
                }
            });
            Shown(stop, port)
        }
    }

    impl Drop for Shown {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    impl Host for FakeHost {
        fn discovery(&self) -> Discovery {
            Discovery::default()
        }
        fn program_sound(&self) -> Option<Box<dyn vesper_core::sound::ProgramSound>> {
            None
        }
        fn documents(&self) -> Option<Documents> {
            None
        }
        fn write_documents(&self, _: Vec<DocChange>) -> Result<(), ApiError> {
            Ok(())
        }
        fn notice(&self, _: &'static str, _: String) {}
        fn screen_pictures(&self, _: model::ScreenId) -> Option<Box<dyn crate::ScreenPictures>> {
            None
        }
        fn screens(&self) -> Vec<crate::ScreenInfo> {
            Vec::new()
        }
        fn zero(&self) -> std::time::Instant {
            std::time::Instant::now()
        }
        fn desk(&self) -> Option<Arc<dyn crate::Desk>> {
            None
        }
        fn screen(&self, screen: &str) -> Option<Box<dyn ScreenPlace>> {
            let place = Box::new(FakePlace(self.port.clone()));
            (screen == self.screen).then_some(place as Box<dyn ScreenPlace>)
        }
        fn has_screen(&self, screen: &str) -> bool {
            screen == self.screen
        }
        fn still_path(&self, media: &str) -> Result<PathBuf, String> {
            uuid::Uuid::parse_str(media).map_err(|e| e.to_string())?;
            Ok(self.still.clone())
        }
    }

    /// The middle sample of a scene's luma, tapped from the engine: the first within 6 of
    /// `want`, else the last seen in 10 s.
    fn middle_luma(t: &Transept, scene: &str, want: i16) -> u8 {
        let (tx, rx) = std::sync::mpsc::sync_channel::<u8>(8);
        let deadline = Instant::now() + Duration::from_secs(10);
        let tap = t
            .tap(Feed::Scene(scene.into()), move |f| {
                if let Some(p) = f.planes.first()
                    && !p.data.is_empty()
                {
                    let _ = tx.try_send(p.data[p.data.len() / 2]);
                }
            })
            .unwrap();
        let mut last = 0;
        while Instant::now() < deadline {
            if let Ok(y) = rx.recv_timeout(Duration::from_millis(500)) {
                last = y;
                if (i16::from(y) - want).abs() <= 6 {
                    break;
                }
            }
        }
        drop(tap);
        last
    }

    /// Two cameras no scene on program or preview uses: the engine lets go of the one, and goes
    /// on receiving the one set to be kept, also once it is started again.
    #[test]
    fn a_camera_kept_connected_is_received_while_no_scene_uses_it() {
        let dir = std::env::temp_dir().join(format!("transept-kept-{}", uuid::Uuid::new_v4()));
        let file = dir.join(SETTINGS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"enabled": true}"#).unwrap();
        let (tx, _) = broadcast::channel(64);
        let t = Arc::new(Transept::load(&dir, tx));
        t.start_saved(&Discovery::default());
        assert!(t.status().running, "{:?}", t.status().problem);
        let source = Shown::new([90, 90, 90, 255]);
        let put = |name: &str, source: Option<u16>, keep_connected| protocol::PutTranseptCamera {
            name: name.into(),
            source: source.map(|p| format!("127.0.0.1:{p}")),
            keep_connected,
            ..Default::default()
        };
        // Cameras without a picture on program and preview.
        for (id, name) in [("one", "One"), ("two", "Two")] {
            t.add(id, put(name, None, true)).unwrap();
        }
        t.add("kept", put("Kept", Some(source.1), false)).unwrap();
        t.add("other", put("Other", Some(source.1), false)).unwrap();
        let input = |camera: &str| {
            let engine = lock(&t.inner).engine.clone().unwrap();
            let n = lock(&engine.inputs)[camera];
            (n, engine)
        };
        let received = |camera: &str| {
            let (n, engine) = input(camera);
            let state = engine.sw.state();
            let inputs = state["inputs"].as_array().unwrap();
            let i = inputs.iter().find(|i| i["id"] == n).unwrap();
            i["active"].as_bool().expect("the state says whether")
        };
        let until = |what: &str, camera: &str, on: bool| {
            let deadline = Instant::now() + Duration::from_secs(25);
            while received(camera) != on {
                assert!(Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        until("not used, still received", "kept", false);
        until("not used, still received", "other", false);

        // Turned on: received, on the input it had (its picture may be on air).
        let before = input("kept").0;
        let c = t.update("kept", put("Kept", Some(source.1), true)).unwrap();
        assert!(c.camera.keep_connected);
        assert_eq!(input("kept").0, before);
        until("not received", "kept", true);
        // Well past the time an unused input is let go after.
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(12) {
            assert!(received("kept"), "let go after {:?}", since.elapsed());
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!received("other"));

        t.restart(&Discovery::default()).unwrap();
        until("not received after a restart", "kept", true);
        t.update("kept", put("Kept", Some(source.1), false))
            .unwrap();
        until("turned off, still received", "kept", false);
        t.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Inputs of every kind on a running engine (CPU): a colour, a still, a screen as
    /// a source of this machine, a title, a network source; scenes of them placed, a global layer, the
    /// multiview's tiles naming them; kept and put back by a restart.
    #[test]
    fn inputs_scenes_and_global_layers_reach_the_engine() {
        // Run with a deadline: a deadlock fails the test instead of hanging it.
        let (tx, rx) = std::sync::mpsc::channel();
        let body = std::thread::spawn(move || {
            library_reaches_the_engine();
            let _ = tx.send(());
        });
        match rx.recv_timeout(Duration::from_secs(180)) {
            Ok(()) => body.join().unwrap(),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                std::panic::resume_unwind(body.join().unwrap_err())
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                panic!("the library test didn't finish within 180 s (a deadlock?)")
            }
        }
    }

    fn library_reaches_the_engine() {
        let dir = std::env::temp_dir().join(format!("transept-lib-{}", uuid::Uuid::new_v4()));
        let file = dir.join(SETTINGS_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"enabled": true}"#).unwrap();
        // A synthetic still: 4 × 4 blue.
        let still = dir.join("blue.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255]))
            .save(&still)
            .unwrap();
        let screen = uuid::Uuid::new_v4().to_string();
        // (Not there yet when the input is made.)
        let port = Arc::new(std::sync::atomic::AtomicU16::new(0));
        let (tx, _) = broadcast::channel(64);
        let t = Arc::new(Transept::load(&dir, tx.clone()));
        t.set_host(Arc::new(FakeHost {
            screen: screen.clone(),
            port: port.clone(),
            still: still.clone(),
        }));
        t.start_saved(&Discovery::default());
        assert!(t.status().running, "{:?}", t.status().problem);

        let add = |name: &str, source: TranseptInputSource| {
            let id = uuid::Uuid::new_v4().to_string();
            let e = t
                .add_input(
                    &id,
                    PutTranseptInput {
                        name: name.into(),
                        source,
                    },
                )
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(e.problem, None, "{name}");
            id
        };
        let green = add(
            "Green",
            TranseptInputSource::Colour {
                colour: "#00FF00".into(),
            },
        );
        let blue = add(
            "Blue still",
            TranseptInputSource::Still {
                media: uuid::Uuid::new_v4().to_string(),
            },
        );
        let red = add(
            "Lyrics",
            TranseptInputSource::Screen {
                screen: screen.clone(),
            },
        );
        let name = add(
            "Name",
            TranseptInputSource::Title {
                title: TranseptTitle {
                    text: "A Speaker".into(),
                    subtext: "Guest".into(),
                    ..TranseptTitle::default()
                },
            },
        );
        add(
            "Somewhere",
            TranseptInputSource::Network {
                source: "HOST (Nothing)".into(),
            },
        );
        // Refusals: a name taken, no such screen, a bad colour, no such camera.
        let put = |name: &str, source| PutTranseptInput {
            name: name.into(),
            source,
        };
        let bad = [
            (
                put(
                    "green",
                    TranseptInputSource::Colour {
                        colour: "#000000".into(),
                    },
                ),
                "name",
            ),
            (
                put(
                    "S",
                    TranseptInputSource::Screen {
                        screen: uuid::Uuid::new_v4().to_string(),
                    },
                ),
                "source.screen",
            ),
            (
                put(
                    "C",
                    TranseptInputSource::Colour {
                        colour: "green".into(),
                    },
                ),
                "source.colour",
            ),
            (
                put(
                    "P",
                    TranseptInputSource::Preset {
                        camera: "nope".into(),
                        preset: 1,
                    },
                ),
                "source.camera",
            ),
        ];
        for (p, field) in bad {
            let e = t.add_input("x", p).unwrap_err();
            assert_eq!(e.field.as_deref(), Some(field), "{e:?}");
        }

        let scene = |name: &str, layers: Vec<SceneLayer>| {
            let id = uuid::Uuid::new_v4().to_string();
            t.add_scene(
                &id,
                PutTranseptScene {
                    name: name.into(),
                    layers,
                },
            )
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
        };
        let full = |input: &str| {
            layer(LayerSource::Input {
                input: input.into(),
            })
        };
        let s_green = scene("Green", vec![full(&green)]);
        let s_blue = scene("Blue", vec![full(&blue)]);
        let s_red = scene("Red", vec![full(&red)]);
        assert!(s_green.layers[0].id > 0, "numbered");
        let y = |rgb: (u8, u8, u8)| i16::from(Ycc::from_rgb(rgb.0, rgb.1, rgb.2).0);
        let near = |got: u8, want: i16| (i16::from(got) - want).abs() <= 6;
        let g = middle_luma(&t, &s_green.id, y((0, 255, 0)));
        assert!(near(g, y((0, 255, 0))), "green scene: Y {g}");
        let b = middle_luma(&t, &s_blue.id, y((0, 0, 255)));
        assert!(near(b, y((0, 0, 255))), "still scene: Y {b}");
        let shown = Shown::new([255, 0, 0, 255]);
        port.store(shown.1, Ordering::Relaxed);
        let r = middle_luma(&t, &s_red.id, y((255, 0, 0)));
        assert!(near(r, y((255, 0, 0))), "screen scene: Y {r}");
        // The display started again: the screen's source is somewhere else.
        let again = Shown::new([255, 255, 0, 255]);
        port.store(again.1, Ordering::Relaxed);
        drop(shown);
        let r = middle_luma(&t, &s_red.id, y((255, 255, 0)));
        assert!(near(r, y((255, 255, 0))), "the screen's new source: Y {r}");

        // Nested, with the title as a lower third over it.
        let mut over = full(&name);
        over.rect = [0.0, 0.6, 1.0, 0.4];
        let s_show = scene(
            "Show",
            vec![
                layer(LayerSource::Scene {
                    scene: s_green.id.clone(),
                }),
                over,
            ],
        );
        // A layer hidden by an operator: kept.
        let hidden = t
            .set_layer_visible(&s_show.id, s_show.layers[1].id, false)
            .unwrap();
        assert!(!hidden.layers[1].visible);
        // A global layer over every scene, shown and hidden.
        let g = t
            .add_global_layer(SceneLayer {
                rect: [0.85, 0.05, 0.1, 0.1],
                ..full(&blue)
            })
            .unwrap();
        assert_eq!(g.id, 1);
        assert!(!t.set_global_visible(g.id, false).unwrap().visible);
        // In use: refused, naming the user.
        let e = t.remove_input(&blue, false).unwrap_err();
        assert_eq!(e.code, ErrorCode::Conflict);
        let e = t.remove_scene(&s_green.id).unwrap_err();
        assert!(e.message.contains("Show"), "{}", e.message);
        // The multiview names the scenes and inputs on it.
        let st = t.status();
        assert!(
            st.multiview
                .iter()
                .any(|m| m.kind == MultiviewTileKind::Scene && m.id.as_deref() == Some(&s_show.id)),
            "{:?}",
            st.multiview
        );
        assert!(
            st.multiview
                .iter()
                .any(|m| m.kind == MultiviewTileKind::Program)
        );
        // A title's text, live.
        let e = t
            .set_title_text(
                &name,
                PutTitleText {
                    text: "Another".into(),
                    subtext: None,
                },
            )
            .unwrap();
        let TranseptInputSource::Title { title } = &e.input.source else {
            panic!("a title");
        };
        assert_eq!(
            (title.text.as_str(), title.subtext.as_str()),
            ("Another", "Guest")
        );

        // Kept: a new Transept from the file puts everything back on its engine.
        t.stop();
        let t2 = Arc::new(Transept::load(&dir, tx));
        t2.set_host(Arc::new(FakeHost {
            screen,
            port: port.clone(),
            still,
        }));
        t2.start_saved(&Discovery::default());
        let st2 = t2.status();
        assert_eq!(st2.inputs.len(), 5);
        assert!(
            st2.inputs.iter().all(|i| i.problem.is_none()),
            "{:?}",
            st2.inputs
        );
        let show = st2.scenes.iter().find(|s| s.id == s_show.id).unwrap();
        assert!(!show.layers[1].visible, "hidden kept");
        assert!(!st2.global_layers[0].visible);
        let g = middle_luma(&t2, &s_green.id, y((0, 255, 0)));
        assert!(
            near(g, y((0, 255, 0))),
            "green scene after a restart: Y {g}"
        );
        t2.stop();
        let _ = std::fs::remove_dir_all(dir);
    }
}

//! Transept's **vertical version**: a second mix of the engine (`add_mix`, 1080 × 1920) made
//! beside the program for Shorts and Reels, while the setting is on and the program is
//! landscape (a vertical or square program has none).
//!
//! - **Two modes** (`VerticalMode`, kept with the setting): **follow** (the default) makes it
//!   with `add_following_mix`: it follows program's scenes and transitions, the centre of each
//!   bus's program-size picture cropped to 9:16 by the engine, so it needs no second operator;
//!   its buses, cut, take and transition are refused (`409`) and the scenes' vertical framing
//!   isn't used (the engine crops program's pictures, it doesn't draw scenes for the tall
//!   frame). **separate** makes it with `add_mix`, as described below. Changing the mode makes
//!   it again in the other mode.
//! - **Its own buses** in the separate mode (`mix_program`, `mix_preview`), transition (`mix_transition`; no
//!   stingers, no T-bar), cut (`mix_cut`) and take (`mix_auto`): operators switch it on its own.
//!   Its buses and transition are kept with the rest (`machine/transept.json`, `vertical`) and
//!   put back at the engine's next start; without kept buses it starts on the program's scenes.
//! - **Its own scenes:** the engine draws a scene at the mix's size from fractions of the
//!   frame, so a 16:9 scene drawn as it is would be squeezed. Each scene therefore has a
//!   second engine scene input, its **vertical framing**: the same layers, each placed and
//!   cropped for the tall frame. By default that is a **centre crop** of the scene (the middle
//!   9:16 of a 16:9 frame: each layer cut where the window cuts it, its crop narrowed to
//!   match); a layer can be placed by hand per scene (`TranseptScene::vertical`,
//!   `PUT …/scenes/{id}/vertical`). Global layers keep their size in pixels, shrunk only to fit
//!   the width, and their distance to the nearer top or bottom edge, so a lower third stays at
//!   the bottom. A layer showing another scene shows that scene's (landscape) picture, cropped.
//!   Layers shown and hidden by operators are shown and hidden in the vertical framing too.
//! - **Its output** is on the network as `HOST (Transept Vertical)` and tapped in this process
//!   ([`Feed::Vertical`], the engine's `tap_mix`) for the streams, the recording and the
//!   preview video; its preview is the vertical framing of the scene on its preview
//!   ([`Feed::VerticalScene`]).
//! - **Format lock:** turning it on or off answers `409` while anything streams or records
//!   (as the program format does; the API checks it).

use super::*;
use protocol::{
    PutVerticalFraming, TRANSEPT_VERTICAL_SIZE, VerticalFrame, VerticalMode, VerticalStatus,
};

/// The vertical version's name on the network: `HOST (Transept Vertical)`.
pub const MIX_NAME: &str = "Transept Vertical";

/// Numbers each vertical version made ([`Transept::vertical_mix`]).
static MIXES_MADE: AtomicU64 = AtomicU64::new(0);

/// What is kept of the vertical version in [`SETTINGS_FILE`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Kept {
    #[serde(default)]
    pub enabled: bool,
    /// Follow program (the default) or switched on its own.
    #[serde(default)]
    pub mode: VerticalMode,
    #[serde(default)]
    pub transition: TranseptTransition,
    /// The scenes last on its program and preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

impl Transept {
    /// Turns the vertical version on or off and sets its mode (`None`: as it is; admins;
    /// blocking): saved, and made, made again in the other mode, or ended on the running
    /// engine.
    pub fn set_vertical(
        &self,
        enabled: bool,
        mode: Option<VerticalMode>,
    ) -> Result<VerticalStatus, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let mode_changed = mode.is_some_and(|m| m != doc.vertical.mode);
        doc.vertical.enabled = enabled;
        if let Some(m) = mode {
            doc.vertical.mode = m;
        }
        self.save(&doc)?;
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc.clone();
            inner.vertical_problem = None;
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            if !enabled || mode_changed {
                self.stop_vertical(&engine);
            }
            if enabled {
                self.start_vertical(&engine, &doc);
            }
        }
        self.publish();
        Ok(self.status().vertical)
    }

    /// Sets the vertical version's next transition (operators; blocking): checked as the
    /// program's (`400` with the field), handed to its mix while it is made (`409` refused:
    /// nothing saved), then saved.
    pub fn set_vertical_transition(
        &self,
        mut t: TranseptTransition,
    ) -> Result<TranseptTransition, ApiError> {
        let _c = lock(&self.config);
        let (mut doc, engine) = {
            let inner = lock(&self.inner);
            (inner.doc.clone(), inner.engine.clone())
        };
        checked_transition(&doc, &mut t)?;
        if let Some(engine) = &engine {
            apply_transition(engine, &t)?;
        }
        if doc.vertical.transition == t {
            return Ok(t);
        }
        let before = std::mem::replace(&mut doc.vertical.transition, t.clone());
        if let Err(e) = self.save(&doc) {
            // Not saved: the mix goes back to the stored transition.
            if let Some(engine) = &engine {
                let _ = apply_transition(engine, &before);
            }
            return Err(e);
        }
        lock(&self.inner).doc = doc;
        self.publish();
        Ok(t)
    }

    /// Puts a scene's vertical framing on the vertical version's preview (operators;
    /// blocking): `404` no such scene, `409` Transept off, the vertical version not made, or
    /// the engine refused.
    pub fn vertical_preview(&self, scene: &str) -> Result<VerticalStatus, ApiError> {
        let (engine, mix, input) = self.vertical_scene_input(scene)?;
        let r = engine.sw.mix_preview(mix, input);
        self.after_vertical(&engine, r)
    }

    /// Puts a scene's vertical framing straight on the vertical version's program, a cut
    /// (operators; blocking); errors as [`Transept::vertical_preview`].
    pub fn vertical_program(&self, scene: &str) -> Result<VerticalStatus, ApiError> {
        let (engine, mix, input) = self.vertical_scene_input(scene)?;
        let r = engine.sw.mix_program(mix, input);
        self.after_vertical(&engine, r)
    }

    /// Swaps the vertical version's program and preview at once (operators; blocking).
    pub fn vertical_cut(&self) -> Result<VerticalStatus, ApiError> {
        let (engine, mix) = self.vertical_engine()?;
        let r = engine.sw.mix_cut(mix);
        self.after_vertical(&engine, r)
    }

    /// Runs the vertical version's transition (operators; blocking).
    pub fn vertical_take(&self) -> Result<VerticalStatus, ApiError> {
        let (engine, mix) = self.vertical_engine()?;
        let r = engine.sw.mix_auto(mix);
        self.after_vertical(&engine, r)
    }

    /// Places a scene's layers in the vertical version (admins; blocking): `put.layers`
    /// placed by hand, the others centre-cropped (absent: all of them). A camera's own scene
    /// too. `404` no such scene, `400` a layer not in the scene, listed twice, or placed
    /// outside what a layer may be.
    pub fn set_vertical_framing(
        &self,
        scene: &str,
        put: PutVerticalFraming,
    ) -> Result<TranseptScene, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        let i = doc
            .scenes
            .iter()
            .position(|s| s.id == scene)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such scene"))?;
        let frames = match put.layers {
            None => None,
            Some(frames) => Some(checked_frames(&doc.scenes[i], frames)?),
        };
        doc.scenes[i].vertical = frames.filter(|f| !f.is_empty());
        let s = doc.scenes[i].clone();
        self.save(&doc)?;
        let engine = {
            let mut inner = lock(&self.inner);
            inner.doc = doc;
            inner.engine.clone()
        };
        if let Some(engine) = engine {
            self.sync_vertical(&engine);
        }
        self.publish();
        Ok(s)
    }

    /// The vertical version's number while the running engine makes it (`None`: it isn't
    /// made); a new number each time it is made, so a tap made on an older one is made again.
    pub fn vertical_mix(&self) -> Option<u64> {
        let inner = lock(&self.inner);
        let engine = inner.engine.as_ref()?;
        lock(&engine.mix).map(|(_, n)| n)
    }

    /// The scene on the vertical version's preview as last read (`None`: none, it isn't
    /// made, or it follows program and has no preview of its own), for the video's vertical
    /// preview.
    pub fn vertical_preview_scene(&self) -> Option<String> {
        let inner = lock(&self.inner);
        let engine = inner.engine.as_ref()?;
        lock(&engine.mix).as_ref()?;
        if engine.mix_follows.load(Ordering::Relaxed) {
            return None;
        }
        inner.vbuses.preview.clone()
    }

    /// The vertical version is made and follows program.
    pub fn vertical_follows(&self) -> bool {
        let inner = lock(&self.inner);
        inner
            .engine
            .as_ref()
            .is_some_and(|e| lock(&e.mix).is_some() && e.mix_follows.load(Ordering::Relaxed))
    }

    /// Makes the vertical version on a running engine when it is on and the program is
    /// landscape (the config lock held): the mix, every scene's vertical framing, its
    /// transition, and its buses (as kept, else the program's scenes). What went wrong is
    /// its status's problem.
    pub(super) fn start_vertical(&self, engine: &Engine, doc: &Doc) {
        if !doc.vertical.enabled || lock(&engine.mix).is_some() {
            return;
        }
        if !engine.format.resolution.landscape() {
            lock(&self.inner).vertical_problem =
                Some("the program is vertical or square: it has no vertical version".into());
            return;
        }
        let (w, h) = TRANSEPT_VERTICAL_SIZE;
        let follow = doc.vertical.mode == VerticalMode::Follow;
        let made = if follow {
            engine
                .sw
                .add_following_mix(MIX_NAME, w as usize, h as usize)
        } else {
            engine.sw.add_mix(MIX_NAME, w as usize, h as usize)
        };
        let mix = match made {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("Transept: the vertical version wasn't made: {e}");
                lock(&self.inner).vertical_problem =
                    Some(format!("the engine didn't make the vertical version: {e}"));
                return;
            }
        };
        let n = MIXES_MADE.fetch_add(1, Ordering::Relaxed) + 1;
        engine.mix_follows.store(follow, Ordering::Relaxed);
        *lock(&engine.mix) = Some((mix, n));
        lock(&self.inner).vertical_problem = None;
        if follow {
            // Program's scenes and transitions, centre-cropped by the engine: no vertical
            // scenes, buses or transition of its own.
            tracing::info!("Transept: the vertical version is made, following program");
            return;
        }
        self.sync_vertical(engine);
        if let Err(e) = apply_transition(engine, &doc.vertical.transition) {
            tracing::warn!("Transept: the vertical transition: {}", e.message);
        }
        let vscenes = lock(&engine.vscenes).clone();
        let first = doc.scenes.first().map(|s| s.id.clone());
        let program = (doc.vertical.program.clone())
            .filter(|s| vscenes.contains_key(s))
            .or_else(|| doc.program.clone())
            .or_else(|| first.clone());
        let preview = (doc.vertical.preview.clone())
            .filter(|s| vscenes.contains_key(s))
            .or_else(|| doc.preview.clone())
            .or(first);
        if let Some(&v) = program.as_ref().and_then(|s| vscenes.get(s))
            && let Err(e) = engine.sw.mix_program(mix, v)
        {
            tracing::warn!("Transept: the vertical program back on: {e}");
        }
        if let Some(&v) = preview.as_ref().and_then(|s| vscenes.get(s))
            && let Err(e) = engine.sw.mix_preview(mix, v)
        {
            tracing::warn!("Transept: the vertical preview back on: {e}");
        }
        self.refresh_multiview();
        tracing::info!(
            scenes = vscenes.len(),
            "Transept: the vertical version is made"
        );
    }

    /// Ends the vertical version on a running engine (the config lock held): the mix removed
    /// (its source withdrawn), then the vertical scenes.
    fn stop_vertical(&self, engine: &Engine) {
        let mix = lock(&engine.mix).take();
        if let Some((m, _)) = mix
            && let Err(e) = engine.sw.remove_mix(m)
        {
            tracing::warn!("Transept: removing the vertical version: {e}");
        }
        let vscenes: Vec<u32> = lock(&engine.vscenes).drain().map(|(_, v)| v).collect();
        for v in vscenes {
            if let Err(e) = engine.sw.remove_input(v) {
                tracing::warn!("Transept: removing a vertical scene: {e}");
            }
        }
        engine.mix_follows.store(false, Ordering::Relaxed);
        lock(&self.inner).vbuses = Buses::default();
        self.refresh_multiview();
    }

    /// Brings every scene's vertical framing up to date while the vertical version is made:
    /// a vertical scene input per scene (made, renamed, removed with its scene), each with its
    /// layers placed for the tall frame.
    pub(super) fn sync_vertical(&self, engine: &Engine) {
        if lock(&engine.mix).is_none() || engine.mix_follows.load(Ordering::Relaxed) {
            return;
        }
        let doc = lock(&self.inner).doc.clone();
        let mut made = false;
        for s in &doc.scenes {
            let label = format!("{} (vertical)", s.name);
            let known = lock(&engine.vscenes).get(&s.id).copied();
            match known {
                Some(v) => {
                    if let Err(e) = engine.sw.rename_input(v, &label) {
                        tracing::warn!(scene = %s.name, "Transept: renaming a vertical scene: {e}");
                    }
                }
                None => match engine.sw.add_input(&label, Source::Scene) {
                    Ok(v) => {
                        lock(&engine.vscenes).insert(s.id.clone(), v);
                        made = true;
                    }
                    Err(e) => {
                        tracing::warn!(scene = %s.name, "Transept: the engine didn't take a vertical scene: {e}")
                    }
                },
            }
        }
        let gone: Vec<(String, u32)> = lock(&engine.vscenes)
            .iter()
            .filter(|(id, _)| !doc.scenes.iter().any(|s| &s.id == *id))
            .map(|(id, v)| (id.clone(), *v))
            .collect();
        for (id, v) in &gone {
            lock(&engine.vscenes).remove(id);
            if let Err(e) = engine.sw.remove_input(*v) {
                tracing::warn!("Transept: removing a vertical scene: {e}");
            }
        }
        let main = engine.format.resolution.size();
        for s in &doc.scenes {
            let v = lock(&engine.vscenes).get(&s.id).copied();
            if let Some(v) = v
                && let Err(e) = engine.sw.scene_items(v, items(engine, s, &doc, main))
            {
                tracing::warn!(scene = %s.name, "Transept: a vertical scene's layers: {e}");
            }
        }
        if made || !gone.is_empty() {
            self.refresh_multiview();
        }
    }

    /// The running engine and its vertical mix (`409` Transept off, the version not made,
    /// or following program: it has no buses of its own).
    fn vertical_engine(&self) -> Result<(Arc<Engine>, u32), ApiError> {
        let engine = self.engine()?;
        let mix = lock(&engine.mix).map(|(m, _)| m).ok_or_else(not_made)?;
        if engine.mix_follows.load(Ordering::Relaxed) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the vertical version follows program: it is switched with program",
            ));
        }
        Ok((engine, mix))
    }

    /// The running engine, its vertical mix and a scene's vertical framing (`404` no such
    /// scene, `409` as [`Transept::vertical_engine`] or the scene not on the engine).
    fn vertical_scene_input(&self, scene: &str) -> Result<(Arc<Engine>, u32, u32), ApiError> {
        find_scene(&lock(&self.inner).doc, scene)?;
        let (engine, mix) = self.vertical_engine()?;
        let v = lock(&engine.vscenes).get(scene).copied();
        let v = v.ok_or_else(|| not_on_engine("vertical scene"))?;
        Ok((engine, mix, v))
    }

    /// After a vertical-version command: the state read and taken, then the vertical
    /// version's status, or the engine's refusal (`409`).
    fn after_vertical(
        &self,
        engine: &Arc<Engine>,
        r: Result<(), String>,
    ) -> Result<VerticalStatus, ApiError> {
        let read_at = Instant::now();
        let state = engine.sw.state();
        self.take_state(&Arc::downgrade(engine), &state, read_at);
        self.publish();
        r.map_err(refused)?;
        Ok(self.status().vertical)
    }
}

/// `409`: the vertical version isn't made now.
pub(super) fn not_made() -> ApiError {
    ApiError::new(
        ErrorCode::Conflict,
        "the vertical version isn't made: turn it on in Config ▸ Output (a landscape program)",
    )
}

/// Hands the vertical mix its transition (a luma wipe's pattern looked up), when it is made.
fn apply_transition(engine: &Engine, t: &TranseptTransition) -> Result<(), ApiError> {
    let Some((mix, _)) = *lock(&engine.mix) else {
        return Ok(());
    };
    if engine.mix_follows.load(Ordering::Relaxed) {
        // Kept for the separate mode; following program takes program's transitions.
        return Ok(());
    }
    let pattern = t
        .pattern
        .as_ref()
        .and_then(|p| lock(&engine.extra).get(p).copied());
    if t.kind == protocol::TransitionKind::Luma && pattern.is_none() {
        return Err(not_on_engine("pattern input"));
    }
    let (kind, secs) = engine_transition(t, pattern);
    engine.sw.mix_transition(mix, kind, secs).map_err(refused)
}

/// Turns scenes' vertical framings black (before an input they show goes).
pub(super) fn blank(engine: &Engine, scenes: &[&TranseptScene]) {
    for s in scenes {
        let v = lock(&engine.vscenes).get(&s.id).copied();
        if let Some(v) = v {
            let black = s
                .layers
                .iter()
                .map(|_| full_frame(ItemSource::Colour(Ycc::BLACK)))
                .collect();
            if let Err(e) = engine.sw.scene_items(v, black) {
                tracing::warn!(scene = %s.name, "Transept: a vertical scene's layers: {e}");
            }
        }
    }
}

/// The vertical version's buses from the engine's state (its `mixes[]` entry): scene IDs.
pub(super) fn buses_of(engine: &Engine, state: &Value) -> Buses {
    let Some((mix, _)) = *lock(&engine.mix) else {
        return Buses::default();
    };
    if engine.mix_follows.load(Ordering::Relaxed) {
        // Program's buses: the status shows them (`status_of`).
        return Buses::default();
    }
    let Some(m) = state["mixes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"].as_u64() == Some(u64::from(mix)))
    else {
        return Buses::default();
    };
    let vscenes = lock(&engine.vscenes).clone();
    let scene_of = |v: &Value| {
        let n = v.as_u64()?;
        vscenes
            .iter()
            .find(|(_, i)| u64::from(**i) == n)
            .map(|(id, _)| id.clone())
    };
    let t = &m["transition"];
    Buses {
        program: scene_of(&m["program"]),
        preview: scene_of(&m["preview"]),
        running: t["running"].as_bool().unwrap_or(false),
        position: t["position"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32,
        ftb: false,
        ftb_level: 0.0,
    }
}

/// The vertical version in the status.
pub(super) fn status_of(inner: &Inner) -> VerticalStatus {
    let kept = &inner.doc.vertical;
    let running = inner
        .engine
        .as_ref()
        .is_some_and(|e| lock(&e.mix).is_some());
    let follows = running
        && inner
            .engine
            .as_ref()
            .is_some_and(|e| e.mix_follows.load(Ordering::Relaxed));
    let (width, height) = TRANSEPT_VERTICAL_SIZE;
    VerticalStatus {
        enabled: kept.enabled,
        mode: kept.mode,
        running,
        problem: inner
            .vertical_problem
            .clone()
            .filter(|_| kept.enabled && !running && inner.engine.is_some()),
        width,
        height,
        transition: kept.transition.clone(),
        switcher: running.then(|| {
            let (b, transition) = if follows {
                (&inner.buses, &inner.doc.transition)
            } else {
                (&inner.vbuses, &kept.transition)
            };
            SwitcherStatus {
                program: b.program.clone(),
                preview: b.preview.clone(),
                transition: transition.clone(),
                in_transition: b.running || (b.position > 0.001 && b.position < 0.999),
                position: b.position,
                ftb: false,
                ftb_level: 0.0,
                tally: protocol::TranseptTally::default(),
            }
        }),
    }
}

/// A scene's hand-placed frames still meaning something after its layers changed: those of
/// layers it still has.
pub(super) fn kept_frames(
    old: &TranseptScene,
    layers: &[SceneLayer],
) -> Option<Vec<VerticalFrame>> {
    let kept: Vec<VerticalFrame> = old
        .vertical
        .iter()
        .flatten()
        .filter(|f| layers.iter().any(|l| l.id == f.layer))
        .cloned()
        .collect();
    (!kept.is_empty()).then_some(kept)
}

/// Frames from a request (`400` with the field): each of a layer of `s`, once, with a place
/// and crop a layer may have.
fn checked_frames(
    s: &TranseptScene,
    frames: Vec<VerticalFrame>,
) -> Result<Vec<VerticalFrame>, ApiError> {
    let mut seen = std::collections::HashSet::new();
    for (n, f) in frames.iter().enumerate() {
        let at = |what: &str| format!("layers[{n}].{what}");
        if !s.layers.iter().any(|l| l.id == f.layer) {
            return Err(ApiError::invalid(
                at("layer"),
                format!("the scene has no layer {}", f.layer),
            ));
        }
        if !seen.insert(f.layer) {
            return Err(ApiError::invalid(
                at("layer"),
                format!("layer {} is listed twice", f.layer),
            ));
        }
        let [x, y, w, h] = f.rect;
        let rect_ok = f.rect.iter().all(|v| v.is_finite())
            && w > 0.0
            && h > 0.0
            && w <= 4.0
            && h <= 4.0
            && (-4.0..=4.0).contains(&x)
            && (-4.0..=4.0).contains(&y);
        if !rect_ok {
            return Err(ApiError::invalid(
                at("rect"),
                "a layer's place is x, y in −4–4 and a width and height over 0, at most 4 frames",
            ));
        }
        let [x0, y0, x1, y1] = f.crop;
        let crop_ok = f
            .crop
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            && x1 > x0
            && y1 > y0;
        if !crop_ok {
            return Err(ApiError::invalid(
                at("crop"),
                "a crop is x0, y0, x1, y1 within 0–1, x1 past x0 and y1 past y0",
            ));
        }
    }
    Ok(frames)
}

/// A scene's layers for its vertical framing: its own, each where it was placed by hand or
/// centre-cropped, then a copy of each global layer fitted to the tall frame.
fn items(engine: &Engine, s: &TranseptScene, doc: &Doc, main: (usize, usize)) -> Vec<scene::Item> {
    let mix = TRANSEPT_VERTICAL_SIZE;
    let mix = (mix.0 as usize, mix.1 as usize);
    let mut out: Vec<scene::Item> = s
        .layers
        .iter()
        .map(|l| {
            let f = s
                .vertical
                .iter()
                .flatten()
                .find(|f| f.layer == l.id)
                .cloned()
                .unwrap_or_else(|| default_frame(l, main, mix));
            let [x, y, w, h] = f.rect;
            let [x0, y0, x1, y1] = f.crop;
            let base = library::item_of(engine, l);
            if w <= 0.0 || h <= 0.0 {
                // Outside the tall frame: kept (its number stays) but not drawn.
                return scene::Item {
                    rect: (0.0, 0.0, 0.01, 0.01),
                    opacity: 0.0,
                    ..base
                };
            }
            scene::Item {
                rect: (x, y, w, h),
                crop: (x0, y0, x1, y1),
                ..base
            }
        })
        .collect();
    for g in &doc.global_layers {
        let [x, y, w, h] = global_rect(g.rect, main, mix);
        out.push(scene::Item {
            id: library::GLOBAL_LAYER_BASE + g.id,
            global: Some(g.id),
            visible: g.visible,
            rect: (x, y, w, h),
            ..library::item_of(engine, g)
        });
    }
    out.truncate(protocol::TRANSEPT_MAX_LAYERS);
    out
}

/// The share of the program's width the tall frame shows when centre-cropped (at most all
/// of it).
fn window(main: (usize, usize), mix: (usize, usize)) -> f32 {
    let main_aspect = main.0 as f32 / main.1.max(1) as f32;
    let mix_aspect = mix.0 as f32 / mix.1.max(1) as f32;
    (mix_aspect / main_aspect).min(1.0)
}

/// A layer's place and crop in a centre crop of its scene: the middle `window` of the
/// program's width shown full height; a layer cut where the window cuts it (its crop
/// narrowed by as much), one wholly outside it of no size.
pub fn default_frame(l: &SceneLayer, main: (usize, usize), mix: (usize, usize)) -> VerticalFrame {
    let a = window(main, mix);
    let c0 = (1.0 - a) / 2.0;
    let [x, y, w, h] = l.rect;
    let [x0, y0, x1, y1] = l.crop;
    let left = x.max(c0);
    let right = (x + w).min(c0 + a);
    if right <= left || w <= 0.0 {
        return VerticalFrame {
            layer: l.id,
            rect: [0.0, y, 0.0, h],
            crop: l.crop,
        };
    }
    let cut_left = (left - x) / w;
    let cut_right = (x + w - right) / w;
    let span = x1 - x0;
    VerticalFrame {
        layer: l.id,
        rect: [(left - c0) / a, y, (right - left) / a, h],
        crop: [x0 + cut_left * span, y0, x1 - cut_right * span, y1],
    }
}

/// A global layer's place in the tall frame: its size in pixels kept (shrunk only to fit
/// the width), its centre kept across where the centre crop puts it (inside the frame), and
/// its distance to the nearer top or bottom edge kept in pixels.
pub fn global_rect(rect: [f32; 4], main: (usize, usize), mix: (usize, usize)) -> [f32; 4] {
    let [x, y, w, h] = rect;
    let (mw, mh) = (main.0 as f32, main.1 as f32);
    let (vw, vh) = (mix.0 as f32, mix.1 as f32);
    let (wpx, hpx) = (w * mw, h * mh);
    let k = if wpx > vw { vw / wpx } else { 1.0 };
    let (nw, nh) = ((wpx * k / vw).min(1.0), (hpx * k / vh).min(1.0));
    let a = window(main, mix);
    let c0 = (1.0 - a) / 2.0;
    let centre = (x + w / 2.0 - c0) / a;
    let nx = (centre - nw / 2.0).clamp(0.0, 1.0 - nw);
    let ny = if y + h / 2.0 > 0.5 {
        let gap = (1.0 - y - h).max(0.0) * mh * k / vh;
        (1.0 - nh - gap).max(0.0)
    } else {
        (y.max(0.0) * mh * k / vh).min(1.0 - nh)
    };
    [nx, ny, nw, nh]
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: (usize, usize) = (1920, 1080);
    const TALL: (usize, usize) = (1080, 1920);

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    fn layer(rect: [f32; 4]) -> SceneLayer {
        SceneLayer {
            rect,
            ..SceneLayer::full(
                3,
                LayerSource::Colour {
                    colour: "#000000".into(),
                },
            )
        }
    }

    #[test]
    fn a_full_frame_layer_is_centre_cropped() {
        let f = default_frame(&layer([0.0, 0.0, 1.0, 1.0]), HD, TALL);
        assert_eq!(f.layer, 3);
        assert!(near(f.rect, [0.0, 0.0, 1.0, 1.0]), "{:?}", f.rect);
        // The middle 81/256 of a 16:9 picture is 9:16.
        let a = 81.0 / 256.0;
        assert!(
            near(f.crop, [(1.0 - a) / 2.0, 0.0, (1.0 + a) / 2.0, 1.0]),
            "{:?}",
            f.crop
        );
        // Square: the middle 9/16.
        let s = default_frame(&layer([0.0, 0.0, 1.0, 1.0]), HD, (1080, 1080));
        assert!(near(s.crop, [0.21875, 0.0, 0.78125, 1.0]), "{:?}", s.crop);
    }

    #[test]
    fn layers_are_cut_where_the_window_cuts_them() {
        // A box over the right half: the window (0.342–0.658) shows its left part.
        let f = default_frame(&layer([0.5, 0.25, 0.5, 0.5]), HD, TALL);
        let a = 81.0 / 256.0;
        let c0 = (1.0 - a) / 2.0;
        assert!(
            near(f.rect, [(0.5 - c0) / a, 0.25, (c0 + a - 0.5) / a, 0.5]),
            "{:?}",
            f.rect
        );
        assert!((f.crop[0] - 0.0).abs() < 1e-4);
        assert!(
            (f.crop[2] - (c0 + a - 0.5) / 0.5).abs() < 1e-4,
            "{:?}",
            f.crop
        );
        // A picture in picture in the left corner is outside it: no size.
        let off = default_frame(&layer([0.02, 0.02, 0.25, 0.25]), HD, TALL);
        assert_eq!(off.rect[2], 0.0);
    }

    #[test]
    fn a_lower_third_stays_at_the_bottom_and_fits_the_width() {
        // A full-width band 10% high, 5% off the bottom.
        let r = global_rect([0.0, 0.85, 1.0, 0.1], HD, TALL);
        let k = 1080.0 / 1920.0;
        let nh = 108.0 * k / 1920.0;
        let gap = 0.05 * 1080.0 * k / 1920.0;
        assert!(near(r, [0.0, 1.0 - nh - gap, 1.0, nh]), "{r:?}");
        // A logo top right keeps its pixel size and stays inside the frame.
        let logo = global_rect([0.85, 0.05, 0.1, 0.1], HD, TALL);
        assert!((logo[2] - 192.0 / 1080.0).abs() < 1e-4, "{logo:?}");
        assert!(logo[0] + logo[2] <= 1.0 + 1e-6 && logo[1] < 0.1, "{logo:?}");
    }

    #[test]
    fn frames_are_checked_and_kept_for_layers_that_stay() {
        let mut s = TranseptScene {
            id: "s".into(),
            name: "Wide".into(),
            camera: None,
            layers: vec![layer([0.0, 0.0, 1.0, 1.0])],
            vertical: None,
            problem: None,
        };
        let ok = VerticalFrame {
            layer: 3,
            rect: [0.0, 0.0, 1.0, 1.0],
            crop: [0.1, 0.0, 0.4, 1.0],
        };
        assert!(checked_frames(&s, vec![ok.clone()]).is_ok());
        for (bad, field) in [
            (
                VerticalFrame {
                    layer: 9,
                    ..ok.clone()
                },
                "layers[0].layer",
            ),
            (
                VerticalFrame {
                    rect: [0.0, 0.0, 0.0, 1.0],
                    ..ok.clone()
                },
                "layers[0].rect",
            ),
            (
                VerticalFrame {
                    crop: [0.5, 0.0, 0.4, 1.0],
                    ..ok.clone()
                },
                "layers[0].crop",
            ),
        ] {
            let e = checked_frames(&s, vec![bad]).unwrap_err();
            assert_eq!(e.field.as_deref(), Some(field));
        }
        let e = checked_frames(&s, vec![ok.clone(), ok.clone()]).unwrap_err();
        assert_eq!(e.field.as_deref(), Some("layers[1].layer"));
        s.vertical = Some(vec![ok.clone()]);
        assert_eq!(kept_frames(&s, &s.layers), Some(vec![ok]));
        assert_eq!(kept_frames(&s, &[]), None);
    }
}

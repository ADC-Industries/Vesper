//! **Scene thumbnails** (`GET /api/v1/transept/scenes/{id}/thumbnail`): a scene's picture as
//! the engine draws it now (`Switcher::scene_jpeg`, [`THUMB_WIDTH`] wide), for the app's scene
//! lists where the multiview doesn't show a scene live.
//!
//! Kept here, one per scene, so any number of clients asking costs the engine at most one
//! drawing per scene every [`THUMB_REFRESH`]; a scene changed (its layers, the global layers
//! over it) is drawn again sooner, at most every [`THUMB_SETTLE`] (a run of edits, such as a
//! layer dragged, is drawn as it settles, not at every step). The engine brings a scene's
//! inputs into use at a thumbnail's size for a few seconds after each drawing, so a client
//! asking every few seconds while it shows the scene sees it live. Drawings are one at a time
//! (off the status lock), and a thumbnail of an engine gone (a restart) is never served.

use super::*;
use std::hash::{Hash, Hasher};

/// A thumbnail's width in pixels (its height: the program's shape).
pub const THUMB_WIDTH: usize = 320;

/// A scene's thumbnail is drawn again at most this often while unchanged.
pub const THUMB_REFRESH: Duration = Duration::from_secs(3);

/// A changed scene's thumbnail is drawn again at most this often.
pub const THUMB_SETTLE: Duration = Duration::from_millis(500);

/// One scene's picture as served.
#[derive(Clone, Debug)]
pub struct SceneThumb {
    pub jpeg: Arc<Vec<u8>>,
    /// The picture's tag (`ETag`): it changes with every drawing.
    pub etag: String,
}

struct Kept {
    jpeg: Arc<Vec<u8>>,
    made: Instant,
    /// The engine it was drawn on ([`Transept::generation`]).
    generation: u64,
    /// The scene as it was drawn ([`print`]).
    print: u64,
    /// Its number among all drawings (the tag).
    number: u64,
}

/// The thumbnails kept, by scene ID.
#[derive(Default)]
pub(super) struct Thumbs {
    kept: Mutex<HashMap<String, Kept>>,
    /// One drawing at a time.
    drawing: Mutex<()>,
    drawn: AtomicU64,
}

/// What the scene's picture follows besides its inputs' pictures: its layers and the global
/// layers over it.
fn print(scene: &TranseptScene, globals: &[SceneLayer]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&scene.layers)
        .unwrap_or_default()
        .hash(&mut h);
    serde_json::to_string(globals)
        .unwrap_or_default()
        .hash(&mut h);
    h.finish()
}

/// The kept picture `k` still serves a scene that prints as `p` on engine `generation`.
fn fresh(k: &Kept, generation: u64, p: u64, now: Instant) -> bool {
    let age = now.saturating_duration_since(k.made);
    k.generation == generation
        && if k.print == p {
            age < THUMB_REFRESH
        } else {
            age < THUMB_SETTLE
        }
}

impl Transept {
    /// Scene `id`'s thumbnail (see the module docs): the kept one while fresh, else drawn now.
    /// `404` no such scene, `409` Transept off or the scene isn't on the engine.
    pub fn scene_thumbnail(&self, id: &str) -> Result<SceneThumb, ApiError> {
        let (engine, input, p) = self.thumb_target(id)?;
        let thumbs = &self.thumbs;
        if let Some(t) = thumbs.fresh(id, engine.generation, p) {
            return Ok(t);
        }
        let _one = lock(&thumbs.drawing);
        // Drawn by another request while this one waited.
        if let Some(t) = thumbs.fresh(id, engine.generation, p) {
            return Ok(t);
        }
        let jpeg = engine
            .sw
            .scene_jpeg(input, THUMB_WIDTH)
            .map_err(|e| ApiError::new(ErrorCode::Conflict, format!("the scene's picture: {e}")))?;
        let number = thumbs.drawn.fetch_add(1, Ordering::Relaxed) + 1;
        let jpeg = Arc::new(jpeg);
        let known: Vec<String> = lock(&self.inner)
            .doc
            .scenes
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let mut kept = lock(&thumbs.kept);
        // Scenes removed since: forgotten.
        kept.retain(|k, _| known.contains(k));
        kept.insert(
            id.to_string(),
            Kept {
                jpeg: jpeg.clone(),
                made: Instant::now(),
                generation: engine.generation,
                print: p,
                number,
            },
        );
        Ok(SceneThumb {
            jpeg,
            etag: etag(engine.generation, number),
        })
    }

    /// The running engine, the scene's input on it and the scene's print.
    fn thumb_target(&self, id: &str) -> Result<(Arc<Engine>, u32, u64), ApiError> {
        let inner = lock(&self.inner);
        let scene = find_scene(&inner.doc, id)?;
        let engine = inner.engine.clone().ok_or_else(off)?;
        let input = lock(&engine.scenes).get(id).copied();
        let input = input.ok_or_else(|| not_on_engine("scene"))?;
        let globals = if scene.camera.is_some() {
            &[][..]
        } else {
            &inner.doc.global_layers[..]
        };
        Ok((engine.clone(), input, print(scene, globals)))
    }
}

impl Thumbs {
    fn fresh(&self, id: &str, generation: u64, p: u64) -> Option<SceneThumb> {
        let kept = lock(&self.kept);
        let k = kept.get(id)?;
        fresh(k, generation, p, Instant::now()).then(|| SceneThumb {
            jpeg: k.jpeg.clone(),
            etag: etag(k.generation, k.number),
        })
    }
}

fn etag(generation: u64, number: u64) -> String {
    format!("\"t{generation}-{number}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(made: Instant, print: u64) -> Kept {
        Kept {
            jpeg: Arc::new(vec![1]),
            made,
            generation: 2,
            print,
            number: 1,
        }
    }

    #[test]
    fn unchanged_is_kept_for_the_refresh() {
        let t0 = Instant::now();
        let k = kept(t0, 7);
        assert!(fresh(&k, 2, 7, t0 + Duration::from_secs(1)));
        assert!(!fresh(&k, 2, 7, t0 + THUMB_REFRESH));
    }

    #[test]
    fn changed_is_drawn_again_once_settled() {
        let t0 = Instant::now();
        let k = kept(t0, 7);
        assert!(fresh(&k, 2, 8, t0 + Duration::from_millis(100)));
        assert!(!fresh(&k, 2, 8, t0 + THUMB_SETTLE));
    }

    #[test]
    fn another_engine_never_serves_it() {
        let t0 = Instant::now();
        assert!(!fresh(&kept(t0, 7), 3, 7, t0));
    }

    #[test]
    fn the_print_follows_layers_and_globals() {
        let s: TranseptScene = serde_json::from_value(serde_json::json!({
            "id": "s", "name": "S",
            "layers": [{"source": {"kind": "colour", "colour": "#102030"}}],
        }))
        .unwrap();
        let a = print(&s, &[]);
        assert_eq!(a, print(&s.clone(), &[]));
        let mut renamed = s.clone();
        renamed.name = "T".into();
        assert_eq!(a, print(&renamed, &[]), "a name isn't in the picture");
        assert_ne!(a, print(&s, &s.layers), "a global layer is");
        let mut moved = s.clone();
        moved.layers[0].rect = [0.5, 0.5, 0.5, 0.5];
        assert_ne!(a, print(&moved, &[]), "a layer moved is");
    }
}

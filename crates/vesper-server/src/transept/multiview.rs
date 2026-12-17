//! The **multiview's layout** chosen (`PUT /api/v1/transept/multiview`, admins): the engine's
//! own (every camera, input and scene below preview and program), the scenes only, the
//! cameras only, or preview and program alone. Kept in [`super::SETTINGS_FILE`] (machine-local,
//! with the box's settings), handed to the engine (`Switcher::set_multiview_layout`) at once,
//! at every start and whenever scenes, cameras or inputs change (the tiles name the engine's
//! inputs, so a layout of our own is made again from what there is now). The layout the
//! engine then reports is the status's `multiview` ([`Transept::refresh_multiview`]), which the
//! app crops the `inputs` video stream by.

use super::*;
use idn_switcher::multiview::{TileKind, TileSpec, default_layout};
use protocol::MultiviewLayout;

/// The tiles of `layout` for the engine's inputs now: `None` is the engine's own layout.
/// `scenes` and `cameras` are the engine's inputs of each, in Vesper's order.
pub(super) fn tiles_for(
    layout: MultiviewLayout,
    scenes: &[u32],
    cameras: &[u32],
) -> Option<Vec<TileSpec>> {
    let below = match layout {
        MultiviewLayout::All => return None,
        MultiviewLayout::Buses => {
            // Side by side, centred top to bottom: the multiview is 16:9, so are they.
            let tile = |kind, x| TileSpec {
                kind,
                rect: (x, 0.25, 0.5, 0.5),
                label: true,
                tally: true,
            };
            return Some(vec![
                tile(TileKind::Preview, 0.0),
                tile(TileKind::Program, 0.5),
            ]);
        }
        MultiviewLayout::Scenes => scenes.iter().map(|&n| (n, true)).collect::<Vec<_>>(),
        MultiviewLayout::Cameras => cameras.iter().map(|&n| (n, false)).collect(),
    };
    // The engine's default geometry for just these (preview and program across the top).
    let mut tiles = default_layout(&below);
    tiles.truncate(idn_switcher::multiview::MAX_TILES);
    Some(tiles)
}

impl Transept {
    /// Sets the multiview's layout (admins): kept, then applied to the running engine.
    pub fn set_multiview_layout(
        &self,
        layout: MultiviewLayout,
    ) -> Result<TranseptStatus, ApiError> {
        let _c = lock(&self.config);
        let mut doc = lock(&self.inner).doc.clone();
        if doc.multiview_layout != layout {
            doc.multiview_layout = layout;
            self.save(&doc)?;
            lock(&self.inner).doc.multiview_layout = layout;
        }
        self.refresh_multiview();
        self.publish();
        Ok(self.status())
    }

    /// Hands the engine the layout chosen, made from its inputs now (before the layout is read
    /// back by [`Transept::refresh_multiview`]; `None`, the engine's own, every time too, so a
    /// layout of ours never outlives the choice). A refusal is logged: the engine keeps the one
    /// it had.
    pub(super) fn apply_multiview_layout(&self, engine: &Engine) {
        let (layout, scene_order, camera_order) = {
            let inner = lock(&self.inner);
            (
                inner.doc.multiview_layout,
                inner
                    .doc
                    .scenes
                    .iter()
                    .map(|s| s.id.clone())
                    .collect::<Vec<_>>(),
                inner
                    .doc
                    .cameras
                    .iter()
                    .map(|c| c.id.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let scenes = {
            let m = lock(&engine.scenes);
            scene_order
                .iter()
                .filter_map(|id| m.get(id).copied())
                .collect::<Vec<_>>()
        };
        let cameras = {
            let m = lock(&engine.inputs);
            camera_order
                .iter()
                .filter_map(|id| m.get(id).copied())
                .collect::<Vec<_>>()
        };
        let tiles = tiles_for(layout, &scenes, &cameras);
        if let Err(e) = engine.sw.set_multiview_layout(tiles) {
            tracing::warn!("Transept: the multiview's layout: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_is_the_engines_own() {
        assert!(tiles_for(MultiviewLayout::All, &[1, 2], &[3]).is_none());
    }

    #[test]
    fn buses_are_two_tiles_side_by_side() {
        let t = tiles_for(MultiviewLayout::Buses, &[1, 2], &[3]).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].kind, TileKind::Preview);
        assert_eq!(t[1].kind, TileKind::Program);
        assert_eq!(t[0].rect, (0.0, 0.25, 0.5, 0.5));
        assert_eq!(t[1].rect, (0.5, 0.25, 0.5, 0.5));
    }

    #[test]
    fn scenes_only_shows_the_scenes_in_order() {
        let t = tiles_for(MultiviewLayout::Scenes, &[7, 5, 9], &[1, 2]).unwrap();
        let shown: Vec<TileKind> = t
            .iter()
            .map(|t| t.kind)
            .filter(|k| !matches!(k, TileKind::Program | TileKind::Preview))
            .collect();
        assert_eq!(
            shown,
            vec![TileKind::Scene(7), TileKind::Scene(5), TileKind::Scene(9)]
        );
        assert!(t.iter().any(|t| t.kind == TileKind::Program));
        assert!(t.iter().any(|t| t.kind == TileKind::Preview));
    }

    #[test]
    fn cameras_only_shows_the_cameras() {
        let t = tiles_for(MultiviewLayout::Cameras, &[7], &[1, 2]).unwrap();
        let shown: Vec<TileKind> = t
            .iter()
            .map(|t| t.kind)
            .filter(|k| !matches!(k, TileKind::Program | TileKind::Preview))
            .collect();
        assert_eq!(shown, vec![TileKind::Input(1), TileKind::Input(2)]);
    }
}

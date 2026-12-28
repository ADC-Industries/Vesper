//! Pictures drawn beside the screens: what one is ([`ThumbJob`]). The drawer itself is the
//! server's.

use crate::data::ShowData;
use model::{MediaDisplay, Size, Slide};
use render::{DecodePriority, ImageSource, LayerContent, RenderedFrame, Renderer, ScreenConfig};
use std::path::PathBuf;

/// A picture to draw: one slide over its background, opaque, at a size.
pub struct ThumbJob {
    /// The slide.
    pub slide: Slide,
    /// Canvas size of its presentation.
    pub canvas: Size,
    /// Background image file and how it is drawn.
    pub background: Option<(PathBuf, MediaDisplay)>,
    /// Output width, px.
    pub width: u32,
    /// Output height, px.
    pub height: u32,
    /// Someone is waiting for it (drawn before the others).
    pub interactive: bool,
    /// Keep alpha (transparent where the slide draws nothing) instead of flattening on black.
    pub transparent: bool,
    /// Where the frame goes.
    pub reply: tokio::sync::oneshot::Sender<anyhow::Result<RenderedFrame>>,
}

impl ThumbJob {
    /// Its layers (its background picture, then the slide).
    pub fn layers<'a>(&'a self, resolver: &'a dyn render::MediaResolver) -> Vec<LayerContent<'a>> {
        let mut layers = Vec::new();
        if let Some((path, display)) = &self.background {
            layers.push(LayerContent::media(
                ImageSource::Path(path.clone()),
                display.clone(),
            ));
        }
        layers.push(LayerContent::slide_with_media(
            &self.slide,
            self.canvas,
            resolver,
        ));
        layers
    }

    pub fn config(&self) -> ScreenConfig {
        if self.transparent {
            ScreenConfig::transparent(self.width, self.height)
        } else {
            ScreenConfig::opaque(self.width, self.height)
        }
    }

    /// Jobs that take about as long as each other: by size, doubling.
    pub fn class(&self) -> u32 {
        (self.width.max(1) as u64 * self.height.max(1) as u64).ilog2()
    }
}

pub fn files(data: &ShowData) -> impl Fn(model::MediaAssetId) -> Option<ImageSource> + '_ {
    |id| data.content.asset_path(id).ok().map(ImageSource::Path)
}

/// A job on the live render thread (a picture that is part of a display: its identify label).
/// `None` while one of its images is still decoding.
pub fn draw_now(
    renderer: &mut Renderer,
    data: &ShowData,
    job: &ThumbJob,
) -> Option<anyhow::Result<RenderedFrame>> {
    let files = files(data);
    let layers = job.layers(&files);
    let size = (job.width, job.height);
    if renderer.request_images(&layers, size, DecodePriority::Thumbnail) > 0 {
        return None;
    }
    let res = renderer.render_layers(job.config(), &layers);
    // An image evicted between the check and the render: wait for it again.
    if res.is_ok() && renderer.missing_images() > 0 {
        return None;
    }
    Some(res)
}

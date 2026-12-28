//! Which live sources slides are filled with; the receivers are `vesper-display`'s.

/// A slide element whose fill is a live source (stage 3: a camera box on a slide).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveFill {
    /// The element.
    pub element: model::ElementId,
    /// The source to receive (`HOST (name)` or `ip:port`).
    pub source: String,
    /// How its alpha is read.
    pub alpha: model::SourceAlpha,
}

/// Whether `slide` has a visible element with a live-source fill.
pub fn has_live_fills(slide: &model::Slide) -> bool {
    slide.elements.iter().any(|e| {
        !e.hidden && e.fill.enabled && matches!(e.fill.kind, model::FillKind::LiveSource { .. })
    })
}

/// The live-source fills of `slide` with a source to receive: a fill's logical input
/// resolves through this machine's bindings (`data`), else its `source` is used; fills with
/// neither are left out (they draw nothing).
pub fn live_fills(slide: &model::Slide, data: &crate::data::ShowData) -> Vec<LiveFill> {
    slide
        .elements
        .iter()
        .filter(|e| !e.hidden && e.fill.enabled)
        .filter_map(|e| {
            let model::FillKind::LiveSource {
                source,
                input,
                display,
            } = &e.fill.kind
            else {
                return None;
            };
            let bound = input.and_then(|i| data.input_source(i).ok());
            let input_alpha = input
                .and_then(|i| data.video_inputs.iter().find(|v| v.id == i))
                .map(|v| v.alpha);
            let source = bound.or_else(|| {
                let s = source.trim();
                (!s.is_empty()).then(|| s.to_string())
            })?;
            Some(LiveFill {
                element: e.id,
                source,
                alpha: match (display.alpha, input_alpha) {
                    (model::SourceAlpha::Auto, Some(a)) => a,
                    (a, _) => a,
                },
            })
        })
        .collect()
}

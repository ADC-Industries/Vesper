//! Caption lines as a slide; the engine that hears them is `vesper-display`'s.

use model::CaptionPosition;

/// The canvas height the style's sizes are given for.
const STYLE_HEIGHT: f64 = 1080.0;

/// What the screens draw on the captions layer (part of the show state).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Shown {
    /// On audience screens (per look).
    pub audience: bool,
    /// On stage screens.
    pub stage: bool,
    /// The box's style.
    pub style: model::CaptionStyle,
    /// The lines, oldest first (empty: nothing drawn).
    pub lines: Vec<String>,
}

/// The captions layer's slide for `shown` on a screen of `size` (its own canvas, so the
/// band keeps its proportions on any screen).
pub fn slide(shown: &Shown, size: model::Size) -> model::Slide {
    use model::{
        CharStyle, Element, FitMode, Paragraph, ParagraphStyle, Rect, TextAlign, TextBox,
        VerticalAlign,
    };
    let (w, h) = (size.width.max(1.0), size.height.max(1.0));
    let k = h / STYLE_HEIGHT;
    let st = &shown.style;
    let size_px = st.size * k;
    let margin = st.margin * k;
    let pad = size_px * 0.3;
    let rows = shown.lines.len().max(1) as f64;
    let band_h = (rows * size_px * 1.25 + 2.0 * pad).min(h);
    let y = match st.position {
        CaptionPosition::Bottom => (h - margin - band_h).max(0.0),
        CaptionPosition::Top => margin.min(h - band_h).max(0.0),
    };
    let band_r = Rect::new(margin, y, (w - 2.0 * margin).max(1.0), band_h);
    let mut s = model::Slide::new();
    if st.background.a > 0.0 {
        let mut band = Element::new(band_r);
        band.name = "Captions Band".into();
        band.fill = model::Fill::color(st.background);
        s.elements.push(band);
    }
    let text_r = Rect::new(
        band_r.x + pad,
        band_r.y + pad * 0.5,
        (band_r.width - 2.0 * pad).max(1.0),
        (band_r.height - pad).max(1.0),
    );
    let mut t = Element::text(
        text_r,
        TextBox {
            paragraphs: Paragraph::from_lines(&shown.lines.join("\n")),
            default_style: CharStyle {
                font_family: Some(if st.font.trim().is_empty() {
                    "DejaVu Sans".to_string()
                } else {
                    st.font.trim().to_string()
                }),
                font_weight: Some(600),
                size: Some(size_px),
                color: Some(st.color),
                ..CharStyle::default()
            },
            default_paragraph: ParagraphStyle {
                alignment: Some(TextAlign::Center),
                ..ParagraphStyle::default()
            },
            vertical_align: VerticalAlign::Middle,
            fit: FitMode::ShrinkToFit,
            ..TextBox::default()
        },
    );
    t.name = "Captions".into();
    s.elements.push(t);
    s
}

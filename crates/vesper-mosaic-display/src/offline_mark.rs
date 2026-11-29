//! The "offline" mark (plan §5, "Signage"): while a screen plays its fallback slideshow
//! ([`crate::slideshow`]), a small dim pill in the bottom-right corner of the picture as the
//! audience sees it says the screen isn't live. It is drawn over the still by the screen's
//! renderer, inside the render size (so inside the screen's overscan), and turned with the
//! screen. The site's server switches it off per screen (`BoxSlideshow::no_mark`).
//!
//! Without a font on the box the words are left out (the pill and its dot stay).

use model::{
    CharStyle, Color, Element, ElementKind, Fill, FitMode, Layer, Paragraph, ParagraphStyle, Rect,
    Shape, Size, Slide, TextAlign, TextBox, VerticalAlign,
};
use render::patterns::Scene;

/// The mark's words.
pub const TEXT: &str = "Offline · showing saved slides";

/// The pill's fill: black, dim.
pub const PILL: Color = Color::rgba(0.0, 0.0, 0.0, 0.6);
/// The dot before the words: amber.
pub const DOT: Color = Color::rgb(1.0, 0.72, 0.2);

/// The pill on the upright picture of `size` (the picture as the audience sees it), px:
/// `(x, y, width, height)`. Its height is 6 % of the short side (65 px at 1080p, the words
/// about half of it), set in from the bottom and right edges by half that.
pub fn upright_pill((w, h): (f64, f64)) -> (f64, f64, f64, f64) {
    let short = w.min(h).max(1.0);
    let ph = (short * 0.06).round().max(8.0);
    let pw = (ph * 9.2).min(w * 0.9).round();
    let margin = (ph * 0.5).round();
    (w - margin - pw, h - margin - ph, pw, ph)
}

/// The quarter turns of `rotation` degrees (others round to the nearest quarter).
fn quarter_turns(rotation: u16) -> u32 {
    (((rotation as u32 % 360) + 45) / 90) % 4
}

/// Where the rectangle `r` of the upright picture of `size` is on the screen's render
/// (turned counter-clockwise as far as the screen is turned clockwise, as
/// [`crate::wall::turned_rect`]).
fn on_render((x, y, w, h): (f64, f64, f64, f64), (iw, ih): (f64, f64), q: u32) -> Rect {
    let (x, y, w, h) = match q {
        1 => (y, iw - x - w, h, w),
        2 => (iw - x - w, ih - y - h, w, h),
        3 => (ih - y - h, x, h, w),
        _ => (x, y, w, h),
    };
    Rect::new(x, y, w, h)
}

/// An element drawn at `r` of the upright picture, placed on the render: its bounds centred
/// where `r` lands, turned with the picture.
fn placed(mut e: Element, r: (f64, f64, f64, f64), upright: (f64, f64), q: u32) -> Element {
    let at = on_render(r, upright, q);
    let (cx, cy) = (at.x + at.width / 2.0, at.y + at.height / 2.0);
    e.bounds = Rect::new(cx - r.2 / 2.0, cy - r.3 / 2.0, r.2, r.3);
    e.rotation = ((4 - q) % 4) as f64 * 90.0;
    e
}

fn shape(shape: Shape, c: Color) -> Element {
    Element {
        kind: ElementKind::Shape { shape },
        fill: Fill::color(c),
        ..Element::new(Rect::new(0.0, 0.0, 1.0, 1.0))
    }
}

/// The mark for a screen whose render is `size` px (its mode less the overscan), turned
/// `rotation` degrees clockwise; `words`: with the words (a box with fonts).
pub fn scene((w, h): (u32, u32), rotation: u16, words: bool) -> Scene {
    let q = quarter_turns(rotation);
    let render = (w.max(1) as f64, h.max(1) as f64);
    let upright = if q % 2 == 1 {
        (render.1, render.0)
    } else {
        render
    };
    let (x, y, pw, ph) = upright_pill(upright);
    let pad = ph * 0.45;
    let dot = (ph * 0.26).round();
    let mut els = vec![
        placed(
            shape(Shape::RoundedRectangle { roundness: 0.5 }, PILL),
            (x, y, pw, ph),
            upright,
            q,
        ),
        placed(
            shape(Shape::Ellipse, DOT),
            (x + pad, y + (ph - dot) / 2.0, dot, dot),
            upright,
            q,
        ),
    ];
    if words {
        let tx = x + pad + dot + ph * 0.25;
        let text = Element::text(
            Rect::new(0.0, 0.0, 1.0, 1.0),
            TextBox {
                paragraphs: Paragraph::from_lines(TEXT),
                default_style: CharStyle {
                    font_family: Some("DejaVu Sans".into()),
                    font_weight: Some(600),
                    size: Some((ph * 0.44).round()),
                    color: Some(Color::rgba(1.0, 1.0, 1.0, 0.85)),
                    ..CharStyle::default()
                },
                default_paragraph: ParagraphStyle {
                    alignment: Some(TextAlign::Left),
                    ..ParagraphStyle::default()
                },
                vertical_align: VerticalAlign::Middle,
                fit: FitMode::ShrinkToFit,
                ..TextBox::default()
            },
        );
        els.push(placed(text, (tx, y, x + pw - pad - tx, ph), upright, q));
    }
    Scene {
        slide: Slide {
            elements: els,
            ..Slide::new()
        },
        canvas: Size::new(render.0, render.1),
        rects: Vec::new(),
        // Over the still; the identify label, on the same layer, goes over it.
        layer: Layer::Captions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The centre of the scene's pill on the render.
    fn pill_centre(s: &Scene) -> (f64, f64) {
        let b = s.slide.elements[0].bounds;
        (b.x + b.width / 2.0, b.y + b.height / 2.0)
    }

    #[test]
    fn the_pill_sits_in_the_corner_of_the_upright_picture() {
        let (x, y, w, h) = upright_pill((1920.0, 1080.0));
        assert_eq!((w, h), (598.0, 65.0), "words about 3 % of 1080 high");
        assert_eq!((x + w, y + h), (1920.0 - 33.0, 1080.0 - 33.0));
        // A portrait picture: the same size from its short side, inside its width.
        let (x, _, w, h) = upright_pill((1080.0, 1920.0));
        assert_eq!(h, 65.0);
        assert!(x > 0.0 && x + w < 1080.0);
        // A small render: never wider than the picture.
        let (x, _, w, _) = upright_pill((320.0, 180.0));
        assert!(x >= 0.0 && w <= 320.0 * 0.9);
    }

    #[test]
    fn the_mark_turns_with_the_screen() {
        // The audience's bottom-right corner on a screen turned clockwise lies, on the
        // render (the panel's own orientation), at: 0° bottom-right, 90° top-right,
        // 180° top-left, 270° bottom-left.
        let corner = |rotation: u16, size: (u32, u32)| {
            let s = scene(size, rotation, true);
            let (cx, cy) = pill_centre(&s);
            assert_eq!(s.slide.elements.len(), 3);
            assert_eq!(
                s.slide.elements[0].rotation,
                [0.0, 270.0, 180.0, 90.0][(rotation / 90) as usize]
            );
            (cx > size.0 as f64 / 2.0, cy > size.1 as f64 / 2.0)
        };
        assert_eq!(corner(0, (1920, 1080)), (true, true));
        assert_eq!(corner(90, (1920, 1080)), (true, false));
        assert_eq!(corner(180, (1920, 1080)), (false, false));
        assert_eq!(corner(270, (1920, 1080)), (false, true));
        // Turned a quarter, the pill runs along the render's short side, by its edge.
        let s = scene((1920, 1080), 90, false);
        assert_eq!(s.slide.elements.len(), 2, "no words without fonts");
        let b = s.slide.elements[0].bounds;
        let (cx, cy) = pill_centre(&s);
        assert_eq!(
            (b.width, b.height),
            (598.0, 65.0),
            "turned about its centre"
        );
        assert_eq!(cx, 1920.0 - 33.0 - 32.5, "by the right edge");
        assert_eq!(cy, 33.0 + 299.0, "set in from the top");
        assert_eq!(s.canvas, Size::new(1920.0, 1080.0));
    }
}

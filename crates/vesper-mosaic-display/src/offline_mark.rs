//! The "offline" mark (plan §5, "Signage"): while a screen plays its fallback slideshow
//! ([`crate::slideshow`]), a small dim pill in the bottom-right corner of the picture as the
//! audience sees it says the screen isn't live. It is drawn over the still by the screen's
//! renderer, inside the render size (so inside the screen's overscan), and turned with the
//! screen. The site's server switches it off per screen (`BoxSlideshow::no_mark`).
//!
//! While the box's site doesn't answer ([`SiteWatch`]), the same pill says so instead and that
//! the box keeps looking for it ([`searching`]), on every screen that shows no live picture: over
//! its fallback (the slideshow's stills, unless switched off there; the logo; black; the last
//! picture once its hold is over). On a video wall, on the bottom-right screen only. After
//! [`SiteWatch::SAID_FOR`] it goes again, so a display left on overnight shows its fallback alone.
//!
//! Without a font on the box the words are left out (the pill and its dot stay).

use model::{
    CharStyle, Color, Element, ElementKind, Fill, FitMode, Layer, Paragraph, ParagraphStyle, Rect,
    Shape, Size, Slide, TextAlign, TextBox, VerticalAlign,
};
use render::patterns::Scene;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The mark's words.
pub const TEXT: &str = "Offline · showing saved slides";

/// The words while the site `name` (empty: not known) doesn't answer.
pub fn searching(name: &str) -> String {
    /// A longer name is cut (the pill is one line).
    const LONGEST: usize = 40;
    let name = name.trim();
    let name = match name {
        "" => "the site".to_string(),
        n if n.chars().count() > LONGEST => {
            format!(
                "{}…",
                n.chars().take(LONGEST - 1).collect::<String>().trim()
            )
        }
        n => n.to_string(),
    };
    format!("No response from {name} - Searching")
}

/// Whether the box's site answers, for the screens: looked at now and then
/// ([`SiteWatch::look`]), read by each of them ([`SiteWatch::words`]).
#[derive(Clone, Debug, Default)]
pub struct SiteWatch(Arc<Mutex<Watched>>);

#[derive(Debug, Default)]
struct Watched {
    since: Option<Instant>,
    words: Option<String>,
    /// This loss was said (and logged), whether the words still show or not.
    said: bool,
}

impl SiteWatch {
    /// The site is said not to answer after this long without it (a server starting again, a
    /// short loss of the network, say nothing).
    pub const SAID_AFTER: Duration = Duration::from_secs(10);

    /// How long the words show (owner, 2027-01-01: they go after a while). The box keeps
    /// looking; the next loss is said again.
    pub const SAID_FOR: Duration = Duration::from_secs(5 * 60);

    /// One look at `now`: the box is in the site named `site` (`None`: in none), which
    /// `answers` or doesn't.
    pub fn look(&self, now: Instant, site: Option<&str>, answers: bool) {
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(name) = site.filter(|_| !answers) else {
            if w.said {
                tracing::info!("the site answers again");
            }
            *w = Watched::default();
            return;
        };
        let since = *w.since.get_or_insert(now);
        let away = now.saturating_duration_since(since);
        if away < Self::SAID_AFTER {
            return;
        }
        let words = searching(name);
        if !std::mem::replace(&mut w.said, true) {
            tracing::warn!("{words}");
        }
        w.words = (away < Self::SAID_AFTER + Self::SAID_FOR).then_some(words);
    }

    /// What the screens say while the site doesn't answer (`None`: it does, the box is in none,
    /// or it was said for long enough).
    pub fn words(&self) -> Option<String> {
        let w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        w.words.clone()
    }
}

/// The pill's fill: black, dim.
pub const PILL: Color = Color::rgba(0.0, 0.0, 0.0, 0.6);
/// The dot before the words: amber.
pub const DOT: Color = Color::rgb(1.0, 0.72, 0.2);

/// The pill for `text` on the upright picture of `size` (the picture as the audience sees it),
/// px: `(x, y, width, height)`. Its height is 6 % of the short side (65 px at 1080p, the words
/// about half of it), its width goes by the words' length, set in from the bottom and right
/// edges by half its height.
pub fn upright_pill((w, h): (f64, f64), text: &str) -> (f64, f64, f64, f64) {
    let short = w.min(h).max(1.0);
    let ph = (short * 0.06).round().max(8.0);
    let pw = (ph * (1.4 + 0.31 * text.chars().count() as f64))
        .min(w * 0.9)
        .round();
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

/// The mark saying `text` for a screen whose render is `size` px (its mode less the overscan),
/// turned `rotation` degrees clockwise; `words`: with the words (a box with fonts).
pub fn scene((w, h): (u32, u32), rotation: u16, text: &str, words: bool) -> Scene {
    let q = quarter_turns(rotation);
    let render = (w.max(1) as f64, h.max(1) as f64);
    let upright = if q % 2 == 1 {
        (render.1, render.0)
    } else {
        render
    };
    let (x, y, pw, ph) = upright_pill(upright, text);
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
        let said = Element::text(
            Rect::new(0.0, 0.0, 1.0, 1.0),
            TextBox {
                paragraphs: Paragraph::from_lines(text),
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
        els.push(placed(said, (tx, y, x + pw - pad - tx, ph), upright, q));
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
        let (x, y, w, h) = upright_pill((1920.0, 1080.0), TEXT);
        assert_eq!((w, h), (696.0, 65.0), "words about 3 % of 1080 high");
        assert_eq!((x + w, y + h), (1920.0 - 33.0, 1080.0 - 33.0));
        // A portrait picture: the same size from its short side, inside its width.
        let (x, _, w, h) = upright_pill((1080.0, 1920.0), TEXT);
        assert_eq!(h, 65.0);
        assert!(x > 0.0 && x + w < 1080.0);
        // A small render: never wider than the picture.
        let (x, _, w, _) = upright_pill((320.0, 180.0), TEXT);
        assert!(x >= 0.0 && w <= 320.0 * 0.9);
        // More words, a wider pill; still inside a narrow picture.
        let long = searching(&"Example ".repeat(20));
        assert!(upright_pill((1920.0, 1080.0), &long).2 > 696.0);
        let (x, _, w, _) = upright_pill((1080.0, 1920.0), &long);
        assert!(x > 0.0 && x + w < 1080.0);
    }

    #[test]
    fn a_site_that_stops_answering_is_said_after_a_while_until_it_answers() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let w = SiteWatch::default();
        let screens = w.clone();
        // In no site: nothing to say, however long.
        w.look(at(0), None, false);
        w.look(at(100), None, false);
        assert_eq!(screens.words(), None);
        // A short loss says nothing and doesn't count towards the next one.
        w.look(at(101), Some("Example Church"), false);
        w.look(at(109), Some("Example Church"), false);
        w.look(at(110), Some("Example Church"), true);
        w.look(at(112), Some("Example Church"), false);
        assert_eq!(screens.words(), None);
        w.look(at(122), Some("Example Church"), false);
        assert_eq!(
            screens.words().as_deref(),
            Some("No response from Example Church - Searching")
        );
        w.look(at(124), Some("Example Church"), true);
        assert_eq!(screens.words(), None);
        // A long loss: the words go after a while, and the next loss is said again.
        w.look(at(200), Some("Example Church"), false);
        w.look(at(209 + 300), Some("Example Church"), false);
        assert!(screens.words().is_some());
        w.look(at(210 + 300), Some("Example Church"), false);
        assert_eq!(screens.words(), None);
        w.look(at(9000), Some("Example Church"), false);
        assert_eq!(screens.words(), None);
        w.look(at(9001), Some("Example Church"), true);
        w.look(at(9002), Some("Example Church"), false);
        w.look(at(9012), Some("Example Church"), false);
        assert!(screens.words().is_some());
        // The name isn't known, or is very long.
        assert_eq!(searching(" "), "No response from the site - Searching");
        assert!(searching(&"x".repeat(200)).chars().count() < 75);
    }

    #[test]
    fn the_mark_turns_with_the_screen() {
        // The audience's bottom-right corner on a screen turned clockwise lies, on the
        // render (the panel's own orientation), at: 0° bottom-right, 90° top-right,
        // 180° top-left, 270° bottom-left.
        let corner = |rotation: u16, size: (u32, u32)| {
            let s = scene(size, rotation, TEXT, true);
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
        let s = scene((1920, 1080), 90, TEXT, false);
        assert_eq!(s.slide.elements.len(), 2, "no words without fonts");
        let b = s.slide.elements[0].bounds;
        let (cx, cy) = pill_centre(&s);
        assert_eq!(
            (b.width, b.height),
            (696.0, 65.0),
            "turned about its centre"
        );
        assert_eq!(cx, 1920.0 - 33.0 - 32.5, "by the right edge");
        assert_eq!(cy, 33.0 + 348.0, "set in from the top");
        assert_eq!(s.canvas, Size::new(1920.0, 1080.0));
    }
}

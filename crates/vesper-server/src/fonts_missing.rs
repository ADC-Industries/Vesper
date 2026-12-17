//! Which fonts a presentation or playlist uses that a box lacks (`GET /api/v1/fonts/missing`):
//! the warning before a service that a box would render some text in a substitute.
//!
//! A font is **missing** on a box when the box has it neither among the media library's fonts
//! on its disk nor in its system: its family isn't there at all, or no face of the family
//! has the weight (within 100 of it) and the style asked for. (The renderer would then use a
//! substitute, the fallback family, or emboldened or slanted glyphs.)
//!
//! **This box** works it out from the families its renderer has ([`crate::Shared::fonts`]).
//! **The site's show boxes** each tell the box hosting the Codex, at every poll, the fonts its
//! copy of the collection uses that it lacks (`codex::link::BoxFonts`, the way they tell their
//! position in the change log); the box hosting the Codex lists those of them a presentation
//! uses for the show boxes that follow its collection. A box not heard from in 24 hours isn't
//! listed; on a show box only the box itself is.

use crate::Shared;
use model::{CharStyle, Presentation, TextBox};
use protocol::{BoxMissingFonts, FontUse, MissingFonts};
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

/// The shown collection's missing fonts as last worked out: for which presentations (the
/// list itself, held weakly: its allocation stays while the memo does, so no later list can
/// take its address) and which fonts (their generation).
pub(crate) struct Memo {
    presentations: Weak<Vec<Arc<Presentation>>>,
    fonts: u64,
    missing: Vec<FontUse>,
}

impl Memo {
    /// Whether it was worked out for this list and these fonts.
    fn fits(&self, presentations: &Arc<Vec<Arc<Presentation>>>, fonts: u64) -> bool {
        self.fonts == fonts && Weak::ptr_eq(&self.presentations, &Arc::downgrade(presentations))
    }
}

/// The fonts of a text box's text: each run's style over the box's (runs of blanks left
/// out: they draw nothing).
pub fn text_fonts(tb: &TextBox, out: &mut BTreeSet<FontUse>) {
    let base = tb.default_style.merged(&CharStyle::fallback());
    for p in &tb.paragraphs {
        for r in p.runs.iter().filter(|r| !r.text.trim().is_empty()) {
            out.insert(font_use(&r.style.merged(&base)));
        }
    }
}

fn font_use(style: &CharStyle) -> FontUse {
    let f = style.font_ref();
    FontUse {
        family: f.family,
        weight: f.weight,
        italic: f.italic,
    }
}

/// The fonts a presentation's slides use (every section's slides, enabled or not).
pub fn presentation_fonts(p: &Presentation, out: &mut BTreeSet<FontUse>) {
    for section in &p.sections {
        for slide in &section.slides {
            for e in &slide.elements {
                if let Some(tb) = e.text_box() {
                    text_fonts(tb, out);
                }
            }
        }
    }
}

/// Of `uses`, the fonts `families` lack (see the module docs), in order.
pub fn missing(uses: &BTreeSet<FontUse>, families: &[render::FontFamily]) -> Vec<FontUse> {
    uses.iter()
        .filter(|u| {
            let Some(fam) = families
                .iter()
                .find(|f| f.family.eq_ignore_ascii_case(&u.family))
            else {
                return true;
            };
            !fam.faces
                .iter()
                .any(|x| x.italic == u.italic && x.weight.abs_diff(u.weight) <= 100)
        })
        .cloned()
        .collect()
}

/// The fonts the shown collection's presentations use that this box lacks (remembered until
/// the presentations or the fonts change).
pub fn collection_missing(sh: &Shared) -> Vec<FontUse> {
    let data = sh.data();
    let presentations = &data.content.presentations;
    let fonts = sh
        .fonts_generation
        .load(std::sync::atomic::Ordering::Relaxed);
    if let Some(m) = crate::lock(&sh.fonts_missing_memo).as_ref()
        && m.fits(presentations, fonts)
    {
        return m.missing.clone();
    }
    let mut uses = BTreeSet::new();
    for p in data.content.presentations.iter() {
        presentation_fonts(p, &mut uses);
    }
    let missing = missing(&uses, &crate::lock(&sh.fonts).0);
    *crate::lock(&sh.fonts_missing_memo) = Some(Memo {
        presentations: Arc::downgrade(presentations),
        fonts,
        missing: missing.clone(),
    });
    missing
}

/// What `GET /fonts/missing` asks about.
pub enum Subject {
    /// A presentation of the shown collection.
    Presentation(model::PresentationId),
    /// A playlist of the shown collection: its presentations.
    Playlist(model::PlaylistId),
}

/// The fonts `subject` uses, `None` when the shown collection has no such document.
pub fn subject_fonts(sh: &Shared, subject: &Subject) -> Option<BTreeSet<FontUse>> {
    let data = sh.data();
    let content = &data.content;
    let find = |id: &model::PresentationId| {
        content
            .presentation_index
            .get(id)
            .and_then(|i| content.presentations.get(*i))
    };
    let mut uses = BTreeSet::new();
    match subject {
        Subject::Presentation(id) => presentation_fonts(find(id)?, &mut uses),
        Subject::Playlist(id) => {
            let node = content.playlists.get(id)?;
            if let model::PlaylistNodeKind::Playlist { items, .. } = &node.kind {
                for it in items {
                    if let model::PlaylistItemKind::Presentation { presentation, .. } = &it.kind
                        && let Some(p) = find(&presentation.id)
                    {
                        presentation_fonts(p, &mut uses);
                    }
                }
            }
        }
    }
    Some(uses)
}

/// Per box, the fonts of `uses` it lacks (see the module docs): this box first, then the
/// show boxes following the shown collection, by name; only boxes lacking some.
pub fn report(sh: &Shared, uses: &BTreeSet<FontUse>) -> MissingFonts {
    let mut boxes = Vec::new();
    let here = missing(uses, &crate::lock(&sh.fonts).0);
    if !here.is_empty() {
        boxes.push(BoxMissingFonts {
            name: sh.auth.identity().name,
            this_box: true,
            missing: here,
        });
    }
    if sh.codex_is_host() {
        let active = sh.codex().active;
        for b in sh.codex_link.box_fonts() {
            if b.collection != Some(active) {
                continue;
            }
            let lacks: Vec<FontUse> = b
                .fonts
                .missing
                .iter()
                .filter(|f| uses.contains(f))
                .cloned()
                .collect();
            if !lacks.is_empty() {
                boxes.push(BoxMissingFonts {
                    name: b.name,
                    this_box: false,
                    missing: lacks,
                });
            }
        }
    }
    MissingFonts { boxes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Element, Paragraph, Rect, TextRun};

    fn family(name: &str, faces: &[(u16, bool)]) -> render::FontFamily {
        render::FontFamily {
            family: name.into(),
            faces: faces
                .iter()
                .map(|&(weight, italic)| render::FontFace {
                    weight,
                    italic,
                    postscript_name: None,
                })
                .collect(),
            library: false,
        }
    }

    fn uses(list: &[(&str, u16, bool)]) -> BTreeSet<FontUse> {
        list.iter()
            .map(|&(f, w, i)| FontUse {
                family: f.into(),
                weight: w,
                italic: i,
            })
            .collect()
    }

    /// The memo answers only for the very list it was worked out for (a later list, even at a
    /// freed list's address, never) and the same fonts.
    #[test]
    fn the_memo_fits_its_own_list_only() {
        let list = Arc::new(vec![Arc::new(Presentation::new("Synthetic"))]);
        let memo = Memo {
            presentations: Arc::downgrade(&list),
            fonts: 3,
            missing: Vec::new(),
        };
        assert!(memo.fits(&list, 3));
        assert!(!memo.fits(&list, 4), "the fonts changed");
        drop(list);
        for _ in 0..64 {
            let other = Arc::new(vec![Arc::new(Presentation::new("Synthetic"))]);
            assert!(!memo.fits(&other, 3), "another list");
        }
    }

    #[test]
    fn missing_families_and_faces() {
        let have = [
            family("Made-up Sans", &[(400, false), (700, false)]),
            family("Made-up Serif", &[(400, false)]),
        ];
        let want = uses(&[
            ("made-up sans", 700, false),
            ("Made-up Sans", 300, false),
            ("Made-up Serif", 700, false),
            ("Made-up Serif", 400, true),
            ("Nowhere Mono", 400, false),
        ]);
        assert_eq!(
            missing(&want, &have),
            uses(&[
                ("Made-up Serif", 400, true),
                ("Made-up Serif", 700, false),
                ("Nowhere Mono", 400, false),
            ])
            .into_iter()
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_text_box_uses_its_runs_fonts_over_its_own() {
        let mut tb = TextBox {
            paragraphs: vec![Paragraph {
                runs: vec![
                    TextRun::plain("Amazing "),
                    TextRun::styled(
                        "grace",
                        CharStyle {
                            font_weight: Some(700),
                            italic: Some(true),
                            ..CharStyle::default()
                        },
                    ),
                    TextRun::styled(
                        "  ",
                        CharStyle {
                            font_family: Some("Blank Only".into()),
                            ..CharStyle::default()
                        },
                    ),
                ],
                ..Paragraph::default()
            }],
            ..TextBox::default()
        };
        tb.default_style.font_family = Some("Made-up Sans".into());
        let mut out = BTreeSet::new();
        let p = Presentation {
            sections: vec![{
                let mut s = model::Section::new("Verse");
                let mut slide = model::Slide::new();
                slide
                    .elements
                    .push(Element::text(Rect::new(0.0, 0.0, 100.0, 100.0), tb));
                s.slides = vec![slide];
                s
            }],
            ..Presentation::new("Synthetic")
        };
        presentation_fonts(&p, &mut out);
        assert_eq!(
            out,
            uses(&[("Made-up Sans", 400, false), ("Made-up Sans", 700, true)])
        );
    }
}

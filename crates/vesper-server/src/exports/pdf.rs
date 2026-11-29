//! The PDFs Vesper writes, with `pdf-writer` (MIT OR Apache-2.0, pure Rust): pages of slide
//! pictures, and pages of text (the order of service).
//!
//! Text is laid out here ([`layout`]: word wrap, page breaks) against [`Metrics`], then written
//! with an embedded TrueType font, subset to the glyphs used (`subsetter`, MIT OR Apache-2.0), as
//! a CID font with a `ToUnicode` map so the words can be searched and copied. One glyph per
//! character, no shaping: Latin, Greek and Cyrillic text prints as typed; scripts that need
//! shaping (Arabic, the Indic scripts) and characters the font lacks don't (docs: Deferred).

use pdf_writer::types::{CidFontType, FontFlags, SystemInfo};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::Arc;

/// Width of a slide picture's page, pt (11 in; the height follows the slide's aspect).
pub const SLIDE_PAGE_WIDTH: f32 = 792.0;

/// The producer named in every PDF's document information.
fn producer() -> String {
    format!("{} {}", protocol::PRODUCT_NAME, crate::VERSION)
}

/// A slide's picture for [`slides_pdf`].
pub struct SlideImage {
    /// Baseline JPEG bytes (RGB).
    pub jpeg: Vec<u8>,
    /// Pixels.
    pub width: u32,
    /// Pixels.
    pub height: u32,
}

/// A PDF with a page per slide picture, each page the picture's aspect at
/// [`SLIDE_PAGE_WIDTH`] wide, the picture filling it.
pub fn slides_pdf(title: &str, slides: &[SlideImage]) -> Vec<u8> {
    let mut pdf = SlidesPdf::new(Vec::new()).expect("writing to memory");
    for s in slides {
        pdf.add(&s.jpeg, s.width, s.height)
            .expect("writing to memory");
    }
    pdf.finish(title).expect("writing to memory")
}

/// [`slides_pdf`] written as it goes: each page goes to `out` when it is added, so only one
/// slide's picture is in memory at a time (an export of hundreds of 4K slides goes to a
/// file, not to RAM). Each object is written with `pdf-writer`; the cross-reference table is
/// written here from the offsets they were written at.
pub struct SlidesPdf<W: std::io::Write> {
    out: W,
    /// Bytes written so far.
    at: u64,
    /// Each object's number and offset.
    offsets: Vec<(i32, u64)>,
    /// The pages, in order.
    kids: Vec<Ref>,
    next: i32,
}

const CATALOG: Ref = Ref::new(1);
const PAGE_TREE: Ref = Ref::new(2);
const INFO: Ref = Ref::new(3);

impl<W: std::io::Write> SlidesPdf<W> {
    /// Starts the file (its header).
    pub fn new(mut out: W) -> std::io::Result<Self> {
        let header = b"%PDF-1.7\n%\x80\x80\x80\x80\n\n";
        out.write_all(header)?;
        Ok(SlidesPdf {
            out,
            at: header.len() as u64,
            offsets: Vec::new(),
            kids: Vec::new(),
            next: 4,
        })
    }

    fn alloc(&mut self) -> Ref {
        let r = Ref::new(self.next);
        self.next += 1;
        r
    }

    /// Writes `chunk`, which holds the one object `id`.
    fn put(&mut self, id: Ref, chunk: &pdf_writer::Chunk) -> std::io::Result<()> {
        self.offsets.push((id.get(), self.at));
        self.out.write_all(chunk.as_bytes())?;
        self.at += chunk.len() as u64;
        Ok(())
    }

    /// Adds a page showing `jpeg` (`width` × `height` px).
    pub fn add(&mut self, jpeg: &[u8], width: u32, height: u32) -> std::io::Result<()> {
        let (page_id, image_id, content_id) = (self.alloc(), self.alloc(), self.alloc());
        let w = SLIDE_PAGE_WIDTH;
        let h = (w * height as f32 / width.max(1) as f32).max(1.0);
        let mut c = pdf_writer::Chunk::new();
        let mut page = c.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, w, h));
        page.parent(PAGE_TREE);
        page.contents(content_id);
        page.resources().x_objects().pair(Name(b"Im1"), image_id);
        page.finish();
        self.put(page_id, &c)?;
        let mut c = pdf_writer::Chunk::with_capacity(jpeg.len() + 256);
        let mut image = c.image_xobject(image_id, jpeg);
        image.filter(Filter::DctDecode);
        image.width(width as i32);
        image.height(height as i32);
        image.color_space().device_rgb();
        image.bits_per_component(8);
        image.finish();
        self.put(image_id, &c)?;
        let mut content = Content::new();
        content.save_state();
        content.transform([w, 0.0, 0.0, h, 0.0, 0.0]);
        content.x_object(Name(b"Im1"));
        content.restore_state();
        let mut c = pdf_writer::Chunk::new();
        c.stream(content_id, &content.finish());
        self.put(content_id, &c)?;
        self.kids.push(page_id);
        Ok(())
    }

    /// Writes the page tree, catalog, document information, cross-reference table and
    /// trailer; returns the output.
    pub fn finish(mut self, title: &str) -> std::io::Result<W> {
        let mut c = pdf_writer::Chunk::new();
        c.pages(PAGE_TREE)
            .kids(self.kids.iter().copied())
            .count(self.kids.len() as i32);
        self.put(PAGE_TREE, &c)?;
        let mut c = pdf_writer::Chunk::new();
        c.indirect(CATALOG)
            .start::<pdf_writer::writers::Catalog>()
            .pages(PAGE_TREE);
        self.put(CATALOG, &c)?;
        let producer = producer();
        let mut c = pdf_writer::Chunk::new();
        c.indirect(INFO)
            .start::<pdf_writer::writers::DocumentInfo>()
            .title(TextStr(title))
            .producer(TextStr(&producer));
        self.put(INFO, &c)?;
        // Every number from 1 to `next - 1` is written once.
        self.offsets.sort_unstable();
        let xref = self.at;
        let mut t = format!("xref\n0 {}\n0000000000 65535 f\r\n", self.next);
        for (_, at) in &self.offsets {
            t.push_str(&format!("{at:010} 00000 n\r\n"));
        }
        t.push_str(&format!(
            "trailer\n<<\n  /Size {}\n  /Root {} 0 R\n  /Info {} 0 R\n>>\nstartxref\n{xref}\n%%EOF",
            self.next,
            CATALOG.get(),
            INFO.get()
        ));
        self.out.write_all(t.as_bytes())?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Paper sizes, pt.
pub const LETTER: (f32, f32) = (612.0, 792.0);
/// A4, pt.
pub const A4: (f32, f32) = (595.28, 841.89);

/// How a paragraph looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Font size, pt.
    pub size: f32,
    /// Bold face.
    pub bold: bool,
    /// Grey level of the text (0 black … 1 white).
    pub gray: f32,
    /// Left indent from the margin, pt.
    pub indent: f32,
    /// Space above the paragraph, pt (dropped at the top of a page).
    pub space_before: f32,
    /// Keep with the next paragraph (headings): never the last thing on a page.
    pub keep_with_next: bool,
}

/// A paragraph of text: its lines (`\n`) wrap at the page's width.
#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    /// How it looks.
    pub style: Style,
    /// The text.
    pub text: String,
}

/// Character widths for layout.
pub trait Metrics {
    /// The advance of `c` at size 1 (em units: 0.5 is half the font size).
    fn advance(&self, c: char, bold: bool) -> f32;
}

/// A line placed on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Left of the line, pt from the page's left.
    pub x: f32,
    /// Baseline, pt from the page's top.
    pub y: f32,
    /// How it looks.
    pub style: Style,
    /// The text.
    pub text: String,
}

/// The page geometry of [`layout`].
#[derive(Clone, Copy, Debug)]
pub struct PageBox {
    /// Paper width and height, pt.
    pub paper: (f32, f32),
    /// Margin on every side, pt.
    pub margin: f32,
}

/// Line height as a multiple of the font size.
const LEADING: f32 = 1.3;

/// `text` broken into lines no wider than `width` (at `size`): at spaces where it can, inside
/// a word longer than a line where it must.
pub fn wrap(text: &str, width: f32, size: f32, bold: bool, m: &dyn Metrics) -> Vec<String> {
    let w = |s: &str| s.chars().map(|c| m.advance(c, bold)).sum::<f32>() * size;
    let mut out = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.trim_end();
        if raw.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for word in raw.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if w(&candidate) <= width {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            // A word wider than the line: break it by characters.
            let mut piece = String::new();
            for c in word.chars() {
                piece.push(c);
                if w(&piece) > width && piece.chars().count() > 1 {
                    piece.pop();
                    out.push(std::mem::take(&mut piece));
                    piece.push(c);
                }
            }
            line = piece;
        }
        out.push(line);
    }
    out
}

/// Lays paragraphs out on pages: lines wrapped at the margins, a new page when the next line
/// doesn't fit, a heading never left alone at the bottom of a page. Always at least one page.
pub fn layout(paras: &[Para], m: &dyn Metrics, page: PageBox) -> Vec<Vec<Placed>> {
    let (pw, ph) = page.paper;
    let bottom = ph - page.margin;
    let mut pages: Vec<Vec<Placed>> = vec![Vec::new()];
    let mut y = page.margin;
    for (i, p) in paras.iter().enumerate() {
        let st = p.style;
        let lh = st.size * LEADING;
        let width = (pw - 2.0 * page.margin - st.indent).max(st.size);
        let lines = wrap(&p.text, width, st.size, st.bold, m);
        let top_of_page = pages.last().is_none_or(Vec::is_empty);
        let before = if top_of_page { 0.0 } else { st.space_before };
        // What has to fit with the first line: a heading keeps the next paragraph's first line.
        let mut need = before + lh;
        if st.keep_with_next
            && let Some(n) = paras.get(i + 1)
        {
            need += n.style.space_before + n.style.size * LEADING;
        }
        if !top_of_page && y + need > bottom {
            pages.push(Vec::new());
            y = page.margin;
        } else {
            y += before;
        }
        for line in lines {
            if y + lh > bottom && !pages.last().is_none_or(Vec::is_empty) {
                pages.push(Vec::new());
                y = page.margin;
            }
            // The baseline sits one font size down the line box.
            let base = y + st.size * 1.0;
            if !line.is_empty() {
                pages.last_mut().expect("a page").push(Placed {
                    x: page.margin + st.indent,
                    y: base,
                    style: st,
                    text: line,
                });
            }
            y += lh;
        }
    }
    pages
}

/// A TrueType face for PDF text.
#[derive(Clone)]
pub struct FontFile {
    /// The font file's bytes (a collection holds several faces).
    pub data: Arc<Vec<u8>>,
    /// The face's index in the file.
    pub index: u32,
    /// Its PostScript-ish name (letters and digits only), for `/BaseFont`.
    pub name: String,
}

/// The regular and bold faces of a PDF's text.
#[derive(Clone)]
pub struct Fonts {
    /// Regular.
    pub regular: FontFile,
    /// Bold (the regular face again when there's no bold one).
    pub bold: FontFile,
}

/// Parsed faces, for metrics and glyph lookup.
pub struct Faces<'a> {
    regular: ttf_parser::Face<'a>,
    bold: ttf_parser::Face<'a>,
}

impl<'a> Faces<'a> {
    /// Parses both faces.
    pub fn parse(f: &'a Fonts) -> anyhow::Result<Self> {
        Ok(Faces {
            regular: ttf_parser::Face::parse(&f.regular.data, f.regular.index)?,
            bold: ttf_parser::Face::parse(&f.bold.data, f.bold.index)?,
        })
    }

    fn face(&self, bold: bool) -> &ttf_parser::Face<'a> {
        if bold { &self.bold } else { &self.regular }
    }
}

impl Metrics for Faces<'_> {
    fn advance(&self, c: char, bold: bool) -> f32 {
        let f = self.face(bold);
        let g = f.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
        f.glyph_hor_advance(g).unwrap_or(0) as f32 / f.units_per_em().max(1) as f32
    }
}

/// Whether a face can be embedded here: TrueType outlines (a `glyf` table).
pub fn embeddable(data: &[u8], index: u32) -> bool {
    ttf_parser::Face::parse(data, index).is_ok_and(|f| f.tables().glyf.is_some())
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

/// One embedded font's glyphs: original glyph ID → CID (the subset's glyph ID), and the text
/// each CID stands for.
struct Used {
    remap: subsetter::GlyphRemapper,
    chars: BTreeMap<u16, char>,
}

impl Used {
    fn new() -> Self {
        Used {
            remap: subsetter::GlyphRemapper::new(),
            chars: BTreeMap::new(),
        }
    }

    /// The CIDs of `text` as the 2-byte codes `Identity-H` shows.
    fn encode(&mut self, face: &ttf_parser::Face, text: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() * 2);
        for c in text.chars() {
            let g = face.glyph_index(c).map_or(0, |g| g.0);
            let cid = self.remap.remap(g);
            if g != 0 {
                self.chars.entry(cid).or_insert(c);
            }
            out.extend_from_slice(&cid.to_be_bytes());
        }
        out
    }
}

/// A PDF of laid-out text pages ([`layout`]), with `fonts` embedded.
pub fn text_pdf(
    title: &str,
    pages: &[Vec<Placed>],
    paper: (f32, f32),
    fonts: &Fonts,
) -> anyhow::Result<Vec<u8>> {
    let faces = Faces::parse(fonts)?;
    let mut used = [Used::new(), Used::new()];
    // Glyph 0 (.notdef) is always CID 0.
    for u in &mut used {
        u.remap.remap(0);
    }
    let mut contents = Vec::new();
    for page in pages {
        let mut c = Content::new();
        c.begin_text();
        for l in page {
            let k = usize::from(l.style.bold);
            let codes = used[k].encode(faces.face(l.style.bold), &l.text);
            c.set_fill_gray(l.style.gray);
            c.set_font(Name(if l.style.bold { b"F2" } else { b"F1" }), l.style.size);
            c.set_text_matrix([1.0, 0.0, 0.0, 1.0, l.x, paper.1 - l.y]);
            c.show(Str(&codes));
        }
        c.end_text();
        contents.push(c.finish());
    }

    let mut pdf = Pdf::new();
    let mut next = Ref::new(1);
    let mut alloc = || next.bump();
    let catalog = alloc();
    let tree = alloc();
    let info = alloc();
    let font_refs: Vec<[Ref; 5]> = (0..2)
        .map(|_| [alloc(), alloc(), alloc(), alloc(), alloc()])
        .collect();
    let page_refs: Vec<(Ref, Ref)> = pages.iter().map(|_| (alloc(), alloc())).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(page_refs.iter().map(|p| p.0))
        .count(page_refs.len() as i32);
    for ((page_id, content_id), content) in page_refs.iter().zip(contents) {
        let mut page = pdf.page(*page_id);
        page.media_box(Rect::new(0.0, 0.0, paper.0, paper.1));
        page.parent(tree);
        page.contents(*content_id);
        let mut res = page.resources();
        let mut f = res.fonts();
        f.pair(Name(b"F1"), font_refs[0][0]);
        f.pair(Name(b"F2"), font_refs[1][0]);
        f.finish();
        res.finish();
        page.finish();
        pdf.stream(*content_id, &content);
    }
    for (k, file) in [&fonts.regular, &fonts.bold].into_iter().enumerate() {
        let face = faces.face(k == 1);
        let [type0, cid, descriptor, cmap, font_file] = font_refs[k];
        let u = &used[k];
        let subset = subsetter::subset(&file.data, file.index, &u.remap)
            .map_err(|e| anyhow::anyhow!("font subset: {e}"))?;
        let upem = face.units_per_em().max(1) as f32;
        let scale = |v: f32| v * 1000.0 / upem;
        // A subset's name starts with six capital letters and `+`.
        let tag: String = (0..6)
            .map(|i| (b'A' + ((k * 7 + i * 3 + u.chars.len()) % 26) as u8) as char)
            .collect();
        let base = format!("{tag}+{}", file.name);
        let system = SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };
        pdf.type0_font(type0)
            .base_font(Name(base.as_bytes()))
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(cmap);
        let mut cf = pdf.cid_font(cid);
        cf.subtype(CidFontType::Type2)
            .base_font(Name(base.as_bytes()))
            .system_info(system)
            .font_descriptor(descriptor)
            .cid_to_gid_map_predefined(Name(b"Identity"));
        {
            let mut w = cf.widths();
            for old in u.remap.remapped_gids() {
                let new = u.remap.get(old).unwrap_or(0);
                let adv = face
                    .glyph_hor_advance(ttf_parser::GlyphId(old))
                    .unwrap_or(0) as f32;
                w.consecutive(new, [scale(adv)]);
            }
        }
        cf.finish();
        let bb = face.global_bounding_box();
        let mut d = pdf.font_descriptor(descriptor);
        d.name(Name(base.as_bytes()))
            .flags(FontFlags::NON_SYMBOLIC)
            .bbox(Rect::new(
                scale(bb.x_min as f32),
                scale(bb.y_min as f32),
                scale(bb.x_max as f32),
                scale(bb.y_max as f32),
            ))
            .italic_angle(face.italic_angle())
            .ascent(scale(face.ascender() as f32))
            .descent(scale(face.descender() as f32))
            .cap_height(scale(
                face.capital_height().unwrap_or(face.ascender()) as f32
            ))
            .stem_v(if k == 1 { 140.0 } else { 80.0 })
            .font_file2(font_file);
        d.finish();
        let mut cm = pdf_writer::types::UnicodeCmap::new(Name(b"Custom"), system);
        for (cid, c) in &u.chars {
            cm.pair(*cid, *c);
        }
        let cm = cm.finish();
        pdf.cmap(cmap, &cm);
        let packed = deflate(&subset);
        pdf.stream(font_file, &packed)
            .filter(Filter::FlateDecode)
            .pair(Name(b"Length1"), subset.len() as i32);
    }
    let producer = producer();
    pdf.document_info(info)
        .title(TextStr(title))
        .producer(TextStr(&producer));
    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character half an em wide (a space too).
    struct Mono;
    impl Metrics for Mono {
        fn advance(&self, _c: char, _bold: bool) -> f32 {
            0.5
        }
    }

    const BODY: Style = Style {
        size: 10.0,
        bold: false,
        gray: 0.0,
        indent: 0.0,
        space_before: 0.0,
        keep_with_next: false,
    };

    #[test]
    fn wrap_breaks_at_spaces_and_inside_long_words() {
        // 10 pt, 5 pt per character: 40 pt holds 8 characters.
        let l = wrap("Amazing grace how sweet", 40.0, 10.0, false, &Mono);
        assert_eq!(l, ["Amazing", "grace", "how", "sweet"]);
        let l = wrap("aa bb cc dd", 40.0, 10.0, false, &Mono);
        assert_eq!(l, ["aa bb cc", "dd"]);
        let l = wrap("abcdefghijkl", 40.0, 10.0, false, &Mono);
        assert_eq!(l, ["abcdefgh", "ijkl"]);
        // Lines and empty lines are kept.
        let l = wrap("one\n\ntwo", 40.0, 10.0, false, &Mono);
        assert_eq!(l, ["one", "", "two"]);
    }

    #[test]
    fn layout_breaks_pages_and_keeps_headings_with_what_follows() {
        let page = PageBox {
            paper: (200.0, 100.0),
            margin: 10.0,
        };
        // 80 pt of height, 13 pt per line: 6 lines a page.
        let paras: Vec<Para> = (0..8)
            .map(|i| Para {
                style: BODY,
                text: format!("line {i}"),
            })
            .collect();
        let pages = layout(&paras, &Mono, page);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].len(), 6);
        assert_eq!(pages[1][0].text, "line 6");
        assert_eq!(pages[1][0].y, 20.0, "a new page starts at the margin");

        // A heading that would be the last line of page 1 moves to page 2 with its paragraph.
        let mut paras: Vec<Para> = (0..5)
            .map(|i| Para {
                style: BODY,
                text: format!("line {i}"),
            })
            .collect();
        paras.push(Para {
            style: Style {
                bold: true,
                keep_with_next: true,
                ..BODY
            },
            text: "Heading".into(),
        });
        paras.push(Para {
            style: BODY,
            text: "after".into(),
        });
        let pages = layout(&paras, &Mono, page);
        assert_eq!(pages[0].len(), 5);
        assert_eq!(pages[1][0].text, "Heading");
        assert_eq!(pages[1][1].text, "after");

        // Nothing at all is still one (empty) page.
        assert_eq!(layout(&[], &Mono, page).len(), 1);
    }

    #[test]
    fn slides_pdf_has_a_page_per_slide() {
        let img = image::RgbImage::from_pixel(32, 18, image::Rgb([200, 30, 30]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
            .encode_image(&img)
            .unwrap();
        let s = || SlideImage {
            jpeg: jpeg.clone(),
            width: 32,
            height: 18,
        };
        let pdf = slides_pdf("Synthetic deck", &[s(), s(), s()]);
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-"));
        assert!(text.contains("/Count 3"));
        assert_eq!(text.matches("/DCTDecode").count(), 3);
        // 16:9 at 792 pt wide.
        assert!(text.contains("[0 0 792 445.5]"), "media box");
        assert!(text.contains("(Synthetic deck)"));
    }

    /// The cross-reference table of a streamed PDF points at each object.
    #[test]
    fn the_streamed_pdfs_cross_references_point_at_its_objects() {
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xD9];
        let pdf = slides_pdf(
            "Synthetic",
            &[
                SlideImage {
                    jpeg: jpeg.clone(),
                    width: 16,
                    height: 9,
                },
                SlideImage {
                    jpeg,
                    width: 4,
                    height: 3,
                },
            ],
        );
        let text = String::from_utf8_lossy(&pdf).to_string();
        let tail = &text[text.rfind("startxref\n").unwrap() + 10..];
        let xref: usize = tail.lines().next().unwrap().parse().unwrap();
        assert!(pdf[xref..].starts_with(b"xref\n0 10\n"));
        let entries: Vec<&[u8]> = pdf[xref..]
            .split(|b| *b == b'\n')
            .skip(2)
            .take(10)
            .collect();
        assert!(entries[0].starts_with(b"0000000000 65535 f"));
        for (n, e) in entries.iter().enumerate().skip(1) {
            assert_eq!(e.len(), 19, "20 bytes with the newline");
            let at: usize = std::str::from_utf8(&e[..10]).unwrap().parse().unwrap();
            let want = format!("{n} 0 obj");
            assert!(pdf[at..].starts_with(want.as_bytes()), "object {n}");
        }
        assert!(text.contains("/Size 10") && text.contains("/Root 1 0 R"));
        assert!(text.ends_with("%%EOF"));
    }
}

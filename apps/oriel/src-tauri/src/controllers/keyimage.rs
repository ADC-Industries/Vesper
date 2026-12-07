//! Stream Deck key images: a label (and an optional second, smaller line), an optional colour
//! and a highlight (the key's macro, look, prop or message is active; or it is the live one),
//! drawn in Inter (the font Oriel's web build ships, decoded from its WOFF2), then turned and
//! encoded the way each model wants (JPEG, or BMP for the first-generation models).

use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont};
use image::{Rgb, RgbImage};
use serde::Deserialize;

use super::streamdeck::{ImageFormat, Model};

/// Inter, Latin and Latin Extended (the subsets Oriel's web build ships).
const INTER_LATIN: &[u8] =
    include_bytes!("../../../../../packages/ui/src/fonts/inter-latin-wght-normal.woff2");
const INTER_LATIN_EXT: &[u8] =
    include_bytes!("../../../../../packages/ui/src/fonts/inter-latin-ext-wght-normal.woff2");

/// How a key is highlighted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Highlight {
    #[default]
    None,
    /// Its macro, look, prop, message or timer is active (a green ring).
    Active,
    /// It is what's live (a red ring).
    Live,
    /// Pressed just now (the press flash: a ring in [`KeyFace::ring`], green without one).
    Flash,
}

/// What a key shows (the frontend's `KeyFace`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyFace {
    /// The key's index on the device (row by row from the top left).
    pub key: u8,
    /// The label (wrapped to three lines at most; empty with no colour: a dark key).
    #[serde(default)]
    pub label: String,
    /// A second, smaller line under the label (the next slide's name).
    #[serde(default)]
    pub detail: Option<String>,
    /// The background, `#rrggbb`.
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub highlight: Highlight,
    /// A [`Highlight::Flash`] ring's colour, `#rrggbb`.
    #[serde(default)]
    pub ring: Option<String>,
}

const DARK: [u8; 3] = [0x22, 0x25, 0x2b];
const GREEN: [u8; 3] = [0x2f, 0xbf, 0x71];
const RED: [u8; 3] = [0xe5, 0x48, 0x4d];

/// `#rrggbb` (or `rrggbb`) as RGB.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([c(0)?, c(2)?, c(4)?])
}

fn fonts() -> &'static [FontVec] {
    static FONTS: OnceLock<Vec<FontVec>> = OnceLock::new();
    FONTS.get_or_init(|| {
        [INTER_LATIN, INTER_LATIN_EXT]
            .iter()
            .filter_map(|w| wuff::decompress_woff2(w).ok())
            .filter_map(|ttf| FontVec::try_from_vec(ttf).ok())
            .map(|mut f| {
                // Semi-bold: legible on a small key from a step away.
                f.set_variation(b"wght", 600.0);
                f
            })
            .collect()
    })
}

/// The first font with a glyph for `c` (else the first font's missing glyph).
fn font_for(c: char) -> Option<&'static FontVec> {
    let fs = fonts();
    fs.iter().find(|f| f.glyph_id(c).0 != 0).or(fs.first())
}

fn text_width(s: &str, scale: PxScale) -> f32 {
    let mut w = 0.0;
    for c in s.chars() {
        if let Some(f) = font_for(c) {
            w += f.as_scaled(scale).h_advance(f.glyph_id(c));
        }
    }
    w
}

/// `text` broken into lines no wider than `max` (words kept whole where they fit; a word wider
/// than a line is cut).
fn wrap(text: &str, scale: PxScale, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if text_width(&candidate, scale) <= max {
                line = candidate;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            // The word alone: cut where it overflows.
            let mut part = String::new();
            for c in word.chars() {
                let next = format!("{part}{c}");
                if !part.is_empty() && text_width(&next, scale) > max {
                    lines.push(std::mem::take(&mut part));
                    part.push(c);
                } else {
                    part = next;
                }
            }
            line = part;
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

/// `s` shortened with "…" to fit `max`.
fn ellipsize(s: &str, scale: PxScale, max: f32) -> String {
    if text_width(s, scale) <= max {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && text_width(&format!("{out}…"), scale) > max {
        out.pop();
    }
    format!("{}…", out.trim_end())
}

fn blend(img: &mut RgbImage, x: i32, y: i32, color: [u8; 3], a: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || a <= 0.0 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let a = a.min(1.0);
    for (v, c) in p.0.iter_mut().zip(color) {
        *v = (*v as f32 * (1.0 - a) + c as f32 * a).round() as u8;
    }
}

/// Draws `s` with its left end at `x` and its baseline at `baseline`.
fn draw_line(img: &mut RgbImage, s: &str, scale: PxScale, x: f32, baseline: f32, color: [u8; 3]) {
    let mut caret = x;
    for c in s.chars() {
        let Some(f) = font_for(c) else { continue };
        let sf = f.as_scaled(scale);
        let id = f.glyph_id(c);
        let g = id.with_scale_and_position(scale, ab_glyph::point(caret, baseline));
        caret += sf.h_advance(id);
        if let Some(o) = f.outline_glyph(g) {
            let b = o.px_bounds();
            o.draw(|gx, gy, a| {
                blend(
                    img,
                    b.min.x as i32 + gx as i32,
                    b.min.y as i32 + gy as i32,
                    color,
                    a,
                );
            });
        }
    }
}

/// White text on dark colours, near-black on light ones.
fn text_color(bg: [u8; 3]) -> [u8; 3] {
    let l = 0.2126 * bg[0] as f32 + 0.7152 * bg[1] as f32 + 0.0722 * bg[2] as f32;
    if l > 150.0 {
        [0x14, 0x16, 0x1a]
    } else {
        [0xff, 0xff, 0xff]
    }
}

/// The key drawn upright, `px` × `px`.
pub fn render(face: &KeyFace, px: u32) -> RgbImage {
    let color = face.color.as_deref().and_then(parse_color);
    let blank = face.label.trim().is_empty()
        && face.detail.as_deref().is_none_or(|d| d.trim().is_empty())
        && color.is_none()
        && face.highlight == Highlight::None;
    if blank || px == 0 {
        return RgbImage::new(px, px);
    }
    let bg = color.unwrap_or(DARK);
    let mut img = RgbImage::from_pixel(px, px, Rgb(bg));
    let s = px as f32;
    // The highlight: a ring inside the key's edge.
    let ring = match face.highlight {
        Highlight::None => None,
        Highlight::Active => Some(GREEN),
        Highlight::Live => Some(RED),
        Highlight::Flash => Some(face.ring.as_deref().and_then(parse_color).unwrap_or(GREEN)),
    };
    let ring_w = (s * 0.075).round().max(3.0) as u32;
    if let Some(rc) = ring {
        for y in 0..px {
            for x in 0..px {
                if x < ring_w || y < ring_w || x >= px - ring_w || y >= px - ring_w {
                    img.put_pixel(x, y, Rgb(rc));
                }
            }
        }
    }
    let fg = text_color(bg);
    let pad = s * 0.08 + if ring.is_some() { ring_w as f32 } else { 0.0 };
    let max_w = s - 2.0 * pad;
    let detail = face
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty());
    let detail_scale = PxScale::from(s * 0.15);
    let detail_h = if detail.is_some() { s * 0.2 } else { 0.0 };
    let avail_h = s - 2.0 * pad - detail_h;

    // The largest size (down to a floor) at which the label fits in three lines.
    let label = face.label.trim();
    let mut size = s * 0.24;
    let min = s * 0.14;
    let (lines, scale) = loop {
        let scale = PxScale::from(size);
        let lines = wrap(label, scale, max_w);
        let line_h = size * 1.1;
        // Smaller rather than a word cut in two (unless even the smallest size needs it).
        let words_fit = label
            .split_whitespace()
            .all(|w| text_width(w, scale) <= max_w);
        if (words_fit && lines.len() <= 3 && lines.len() as f32 * line_h <= avail_h) || size <= min
        {
            break (lines, scale);
        }
        size -= s * 0.01;
    };
    let line_h = scale.y * 1.1;
    let max_lines = ((avail_h / line_h).floor() as usize).clamp(1, 3);
    let mut lines = lines;
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        let last = lines.pop().unwrap_or_default();
        lines.push(ellipsize(&format!("{last}…"), scale, max_w));
    }
    let ascent = font_for('A').map_or(scale.y * 0.75, |f| f.as_scaled(scale).ascent());
    let block_h = lines.len() as f32 * line_h;
    let top = pad + (avail_h - block_h) / 2.0;
    for (i, l) in lines.iter().enumerate() {
        let w = text_width(l, scale);
        let x = (s - w) / 2.0;
        let baseline = top + i as f32 * line_h + ascent * 0.95 + (line_h - scale.y) / 2.0;
        draw_line(&mut img, l, scale, x, baseline, fg);
    }
    if let Some(d) = detail {
        let d = ellipsize(d, detail_scale, max_w);
        let w = text_width(&d, detail_scale);
        let baseline = s - pad - detail_h * 0.25;
        let dim = [
            ((fg[0] as u16 + bg[0] as u16 * 2) / 3) as u8,
            ((fg[1] as u16 + bg[1] as u16 * 2) / 3) as u8,
            ((fg[2] as u16 + bg[2] as u16 * 2) / 3) as u8,
        ];
        let dim = if fg[0] > 128 {
            [dim[0].max(0xb8), dim[1].max(0xb8), dim[2].max(0xb8)]
        } else {
            dim
        };
        draw_line(&mut img, &d, detail_scale, (s - w) / 2.0, baseline, dim);
    }
    img
}

/// The upright image turned and flipped into the device's orientation (rotation is
/// counter-clockwise, then the horizontal and vertical flips).
pub fn to_device(img: &RgbImage, model: &Model) -> RgbImage {
    let mut out = match model.rotate {
        90 => image::imageops::rotate270(img),
        180 => image::imageops::rotate180(img),
        270 => image::imageops::rotate90(img),
        _ => img.clone(),
    };
    if model.flip_h {
        image::imageops::flip_horizontal_in_place(&mut out);
    }
    if model.flip_v {
        image::imageops::flip_vertical_in_place(&mut out);
    }
    out
}

/// A 24-bit BMP (bottom-up rows, BGR): what the first-generation models take.
pub fn bmp(img: &RgbImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let row = (w as usize * 3).div_ceil(4) * 4;
    let size = 54 + row * h as usize;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((row * h as usize) as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    for y in (0..h).rev() {
        let start = out.len();
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            out.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        out.resize(start + row, 0);
    }
    out
}

/// A key face as the bytes `model` takes for one key (empty for a model without displays).
pub fn encode(face: &KeyFace, model: &Model) -> Vec<u8> {
    match model.format {
        ImageFormat::None => Vec::new(),
        ImageFormat::Bmp => bmp(&to_device(&render(face, model.key_px), model)),
        ImageFormat::Jpeg => {
            let img = to_device(&render(face, model.key_px), model);
            let mut out = Vec::new();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
            if enc.encode_image(&img).is_err() {
                return Vec::new();
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::streamdeck::MODELS;
    use super::*;

    fn face(label: &str) -> KeyFace {
        KeyFace {
            key: 0,
            label: label.into(),
            ..Default::default()
        }
    }

    #[test]
    fn the_font_oriel_ships_is_decoded() {
        assert_eq!(fonts().len(), 2, "Inter Latin and Latin Extended");
        assert!(font_for('A').is_some_and(|f| f.glyph_id('A').0 != 0));
        assert!(font_for('ő').is_some_and(|f| f.glyph_id('ő').0 != 0));
    }

    #[test]
    fn each_model_gets_its_size_and_format() {
        for m in MODELS {
            let bytes = encode(&face("Next slide"), m);
            match m.format {
                ImageFormat::None => assert!(bytes.is_empty(), "{}", m.name),
                ImageFormat::Jpeg => {
                    assert_eq!(&bytes[..2], &[0xff, 0xd8], "{}: a JPEG", m.name);
                    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
                        .unwrap();
                    assert_eq!(
                        (img.width(), img.height()),
                        (m.key_px, m.key_px),
                        "{}",
                        m.name
                    );
                }
                ImageFormat::Bmp => {
                    assert_eq!(&bytes[..2], b"BM", "{}: a BMP", m.name);
                    let px = m.key_px as usize;
                    assert_eq!(bytes.len(), 54 + px * px * 3, "{}", m.name);
                    assert_eq!(
                        i32::from_le_bytes(bytes[18..22].try_into().unwrap()),
                        px as i32
                    );
                    assert_eq!(
                        i32::from_le_bytes(bytes[22..26].try_into().unwrap()),
                        px as i32
                    );
                }
            }
        }
    }

    #[test]
    fn a_label_is_drawn_and_a_blank_key_is_black() {
        let blank = render(&face(""), 72);
        assert!(blank.pixels().all(|p| p.0 == [0, 0, 0]));
        let img = render(&face("Chorus"), 72);
        let white = img.pixels().filter(|p| p.0[0] > 200).count();
        assert!(white > 40, "text pixels drawn: {white}");
        // A long label still fits: no text pixel in the outer margin.
        let long = render(&face("A very long label that has to wrap over lines"), 72);
        for x in 0..72 {
            assert!(long.get_pixel(x, 0).0[0] < 200 && long.get_pixel(x, 71).0[0] < 200);
        }
    }

    #[test]
    fn colour_and_highlight_show() {
        let red = render(
            &KeyFace {
                color: Some("#c03030".into()),
                ..face("Look")
            },
            96,
        );
        assert_eq!(red.get_pixel(48, 4).0, [0xc0, 0x30, 0x30]);
        let active = render(
            &KeyFace {
                highlight: Highlight::Active,
                ..face("Look")
            },
            96,
        );
        assert_eq!(active.get_pixel(1, 48).0, GREEN);
        let live = render(
            &KeyFace {
                highlight: Highlight::Live,
                ..face("")
            },
            96,
        );
        assert_eq!(live.get_pixel(95, 95).0, RED);
        // The press flash in the colour it is given (green without one), as the frontend
        // sends it.
        let flash: KeyFace = serde_json::from_value(serde_json::json!({
            "key": 3, "label": "Next", "highlight": "flash", "ring": "#3b8cff"
        }))
        .unwrap();
        assert_eq!(flash.highlight, Highlight::Flash);
        let img = render(&flash, 96);
        assert_eq!(img.get_pixel(1, 48).0, [0x3b, 0x8c, 0xff]);
        assert_eq!(img.get_pixel(94, 2).0, [0x3b, 0x8c, 0xff]);
        let plain = render(
            &KeyFace {
                highlight: Highlight::Flash,
                ..face("")
            },
            96,
        );
        assert_eq!(plain.get_pixel(1, 48).0, GREEN, "no colour given: green");
        // Light colours take dark text.
        assert_eq!(text_color([0xf0, 0xe0, 0x40]), [0x14, 0x16, 0x1a]);
        assert_eq!(parse_color("#00ff7f"), Some([0, 255, 127]));
        assert_eq!(parse_color("nope"), None);
    }

    /// Writes sample keys as JPEGs into `$ORIEL_KEY_DUMP` to look at (not run by default).
    #[test]
    #[ignore]
    fn dump_sample_keys() {
        let Ok(dir) = std::env::var("ORIEL_KEY_DUMP") else {
            return;
        };
        let samples = [
            KeyFace {
                detail: Some("Chorus".into()),
                ..face("Next")
            },
            KeyFace {
                highlight: Highlight::Active,
                ..face("Service Countdown")
            },
            KeyFace {
                color: Some("#c0392b".into()),
                ..face("Clear All")
            },
            KeyFace {
                color: Some("#c9a227".into()),
                highlight: Highlight::Live,
                ..face("Chorus")
            },
            face("A very long label that has to wrap over lines"),
            face("Łódź Ünïcödé"),
        ];
        for px in [72u32, 96, 120] {
            let mut sheet = RgbImage::new(
                px * samples.len() as u32 + 8 * (samples.len() as u32 - 1),
                px,
            );
            for (i, f) in samples.iter().enumerate() {
                image::imageops::replace(
                    &mut sheet,
                    &render(f, px),
                    (i as u32 * (px + 8)) as i64,
                    0,
                );
            }
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
                .encode_image(&sheet)
                .unwrap();
            std::fs::write(format!("{dir}/keys-{px}.jpg"), out).unwrap();
        }
    }

    #[test]
    fn the_image_is_turned_for_the_device() {
        // A marker in the top-left corner of the upright image.
        let mut img = RgbImage::new(4, 4);
        img.put_pixel(0, 0, Rgb([255, 0, 0]));
        let at = |m: &Model| {
            let out = to_device(&img, m);
            out.enumerate_pixels()
                .find(|(_, _, p)| p.0 == [255, 0, 0])
                .map(|(x, y, _)| (x, y))
                .unwrap()
        };
        let model = |pid| MODELS.iter().find(|m| m.pid == pid).unwrap();
        // MK.2: flipped both ways, the marker bottom right.
        assert_eq!(at(model(0x0080)), (3, 3));
        // Plus: as drawn.
        assert_eq!(at(model(0x0084)), (0, 0));
        // Mini: turned 90° counter-clockwise (top left → bottom left), then flipped vertically.
        assert_eq!(at(model(0x0063)), (0, 0));
        // Rows in a BMP run bottom-up and BGR.
        let b = bmp(&img);
        let row = 12;
        let top_row = 54 + 3 * row;
        assert_eq!(&b[top_row..top_row + 3], &[0, 0, 255]);
    }
}

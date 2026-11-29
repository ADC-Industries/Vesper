//! Tile maths on CPU frames: the crop, scale and Edge Blend ramps of an output that shows one
//! part of a picture, and the crop of a video wall's tile.
//!
//! Frames are premultiplied RGBA8, tightly packed. The server's output workers use these for a
//! region or tile of a screen ([`reshape`]); a display box uses [`wall_crop`] for its screen's
//! tile of a wall. Pure functions, no state.

use model::BlendCurve;

/// A part of a frame: left, top, width, height in pixels.
pub type Rect = (u32, u32, u32, u32);

/// Copies the `(x, y, w, h)` part of a `sw` × `sh` RGBA8 frame (clamped to the frame; at
/// least 1 × 1). Returns the part's width, height and pixels.
pub fn crop_rgba(src: &[u8], sw: u32, sh: u32, (x, y, w, h): Rect) -> (u32, u32, Vec<u8>) {
    let x = x.min(sw.saturating_sub(1));
    let y = y.min(sh.saturating_sub(1));
    let w = w.min(sw - x).max(1);
    let h = h.min(sh - y).max(1);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let a = ((row * sw + x) * 4) as usize;
        out.extend_from_slice(&src[a..a + (w * 4) as usize]);
    }
    (w, h, out)
}

/// Bilinear scale of a premultiplied RGBA8 frame (premultiplied colour interpolates
/// correctly). Integer arithmetic: a few ms for 1080p → 720p.
pub fn scale_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (sw, sh, dw, dh) = (
        sw as usize,
        sh as usize,
        dw.max(1) as usize,
        dh.max(1) as usize,
    );
    let mut out = vec![0u8; dw * dh * 4];
    if sw == 0 || sh == 0 {
        return out;
    }
    // 16.16 fixed point source coordinates of each destination column, centre-aligned.
    let map = |d: usize, sn: usize, dn: usize| -> (usize, usize, u32) {
        let f = ((d as f64 + 0.5) * sn as f64 / dn as f64 - 0.5).max(0.0);
        let i = (f.floor() as usize).min(sn - 1);
        let j = (i + 1).min(sn - 1);
        (i, j, ((f - i as f64) * 256.0) as u32)
    };
    let cols: Vec<(usize, usize, u32)> = (0..dw).map(|x| map(x, sw, dw)).collect();
    for y in 0..dh {
        let (y0, y1, fy) = map(y, sh, dh);
        let r0 = &src[y0 * sw * 4..(y0 + 1) * sw * 4];
        let r1 = &src[y1 * sw * 4..(y1 + 1) * sw * 4];
        let o = &mut out[y * dw * 4..(y + 1) * dw * 4];
        for (x, &(x0, x1, fx)) in cols.iter().enumerate() {
            for c in 0..4 {
                let a = r0[x0 * 4 + c] as u32;
                let b = r0[x1 * 4 + c] as u32;
                let cc = r1[x0 * 4 + c] as u32;
                let d = r1[x1 * 4 + c] as u32;
                let top = a * (256 - fx) + b * fx;
                let bot = cc * (256 - fx) + d * fx;
                o[x * 4 + c] = ((top * (256 - fy) + bot * fy + 32768) >> 16) as u8;
            }
        }
    }
    out
}

/// Multiplies the edges of an RGBA8 frame by Edge Blend ramps, in place. `edges` are the
/// ramp widths of the left, right, top and bottom edges in this frame's pixels; at `t`
/// (0 at the edge, 1 at the ramp's inner end, sampled at pixel centres) the colour is
/// multiplied by [`BlendCurve::factor`] (gamma-aware); where two ramps meet (a corner) the
/// factors multiply. Alpha is untouched.
pub fn apply_blend(px: &mut [u8], w: u32, h: u32, edges: [f64; 4], curve: &BlendCurve) {
    // Factors in 16.16 fixed point (65536 = 1).
    let table = |n: u32, lo: f64, hi: f64| -> Vec<u32> {
        (0..n)
            .map(|i| {
                let c = i as f64 + 0.5;
                let mut f = 1.0;
                if lo > 0.0 && c < lo {
                    f *= curve.factor(c / lo);
                }
                let d = n as f64 - c;
                if hi > 0.0 && d < hi {
                    f *= curve.factor(d / hi);
                }
                (f * 65536.0).round().clamp(0.0, 65536.0) as u32
            })
            .collect()
    };
    let fx = table(w, edges[0], edges[1]);
    let fy = table(h, edges[2], edges[3]);
    let ramp_cols: Vec<usize> = (0..w as usize).filter(|&x| fx[x] < 65536).collect();
    for y in 0..h as usize {
        let row = &mut px[y * w as usize * 4..(y + 1) * w as usize * 4];
        let mul = |p: &mut [u8], f: u32| {
            for c in &mut p[..3] {
                *c = ((*c as u32 * f + 32768) >> 16) as u8;
            }
        };
        if fy[y] < 65536 {
            for x in 0..w as usize {
                let f = ((fx[x] as u64 * fy[y] as u64) >> 16) as u32;
                mul(&mut row[x * 4..x * 4 + 4], f);
            }
        } else {
            for &x in &ramp_cols {
                mul(&mut row[x * 4..x * 4 + 4], fx[x]);
            }
        }
    }
}

/// The crop, scale and blend of one `w` × `h` frame for an output of `out` px: the `crop`
/// part (`None`: all of it), scaled to `out`, its edges multiplied by the `blend` ramps
/// (widths in the uncropped frame's pixels: left, right, top, bottom; scaled with the crop).
pub fn reshape(
    px: &[u8],
    w: u32,
    h: u32,
    crop: Option<Rect>,
    blend: Option<&([u32; 4], BlendCurve)>,
    (ow, oh): (u32, u32),
) -> Vec<u8> {
    let (cw, ch, cropped) = match crop {
        Some(c) => {
            let (cw, ch, px) = crop_rgba(px, w, h, c);
            (cw, ch, std::borrow::Cow::Owned(px))
        }
        None => (w, h, std::borrow::Cow::Borrowed(px)),
    };
    let mut out = if (ow, oh) != (cw, ch) {
        scale_rgba(&cropped, cw, ch, ow, oh)
    } else {
        cropped.into_owned()
    };
    if let Some((edges, curve)) = blend {
        let (sx, sy) = (ow as f64 / cw as f64, oh as f64 / ch as f64);
        let e = [
            edges[0] as f64 * sx,
            edges[1] as f64 * sx,
            edges[2] as f64 * sy,
            edges[3] as f64 * sy,
        ];
        apply_blend(&mut out, ow, oh, e, curve);
    }
    out
}

/// A screen's tile of a video wall, as a Mosaic screen's tile settings give it: the wall's
/// grid, the tile's place in it, the bezels and the screen's visible size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallTile {
    /// The wall's rows (at least 1).
    pub rows: u16,
    /// The wall's columns (at least 1).
    pub columns: u16,
    /// The tile's row, from 0.
    pub row: u16,
    /// The tile's column, from 0.
    pub column: u16,
    /// The bezels between two screens, mm: across (between columns) and down (between rows).
    pub bezel_mm: [f32; 2],
    /// The screen's visible width and height, mm. Without it the bezels are ignored (they
    /// can't be compared with the screens).
    pub screen_mm: Option<[f32; 2]>,
}

/// The part of a `picture` (width, height px) a wall tile shows. The picture covers the whole
/// wall, bezels included (fit / fill to the wall's shape happen before): with bezels and a
/// screen size, the strips behind the bezels are left out (bezel compensation), so a line
/// crossing two screens stays straight; else the picture is split evenly. Edges are rounded
/// to whole pixels; neighbouring tiles without bezels share their edge, the last tile ends at
/// the picture's edge. `None` when the tile is outside the grid or the picture is empty.
pub fn wall_crop(t: &WallTile, (pw, ph): (u32, u32)) -> Option<Rect> {
    let (cols, rows) = (t.columns.max(1), t.rows.max(1));
    if t.column >= cols || t.row >= rows || pw == 0 || ph == 0 {
        return None;
    }
    let span = |i: u16, n: u16, bezel: f32, screen: Option<f32>, total_px: u32| {
        let (screen, bezel) = match screen {
            Some(s) if s > 0.0 && bezel > 0.0 => (s as f64, bezel as f64),
            _ => (1.0, 0.0),
        };
        let wall = n as f64 * screen + (n - 1) as f64 * bezel;
        let px = |mm: f64| {
            (mm / wall * total_px as f64)
                .round()
                .clamp(0.0, total_px as f64)
        };
        let a = px(i as f64 * (screen + bezel));
        let b = px(i as f64 * (screen + bezel) + screen)
            .max(a + 1.0)
            .min(total_px as f64);
        let a = a.min(b - 1.0);
        (a as u32, (b - a) as u32)
    };
    let (x, w) = span(t.column, cols, t.bezel_mm[0], t.screen_mm.map(|s| s[0]), pw);
    let (y, h) = span(t.row, rows, t.bezel_mm[1], t.screen_mm.map(|s| s[1]), ph);
    Some((x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_ramps_meet_in_light_and_leave_alpha() {
        let curve = BlendCurve::default();
        // Two 8 px wide white tiles whose 4 px edges overlap.
        let mut left = [255u8, 255, 255, 255].repeat(8 * 2);
        let mut right = left.clone();
        apply_blend(&mut left, 8, 2, [0.0, 4.0, 0.0, 0.0], &curve);
        apply_blend(&mut right, 8, 2, [4.0, 0.0, 0.0, 0.0], &curve);
        let light = |v: u8| (v as f64 / 255.0).powf(curve.gamma);
        for k in 0..4 {
            let (a, b) = (&left[(4 + k) * 4..], &right[k * 4..]);
            assert!((light(a[0]) + light(b[0]) - 1.0).abs() < 0.02, "column {k}");
            assert_eq!((a[3], b[3]), (255, 255));
        }
        assert_eq!(
            &left[0..4],
            &[255, 255, 255, 255],
            "the outer edge is untouched"
        );
        assert_eq!(&left[32..36], &left[0..4], "the second row matches");
    }

    #[test]
    fn blend_corners_multiply_both_ramps() {
        let curve = BlendCurve::default();
        let mut px = [200u8, 100, 50, 255].repeat(6 * 6);
        apply_blend(&mut px, 6, 6, [3.0, 0.0, 3.0, 0.0], &curve);
        let at = |x: usize, y: usize| px[(y * 6 + x) * 4];
        // The top-left corner is darker than either edge alone; the far corner is untouched.
        assert!(at(0, 0) < at(0, 5) && at(0, 0) < at(5, 0));
        assert_eq!(
            &px[(5 * 6 + 5) * 4..(5 * 6 + 5) * 4 + 4],
            &[200, 100, 50, 255]
        );
    }

    #[test]
    fn crop_takes_the_rectangle() {
        let src: Vec<u8> = (0..4 * 3).flat_map(|i| [i as u8, 0, 0, 255]).collect();
        let (w, h, out) = crop_rgba(&src, 4, 3, (1, 1, 2, 2));
        assert_eq!((w, h), (2, 2));
        let reds: Vec<u8> = out.chunks(4).map(|p| p[0]).collect();
        assert_eq!(reds, vec![5, 6, 9, 10]);
        // A crop running off the frame is clamped to it.
        let (w, h, _) = crop_rgba(&src, 4, 3, (3, 2, 5, 5));
        assert_eq!((w, h), (1, 1));
    }

    #[test]
    fn scaling_keeps_flat_colours_and_halves() {
        let src: Vec<u8> = [10u8, 200, 30, 255].repeat(8 * 4);
        let out = scale_rgba(&src, 8, 4, 4, 2);
        assert_eq!(out.len(), 4 * 2 * 4);
        assert!(out.chunks(4).all(|p| p == [10, 200, 30, 255]));
        // A left/right split stays split.
        let mut src = Vec::new();
        for _ in 0..4 {
            for x in 0..8 {
                src.extend_from_slice(if x < 4 {
                    &[0, 0, 0, 255]
                } else {
                    &[255, 255, 255, 255]
                });
            }
        }
        let out = scale_rgba(&src, 8, 4, 4, 2);
        assert_eq!(&out[0..4], &[0, 0, 0, 255]);
        assert_eq!(&out[12..16], &[255, 255, 255, 255]);
    }

    #[test]
    fn reshape_crops_scales_and_blends_in_that_order() {
        // 8×4: column x has red = 10 × x.
        let src: Vec<u8> = (0..4)
            .flat_map(|_| (0..8).flat_map(|x| [10 * x as u8, 0, 0, 255]))
            .collect();
        // Crop only: the same pixels as crop_rgba.
        let out = reshape(&src, 8, 4, Some((4, 0, 4, 4)), None, (4, 4));
        assert_eq!(out, crop_rgba(&src, 8, 4, (4, 0, 4, 4)).2);
        // Crop then scale ×2: the scale of the crop.
        let out = reshape(&src, 8, 4, Some((4, 0, 4, 4)), None, (8, 8));
        assert_eq!(
            out,
            scale_rgba(&crop_rgba(&src, 8, 4, (4, 0, 4, 4)).2, 4, 4, 8, 8)
        );
        // Blend widths scale with the crop: a 2 px ramp of the 4 px crop is 4 px at ×2.
        let curve = BlendCurve::default();
        let out = reshape(
            &src,
            8,
            4,
            Some((4, 0, 4, 4)),
            Some(&([2, 0, 0, 0], curve)),
            (8, 8),
        );
        let mut want = scale_rgba(&crop_rgba(&src, 8, 4, (4, 0, 4, 4)).2, 4, 4, 8, 8);
        apply_blend(&mut want, 8, 8, [4.0, 0.0, 0.0, 0.0], &curve);
        assert_eq!(out, want);
        // Nothing to do: the frame itself.
        assert_eq!(reshape(&src, 8, 4, None, None, (8, 4)), src);
    }

    fn tile(row: u16, column: u16, bezel_mm: [f32; 2], screen_mm: Option<[f32; 2]>) -> WallTile {
        WallTile {
            rows: 2,
            columns: 3,
            row,
            column,
            bezel_mm,
            screen_mm,
        }
    }

    #[test]
    fn a_wall_without_bezels_splits_the_picture_evenly() {
        // A 2×3 wall showing a 1920×1080 picture: 640×540 tiles, edges shared.
        let p = (1920, 1080);
        assert_eq!(
            wall_crop(&tile(0, 0, [0.0; 2], None), p),
            Some((0, 0, 640, 540))
        );
        assert_eq!(
            wall_crop(&tile(0, 1, [0.0; 2], None), p),
            Some((640, 0, 640, 540))
        );
        assert_eq!(
            wall_crop(&tile(1, 2, [0.0; 2], None), p),
            Some((1280, 540, 640, 540))
        );
        // A bezel without the screen's size can't be placed: ignored.
        assert_eq!(
            wall_crop(&tile(1, 2, [10.0, 10.0], None), p),
            Some((1280, 540, 640, 540))
        );
        // Uneven sizes: the edges are rounded, every pixel belongs to one tile, the last
        // tile ends at the picture's edge.
        let q = (1000, 501);
        let xs: Vec<_> = (0..3)
            .map(|c| wall_crop(&tile(0, c, [0.0; 2], None), q).unwrap())
            .collect();
        assert_eq!(xs[0].0, 0);
        assert_eq!(xs[0].0 + xs[0].2, xs[1].0);
        assert_eq!(xs[1].0 + xs[1].2, xs[2].0);
        assert_eq!(xs[2].0 + xs[2].2, 1000);
        let bottom = wall_crop(&tile(1, 0, [0.0; 2], None), q).unwrap();
        assert_eq!(bottom.1 + bottom.3, 501);
    }

    #[test]
    fn bezels_are_left_out_of_the_picture() {
        // 2×3 of 1000×500 mm screens, 20 mm across and 25 mm down between them: the wall is
        // 3040 × 1025 mm. On a 3040×1025 picture, 1 px = 1 mm.
        let s = Some([1000.0, 500.0]);
        let b = [20.0, 25.0];
        let p = (3040, 1025);
        assert_eq!(wall_crop(&tile(0, 0, b, s), p), Some((0, 0, 1000, 500)));
        assert_eq!(wall_crop(&tile(0, 1, b, s), p), Some((1020, 0, 1000, 500)));
        // The bottom-right edge tile ends exactly at the picture's corner.
        assert_eq!(
            wall_crop(&tile(1, 2, b, s), p),
            Some((2040, 525, 1000, 500))
        );
        // At half size every figure halves (rounded).
        assert_eq!(
            wall_crop(&tile(1, 1, b, s), (1520, 513)),
            Some((510, 263, 500, 250))
        );
    }

    #[test]
    fn tiles_outside_the_grid_have_no_crop() {
        assert_eq!(wall_crop(&tile(2, 0, [0.0; 2], None), (1920, 1080)), None);
        assert_eq!(wall_crop(&tile(0, 3, [0.0; 2], None), (1920, 1080)), None);
        assert_eq!(wall_crop(&tile(0, 0, [0.0; 2], None), (0, 1080)), None);
        // A single-screen "wall" shows the whole picture.
        let one = WallTile {
            rows: 1,
            columns: 1,
            row: 0,
            column: 0,
            bezel_mm: [30.0, 30.0],
            screen_mm: Some([1000.0, 560.0]),
        };
        assert_eq!(wall_crop(&one, (1920, 1080)), Some((0, 0, 1920, 1080)));
    }
}

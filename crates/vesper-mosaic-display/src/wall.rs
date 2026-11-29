//! Video walls on a box (`docs/MOSAIC-DISPLAY-PLAN.md` §4, "Wall, one box" and "Wall, linked
//! boxes"): a screen with a [`MosaicTile`] shows its part of the wall's picture.
//!
//! - **The tile's part** ([`plan`]): the picture covers the wall (fit, fill or stretch to the
//!   wall's shape, bezels included), and each tile shows the part behind its screen with the
//!   strips behind the bezels left out ([`output::tile::wall_crop`]). One render per screen:
//!   the crop is the video layer's source crop on the GPU ([`display`]).
//! - **One box**: tiles on one display card flip together. Horizontal neighbours (columns 0
//!   and 1, 2 and 3, … of a row) share a KMS flip pair ([`pairing`], `displays::FlipPair`):
//!   both page flips go back to back for the same picture. Tiles in other pairs still show the
//!   same picture, each at its own next vertical blank.
//! - **Linked boxes**: every tile's receiver is in the wall's IDN sync group (`sync/1`,
//!   [`sync_config`]) on the site clock of the box's embedded Node, so each picture has the
//!   same presentation instant on every box. Pictures are handed over [`SYNC_LEAD`] early and
//!   sent to the display so that they flip at the vertical blank nearest that instant
//!   ([`when_to_send`]). Two boxes can still differ by up to half a refresh (their vertical
//!   blanks aren't locked; genlock is out of scope).
//! - **Health** ([`sync_figures`]): the library's sync figures plus the pictures this box
//!   itself showed too late, as the box's `MosaicSync` for the site's server and Oriel.

use displays::Pairing;
use model::{EdgeInsets, MediaDisplay, ScaleMode};
use output::tile::{Rect, WallTile, wall_crop};
use output::{SyncConfig, SyncDelay, SyncStats};
use protocol::mosaic::{MosaicFit, MosaicSync, MosaicTile};
use std::time::{Duration, Instant};

/// How long before its presentation instant a synced picture is handed over: two refreshes
/// at 50 Hz, room for the render and the copy into the display's buffer.
pub const SYNC_LEAD: Duration = Duration::from_millis(40);
/// The longest sync group name, in bytes (IDN's `sync::MAX_GROUP` counts characters; bytes
/// are never more).
pub const MAX_GROUP: usize = 64;
/// The largest wall, rows or columns.
pub const MAX_GRID: u16 = 16;

/// The tile's sync group: the wall's (`wall:` and its name, as the site's server sets it),
/// else `wall:` and the feed, at most [`MAX_GROUP`] bytes.
pub fn group(tile: &MosaicTile, feed: &str) -> String {
    let mut g = match tile.group.as_deref().map(str::trim) {
        Some(g) if !g.is_empty() => g.to_string(),
        _ => format!("wall:{feed}"),
    };
    if g.len() > MAX_GROUP {
        let mut end = MAX_GROUP;
        while !g.is_char_boundary(end) {
            end -= 1;
        }
        g.truncate(end);
    }
    g
}

/// The receiver settings of a tile in `group`: the group's own delay (`SyncDelay::Auto`, the
/// smallest every display of the group can keep), pictures handed over [`SYNC_LEAD`] early.
pub fn sync_config(group: &str) -> SyncConfig {
    SyncConfig::new(group, SyncDelay::Auto).with_lead(SYNC_LEAD)
}

/// Why a tile can't be shown, for people (`None`: it can).
pub fn check(t: &MosaicTile) -> Option<String> {
    let grid = (1..=MAX_GRID).contains(&t.rows) && (1..=MAX_GRID).contains(&t.columns);
    let inside = t.row < t.rows && t.column < t.columns;
    let bezel = t
        .bezel_mm
        .iter()
        .all(|b| b.is_finite() && (0.0..=10000.0).contains(b));
    let screen = t.screen_mm.is_none_or(|s| {
        s.iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= 100_000.0)
    });
    let group = t.group.as_ref().is_none_or(|g| g.len() <= MAX_GROUP);
    (!(grid && inside && bezel && screen && group)).then(|| {
        format!(
            "tile: 1–{MAX_GRID} rows and columns, its row and column inside, bezels 0–10000 mm, \
             a positive screen size, a group of at most {MAX_GROUP} bytes"
        )
    })
}

fn wall_tile(t: &MosaicTile) -> WallTile {
    WallTile {
        rows: t.rows,
        columns: t.columns,
        row: t.row,
        column: t.column,
        bezel_mm: t.bezel_mm,
        screen_mm: t.screen_mm,
    }
}

/// What a tile shows and where: `crop`, the part of the picture (px, the picture as received,
/// upright); `at`, where it goes on the screen (px of the screen as people see it, upright:
/// the whole screen unless a fitted picture leaves black on it). `None`: nothing of the
/// picture is on this tile (a fitted picture with black across the whole tile), or the tile
/// is outside its grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TilePlan {
    /// The part of the picture.
    pub crop: Rect,
    /// Where on the screen.
    pub at: Rect,
}

/// The wall's width over its height, from the screens' size in mm with the bezels, else from
/// the screen's pixels (`screen`, upright) times the grid.
fn wall_aspect(t: &MosaicTile, screen: (u32, u32)) -> f64 {
    let (cols, rows) = (t.columns.max(1) as f64, t.rows.max(1) as f64);
    match t.screen_mm {
        Some([w, h]) if w > 0.0 && h > 0.0 => {
            let ww = cols * w as f64 + (cols - 1.0) * t.bezel_mm[0].max(0.0) as f64;
            let wh = rows * h as f64 + (rows - 1.0) * t.bezel_mm[1].max(0.0) as f64;
            ww / wh
        }
        _ => (cols * screen.0.max(1) as f64) / (rows * screen.1.max(1) as f64),
    }
}

/// The tile's part of a `picture` (px) on a screen of `screen` px (upright, less overscan)
/// with `fit` applied to the whole wall ([module docs](self)).
pub fn plan(
    t: &MosaicTile,
    fit: MosaicFit,
    picture: (u32, u32),
    screen: (u32, u32),
) -> Option<TilePlan> {
    let (pw, ph) = picture;
    let (sw, sh) = (screen.0.max(1), screen.1.max(1));
    if pw == 0 || ph == 0 {
        return None;
    }
    let wall = wall_aspect(t, screen);
    let pic = pw as f64 / ph as f64;
    let whole = (0, 0, sw, sh);
    match fit {
        MosaicFit::Stretch => {
            wall_crop(&wall_tile(t), picture).map(|crop| TilePlan { crop, at: whole })
        }
        MosaicFit::Fill => {
            // The picture's middle in the wall's shape, then the tile's part of that.
            let (cw, ch) = if pic > wall {
                (((ph as f64 * wall).round() as u32).clamp(1, pw), ph)
            } else {
                (pw, ((pw as f64 / wall).round() as u32).clamp(1, ph))
            };
            let (ox, oy) = ((pw - cw) / 2, (ph - ch) / 2);
            wall_crop(&wall_tile(t), (cw, ch)).map(|(x, y, w, h)| TilePlan {
                crop: (x + ox, y + oy, w, h),
                at: whole,
            })
        }
        MosaicFit::Fit => {
            // The wall in picture pixels, the picture centred in it with black around: the
            // tile shows where its part meets the picture.
            let (ww, wh) = if pic > wall {
                (pw as f64, pw as f64 / wall)
            } else {
                (ph as f64 * wall, ph as f64)
            };
            let (px0, py0) = ((ww - pw as f64) / 2.0, (wh - ph as f64) / 2.0);
            // The tile's part of the wall, in wall pixels (at a fine scale for rounding).
            let scale = 8.0;
            let (fw, fh) = ((ww * scale).round() as u32, (wh * scale).round() as u32);
            let (tx, ty, tw, th) = wall_crop(&wall_tile(t), (fw.max(1), fh.max(1)))?;
            let (tx, ty, tw, th) = (
                tx as f64 / scale,
                ty as f64 / scale,
                tw as f64 / scale,
                th as f64 / scale,
            );
            let x0 = tx.max(px0);
            let y0 = ty.max(py0);
            let x1 = (tx + tw).min(px0 + pw as f64);
            let y1 = (ty + th).min(py0 + ph as f64);
            if x1 - x0 < 0.5 || y1 - y0 < 0.5 {
                return None;
            }
            let crop = (
                ((x0 - px0).round() as u32).min(pw - 1),
                ((y0 - py0).round() as u32).min(ph - 1),
                ((x1 - x0).round() as u32).max(1),
                ((y1 - y0).round() as u32).max(1),
            );
            let crop = (
                crop.0,
                crop.1,
                crop.2.min(pw - crop.0),
                crop.3.min(ph - crop.1),
            );
            // Where that is on the screen.
            let (kx, ky) = (sw as f64 / tw, sh as f64 / th);
            let ax = ((x0 - tx) * kx).round() as u32;
            let ay = ((y0 - ty) * ky).round() as u32;
            let aw = (((x1 - tx) * kx).round() as u32)
                .min(sw)
                .saturating_sub(ax)
                .max(1);
            let ah = (((y1 - ty) * ky).round() as u32)
                .min(sh)
                .saturating_sub(ay)
                .max(1);
            Some(TilePlan {
                crop,
                at: (ax.min(sw - 1), ay.min(sh - 1), aw, ah),
            })
        }
    }
}

/// Quarter turns of a rotation in degrees (others round to the nearest quarter).
fn quarter_turns(rotation: u16) -> u32 {
    (((rotation as u32 % 360) + 45) / 90) % 4
}

/// The size of `size` turned `rotation` degrees (90 and 270 swap the sides).
pub fn turned_size((w, h): (u32, u32), rotation: u16) -> (u32, u32) {
    if quarter_turns(rotation) % 2 == 1 {
        (h, w)
    } else {
        (w, h)
    }
}

/// Where the rectangle `r` of a `size` image is once the image is turned `rotation` degrees
/// counter-clockwise (as the renderer turns a picture upright, `render::VideoFrameRef`).
pub fn turned_rect((x, y, w, h): Rect, (iw, ih): (u32, u32), rotation: u16) -> Rect {
    match quarter_turns(rotation) {
        1 => (y, iw.saturating_sub(x + w), h, w),
        2 => (iw.saturating_sub(x + w), ih.saturating_sub(y + h), w, h),
        3 => (ih.saturating_sub(y + h), x, h, w),
        _ => (x, y, w, h),
    }
}

/// The video layer's display for a tile's `crop` of the upright, turned picture of `size`:
/// that part, stretched over the render (the shape is the plan's).
pub fn display(crop: Rect, (w, h): (u32, u32)) -> MediaDisplay {
    let (x, y, cw, ch) = crop;
    MediaDisplay {
        scale: ScaleMode::Stretch,
        crop: EdgeInsets {
            left: x as f64,
            top: y as f64,
            right: w.saturating_sub(x + cw) as f64,
            bottom: h.saturating_sub(y + ch) as f64,
        },
        ..Default::default()
    }
}

/// The KMS flip pair a tile's display joins ([module docs](self)): horizontal neighbours of
/// a row, the even column fill (role 0), the odd one key (role 1). A tile whose neighbour is
/// on another box or card has the pair to itself and flips alone, at once.
pub fn pairing(t: &MosaicTile, group: &str) -> Pairing {
    Pairing {
        screen: group.to_string(),
        part: format!("row {} pair {}", t.row, t.column / 2),
        key: t.column % 2 == 1,
    }
}

/// What to do with a rendered synced picture now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Wait this long, then send it to the display.
    Wait(Duration),
    /// Send it to the display now.
    Now,
    /// Its vertical blank has passed: showing it now would put this tile out of step.
    Late,
}

/// When to send a picture due on screen at `present_at` to a display whose sink flips at the
/// first vertical blank after the send's copy (`send_cost`, measured) on a `refresh` period.
/// Sent at `present_at − refresh/2 − send_cost`, its flip lands at the vertical blank in
/// `(present_at − refresh/2, present_at + refresh/2]`: the one nearest `present_at`. Later
/// than `present_at + refresh/2` it is [`Due::Late`]; in between, [`Due::Now`].
pub fn when_to_send(
    present_at: Instant,
    now: Instant,
    refresh: Duration,
    send_cost: Duration,
) -> Due {
    let half = refresh / 2;
    let cost = send_cost.min(half);
    let send_at = present_at.checked_sub(half + cost).unwrap_or(present_at);
    if now < send_at {
        Due::Wait(send_at - now)
    } else if now <= present_at + half {
        Due::Now
    } else {
        Due::Late
    }
}

/// The refresh period of a mode of `refresh_mhz` millihertz (60 Hz when it says none).
pub fn refresh_period(refresh_mhz: u32) -> Duration {
    let mhz = if refresh_mhz == 0 {
        60_000
    } else {
        refresh_mhz
    };
    Duration::from_nanos(1_000_000_000_000 / mhz.clamp(1_000, 1_000_000) as u64)
}

/// The box's sync figures for a tile: the library's (`stats`: mode, group, delay, pictures
/// dropped late before the hand-over) plus `late_here`, the pictures this box rendered too
/// late for their vertical blank. `late_recently` is the site's server's to count.
pub fn sync_figures(stats: &SyncStats, late_here: u64) -> MosaicSync {
    MosaicSync {
        group: stats.group.clone(),
        mode: stats.mode.to_string(),
        delay_ms: stats.delay_ms as f32,
        late: stats.late as u64 + late_here,
        late_recently: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(rows: u16, columns: u16, row: u16, column: u16) -> MosaicTile {
        MosaicTile {
            rows,
            columns,
            row,
            column,
            bezel_mm: [0.0; 2],
            screen_mm: None,
            group: Some("wall:Front".into()),
        }
    }

    #[test]
    fn the_group_is_the_walls_else_the_feeds() {
        assert_eq!(group(&tile(1, 2, 0, 0), "STUDIO (Program)"), "wall:Front");
        let mut t = tile(1, 2, 0, 0);
        t.group = None;
        assert_eq!(group(&t, "STUDIO (Program)"), "wall:STUDIO (Program)");
        t.group = Some("  ".into());
        assert_eq!(group(&t, "A"), "wall:A");
        let long = format!("wall:{}", "é".repeat(40));
        t.group = Some(long);
        let g = group(&t, "A");
        assert!(g.len() <= MAX_GROUP && g.starts_with("wall:é"), "{g}");
        let c = sync_config("wall:Front");
        assert_eq!(c.group, "wall:Front");
        assert_eq!(c.delay, SyncDelay::Auto);
        assert_eq!(c.lead, SYNC_LEAD);
    }

    #[test]
    fn tiles_are_checked() {
        assert_eq!(check(&tile(2, 3, 1, 2)), None);
        assert!(check(&tile(2, 3, 2, 0)).is_some(), "row outside");
        assert!(check(&tile(0, 3, 0, 0)).is_some(), "no rows");
        assert!(check(&tile(17, 1, 0, 0)).is_some(), "too many rows");
        let mut t = tile(1, 2, 0, 1);
        t.bezel_mm = [f32::NAN, 0.0];
        assert!(check(&t).is_some());
        t.bezel_mm = [10.0, 10.0];
        t.screen_mm = Some([0.0, 500.0]);
        assert!(check(&t).is_some());
        t.screen_mm = Some([1000.0, 560.0]);
        assert_eq!(check(&t), None);
    }

    #[test]
    fn stretched_tiles_split_the_picture() {
        let hd = (1920, 1080);
        let p = plan(&tile(1, 2, 0, 1), MosaicFit::Stretch, hd, hd).unwrap();
        assert_eq!(p.crop, (960, 0, 960, 1080));
        assert_eq!(p.at, (0, 0, 1920, 1080));
        // 2×2 of a 1080p picture: quarters.
        let p = plan(&tile(2, 2, 1, 0), MosaicFit::Stretch, hd, hd).unwrap();
        assert_eq!(p.crop, (0, 540, 960, 540));
        assert_eq!(plan(&tile(2, 2, 2, 0), MosaicFit::Stretch, hd, hd), None);
        assert_eq!(
            plan(&tile(1, 2, 0, 0), MosaicFit::Stretch, (0, 0), hd),
            None
        );
    }

    #[test]
    fn a_filled_wall_crops_the_picture_to_its_shape() {
        // A 1×2 wall of 16:9 screens is 32:9: a 16:9 picture's middle 1920×540 is used.
        let hd = (1920, 1080);
        let l = plan(&tile(1, 2, 0, 0), MosaicFit::Fill, hd, hd).unwrap();
        let r = plan(&tile(1, 2, 0, 1), MosaicFit::Fill, hd, hd).unwrap();
        assert_eq!(l.crop, (0, 270, 960, 540));
        assert_eq!(r.crop, (960, 270, 960, 540));
        assert_eq!(l.at, (0, 0, 1920, 1080));
        // A 2×2 wall of 16:9 is 16:9 itself: quarters, as stretched.
        let q = plan(&tile(2, 2, 0, 1), MosaicFit::Fill, hd, hd).unwrap();
        assert_eq!(q.crop, (960, 0, 960, 540));
        // A 2×1 wall (16:18) crops the sides.
        let top = plan(&tile(2, 1, 0, 0), MosaicFit::Fill, hd, hd).unwrap();
        assert_eq!(top.crop, (480, 0, 960, 540));
    }

    #[test]
    fn a_fitted_wall_keeps_the_whole_picture_with_black_around() {
        // A 1×2 wall of 16:9 screens (32:9) fitting a 16:9 picture: it fills the wall's
        // middle half, so each screen shows half the picture on its inner half.
        let hd = (1920, 1080);
        let l = plan(&tile(1, 2, 0, 0), MosaicFit::Fit, hd, hd).unwrap();
        let r = plan(&tile(1, 2, 0, 1), MosaicFit::Fit, hd, hd).unwrap();
        assert_eq!(l.crop, (0, 0, 960, 1080));
        assert_eq!(l.at, (960, 0, 960, 1080));
        assert_eq!(r.crop, (960, 0, 960, 1080));
        assert_eq!(r.at, (0, 0, 960, 1080));
        // A 1×4 wall (64:9): the outer tiles are black, the inner ones show a half each.
        assert_eq!(plan(&tile(1, 4, 0, 0), MosaicFit::Fit, hd, hd), None);
        assert_eq!(plan(&tile(1, 4, 0, 3), MosaicFit::Fit, hd, hd), None);
        let inner = plan(&tile(1, 4, 0, 1), MosaicFit::Fit, hd, hd).unwrap();
        assert_eq!(inner.crop, (0, 0, 960, 1080));
        assert_eq!(inner.at, (960, 0, 960, 1080));
        // The picture's shape is the wall's: the same as stretched.
        let q = plan(&tile(2, 2, 1, 1), MosaicFit::Fit, hd, hd).unwrap();
        assert_eq!(q.crop, (960, 540, 960, 540));
        assert_eq!(q.at, (0, 0, 1920, 1080));
    }

    #[test]
    fn bezels_shape_the_wall() {
        // 1×2 of 1000×500 mm screens with 40 mm between: the wall is 2040×500 mm. A picture
        // of that shape at 1 px = 1 mm: the bezel strip is left out.
        let mut t = tile(1, 2, 0, 1);
        t.bezel_mm = [40.0, 0.0];
        t.screen_mm = Some([1000.0, 500.0]);
        let p = plan(&t, MosaicFit::Fill, (2040, 500), (1920, 960)).unwrap();
        assert_eq!(p.crop, (1040, 0, 1000, 500));
        let p = plan(&t, MosaicFit::Stretch, (2040, 500), (1920, 960)).unwrap();
        assert_eq!(p.crop, (1040, 0, 1000, 500));
    }

    #[test]
    fn rectangles_turn_with_the_picture() {
        // A 1920×1080 picture's left half, turned 90° counter-clockwise (1080×1920): the
        // bottom half.
        let size = (1920, 1080);
        assert_eq!(turned_rect((0, 0, 960, 1080), size, 0), (0, 0, 960, 1080));
        assert_eq!(
            turned_rect((0, 0, 960, 1080), size, 90),
            (0, 960, 1080, 960)
        );
        assert_eq!(
            turned_rect((0, 0, 960, 1080), size, 180),
            (960, 0, 960, 1080)
        );
        assert_eq!(turned_rect((0, 0, 960, 1080), size, 270), (0, 0, 1080, 960));
        // A corner pixel goes where the corner goes.
        assert_eq!(turned_rect((1919, 0, 1, 1), size, 90), (0, 0, 1, 1));
        assert_eq!(turned_rect((0, 1079, 1, 1), size, 270), (0, 0, 1, 1));
        assert_eq!(turned_size(size, 90), (1080, 1920));
        assert_eq!(turned_size(size, 180), size);
    }

    #[test]
    fn the_crop_goes_to_the_video_layer() {
        let d = display((960, 270, 960, 540), (1920, 1080));
        assert_eq!(d.scale, ScaleMode::Stretch);
        assert_eq!(
            (d.crop.left, d.crop.top, d.crop.right, d.crop.bottom),
            (960.0, 270.0, 0.0, 270.0)
        );
    }

    #[test]
    fn neighbours_in_a_row_share_a_flip_pair() {
        let g = "wall:Front";
        let a = pairing(&tile(2, 4, 0, 0), g);
        let b = pairing(&tile(2, 4, 0, 1), g);
        let c = pairing(&tile(2, 4, 0, 2), g);
        let d = pairing(&tile(2, 4, 1, 1), g);
        assert_eq!((a.screen.as_str(), &a.part), (g, &b.part));
        assert!(!a.key && b.key);
        assert_ne!(a.part, c.part, "the next pair");
        assert_ne!(b.part, d.part, "another row");
    }

    #[test]
    fn synced_pictures_go_out_for_the_nearest_vertical_blank() {
        let t0 = Instant::now();
        let refresh = refresh_period(60_000);
        assert_eq!(refresh, Duration::from_nanos(16_666_666));
        let cost = Duration::from_millis(2);
        let at = t0 + Duration::from_millis(100);
        // Early: wait until half a refresh and the copy before the instant.
        let send_at = at - refresh / 2 - cost;
        assert_eq!(when_to_send(at, t0, refresh, cost), Due::Wait(send_at - t0));
        // From then until half a refresh after the instant: now.
        assert_eq!(when_to_send(at, send_at, refresh, cost), Due::Now);
        assert_eq!(when_to_send(at, at, refresh, cost), Due::Now);
        assert_eq!(when_to_send(at, at + refresh / 2, refresh, cost), Due::Now);
        // After that its vertical blank has gone.
        assert_eq!(
            when_to_send(
                at,
                at + refresh / 2 + Duration::from_micros(1),
                refresh,
                cost
            ),
            Due::Late
        );
        // A copy measured longer than half a refresh counts as half (never sent a whole
        // refresh early).
        let slow = Duration::from_millis(30);
        assert_eq!(
            when_to_send(at, t0, refresh, slow),
            Due::Wait(at - refresh - t0)
        );
        // 50 Hz and an unknown rate.
        assert_eq!(refresh_period(50_000), Duration::from_millis(20));
        assert_eq!(refresh_period(0), refresh);
    }

    #[test]
    fn sync_figures_add_this_boxs_late_pictures() {
        let s = SyncStats {
            mode: "auto",
            group: "wall:Front".into(),
            delay_ms: 50.4,
            late: 3,
            ..Default::default()
        };
        let y = sync_figures(&s, 2);
        assert_eq!(y.group, "wall:Front");
        assert_eq!(y.mode, "auto");
        assert!((y.delay_ms - 50.4).abs() < 1e-3);
        assert_eq!(y.late, 5);
        assert_eq!(y.late_recently, 0);
    }
}

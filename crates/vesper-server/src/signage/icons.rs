//! The built-in weather icons, drawn with the renderer's own shapes (sun, moon, clouds, rain,
//! snow, fog, lightning): simple, flat and original. Each icon is a list of [`Prim`]itives in
//! a unit square; [`elements`] places them in a box of a slide. Oriel draws the same icons as
//! SVG (`apps/oriel/src/lib/pages/site/weather.ts`, kept in step with this table).

use model::{Color, Element, ElementKind, PathPoint, Point, Rect, Shape, ShapePath};

/// One shape of an icon, in the icon's unit square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prim {
    /// A circle (or ellipse) in the box.
    Ellipse(Rect, Color),
    /// A star with `points` points and an inner radius (sun rays, snowflakes).
    Star(Rect, u32, f64, Color),
    /// A rounded box, rotated clockwise by degrees (rain streaks, fog bars).
    Bar(Rect, f64, Color),
    /// A cloud: three puffs over a rounded base, in the box.
    Cloud(Rect, Color),
    /// A crescent moon in the box.
    Moon(Rect, Color),
    /// A lightning bolt in the box.
    Bolt(Rect, Color),
}

const SUN: Color = Color::rgb(0.98, 0.74, 0.16);
const SUN_CORE: Color = Color::rgb(1.0, 0.85, 0.36);
const MOON: Color = Color::rgb(0.93, 0.91, 0.78);
const CLOUD: Color = Color::rgb(0.93, 0.95, 0.98);
const CLOUD_BACK: Color = Color::rgb(0.70, 0.74, 0.81);
const STORM: Color = Color::rgb(0.58, 0.62, 0.70);
const RAIN: Color = Color::rgb(0.36, 0.66, 1.0);
const SNOW: Color = Color::rgb(0.86, 0.94, 1.0);
const FOG: Color = Color::rgb(0.76, 0.79, 0.85);

const fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}

/// The sun: rays and a core, centred in a square box.
fn sun(x: f64, y: f64, s: f64) -> [Prim; 2] {
    let c = s * 0.26;
    [
        Prim::Star(r(x, y, s, s), 12, 0.74, SUN),
        Prim::Ellipse(r(x + c, y + c, s - 2.0 * c, s - 2.0 * c), SUN_CORE),
    ]
}

/// An icon's shapes (empty: an unknown name).
pub fn prims(name: &str) -> Vec<Prim> {
    let front = Prim::Cloud(r(0.06, 0.36, 0.80, 0.48), CLOUD);
    let storm = Prim::Cloud(r(0.08, 0.06, 0.84, 0.50), STORM);
    let drop = |x: f64, y: f64| Prim::Bar(r(x, y, 0.06, 0.20), 18.0, RAIN);
    let flake = |x: f64, y: f64| Prim::Star(r(x, y, 0.17, 0.17), 6, 0.38, SNOW);
    let mut v = Vec::new();
    match name {
        "clear" => v.extend(sun(0.06, 0.06, 0.88)),
        "clear-night" => v.push(Prim::Moon(r(0.14, 0.10, 0.72, 0.80), MOON)),
        "partly-cloudy" => {
            v.extend(sun(0.36, 0.04, 0.58));
            v.push(front);
        }
        "partly-cloudy-night" => {
            v.push(Prim::Moon(r(0.44, 0.06, 0.44, 0.50), MOON));
            v.push(front);
        }
        "cloudy" => {
            v.push(Prim::Cloud(r(0.30, 0.14, 0.64, 0.40), CLOUD_BACK));
            v.push(front);
        }
        "fog" => {
            v.push(Prim::Cloud(r(0.10, 0.06, 0.80, 0.48), CLOUD));
            v.push(Prim::Bar(r(0.10, 0.62, 0.80, 0.07), 0.0, FOG));
            v.push(Prim::Bar(r(0.20, 0.74, 0.62, 0.07), 0.0, FOG));
            v.push(Prim::Bar(r(0.10, 0.86, 0.80, 0.07), 0.0, FOG));
        }
        "drizzle" => {
            v.push(storm);
            for (x, y) in [
                (0.27, 0.66),
                (0.47, 0.70),
                (0.67, 0.66),
                (0.37, 0.84),
                (0.57, 0.86),
            ] {
                v.push(Prim::Ellipse(r(x, y, 0.07, 0.07), RAIN));
            }
        }
        "rain" => {
            v.push(storm);
            v.extend([drop(0.28, 0.64), drop(0.48, 0.70), drop(0.68, 0.64)]);
        }
        "freezing-rain" => {
            v.push(storm);
            v.extend([drop(0.26, 0.64), flake(0.42, 0.70), drop(0.70, 0.64)]);
        }
        "snow" => {
            v.push(Prim::Cloud(r(0.08, 0.06, 0.84, 0.50), CLOUD));
            v.extend([flake(0.20, 0.64), flake(0.42, 0.76), flake(0.64, 0.64)]);
        }
        "thunderstorm" => {
            v.push(storm);
            v.push(Prim::Bolt(r(0.36, 0.48, 0.30, 0.50), SUN));
        }
        _ => {}
    }
    v
}

/// The crescent's outline in its unit box: an outer arc (left side of a circle) and an inner
/// arc of a larger circle to its right.
pub fn moon_points() -> Vec<(f64, f64)> {
    let mut pts = Vec::new();
    // Outer circle: centre (0, 0), radius 1, from 50° round the left side to 310°.
    for i in 0..=16 {
        let a = (50.0 + 260.0 * i as f64 / 16.0).to_radians();
        pts.push((a.cos(), -a.sin()));
    }
    // Inner circle through both ends: centre (0.45, 0), radius 0.79, back the other way.
    let end = (0.766f64).atan2(0.643 - 0.45);
    for i in 0..=12 {
        let a = -end - (std::f64::consts::TAU - 2.0 * end) * i as f64 / 12.0;
        pts.push((0.45 + 0.79 * a.cos(), -(0.79 * a.sin())));
    }
    // From [-1, 1] to the unit box.
    pts.into_iter()
        .map(|(x, y)| ((x + 1.0) / 2.0, (y + 1.0) / 2.0))
        .collect()
}

/// The bolt's outline in its unit box.
pub const BOLT: [(f64, f64); 7] = [
    (0.55, 0.0),
    (0.08, 0.56),
    (0.44, 0.56),
    (0.28, 1.0),
    (0.92, 0.38),
    (0.54, 0.38),
    (0.78, 0.0),
];

/// A cloud's parts in its unit box: two puffs (ellipses) and the base (a rounded box).
pub const CLOUD_PARTS: [Rect; 3] = [
    r(0.10, 0.22, 0.42, 0.62),
    r(0.32, 0.0, 0.52, 0.78),
    r(0.0, 0.46, 1.0, 0.54),
];

fn shape(b: Rect, shape: Shape, c: Color) -> Element {
    let mut e = Element::new(b);
    e.kind = ElementKind::Shape { shape };
    e.fill = model::Fill::color(c);
    e
}

fn path(b: Rect, pts: &[(f64, f64)], c: Color) -> Element {
    shape(
        b,
        Shape::Path {
            path: ShapePath {
                closed: true,
                points: pts
                    .iter()
                    .map(|&(x, y)| PathPoint {
                        point: Point::new(x, y),
                        handle_in: Point::new(x, y),
                        handle_out: Point::new(x, y),
                        curved: false,
                    })
                    .collect(),
            },
        },
        c,
    )
}

/// The icon `name` as elements in a square centred in `into` (empty: an unknown name).
pub fn elements(name: &str, into: Rect) -> Vec<Element> {
    let s = into.width.min(into.height);
    let (ox, oy) = (
        into.x + (into.width - s) / 2.0,
        into.y + (into.height - s) / 2.0,
    );
    let at = |b: Rect| Rect::new(ox + b.x * s, oy + b.y * s, b.width * s, b.height * s);
    let mut out = Vec::new();
    for p in prims(name) {
        match p {
            Prim::Ellipse(b, c) => out.push(shape(at(b), Shape::Ellipse, c)),
            Prim::Star(b, points, inner_radius, c) => out.push(shape(
                at(b),
                Shape::Star {
                    points,
                    inner_radius,
                },
                c,
            )),
            Prim::Bar(b, deg, c) => {
                let mut e = shape(at(b), Shape::RoundedRectangle { roundness: 0.5 }, c);
                e.rotation = deg;
                out.push(e);
            }
            Prim::Cloud(b, c) => {
                let b = at(b);
                let part = |q: Rect| {
                    Rect::new(
                        b.x + q.x * b.width,
                        b.y + q.y * b.height,
                        q.width * b.width,
                        q.height * b.height,
                    )
                };
                out.push(shape(part(CLOUD_PARTS[0]), Shape::Ellipse, c));
                out.push(shape(part(CLOUD_PARTS[1]), Shape::Ellipse, c));
                out.push(shape(
                    part(CLOUD_PARTS[2]),
                    Shape::RoundedRectangle { roundness: 0.5 },
                    c,
                ));
            }
            Prim::Moon(b, c) => out.push(path(at(b), &moon_points(), c)),
            Prim::Bolt(b, c) => out.push(path(at(b), &BOLT, c)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_drawn_inside_its_box() {
        let into = Rect::new(100.0, 50.0, 400.0, 200.0);
        for name in super::super::weather::ICONS {
            let els = elements(name, into);
            assert!(!els.is_empty(), "{name}");
            for e in &els {
                let b = e.bounds;
                // The square is 200 wide, centred: x 200..400.
                assert!(b.x >= 199.9 && b.x + b.width <= 400.1, "{name}: {b:?}");
                assert!(b.y >= 49.9 && b.y + b.height <= 250.1, "{name}: {b:?}");
            }
        }
        assert!(elements("tornado", into).is_empty());
        for (x, y) in moon_points() {
            assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        }
    }
}

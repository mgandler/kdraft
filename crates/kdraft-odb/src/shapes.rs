//! Features as filled shapes (mm, ODB++ orientation): lines and arcs swept
//! with their symbol, pads as their symbol placed and oriented, surfaces
//! as their contours. Layer images apply polarity in file order: runs of
//! positive features are united, runs of negative features cut what is
//! there so far (see docs/ODB.md, "Polarity").
//!
//! Text and barcodes are not part of these shapes (they are drawn as
//! strokes); see [`crate::features::Shape::Text`].

use kdraft_board::geom::Point;

use crate::features::{Feature, Features, Orient, Shape as FShape};
use crate::geom::{Contour, Seg, Shape};
use crate::symbols;

/// Nesting limit for user symbols that use other user symbols.
const MAX_SYMBOL_DEPTH: usize = 4;

/// Resolves a user-defined symbol name to its shape (mm, symbol frame).
pub type UserSymbols<'a> = dyn Fn(&str, usize) -> Option<Shape> + 'a;

/// A line of width `w` from `a` to `b`, with round or square ends.
pub fn line(a: Point, b: Point, w: f64, round: bool) -> Contour {
    let h = w / 2.0;
    let len = a.dist(b);
    if len < 1e-12 {
        return if round {
            Contour::circle(a, h)
        } else {
            symbols::rect_shape(a, w, w, None)
        };
    }
    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    let (nx, ny) = (-uy * h, ux * h);
    if round {
        // Counter-clockwise: right side forward, cap round b, left side
        // back, cap round a.
        let p0 = Point::new(a.x - nx, a.y - ny);
        let p1 = Point::new(b.x - nx, b.y - ny);
        let p2 = Point::new(b.x + nx, b.y + ny);
        let p3 = Point::new(a.x + nx, a.y + ny);
        Contour {
            island: true,
            start: p0,
            segs: vec![
                Seg::Line(p1),
                Seg::Arc {
                    to: p2,
                    center: b,
                    cw: false,
                },
                Seg::Line(p3),
                Seg::Arc {
                    to: p0,
                    center: a,
                    cw: false,
                },
            ],
        }
    } else {
        let (ex, ey) = (ux * h, uy * h);
        let q = |p: Point, s: f64, t: f64| Point::new(p.x + s * ex - t * nx, p.y + s * ey - t * ny);
        Contour::polygon(&[
            q(a, -1.0, 1.0),
            q(b, 1.0, 1.0),
            q(b, 1.0, -1.0),
            q(a, -1.0, -1.0),
            q(a, -1.0, 1.0),
        ])
    }
}

/// An arc of width `w` (round ends; square-ended arcs are drawn round).
pub fn arc(start: Point, end: Point, center: Point, cw: bool, w: f64) -> Shape {
    let h = w / 2.0;
    let r = start.dist(center);
    if start.approx_eq(end, 1e-9) {
        let mut s = vec![Contour::circle(center, r + h)];
        if r - h > 1e-9 {
            s.push(Contour::circle(center, r - h).hole());
        }
        return s;
    }
    if r < 1e-12 {
        return vec![Contour::circle(start, h)];
    }
    let at = |p: Point, rr: f64| {
        let d = p.dist(center);
        Point::new(
            center.x + (p.x - center.x) * rr / d,
            center.y + (p.y - center.y) * rr / d,
        )
    };
    let (so, eo) = (at(start, r + h), at(end, r + h));
    if r - h <= 1e-9 {
        // The inner edge shrinks to the centre: a sector and two caps.
        return vec![
            Contour {
                island: true,
                start: so,
                segs: vec![
                    Seg::Arc { to: eo, center, cw },
                    Seg::Line(center),
                    Seg::Line(so),
                ],
            },
            Contour::circle(start, h),
            Contour::circle(end, h),
        ];
    }
    let (si, ei) = (at(start, r - h), at(end, r - h));
    vec![Contour {
        island: true,
        start: so,
        segs: vec![
            Seg::Arc { to: eo, center, cw },
            Seg::Arc {
                to: ei,
                center: end,
                cw,
            },
            Seg::Arc {
                to: si,
                center,
                cw: !cw,
            },
            Seg::Arc {
                to: so,
                center: start,
                cw,
            },
        ],
    }]
}

/// The convex hull of `shape` placed at `a` and at `b`.
pub fn sweep(shape: &Shape, a: Point, b: Point) -> Contour {
    let mut pts: Vec<Point> = Vec::new();
    for c in shape.iter().filter(|c| c.island) {
        for p in c.flatten(crate::geom::FLATTEN_TOL) {
            pts.push(Point::new(p.x + a.x, p.y + a.y));
            pts.push(Point::new(p.x + b.x, p.y + b.y));
        }
    }
    let mut h = hull(pts);
    if let Some(f) = h.first().copied() {
        h.push(f);
    }
    Contour::polygon(&h)
}

/// Convex hull, counter-clockwise (monotone chain).
fn hull(mut p: Vec<Point>) -> Vec<Point> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| a.approx_eq(*b, 1e-12));
    if p.len() < 3 {
        return p;
    }
    let cross =
        |o: Point, a: Point, b: Point| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Point> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Point> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Places a symbol shape: clockwise rotation by `o.angle`, then mirror in
/// x when `o.mirror`, then moved to `at`.
pub fn place(shape: &Shape, at: Point, o: Orient) -> Shape {
    let (s, c) = o.angle.to_radians().sin_cos();
    let f = |p: Point| {
        let mut q = Point::new(p.x * c + p.y * s, -p.x * s + p.y * c);
        if o.mirror {
            q.x = -q.x;
        }
        Point::new(at.x + q.x, at.y + q.y)
    };
    shape.iter().map(|k| k.transform(&f, o.mirror)).collect()
}

/// The shape of a symbol: standard, else user-defined.
pub fn symbol(feats: &Features, sym: usize, user: &UserSymbols, depth: usize) -> Option<Shape> {
    let s = feats.symbols.get(sym)?;
    symbols::shape(&s.name, s.units).or_else(|| user(&s.name, depth + 1))
}

/// The filled shape of one feature; `None` for text, barcodes and features
/// whose symbol is unknown.
pub fn feature(feats: &Features, f: &Feature, user: &UserSymbols, depth: usize) -> Option<Shape> {
    match &f.shape {
        FShape::Line { start, end, sym } => {
            let s = feats.symbols.get(*sym)?;
            match symbols::line_width(&s.name, s.units) {
                Some(w) => Some(vec![line(
                    *start,
                    *end,
                    w,
                    symbols::line_end(&s.name).unwrap_or(true),
                )]),
                // Another symbol swept along a line: the convex hull of
                // the symbol at both ends (exact for convex symbols such
                // as rectangles and ovals; the hull for others).
                None => {
                    let sh = symbol(feats, *sym, user, depth)?;
                    Some(vec![sweep(&sh, *start, *end)])
                }
            }
        }
        FShape::Arc {
            start,
            end,
            center,
            sym,
            cw,
        } => {
            let s = feats.symbols.get(*sym)?;
            let w = match symbols::line_width(&s.name, s.units) {
                Some(w) => w,
                None => {
                    let b = crate::geom::bbox(&symbol(feats, *sym, user, depth)?)?;
                    b.width().min(b.height())
                }
            };
            Some(arc(*start, *end, *center, *cw, w))
        }
        FShape::Pad {
            at,
            sym,
            orient,
            resize,
        } => {
            let s = symbol(feats, *sym, user, depth)?;
            let s = match resize {
                Some(r) if r.abs() > 1e-9 => resized(&s, *r),
                _ => s,
            };
            Some(place(&s, *at, *orient))
        }
        FShape::Surface { contours } => Some(contours.clone()),
        FShape::Text { .. } | FShape::Barcode { .. } => None,
    }
}

/// A symbol grown (or shrunk) so that its size changes by `delta` mm:
/// every edge moves out by `delta / 2`, corners round. kdraft's reading of
/// the resize factor of `P -1 <sym> <resize>` (features file, P record,
/// p. 170: "thousandths of the units", mils or microns; the example on
/// p. 172 says "resized by 0.02 mil"): a change of size, not a scale
/// factor.
pub fn resized(shape: &Shape, delta: f64) -> Shape {
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
    let rings = nonzero(shape);
    if rings.is_empty() {
        return Vec::new();
    }
    // Union first: the outline of overlapping rings would double up.
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::float::simplify::SimplifyShape;
    let united: Vec<Vec<Vec<[f64; 2]>>> = rings.simplify_shape(FillRule::NonZero);
    let style = OutlineStyle::new(delta / 2.0).line_join(LineJoin::Round(0.1));
    let out = united.outline(&style);
    polys_to_shape(out.into_iter().flatten().collect())
}

/// User-defined symbols of a job, read once each.
pub struct JobSymbols<'a> {
    job: &'a crate::job::Job,
    cache: std::cell::RefCell<std::collections::HashMap<String, Option<Shape>>>,
}

impl<'a> JobSymbols<'a> {
    pub fn new(job: &'a crate::job::Job) -> JobSymbols<'a> {
        JobSymbols {
            job,
            cache: Default::default(),
        }
    }

    /// The image of user symbol `name` (`None` when missing, unreadable or
    /// nested deeper than [`MAX_SYMBOL_DEPTH`]).
    pub fn get(&self, name: &str, depth: usize) -> Option<Shape> {
        if depth > MAX_SYMBOL_DEPTH {
            return None;
        }
        let key = name.to_ascii_lowercase();
        if let Some(s) = self.cache.borrow().get(&key) {
            return s.clone();
        }
        let s = self
            .job
            .symbol_features(name)
            .ok()
            .flatten()
            .map(|f| image(&f, &|n: &str, d: usize| self.get(n, d), depth))
            .filter(|s| !s.is_empty());
        self.cache.borrow_mut().insert(key, s.clone());
        s
    }
}

/// Contours oriented for a non-zero fill: islands counter-clockwise,
/// holes clockwise.
pub(crate) fn nonzero(shape: &Shape) -> Vec<Vec<[f64; 2]>> {
    shape
        .iter()
        .map(|c| {
            let mut pts: Vec<[f64; 2]> = c
                .flatten(crate::geom::FLATTEN_TOL)
                .iter()
                .map(|p| [p.x, p.y])
                .collect();
            let a: f64 = pts
                .iter()
                .zip(pts.iter().cycle().skip(1))
                .map(|(p, q)| p[0] * q[1] - q[0] * p[1])
                .sum();
            if (a < 0.0) == c.island {
                pts.reverse();
            }
            pts
        })
        .collect()
}

/// The image of a features file: polarity applied in order.
pub fn image(feats: &Features, user: &UserSymbols, depth: usize) -> Shape {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::simplify::SimplifyShape;
    use i_overlay::float::single::SingleFloatOverlay;
    let mut acc: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut run: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut run_negative = false;
    let flush = |acc: &mut Vec<Vec<[f64; 2]>>, run: &mut Vec<Vec<[f64; 2]>>, negative: bool| {
        if run.is_empty() {
            return;
        }
        let rule = if negative {
            OverlayRule::Difference
        } else {
            OverlayRule::Union
        };
        let r = if acc.is_empty() && !negative {
            run.simplify_shape(FillRule::NonZero)
        } else {
            acc.overlay(&*run, rule, FillRule::NonZero)
        };
        *acc = r.into_iter().flatten().collect();
        run.clear();
    };
    for f in &feats.features {
        let Some(s) = feature(feats, f, user, depth) else {
            continue;
        };
        if f.negative != run_negative {
            flush(&mut acc, &mut run, run_negative);
            run_negative = f.negative;
        }
        run.extend(nonzero(&s));
    }
    flush(&mut acc, &mut run, run_negative);
    polys_to_shape(acc)
}

/// Rings from i_overlay (outer counter-clockwise, holes clockwise) as
/// contours.
pub(crate) fn polys_to_shape(rings: Vec<Vec<[f64; 2]>>) -> Shape {
    rings
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|r| {
            let pts: Vec<Point> = r.iter().map(|p| Point::new(p[0], p[1])).collect();
            let a = crate::geom::poly_area(&pts);
            let mut k = Contour::polygon(&pts);
            k.segs.push(Seg::Line(pts[0]));
            k.island = a > 0.0;
            k
        })
        .collect()
}

/// Area of a shape whose contours carry their orientation (islands
/// counter-clockwise, holes clockwise), as [`image`] returns.
pub fn signed_area(shape: &Shape) -> f64 {
    shape
        .iter()
        .map(|c| crate::geom::poly_area(&c.flatten(crate::geom::FLATTEN_TOL)))
        .sum()
}

/// Area of `a` not covered by `b` (both non-zero filled).
pub fn area_minus(a: &Shape, b: &Shape) -> f64 {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;
    let r = nonzero(a).overlay(&nonzero(b), OverlayRule::Difference, FillRule::NonZero);
    signed_area(&polys_to_shape(r.into_iter().flatten().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Job;
    use crate::tests::fixture;

    fn no_user(_: &str, _: usize) -> Option<Shape> {
        None
    }

    #[test]
    fn resize_changes_the_size() {
        // A 2 x 1 mm rectangle resized by 0.2 mm: 2.2 x 1.2 with rounded
        // corners (area 2 + 0.1 * 2 * (2 + 1) + pi 0.01).
        let r = vec![Contour::polygon(&[
            Point::new(-1.0, -0.5),
            Point::new(1.0, -0.5),
            Point::new(1.0, 0.5),
            Point::new(-1.0, 0.5),
        ])];
        let g = resized(&r, 0.2);
        let want = 2.0 + 0.6 + std::f64::consts::PI * 0.01;
        assert!((signed_area(&g) - want).abs() < 2e-3, "{}", signed_area(&g));
        let b = crate::geom::bbox(&g).unwrap();
        assert!((b.width() - 2.2).abs() < 1e-3 && (b.height() - 1.2).abs() < 1e-3);
        // Negative: smaller.
        let s = resized(&r, -0.2);
        assert!(
            (signed_area(&s) - 1.8 * 0.8).abs() < 2e-3,
            "{}",
            signed_area(&s)
        );
    }

    #[test]
    fn user_symbol_from_the_job() {
        let j = Job::open(&fixture()).unwrap();
        let syms = JobSymbols::new(&j);
        let s = syms.get("kd_cross", 0).unwrap();
        assert!(signed_area(&s) > 0.0);
        assert!(syms.get("no_such_symbol", 0).is_none());
        assert!(syms.get("kd_cross", MAX_SYMBOL_DEPTH + 1).is_none());
    }

    #[test]
    fn line_and_arc_areas() {
        let l = line(Point::new(0.0, 0.0), Point::new(10.0, 0.0), 1.0, true);
        let a = crate::geom::contour_area(&l).abs();
        assert!(
            (a - (10.0 + std::f64::consts::PI * 0.25)).abs() < 1e-9,
            "{a}"
        );
        let s = line(Point::new(0.0, 0.0), Point::new(10.0, 0.0), 1.0, false);
        assert!((crate::geom::contour_area(&s).abs() - 11.0).abs() < 1e-9);
        // Half ring r=5, w=1, plus two half-disc caps.
        let h = arc(
            Point::new(5.0, 0.0),
            Point::new(-5.0, 0.0),
            Point::ORIGIN,
            false,
            1.0,
        );
        let want = std::f64::consts::PI * (5.5f64.powi(2) - 4.5f64.powi(2)) / 2.0
            + std::f64::consts::PI * 0.25;
        let got = crate::geom::area(&h);
        assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        let ring = arc(
            Point::new(5.0, 0.0),
            Point::new(5.0, 0.0),
            Point::ORIGIN,
            true,
            1.0,
        );
        let want = std::f64::consts::PI * (5.5f64.powi(2) - 4.5f64.powi(2));
        assert!((crate::geom::area(&ring) - want).abs() < 1e-6);
    }

    #[test]
    fn rectangle_swept_along_a_line_is_exact() {
        let r = vec![symbols::rect_shape(Point::ORIGIN, 2.0, 1.0, None)];
        let c = sweep(&r, Point::new(0.0, 0.0), Point::new(10.0, 0.0));
        assert!((crate::geom::contour_area(&c).abs() - 12.0).abs() < 1e-9);
        // Diagonal: two rectangles plus the band between.
        let c = sweep(&r, Point::new(0.0, 0.0), Point::new(3.0, 4.0));
        let want = 2.0 + 3.0 * 1.0 + 4.0 * 2.0;
        assert!((crate::geom::contour_area(&c).abs() - want).abs() < 1e-9);
    }

    #[test]
    fn place_rotates_clockwise_then_mirrors() {
        let s = vec![Contour::polygon(&[
            Point::new(1.0, 0.0),
            Point::new(2.0, 0.0),
            Point::new(2.0, 1.0),
        ])];
        let p = place(
            &s,
            Point::new(10.0, 0.0),
            Orient {
                angle: 90.0,
                mirror: false,
            },
        );
        assert!(p[0].start.approx_eq(Point::new(10.0, -1.0), 1e-12));
        let m = place(
            &s,
            Point::new(10.0, 0.0),
            Orient {
                angle: 90.0,
                mirror: true,
            },
        );
        assert!(m[0].start.approx_eq(Point::new(10.0, -1.0), 1e-12));
        let m = place(
            &s,
            Point::ORIGIN,
            Orient {
                angle: 0.0,
                mirror: true,
            },
        );
        assert!(m[0].start.approx_eq(Point::new(-1.0, 0.0), 1e-12));
    }

    #[test]
    fn negative_features_cut_in_order() {
        let j = Job::open(&fixture()).unwrap();
        let top = j.features("PCB", "top").unwrap();
        let surface = top
            .features
            .iter()
            .find(|f| matches!(f.shape, FShape::Surface { .. }))
            .unwrap();
        let alone = crate::geom::area(&feature(&top, surface, &no_user, 0).unwrap());
        assert!((alone - 72.0).abs() < 1e-9);
        // Only the surface and the negative r1000 pad after it.
        let mut two = top.clone();
        two.features
            .retain(|f| f.index >= surface.index && f.index <= surface.index + 1);
        let img = image(&two, &no_user, 0);
        let want = 72.0 - std::f64::consts::PI * 0.25;
        assert!(
            (signed_area(&img) - want).abs() < 1e-3,
            "{}",
            signed_area(&img)
        );
        assert_eq!(
            img.iter().filter(|c| !c.island).count(),
            1,
            "the knockout is a hole"
        );
        // The negative pad first, then the surface: nothing is cut.
        two.features.reverse();
        assert!((signed_area(&image(&two, &no_user, 0)) - 72.0).abs() < 1e-3);
    }
}

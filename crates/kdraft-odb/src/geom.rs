//! Planar shapes in ODB++ coordinates (mm, y up): contours of line and
//! circular arc segments; a shape fills even-odd over its contours.

use kdraft_board::geom::Point;
use serde::Serialize;

/// One segment, from the previous point to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Seg {
    Line(Point),
    /// Circular arc around `center`, clockwise when `cw`.
    Arc {
        to: Point,
        center: Point,
        cw: bool,
    },
}

impl Seg {
    pub fn to(&self) -> Point {
        match self {
            Seg::Line(p) | Seg::Arc { to: p, .. } => *p,
        }
    }
}

/// A closed contour: an island (true) or a hole.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contour {
    pub island: bool,
    pub start: Point,
    pub segs: Vec<Seg>,
}

/// Contours filled even-odd.
pub type Shape = Vec<Contour>;

/// Largest chord error when arcs become polylines, mm.
pub const FLATTEN_TOL: f64 = 0.0005;

impl Contour {
    pub fn polygon(points: &[Point]) -> Contour {
        Contour {
            island: true,
            start: points.first().copied().unwrap_or_default(),
            segs: points.iter().skip(1).map(|p| Seg::Line(*p)).collect(),
        }
    }

    /// A full circle (two half arcs, counter-clockwise).
    pub fn circle(c: Point, r: f64) -> Contour {
        let a = Point::new(c.x + r, c.y);
        let b = Point::new(c.x - r, c.y);
        Contour {
            island: true,
            start: a,
            segs: vec![
                Seg::Arc {
                    to: b,
                    center: c,
                    cw: false,
                },
                Seg::Arc {
                    to: a,
                    center: c,
                    cw: false,
                },
            ],
        }
    }

    pub fn hole(mut self) -> Contour {
        self.island = false;
        self
    }

    /// Points along the contour, arcs within `tol`; not repeated at the end.
    pub fn flatten(&self, tol: f64) -> Vec<Point> {
        let mut out = vec![self.start];
        let mut cur = self.start;
        for s in &self.segs {
            match *s {
                Seg::Line(p) => out.push(p),
                Seg::Arc { to, center, cw } => {
                    out.extend(arc_points(cur, to, center, cw, tol).into_iter().skip(1));
                }
            }
            cur = s.to();
        }
        if out.len() > 1 && out[0].approx_eq(*out.last().unwrap_or(&out[0]), 1e-12) {
            out.pop();
        }
        out
    }

    pub fn transform(&self, f: &dyn Fn(Point) -> Point, mirrored: bool) -> Contour {
        Contour {
            island: self.island,
            start: f(self.start),
            segs: self
                .segs
                .iter()
                .map(|s| match *s {
                    Seg::Line(p) => Seg::Line(f(p)),
                    Seg::Arc { to, center, cw } => Seg::Arc {
                        to: f(to),
                        center: f(center),
                        cw: cw != mirrored,
                    },
                })
                .collect(),
        }
    }
}

/// Sweep angle of an arc (radians, positive counter-clockwise); a full
/// turn when start and end coincide.
pub fn arc_sweep(start: Point, end: Point, center: Point, cw: bool) -> f64 {
    let a0 = (start.y - center.y).atan2(start.x - center.x);
    let a1 = (end.y - center.y).atan2(end.x - center.x);
    let tau = std::f64::consts::TAU;
    if start.approx_eq(end, 1e-9) {
        return if cw { -tau } else { tau };
    }
    let ccw = (a1 - a0).rem_euclid(tau);
    if cw {
        ccw - tau
    } else {
        ccw
    }
}

/// Points of an arc within `tol`, both ends included.
pub fn arc_points(start: Point, end: Point, center: Point, cw: bool, tol: f64) -> Vec<Point> {
    let r = start.dist(center);
    if r <= 1e-12 {
        return vec![start, end];
    }
    let sweep = arc_sweep(start, end, center, cw);
    let step = 2.0 * (1.0 - (tol / r).min(1.0)).acos().max(1e-3);
    let n = ((sweep.abs() / step).ceil() as usize).clamp(2, 4096);
    let a0 = (start.y - center.y).atan2(start.x - center.x);
    let mut v: Vec<Point> = (0..=n)
        .map(|i| {
            let a = a0 + sweep * i as f64 / n as f64;
            Point::new(center.x + r * a.cos(), center.y + r * a.sin())
        })
        .collect();
    if let Some(l) = v.last_mut() {
        *l = end;
    }
    v
}

/// Even-odd point test over a shape (arcs flattened finely).
pub fn contains(shape: &Shape, p: Point) -> bool {
    let mut inside = false;
    for c in shape {
        let pts = c.flatten(FLATTEN_TOL / 10.0);
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (a, b) = (pts[i], pts[j]);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

/// Area of a shape (islands add, holes subtract), arcs exact.
pub fn area(shape: &Shape) -> f64 {
    shape
        .iter()
        .map(|c| {
            let a = contour_area(c).abs();
            if c.island {
                a
            } else {
                -a
            }
        })
        .sum()
}

/// Signed area of a contour (counter-clockwise positive), arcs exact.
pub fn contour_area(c: &Contour) -> f64 {
    let mut s = 0.0;
    let mut cur = c.start;
    for seg in &c.segs {
        let to = seg.to();
        s += (cur.x * to.y - to.x * cur.y) / 2.0;
        if let Seg::Arc { center, cw, .. } = *seg {
            let r = cur.dist(center);
            let sweep = arc_sweep(cur, to, center, cw);
            // Circular segment between the chord and the arc.
            s += r * r / 2.0 * (sweep - sweep.sin());
        }
        cur = to;
    }
    if !cur.approx_eq(c.start, 1e-12) {
        s += (cur.x * c.start.y - c.start.x * cur.y) / 2.0;
    }
    s
}

pub fn poly_area(p: &[Point]) -> f64 {
    let n = p.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..n {
        let (a, b) = (p[i], p[(i + 1) % n]);
        s += a.x * b.y - b.x * a.y;
    }
    s / 2.0
}

/// Bounding box of a shape (arcs flattened).
pub fn bbox(shape: &Shape) -> Option<kdraft_board::geom::BBox> {
    kdraft_board::geom::BBox::from_points(shape.iter().flat_map(|c| c.flatten(FLATTEN_TOL)))
}

/// Polygons for boolean operations.
pub fn to_polys(shape: &Shape) -> Vec<Vec<[f64; 2]>> {
    shape
        .iter()
        .map(|c| c.flatten(FLATTEN_TOL).iter().map(|p| [p.x, p.y]).collect())
        .collect()
}

/// Shapes from boolean results (outer contour then holes per shape).
pub fn from_polys(shapes: Vec<Vec<Vec<[f64; 2]>>>) -> Shape {
    let mut out = Vec::new();
    for s in shapes {
        for (i, c) in s.into_iter().enumerate() {
            let pts: Vec<Point> = c.into_iter().map(|[x, y]| Point::new(x, y)).collect();
            if pts.len() < 3 {
                continue;
            }
            let mut k = Contour::polygon(&pts);
            k.segs.push(Seg::Line(pts[0]));
            k.island = i == 0;
            out.push(k);
        }
    }
    out
}

/// `a - b`, both filled even-odd.
pub fn difference(a: &Shape, b: &Shape) -> Shape {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;
    let r = to_polys(a).overlay(&to_polys(b), OverlayRule::Difference, FillRule::EvenOdd);
    from_polys(r)
}

/// Union of shapes (each filled even-odd on its own).
pub fn union(a: &Shape, b: &Shape) -> Shape {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;
    let r = to_polys(a).overlay(&to_polys(b), OverlayRule::Union, FillRule::EvenOdd);
    from_polys(r)
}

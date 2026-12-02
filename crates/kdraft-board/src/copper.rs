//! Copper geometry of a board from the file alone: tracks and arcs with
//! round ends, vias, pads in their real shapes, zone fills from the stored
//! filled polygons, and graphics drawn on copper layers. Each piece carries
//! its net, so a drawing can colour copper per net.
//!
//! Exactness: tracks, arcs, vias, circular, oval, rectangular, rounded,
//! chamfered and trapezoid pads, custom pad primitives and zone fills are
//! the geometry KiCad plots. Approximated: pads with a padstack (KiCad 9
//! `front_inner_back` / `custom`) use their default shape on every layer;
//! unconnected inner-layer flashes of pads and vias with
//! `remove_unused_layers` are dropped when no track, via or zone fill of
//! their net reaches them on that layer (KiCad decides by connectivity);
//! text on copper layers is not drawn.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::geom::{circle_through, BBox, Point};
use crate::model::{Board, Pad, PadType};
use crate::outline::{EdgeShape, PolyItem};

/// A track segment or arc on a copper layer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Track {
    pub layer: String,
    pub start: Point,
    /// Set for arcs (`(arc (start) (mid) (end))`).
    pub mid: Option<Point>,
    pub end: Point,
    pub width: f64,
    pub net: Option<String>,
    pub uuid: Option<String>,
}

/// The stored fill of a zone on one layer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZoneFill {
    pub layer: String,
    pub net: Option<String>,
    /// One `(filled_polygon (pts ...))` each; KiCad stores fractured
    /// polygons (holes joined to the outline), drawn even-odd.
    pub polygons: Vec<Vec<PolyItem>>,
    /// Teardrop zones (`(attr (teardrop ...))`).
    pub teardrop: bool,
}

/// A graphic on a copper layer, board level or inside a footprint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CopperGraphic {
    pub layer: String,
    pub shape: EdgeShape,
    pub width: f64,
    pub filled: bool,
    pub net: Option<String>,
    /// Reference of the footprint it belongs to.
    pub footprint: Option<String>,
}

/// A custom pad primitive in the pad's frame (unrotated, pad centre at the
/// origin).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PadPrimitive {
    pub shape: EdgeShape,
    pub width: f64,
    pub filled: bool,
}

/// What a copper piece is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum CopperKind {
    Zone,
    Graphic,
    Track,
    Pad,
    Via,
}

/// Geometry of copper. Strokes have round ends; areas fill even-odd over
/// their rings.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CopperShape {
    Segment {
        a: Point,
        b: Point,
        width: f64,
    },
    Arc {
        start: Point,
        mid: Point,
        end: Point,
        width: f64,
    },
    Disc {
        center: Point,
        radius: f64,
    },
    Area {
        rings: Vec<Vec<PolyItem>>,
    },
}

/// One piece of copper on one layer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CopperItem {
    pub kind: CopperKind,
    pub net: Option<String>,
    /// Union of these shapes.
    pub shapes: Vec<CopperShape>,
    /// `U1:3` for pads, the reference for footprint graphics.
    pub owner: Option<String>,
}

/// Per-net counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NetStat {
    pub pads: usize,
    pub tracks: usize,
    pub vias: usize,
    pub zones: usize,
}

/// Segments used to flatten arcs for hit tests and areas (not for drawing).
const ARC_STEPS: usize = 24;

/// A full circle as two arcs.
pub fn circle_ring(c: Point, r: f64) -> Vec<PolyItem> {
    vec![
        PolyItem::Arc {
            start: Point::new(c.x + r, c.y),
            mid: Point::new(c.x, c.y + r),
            end: Point::new(c.x - r, c.y),
        },
        PolyItem::Arc {
            start: Point::new(c.x - r, c.y),
            mid: Point::new(c.x, c.y - r),
            end: Point::new(c.x + r, c.y),
        },
    ]
}

/// Points along the arc start -> mid -> end (inclusive), `n` segments.
pub fn arc_points(start: Point, mid: Point, end: Point, n: usize) -> Vec<Point> {
    let Some((c, r)) = circle_through(start, mid, end) else {
        return vec![start, mid, end];
    };
    let ang = |p: Point| (p.y - c.y).atan2(p.x - c.x);
    let tau = std::f64::consts::TAU;
    let (a0, am, a1) = (ang(start), ang(mid), ang(end));
    let ccw = |f: f64, t: f64| (t - f).rem_euclid(tau);
    let mut span = if ccw(a0, am) <= ccw(a0, a1) {
        ccw(a0, a1)
    } else {
        -ccw(a1, a0)
    };
    if start.approx_eq(end, 1e-12) {
        span = if ccw(a0, am) <= std::f64::consts::PI {
            tau
        } else {
            -tau
        };
    }
    let n = n.max(2);
    (0..=n)
        .map(|i| {
            let a = a0 + span * i as f64 / n as f64;
            Point::new(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// A ring flattened to points (arcs sampled).
pub fn flatten_ring(ring: &[PolyItem]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for it in ring {
        match it {
            PolyItem::Point { at } => out.push(*at),
            PolyItem::Arc { start, mid, end } => {
                let pts = arc_points(*start, *mid, *end, ARC_STEPS);
                let skip = usize::from(out.last().is_some_and(|l| l.approx_eq(*start, 1e-9)));
                out.extend(pts.into_iter().skip(skip));
            }
        }
    }
    out
}

fn seg_dist(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    if l2 <= 0.0 {
        return p.dist(a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
    p.dist(Point::new(a.x + t * dx, a.y + t * dy))
}

/// Even-odd point in polygon over all rings.
fn inside_rings(p: Point, rings: &[Vec<Point>]) -> bool {
    let mut inside = false;
    for r in rings {
        let n = r.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let (a, b) = (r[i], r[j]);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

impl CopperShape {
    /// Whether `p` is on the copper, within `tol`.
    pub fn contains(&self, p: Point, tol: f64) -> bool {
        match self {
            CopperShape::Segment { a, b, width } => seg_dist(p, *a, *b) <= width / 2.0 + tol,
            CopperShape::Arc {
                start,
                mid,
                end,
                width,
            } => arc_points(*start, *mid, *end, ARC_STEPS)
                .windows(2)
                .any(|w| seg_dist(p, w[0], w[1]) <= width / 2.0 + tol),
            CopperShape::Disc { center, radius } => p.dist(*center) <= radius + tol,
            CopperShape::Area { rings } => {
                let flat: Vec<Vec<Point>> = rings.iter().map(|r| flatten_ring(r)).collect();
                if inside_rings(p, &flat) {
                    return true;
                }
                tol > 0.0
                    && flat.iter().any(|r| {
                        r.iter()
                            .zip(r.iter().cycle().skip(1))
                            .any(|(a, b)| seg_dist(p, *a, *b) <= tol)
                    })
            }
        }
    }

    pub fn bbox(&self) -> Option<BBox> {
        let grow = |b: BBox, d: f64| BBox {
            min: Point::new(b.min.x - d, b.min.y - d),
            max: Point::new(b.max.x + d, b.max.y + d),
        };
        match self {
            CopperShape::Segment { a, b, width } => {
                BBox::from_points([*a, *b]).map(|x| grow(x, width / 2.0))
            }
            CopperShape::Arc {
                start,
                mid,
                end,
                width,
            } => Some(grow(crate::geom::arc_bbox(*start, *mid, *end), width / 2.0)),
            CopperShape::Disc { center, radius } => Some(grow(BBox::from_point(*center), *radius)),
            CopperShape::Area { rings } => {
                BBox::from_points(rings.iter().flat_map(|r| flatten_ring(r)))
            }
        }
    }
}

impl CopperItem {
    pub fn contains(&self, p: Point, tol: f64) -> bool {
        self.shapes.iter().any(|s| s.contains(p, tol))
    }

    pub fn bbox(&self) -> Option<BBox> {
        self.shapes
            .iter()
            .filter_map(CopperShape::bbox)
            .reduce(|a, b| a.union(&b))
    }
}

/// Copper layers top to bottom: `F.Cu`, `In1.Cu`, ... , `B.Cu`.
pub fn stack_order(layers: &[String]) -> Vec<String> {
    let key = |n: &str| -> i64 {
        match n {
            "F.Cu" => 0,
            "B.Cu" => i64::MAX,
            _ => n
                .strip_prefix("In")
                .and_then(|s| s.strip_suffix(".Cu"))
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(i64::MAX - 1),
        }
    };
    let mut v: Vec<String> = layers
        .iter()
        .filter(|l| l.ends_with(".Cu"))
        .cloned()
        .collect();
    v.sort_by_key(|l| key(l));
    v.dedup();
    v
}

/// Whether a pad's layer list names `layer` (with KiCad's wildcards).
fn pad_lists(pad: &Pad, layer: &str) -> bool {
    pad.layers.iter().any(|l| {
        l == layer
            || (l == "*.Cu" && layer.ends_with(".Cu"))
            || (l == "F&B.Cu" && (layer == "F.Cu" || layer == "B.Cu"))
    })
}

/// A shape transformed from a pad's frame to the board.
fn place_shape(s: &EdgeShape, pad: &Pad) -> EdgeShape {
    let tf = |p: Point| pad.position + p.rotate_kicad(pad.rotation);
    match s {
        EdgeShape::Line { start, end } => EdgeShape::Line {
            start: tf(*start),
            end: tf(*end),
        },
        EdgeShape::Arc { start, mid, end } => EdgeShape::Arc {
            start: tf(*start),
            mid: tf(*mid),
            end: tf(*end),
        },
        EdgeShape::Circle { center, radius } => EdgeShape::Circle {
            center: tf(*center),
            radius: *radius,
        },
        EdgeShape::Rect { start, end } => EdgeShape::Poly {
            items: [
                *start,
                Point::new(end.x, start.y),
                *end,
                Point::new(start.x, end.y),
            ]
            .into_iter()
            .map(|p| PolyItem::Point { at: tf(p) })
            .collect(),
        },
        EdgeShape::Poly { items } => EdgeShape::Poly {
            items: items
                .iter()
                .map(|it| match it {
                    PolyItem::Point { at } => PolyItem::Point { at: tf(*at) },
                    PolyItem::Arc { start, mid, end } => PolyItem::Arc {
                        start: tf(*start),
                        mid: tf(*mid),
                        end: tf(*end),
                    },
                })
                .collect(),
        },
        EdgeShape::Curve { points } => EdgeShape::Curve {
            points: points.map(tf),
        },
    }
}

/// Copper of a graphic shape drawn with `width` and optionally filled.
pub fn graphic_shapes(s: &EdgeShape, width: f64, filled: bool) -> Vec<CopperShape> {
    let mut out = Vec::new();
    let outline_pts: Vec<PolyItem> = match s {
        EdgeShape::Line { start, end } => {
            return vec![CopperShape::Segment {
                a: *start,
                b: *end,
                width,
            }]
        }
        EdgeShape::Arc { start, mid, end } => {
            return vec![CopperShape::Arc {
                start: *start,
                mid: *mid,
                end: *end,
                width,
            }]
        }
        EdgeShape::Circle { center, radius } => {
            if filled {
                return vec![CopperShape::Disc {
                    center: *center,
                    radius: radius + width / 2.0,
                }];
            }
            // A ring: outer and inner circle, even-odd.
            let mut rings = vec![circle_ring(*center, radius + width / 2.0)];
            if radius - width / 2.0 > 0.0 {
                rings.push(circle_ring(*center, radius - width / 2.0));
            }
            return vec![CopperShape::Area { rings }];
        }
        EdgeShape::Rect { start, end } => [
            *start,
            Point::new(end.x, start.y),
            *end,
            Point::new(start.x, end.y),
        ]
        .into_iter()
        .map(|at| PolyItem::Point { at })
        .collect(),
        EdgeShape::Poly { items } => items.clone(),
        EdgeShape::Curve { points } => {
            // Flattened Bezier stroke.
            let [a, b, c, d] = *points;
            let n = 24;
            let pts: Vec<Point> = (0..=n)
                .map(|i| {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    Point::new(
                        w[0] * a.x + w[1] * b.x + w[2] * c.x + w[3] * d.x,
                        w[0] * a.y + w[1] * b.y + w[2] * c.y + w[3] * d.y,
                    )
                })
                .collect();
            return pts
                .windows(2)
                .map(|w| CopperShape::Segment {
                    a: w[0],
                    b: w[1],
                    width,
                })
                .collect();
        }
    };
    if filled {
        out.push(CopperShape::Area {
            rings: vec![outline_pts.clone()],
        });
    }
    if width > 0.0 {
        // The outline stroked with round joins: one segment or arc per edge.
        let mut prev: Option<Point> = None;
        let mut first: Option<Point> = None;
        for it in &outline_pts {
            match it {
                PolyItem::Point { at } => {
                    if let Some(p) = prev {
                        out.push(CopperShape::Segment {
                            a: p,
                            b: *at,
                            width,
                        });
                    }
                    first.get_or_insert(*at);
                    prev = Some(*at);
                }
                PolyItem::Arc { start, mid, end } => {
                    if let Some(p) = prev {
                        if !p.approx_eq(*start, 1e-9) {
                            out.push(CopperShape::Segment {
                                a: p,
                                b: *start,
                                width,
                            });
                        }
                    }
                    first.get_or_insert(*start);
                    out.push(CopperShape::Arc {
                        start: *start,
                        mid: *mid,
                        end: *end,
                        width,
                    });
                    prev = Some(*end);
                }
            }
        }
        if let (Some(p), Some(f)) = (prev, first) {
            if !p.approx_eq(f, 1e-9) {
                out.push(CopperShape::Segment { a: p, b: f, width });
            }
        }
    }
    out
}

/// Ring of a rectangle `w` x `h` centred at the origin with rounded corners
/// of radius `r` and chamfers of size `c` at the named corners.
fn rect_ring(w: f64, h: f64, r: f64, c: f64, chamfered: &[String]) -> Vec<PolyItem> {
    let (hw, hh) = (w / 2.0, h / 2.0);
    let r = r.clamp(0.0, hw.min(hh));
    let c = c.clamp(0.0, w.min(h) / 2.0);
    let ch = |name: &str| c > 0.0 && chamfered.iter().any(|n| n == name);
    let mut out = Vec::new();
    let pt = |x: f64, y: f64| PolyItem::Point {
        at: Point::new(x, y),
    };
    // Corners clockwise on screen (Y down): top-left, top-right,
    // bottom-right, bottom-left. Each corner: (corner, x-dir, y-dir).
    let corners = [
        ("top_left", Point::new(-hw, -hh), 1.0, 1.0),
        ("top_right", Point::new(hw, -hh), -1.0, 1.0),
        ("bottom_right", Point::new(hw, hh), -1.0, -1.0),
        ("bottom_left", Point::new(-hw, hh), 1.0, -1.0),
    ];
    for (i, (name, p, sx, sy)) in corners.iter().enumerate() {
        // Entering along the previous edge, leaving along the next. For
        // even corners (TL, BR) we enter vertically; for odd horizontally.
        let vertical_in = i % 2 == 0;
        if ch(name) {
            let a = if vertical_in {
                Point::new(p.x, p.y + sy * c)
            } else {
                Point::new(p.x + sx * c, p.y)
            };
            let b = if vertical_in {
                Point::new(p.x + sx * c, p.y)
            } else {
                Point::new(p.x, p.y + sy * c)
            };
            out.push(pt(a.x, a.y));
            out.push(pt(b.x, b.y));
        } else if r > 0.0 {
            let a = if vertical_in {
                Point::new(p.x, p.y + sy * r)
            } else {
                Point::new(p.x + sx * r, p.y)
            };
            let b = if vertical_in {
                Point::new(p.x + sx * r, p.y)
            } else {
                Point::new(p.x, p.y + sy * r)
            };
            let k = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
            let mid = Point::new(p.x + sx * r * k, p.y + sy * r * k);
            out.push(PolyItem::Arc {
                start: a,
                mid,
                end: b,
            });
        } else {
            out.push(pt(p.x, p.y));
        }
    }
    out
}

fn rotate_items(items: Vec<PolyItem>, pad: &Pad) -> Vec<PolyItem> {
    match place_shape(&EdgeShape::Poly { items }, pad) {
        EdgeShape::Poly { items } => items,
        _ => Vec::new(),
    }
}

/// The copper shapes of a pad on a layer it is on (no layer test).
pub fn pad_shapes(pad: &Pad) -> Vec<CopperShape> {
    let (w, h) = (pad.size.w, pad.size.h);
    let tf = |p: Point| pad.position + p.rotate_kicad(pad.rotation);
    let base = |shape: &str| -> Vec<CopperShape> {
        match shape {
            "circle" => vec![CopperShape::Disc {
                center: pad.position,
                radius: w / 2.0,
            }],
            "oval" => {
                let d = (w - h).abs() / 2.0;
                let (a, b) = if w >= h {
                    (Point::new(-d, 0.0), Point::new(d, 0.0))
                } else {
                    (Point::new(0.0, -d), Point::new(0.0, d))
                };
                if d <= 0.0 {
                    vec![CopperShape::Disc {
                        center: pad.position,
                        radius: w / 2.0,
                    }]
                } else {
                    vec![CopperShape::Segment {
                        a: tf(a),
                        b: tf(b),
                        width: w.min(h),
                    }]
                }
            }
            "roundrect" => {
                let r = pad.roundrect_rratio.unwrap_or(0.25) * w.min(h);
                let c = pad.chamfer_ratio.unwrap_or(0.0) * w.min(h);
                vec![CopperShape::Area {
                    rings: vec![rotate_items(rect_ring(w, h, r, c, &pad.chamfer), pad)],
                }]
            }
            "chamfered_rect" => {
                let c = pad.chamfer_ratio.unwrap_or(0.0) * w.min(h);
                vec![CopperShape::Area {
                    rings: vec![rotate_items(rect_ring(w, h, 0.0, c, &pad.chamfer), pad)],
                }]
            }
            "trapezoid" => {
                // KiCad's trapezoid: `(rect_delta dx dy)`; dx narrows the
                // left/right edges along Y, dy the top/bottom along X.
                let (dx, dy) = pad
                    .rect_delta
                    .map_or((0.0, 0.0), |d| (d.w / 2.0, d.h / 2.0));
                let (hw, hh) = (w / 2.0, h / 2.0);
                let pts = [
                    Point::new(-hw - dy, hh + dx),
                    Point::new(hw + dy, hh - dx),
                    Point::new(hw - dy, -hh + dx),
                    Point::new(-hw + dy, -hh - dx),
                ];
                vec![CopperShape::Area {
                    rings: vec![pts
                        .into_iter()
                        .map(|p| PolyItem::Point { at: tf(p) })
                        .collect()],
                }]
            }
            _ => {
                let c = pad.chamfer_ratio.unwrap_or(0.0) * w.min(h);
                vec![CopperShape::Area {
                    rings: vec![rotate_items(rect_ring(w, h, 0.0, c, &pad.chamfer), pad)],
                }]
            }
        }
    };
    if pad.shape == "custom" {
        let mut out = base(if pad.anchor == "circle" {
            "circle"
        } else {
            "rect"
        });
        for p in &pad.primitives {
            out.extend(graphic_shapes(
                &place_shape(&p.shape, pad),
                p.width,
                p.filled,
            ));
        }
        out
    } else {
        base(&pad.shape)
    }
}

impl Board {
    /// The artwork of `layer`, when the source describes it as such.
    pub fn art(&self, layer: &str) -> Option<&[CopperItem]> {
        self.art
            .iter()
            .find(|a| a.layer == layer)
            .map(|a| a.items.as_slice())
    }

    /// Copper layer names of the board, top to bottom.
    pub fn copper_layers(&self) -> Vec<String> {
        stack_order(
            &self
                .layers
                .iter()
                .map(|l| l.name.clone())
                .collect::<Vec<_>>(),
        )
    }

    /// All copper on `layer`: zones first, then graphics, tracks, pads and
    /// vias (the order KiCad plots them in does not matter for a union).
    pub fn copper(&self, layer: &str) -> Vec<CopperItem> {
        if let Some(a) = self.art(layer) {
            return a.to_vec();
        }
        let stack = self.copper_layers();
        let idx = |l: &str| stack.iter().position(|s| s == l);
        let Some(li) = idx(layer) else {
            return Vec::new();
        };
        let outer = li == 0 || li + 1 == stack.len();
        let mut out = Vec::new();
        for z in self.zones.iter().filter(|z| z.layer == layer) {
            out.push(CopperItem {
                kind: CopperKind::Zone,
                net: z.net.clone(),
                shapes: vec![CopperShape::Area {
                    rings: z.polygons.clone(),
                }],
                owner: None,
            });
        }
        for g in self.copper_graphics.iter().filter(|g| g.layer == layer) {
            out.push(CopperItem {
                kind: CopperKind::Graphic,
                net: g.net.clone(),
                shapes: graphic_shapes(&g.shape, g.width, g.filled),
                owner: g.footprint.clone(),
            });
        }
        for t in self.tracks.iter().filter(|t| t.layer == layer) {
            let shape = match t.mid {
                Some(mid) => CopperShape::Arc {
                    start: t.start,
                    mid,
                    end: t.end,
                    width: t.width,
                },
                None => CopperShape::Segment {
                    a: t.start,
                    b: t.end,
                    width: t.width,
                },
            };
            out.push(CopperItem {
                kind: CopperKind::Track,
                net: t.net.clone(),
                shapes: vec![shape],
                owner: None,
            });
        }
        // Connectivity of a flash on an inner layer (for remove_unused_layers):
        // the non-pad copper of each net with its box, built once.
        let mut by_net: HashMap<&str, Vec<(usize, BBox)>> = HashMap::new();
        for (i, it) in out.iter().enumerate() {
            if let (Some(n), Some(b)) = (it.net.as_deref(), it.bbox()) {
                by_net.entry(n).or_default().push((i, b));
            }
        }
        let reach = |net: &Option<String>, at: Point, r: f64, skip_via: Option<usize>| -> bool {
            let Some(net) = net else { return false };
            let r = r + 1e-3;
            let near = |b: &BBox| {
                at.x >= b.min.x - r
                    && at.x <= b.max.x + r
                    && at.y >= b.min.y - r
                    && at.y <= b.max.y + r
            };
            by_net.get(net.as_str()).is_some_and(|v| {
                v.iter()
                    .any(|(i, b)| near(b) && out[*i].shapes.iter().any(|s| s.contains(at, r)))
            }) || self.vias.iter().enumerate().any(|(i, v)| {
                Some(i) != skip_via
                    && v.net.as_deref() == Some(net.as_str())
                    && v.position.dist(at) <= r + v.size / 2.0
                    && via_spans(v, &stack, li)
            })
        };
        let mut pads = Vec::new();
        for fp in &self.footprints {
            for pad in &fp.pads {
                if pad.size.w <= 0.0 || !pad_lists(pad, layer) {
                    continue;
                }
                if pad.kind == PadType::NpThruHole {
                    let drill = pad.drill.map_or(0.0, |d| d.shape.tool_diameter());
                    if pad.size.w.min(pad.size.h) <= drill + 1e-6 {
                        continue;
                    }
                }
                // KiCad drops unconnected flashes on the layers it may
                // remove; the outer layers stay with `keep_end_layers`.
                if pad.remove_unused_layers
                    && pad.layers.iter().any(|l| l == "*.Cu")
                    && !(outer && pad.keep_end_layers)
                    && !reach(
                        &pad.net,
                        pad.position,
                        pad.size.w.min(pad.size.h) / 2.0,
                        None,
                    )
                {
                    continue;
                }
                let owner = fp
                    .reference
                    .as_deref()
                    .map(|r| format!("{r}:{}", pad.number));
                pads.push(CopperItem {
                    kind: CopperKind::Pad,
                    net: pad.net.clone(),
                    shapes: pad_shapes(pad),
                    owner,
                });
            }
        }
        let mut vias = Vec::new();
        for (i, v) in self.vias.iter().enumerate() {
            if !via_spans(v, &stack, li) {
                continue;
            }
            let end = v.layers.iter().any(|l| l == layer);
            if v.remove_unused_layers
                && !(end && v.keep_end_layers)
                && !reach(&v.net, v.position, v.size / 2.0, Some(i))
            {
                continue;
            }
            vias.push(CopperItem {
                kind: CopperKind::Via,
                net: v.net.clone(),
                shapes: vec![CopperShape::Disc {
                    center: v.position,
                    radius: v.size / 2.0,
                }],
                owner: None,
            });
        }
        out.extend(pads);
        out.extend(vias);
        out
    }

    /// Net names in file order, without the unnamed net.
    pub fn net_names(&self) -> &[String] {
        &self.nets
    }

    /// Pads, tracks, vias and zone fills per net.
    pub fn net_stats(&self) -> BTreeMap<String, NetStat> {
        let mut m: BTreeMap<String, NetStat> = self
            .nets
            .iter()
            .map(|n| (n.clone(), NetStat::default()))
            .collect();
        let mut add = |n: &Option<String>, f: fn(&mut NetStat)| {
            if let Some(n) = n {
                f(m.entry(n.clone()).or_default());
            }
        };
        for fp in &self.footprints {
            for p in &fp.pads {
                add(&p.net, |s| s.pads += 1);
            }
        }
        for t in &self.tracks {
            add(&t.net, |s| s.tracks += 1);
        }
        for v in &self.vias {
            add(&v.net, |s| s.vias += 1);
        }
        let mut seen: HashMap<(String, String), ()> = HashMap::new();
        for z in &self.zones {
            if let Some(n) = &z.net {
                if seen.insert((n.clone(), z.layer.clone()), ()).is_none() {
                    add(&z.net, |s| s.zones += 1);
                }
            }
        }
        m
    }
}

/// Whether a via has copper on stack index `li`.
fn via_spans(v: &crate::model::Via, stack: &[String], li: usize) -> bool {
    let pos: Vec<usize> = v
        .layers
        .iter()
        .filter_map(|l| stack.iter().position(|s| s == l))
        .collect();
    match (pos.iter().min(), pos.iter().max()) {
        (Some(a), Some(b)) => *a <= li && li <= *b,
        _ => false,
    }
}

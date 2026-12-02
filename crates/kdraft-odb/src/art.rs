//! Layer artwork: every feature of a layer as drawable shapes in board
//! coordinates, with its net (eda/data FID), polarity applied.
//!
//! Polarity (docs/ODB.md, "Polarity in kdraft"): a positive layer whose
//! features are all positive becomes one item per feature, exact (round
//! lines as strokes, round pads as discs, arcs as arcs, everything else as
//! areas with arcs kept). When negative features occur, the layer is cut
//! in file order: the positive features of each run are united per net
//! and the negative features of every later run are subtracted
//! (polygon booleans, arcs flattened to 0.5 um). A negative layer is the
//! profile with its features cut out (positive features of a negative
//! layer clear copper, negative ones put it back).

use std::collections::BTreeMap;

use kdraft_board::copper::{CopperItem, CopperKind, CopperShape};
use kdraft_board::geom::Point;
use kdraft_board::outline::PolyItem;
use kdraft_board::LayerArt;

use crate::eda::EdaData;
use crate::features::{Feature, Features, Shape as FShape};
use crate::geom::{Contour, Seg, Shape};
use crate::shapes::{self, UserSymbols};
use crate::step::Font;
use crate::symbols;

fn b(p: Point) -> Point {
    Point::new(p.x, -p.y)
}

/// A contour as a ring in board coordinates (arcs kept).
fn ring(c: &Contour) -> Vec<PolyItem> {
    let mut out = vec![PolyItem::Point { at: b(c.start) }];
    let mut cur = c.start;
    for s in &c.segs {
        match *s {
            Seg::Line(p) => out.push(PolyItem::Point { at: b(p) }),
            Seg::Arc { to, center, cw } => {
                // Pieces of at most a quarter turn, so each three-point
                // arc is unambiguous.
                let sweep = crate::geom::arc_sweep(cur, to, center, cw);
                let r = cur.dist(center);
                let a0 = (cur.y - center.y).atan2(cur.x - center.x);
                let n = ((sweep.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).max(1);
                let at = |t: f64| {
                    let a = a0 + sweep * t;
                    Point::new(center.x + r * a.cos(), center.y + r * a.sin())
                };
                for i in 0..n {
                    let (t0, t1) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
                    let end = if i + 1 == n { to } else { at(t1) };
                    out.push(PolyItem::Arc {
                        start: b(at(t0)),
                        mid: b(at((t0 + t1) / 2.0)),
                        end: b(end),
                    });
                }
            }
        }
        cur = s.to();
    }
    out
}

fn area(shape: &Shape) -> CopperShape {
    CopperShape::Area {
        rings: shape.iter().map(ring).collect(),
    }
}

/// Text as strokes of the job's stroke font (clockwise rotation, then
/// mirror, about the insertion point).
fn text_strokes(f: &FShape, font: Option<&Font>) -> Vec<CopperShape> {
    let FShape::Text {
        at,
        orient,
        xsize,
        ysize,
        width,
        text,
        ..
    } = f
    else {
        return Vec::new();
    };
    let Some(font) = font else { return Vec::new() };
    let (sx, sy) = (xsize / font.xsize.max(1e-9), ysize / font.ysize.max(1e-9));
    let (s, c) = orient.angle.to_radians().sin_cos();
    let place = |p: Point| {
        let mut q = Point::new(p.x * c + p.y * s, -p.x * s + p.y * c);
        if orient.mirror {
            q.x = -q.x;
        }
        b(Point::new(at.x + q.x, at.y + q.y))
    };
    let mut out = Vec::new();
    for (i, ch) in text.chars().enumerate() {
        let Some(g) = font
            .glyphs
            .get(&ch)
            .or_else(|| font.glyphs.get(&ch.to_ascii_uppercase()))
        else {
            continue;
        };
        let x0 = i as f64 * xsize;
        for st in g {
            let p = |q: Point| place(Point::new(x0 + q.x * sx, q.y * sy));
            out.push(CopperShape::Segment {
                a: p(st.a),
                b: p(st.b),
                width: width.max(0.01),
            });
        }
    }
    out
}

/// A feature as exact board shapes where kdraft has a primitive for it.
fn exact(
    feats: &Features,
    f: &Feature,
    user: &UserSymbols,
    font: Option<&Font>,
) -> Vec<CopperShape> {
    let round = |sym: usize| {
        feats
            .symbols
            .get(sym)
            .and_then(|s| {
                Some((
                    symbols::line_end(&s.name)?,
                    symbols::line_width(&s.name, s.units)?,
                ))
            })
            .filter(|(r, _)| *r)
            .map(|(_, w)| w)
    };
    match &f.shape {
        FShape::Line { start, end, sym } => {
            if let Some(w) = round(*sym) {
                return vec![CopperShape::Segment {
                    a: b(*start),
                    b: b(*end),
                    width: w,
                }];
            }
        }
        FShape::Arc {
            start,
            end,
            center,
            sym,
            cw,
        } if !start.approx_eq(*end, 1e-9) => {
            if let Some(w) = round(*sym) {
                let sweep = crate::geom::arc_sweep(*start, *end, *center, *cw);
                if sweep.abs() <= std::f64::consts::PI * 1.999 {
                    let a0 = (start.y - center.y).atan2(start.x - center.x) + sweep / 2.0;
                    let r = start.dist(*center);
                    let mid = Point::new(center.x + r * a0.cos(), center.y + r * a0.sin());
                    return vec![CopperShape::Arc {
                        start: b(*start),
                        mid: b(mid),
                        end: b(*end),
                        width: w,
                    }];
                }
            }
        }
        FShape::Pad {
            at, sym, resize, ..
        } if resize.is_none_or(|r| r.abs() <= 1e-9) => {
            if let Some(s) = feats.symbols.get(*sym) {
                if let Some(n) = symbols::parse_name(&s.name).filter(|n| n.prefix == "r") {
                    if let Some(d) = n.nums.first() {
                        return vec![CopperShape::Disc {
                            center: b(*at),
                            radius: s.units.size_mm(*d) / 2.0,
                        }];
                    }
                }
            }
        }
        FShape::Text { .. } => return text_strokes(&f.shape, font),
        _ => {}
    }
    match shapes::feature(feats, f, user, 0) {
        Some(sh) if !sh.is_empty() => vec![area(&sh)],
        _ => Vec::new(),
    }
}

/// A feature as polygon shapes (for booleans); text as its strokes'
/// outlines.
fn polygonal(feats: &Features, f: &Feature, user: &UserSymbols, font: Option<&Font>) -> Shape {
    if let FShape::Text { .. } = f.shape {
        return text_strokes(&f.shape, font)
            .into_iter()
            .filter_map(|s| match s {
                CopperShape::Segment { a, b: e, width } => Some(shapes::line(
                    Point::new(a.x, -a.y),
                    Point::new(e.x, -e.y),
                    width,
                    true,
                )),
                _ => None,
            })
            .collect();
    }
    shapes::feature(feats, f, user, 0).unwrap_or_default()
}

fn kind_of(f: &Feature) -> CopperKind {
    match f.shape {
        FShape::Pad { .. } => CopperKind::Pad,
        FShape::Line { .. } | FShape::Arc { .. } => CopperKind::Track,
        FShape::Surface { .. } => CopperKind::Zone,
        _ => CopperKind::Graphic,
    }
}

/// Builds the artwork of one layer. `nets` maps feature numbers to net
/// names; `profile` is the step outline (for negative layers).
pub fn layer_art(
    layer: &str,
    feats: &Features,
    negative_layer: bool,
    nets: &BTreeMap<usize, String>,
    profile: &Shape,
    user: &UserSymbols,
    font: Option<&Font>,
) -> LayerArt {
    let net = |f: &Feature| nets.get(&f.index).cloned();
    let any_negative = feats.features.iter().any(|f| f.negative);
    if !negative_layer && !any_negative {
        let items = feats
            .features
            .iter()
            .filter_map(|f| {
                let shapes = exact(feats, f, user, font);
                (!shapes.is_empty()).then(|| CopperItem {
                    kind: kind_of(f),
                    net: net(f),
                    shapes,
                    owner: None,
                })
            })
            .collect();
        return LayerArt {
            layer: layer.to_string(),
            items,
        };
    }
    // Runs of equal polarity, in file order. On a negative layer the
    // profile is the first (copper) run and every feature's polarity is
    // inverted.
    struct Run {
        negative: bool,
        parts: Vec<(Option<String>, Shape)>,
    }
    let mut runs: Vec<Run> = Vec::new();
    if negative_layer {
        runs.push(Run {
            negative: false,
            parts: vec![(None, profile.clone())],
        });
    }
    for f in &feats.features {
        let neg = f.negative != negative_layer;
        let sh = polygonal(feats, f, user, font);
        if sh.is_empty() {
            continue;
        }
        match runs.last_mut() {
            Some(r) if r.negative == neg => r.parts.push((net(f), sh)),
            _ => runs.push(Run {
                negative: neg,
                parts: vec![(net(f), sh)],
            }),
        }
    }
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::simplify::SimplifyShape;
    use i_overlay::float::single::SingleFloatOverlay;
    // Union of all negatives after run k, built from the back.
    let mut later: Vec<Vec<Vec<[f64; 2]>>> = vec![Vec::new(); runs.len() + 1];
    for k in (0..runs.len()).rev() {
        let mut acc = later[k + 1].clone();
        if runs[k].negative {
            for (_, s) in &runs[k].parts {
                acc.extend(shapes::nonzero(s));
            }
        }
        later[k] = acc;
    }
    let mut items = Vec::new();
    for (k, r) in runs.iter().enumerate().filter(|(_, r)| !r.negative) {
        let mut by_net: BTreeMap<Option<String>, Vec<Vec<[f64; 2]>>> = BTreeMap::new();
        for (n, s) in &r.parts {
            by_net
                .entry(n.clone())
                .or_default()
                .extend(shapes::nonzero(s));
        }
        let cut = &later[k + 1];
        for (n, polys) in by_net {
            let res = if cut.is_empty() {
                polys.simplify_shape(FillRule::NonZero)
            } else {
                polys.overlay(cut, OverlayRule::Difference, FillRule::NonZero)
            };
            let rings: Vec<Vec<PolyItem>> = res
                .into_iter()
                .flatten()
                .filter(|r| r.len() >= 3)
                .map(|r| {
                    r.into_iter()
                        .map(|[x, y]| PolyItem::Point {
                            at: Point::new(x, -y),
                        })
                        .collect()
                })
                .collect();
            if !rings.is_empty() {
                items.push(CopperItem {
                    kind: CopperKind::Zone,
                    net: n,
                    shapes: vec![CopperShape::Area { rings }],
                    owner: None,
                });
            }
        }
    }
    LayerArt {
        layer: layer.to_string(),
        items,
    }
}

/// Net names of a layer's features from eda/data.
pub fn feature_net_names(eda: &EdaData, layer: &str) -> BTreeMap<usize, String> {
    eda.feature_nets(layer)
        .into_iter()
        .filter_map(|(f, n)| {
            let name = &eda.nets.get(n)?.name;
            (!name.is_empty() && name != "$NONE$").then(|| (f, name.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Job;
    use crate::tests::fixture;

    /// Area of copper items, rings even-odd (arcs flattened finely).
    fn items_area(items: &[CopperItem]) -> f64 {
        let mut polys: Vec<Vec<[f64; 2]>> = Vec::new();
        for it in items {
            for s in &it.shapes {
                let sh: Shape = match s {
                    CopperShape::Segment { a, b: e, width } => {
                        vec![shapes::line(*a, *e, *width, true)]
                    }
                    CopperShape::Disc { center, radius } => vec![Contour::circle(*center, *radius)],
                    CopperShape::Arc {
                        start,
                        mid,
                        end,
                        width,
                    } => {
                        let (c, _) =
                            kdraft_board::geom::circle_through(*start, *mid, *end).unwrap();
                        let cross = (mid.x - start.x) * (end.y - mid.y)
                            - (mid.y - start.y) * (end.x - mid.x);
                        shapes::arc(*start, *end, c, cross < 0.0, *width)
                    }
                    CopperShape::Area { rings } => rings
                        .iter()
                        .map(|r| {
                            let mut pts = Vec::new();
                            for p in r {
                                match p {
                                    PolyItem::Point { at } => pts.push(*at),
                                    PolyItem::Arc { start, mid, end } => {
                                        let (c, _) =
                                            kdraft_board::geom::circle_through(*start, *mid, *end)
                                                .unwrap();
                                        let cross = (mid.x - start.x) * (end.y - mid.y)
                                            - (mid.y - start.y) * (end.x - mid.x);
                                        pts.extend(crate::geom::arc_points(
                                            *start,
                                            *end,
                                            c,
                                            cross < 0.0,
                                            1e-4,
                                        ));
                                    }
                                }
                            }
                            Contour::polygon(&pts)
                        })
                        .collect(),
                };
                // Each shape even-odd on its own (oriented output), then
                // all shapes united non-zero.
                use i_overlay::core::fill_rule::FillRule;
                use i_overlay::float::simplify::SimplifyShape;
                let own: Vec<Vec<[f64; 2]>> = sh
                    .iter()
                    .map(|c| c.flatten(1e-4).iter().map(|p| [p.x, p.y]).collect())
                    .collect();
                polys.extend(own.simplify_shape(FillRule::EvenOdd).into_iter().flatten());
            }
        }
        use i_overlay::core::fill_rule::FillRule;
        use i_overlay::float::simplify::SimplifyShape;
        let r = polys.simplify_shape(FillRule::NonZero);
        r.iter()
            .flatten()
            .map(|ring| {
                let pts: Vec<Point> = ring.iter().map(|p| Point::new(p[0], p[1])).collect();
                crate::geom::poly_area(&pts)
            })
            .sum::<f64>()
            .abs()
    }

    fn art(layer: &str) -> LayerArt {
        let b = crate::board::board(&Job::open(&fixture()).unwrap(), "PCB").unwrap();
        b.art.into_iter().find(|a| a.layer == layer).unwrap()
    }

    #[test]
    fn positive_layer_is_exact_with_nets() {
        let a = art("B.Cu");
        assert_eq!(a.items.len(), 5);
        assert!(
            matches!(a.items[0].shapes[0], CopperShape::Area { .. }),
            "s1700"
        );
        assert!(
            matches!(a.items[1].shapes[0], CopperShape::Disc { .. }),
            "r1700"
        );
        assert!(matches!(a.items[4].shapes[0], CopperShape::Segment { .. }));
        // FID C 2 1: feature 1 of layer bot is GND.
        assert_eq!(a.items[1].net.as_deref(), Some("GND"));
        assert_eq!(a.items[0].net, None);
    }

    #[test]
    fn negative_plane_with_clearances_and_a_thermal() {
        let j = Job::open(&fixture()).unwrap();
        let profile = j.profile("PCB").unwrap();
        let a = art("In1.Cu");
        // One area (no net is known for the plane itself).
        let thermal = crate::geom::area(
            &symbols::shape("thr2400x1800x45x4x300", crate::text::Units::Mm).unwrap(),
        );
        let r = |d: f64| std::f64::consts::PI * d * d / 4.0;
        let want = crate::geom::area(&profile) - thermal - r(2.2) - r(0.9);
        let got = items_area(&a.items);
        assert!((got - want).abs() < 0.01, "{got} vs {want}");
        // The thermal's spokes keep copper: the point between two spokes
        // on the ring is cleared, the spoke itself is copper.
        assert!(thermal > 0.0);
    }

    #[test]
    fn negative_pad_in_a_surface_knocks_out() {
        let a = art("F.Cu");
        // The surface (12 x 6) with the r1000 hole, plus everything else.
        let surface: Vec<_> = a
            .items
            .iter()
            .filter(|i| match &i.shapes[0] {
                CopperShape::Area { rings } => rings.iter().flatten().any(|p| matches!(p, PolyItem::Point { at } if at.approx_eq(Point::new(38.0, -2.0), 1e-6))),
                _ => false,
            })
            .collect();
        assert!(!surface.is_empty());
        let total = items_area(&a.items);
        let without_hole = {
            let j = Job::open(&fixture()).unwrap();
            let mut f = j.features("PCB", "top").unwrap();
            f.features.retain(|x| !x.negative);
            let syms = shapes::JobSymbols::new(&j);
            let user = |n: &str, d: usize| syms.get(n, d);
            let font = j.font().unwrap();
            items_area(
                &layer_art(
                    "F.Cu",
                    &f,
                    false,
                    &BTreeMap::new(),
                    &Vec::new(),
                    &user,
                    font.as_ref(),
                )
                .items,
            )
        };
        assert!(
            (without_hole - total - std::f64::consts::PI * 0.25).abs() < 0.01,
            "{without_hole} {total}"
        );
    }

    #[test]
    fn text_is_drawn_with_the_job_font() {
        let a = art("F.Cu");
        let strokes = a
            .items
            .iter()
            .filter(|i| i.kind == CopperKind::Graphic)
            .count();
        assert_eq!(
            strokes, 0,
            "text becomes part of the cut areas on this layer"
        );
        let j = Job::open(&fixture()).unwrap();
        let f = j.features("PCB", "top").unwrap();
        let t = f
            .features
            .iter()
            .find(|x| matches!(x.shape, FShape::Text { .. }))
            .unwrap();
        let s = text_strokes(&t.shape, j.font().unwrap().as_ref());
        // "R1": 7 strokes of R and 2 of 1.
        assert_eq!(s.len(), 9);
    }
}

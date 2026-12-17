//! The kdraft board model from an ODB++ step: outline from the profile,
//! holes from drill layers, footprints from components and packages,
//! stack-up from the matrix and attributes, layer names mapped to kdraft's
//! (KiCad's) names so palettes and layer roles apply.
//!
//! Coordinates: ODB++ has y up, kdraft (like KiCad) y down: y is negated.
//! Angles: ODB++ turns clockwise, KiCad counter-clockwise on screen; with
//! y negated a placement angle `r` becomes `-r`.
//!
//! Component placement (see docs/ODB.md, "Components"): package
//! coordinates are rotated clockwise by `rot`, then mirrored in x when the
//! component is on the bottom layer or flagged `M`. Checked against the
//! toeprints of the public samples (all top and bottom parts) and against
//! user board B's `.kicad_pcb` (KiCad 9 export: every footprint's angle is
//! the negated ODB++ angle on both sides).

use std::collections::BTreeMap;

use kdraft_board::geom::{normalize_deg, BBox, Point};
use kdraft_board::outline::{
    EdgePrimitive, EdgeShape, EdgeSource, Outline, PolyItem, DEFAULT_CHAIN_TOLERANCE,
};
use kdraft_board::{
    Attributes, Board, BoardHash, Drill, DrillHit, DrillShape, Footprint, FpGraphic, FpLayer,
    Layer, MountType, Origin, Pad, PadType, Side, Size, Stackup, StackupLayer, TitleBlock,
};

use crate::eda::{Component, EdaData, Outline as PkgOutline, Package};
use crate::error::R;
use crate::features::Shape;
use crate::geom::{Contour, Seg};
use crate::job::Job;
use crate::matrix::{LayerType, MatrixLayer};
use crate::step::ToolType;
use crate::symbols;
use crate::text::Units;

/// ODB++ point (mm, y up) to kdraft board coordinates (y down).
pub fn to_board(p: Point) -> Point {
    Point::new(p.x, -p.y)
}

/// Package point to ODB++ board point for a component.
pub fn place(c: &Component, bottom: bool, p: Point) -> Point {
    let (s, co) = c.rot.to_radians().sin_cos();
    // Clockwise rotation (y up).
    let mut q = Point::new(p.x * co + p.y * s, -p.x * s + p.y * co);
    if bottom || c.mirror {
        q.x = -q.x;
    }
    Point::new(c.at.x + q.x, c.at.y + q.y)
}

/// Midpoint of an arc for kdraft's three-point arcs.
fn arc_mid(start: Point, end: Point, center: Point, cw: bool) -> Point {
    let sweep = crate::geom::arc_sweep(start, end, center, cw);
    let a0 = (start.y - center.y).atan2(start.x - center.x) + sweep / 2.0;
    let r = start.dist(center);
    Point::new(center.x + r * a0.cos(), center.y + r * a0.sin())
}

/// Edge shapes of a contour in board coordinates (full circles split).
fn contour_edges(c: &Contour, f: &dyn Fn(Point) -> Point) -> Vec<EdgeShape> {
    let mut out = Vec::new();
    let mut cur = c.start;
    for s in &c.segs {
        match *s {
            Seg::Line(p) => {
                if !p.approx_eq(cur, 1e-9) {
                    out.push(EdgeShape::Line {
                        start: f(cur),
                        end: f(p),
                    });
                }
            }
            Seg::Arc { to, center, cw } => {
                if to.approx_eq(cur, 1e-9) {
                    out.push(EdgeShape::Circle {
                        center: f(center),
                        radius: cur.dist(center),
                    });
                } else {
                    out.push(EdgeShape::Arc {
                        start: f(cur),
                        mid: f(arc_mid(cur, to, center, cw)),
                        end: f(to),
                    });
                }
            }
        }
        cur = s.to();
    }
    if !cur.approx_eq(c.start, 1e-9) {
        out.push(EdgeShape::Line {
            start: f(cur),
            end: f(c.start),
        });
    }
    out
}

/// kdraft layer names for the board layers of the matrix.
pub fn layer_names(job: &Job) -> Vec<(String, String, String)> {
    // (kdraft name, ODB++ name, kind)
    let m = &job.matrix;
    let cu: Vec<&MatrixLayer> = m.copper();
    let first = cu.first().map(|l| l.row);
    let last = cu.last().map(|l| l.row);
    let top = |l: &MatrixLayer| first.is_none_or(|r| l.row < r);
    let bottom = |l: &MatrixLayer| last.is_some_and(|r| l.row > r);
    let mut out = Vec::new();
    for (i, l) in cu.iter().enumerate() {
        let name = if i == 0 {
            "F.Cu".to_string()
        } else if i + 1 == cu.len() {
            "B.Cu".to_string()
        } else {
            format!("In{i}.Cu")
        };
        let kind = match l.kind {
            LayerType::PowerGround => "power",
            LayerType::Mixed => "mixed",
            _ => "signal",
        };
        out.push((name, l.name.clone(), kind.to_string()));
    }
    // Layers without a KiCad name are numbered per kind; the prefix says
    // what they are, so palettes colour them like their KiCad kin
    // (kdraft_doc::palette::kin_of).
    let mut count: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut own = |prefix: &'static str| -> String {
        let n = count.entry(prefix).or_insert(0);
        *n += 1;
        format!("{prefix}.{n}")
    };
    for l in &m.layers {
        let upper = l.name.to_ascii_uppercase();
        let side = |f: &str, b: &str| -> Option<String> {
            if bottom(l) || upper.starts_with("B.") || upper.contains("BOT") {
                Some(b.to_string())
            } else if top(l) || upper.starts_with("F.") || upper.contains("TOP") {
                Some(f.to_string())
            } else {
                None
            }
        };
        let taken = |n: &Option<String>| {
            n.as_ref()
                .is_some_and(|n| out.iter().any(|(k, _, _)| k == n))
        };
        // Solder mask, paste and silk on an outer side take KiCad's name;
        // a second one on the same side, or one between copper layers
        // (coverlay), gets its own.
        let sided = |f: &str,
                     b: &str,
                     prefix: &'static str,
                     own: &mut dyn FnMut(&'static str) -> String| {
            let n = if top(l) || bottom(l) {
                side(f, b)
            } else {
                None
            };
            match n {
                Some(n) if !taken(&Some(n.clone())) => n,
                _ => own(prefix),
            }
        };
        let (name, kind) = match l.kind {
            LayerType::SolderMask => (sided("F.Mask", "B.Mask", "Mask", &mut own), "mask"),
            LayerType::SolderPaste => (sided("F.Paste", "B.Paste", "Paste", &mut own), "paste"),
            LayerType::SilkScreen => (sided("F.SilkS", "B.SilkS", "Silk", &mut own), "silk"),
            // Stiffeners, coverlay and bend areas of rigid-flex jobs.
            LayerType::Mask => (own("Mask"), "mask"),
            LayerType::Rout => (own("Rout"), "rout"),
            LayerType::Document => {
                // KiCad exports keep KiCad's names.
                let known = [
                    ("F.FAB", "F.Fab"),
                    ("B.FAB", "B.Fab"),
                    ("F.COURTYARD", "F.CrtYd"),
                    ("B.COURTYARD", "B.CrtYd"),
                    ("F.CRTYD", "F.CrtYd"),
                    ("B.CRTYD", "B.CrtYd"),
                    ("F.ADHESIVE", "F.Adhes"),
                    ("B.ADHESIVE", "B.Adhes"),
                    ("USER.DRAWINGS", "Dwgs.User"),
                    ("USER.COMMENTS", "Cmts.User"),
                    ("USER.ECO1", "Eco1.User"),
                    ("USER.ECO2", "Eco2.User"),
                    ("MARGIN", "Margin"),
                ];
                if upper == "EDGE.CUTS" {
                    continue;
                } else if let Some((_, k)) = known.iter().find(|(n, _)| *n == upper) {
                    (k.to_string(), "user")
                } else if let Some(n) = upper
                    .strip_prefix("USER.")
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    (format!("User.{n}"), "user")
                } else {
                    (own("Doc"), "document")
                }
            }
            _ => continue,
        };
        if !out.iter().any(|(k, _, _)| *k == name) {
            out.push((name, l.name.clone(), kind.to_string()));
        }
    }
    out
}

fn copper_thickness(units: Units, v: f64) -> f64 {
    match units {
        Units::Mm => v / 1000.0,
        // Ounces per square foot: 1 oz is 34.79 um.
        Units::Inch => v * 0.03479,
    }
}

fn stackup(job: &Job, step: &str, names: &[(String, String, String)]) -> Option<Stackup> {
    let m = &job.matrix;
    if !m.layers.iter().any(|l| l.kind == LayerType::Dielectric) {
        return None;
    }
    let first = m.copper().first().map(|l| l.row)?;
    let last = m.copper().last().map(|l| l.row)?;
    let mut layers = Vec::new();
    let mut d = 0;
    for l in m.layers.iter().filter(|l| l.board) {
        let (au, attrs) = job.layer_attrs(step, &l.name).unwrap_or_default();
        let u = au.unwrap_or(job.units());
        let thick = |k: &str| attrs.get(k).and_then(|v| crate::text::num(v));
        let kd = names
            .iter()
            .find(|(_, o, _)| *o == l.name)
            .map(|(k, _, _)| k.clone());
        let (name, kind, thickness) = match l.kind {
            k if k.is_copper() => (
                kd.unwrap_or_else(|| l.name.clone()),
                "copper".to_string(),
                thick(".copper_weight").map(|v| copper_thickness(u, v)),
            ),
            LayerType::Dielectric => {
                d += 1;
                (
                    format!("dielectric {d}"),
                    match l
                        .dielectric_type
                        .as_deref()
                        .map(str::to_ascii_lowercase)
                        .as_deref()
                    {
                        Some("core") => "core".to_string(),
                        Some("prepreg") => "prepreg".to_string(),
                        _ => "dielectric".to_string(),
                    },
                    thick(".layer_dielectric").map(|v| u.mm(v)),
                )
            }
            LayerType::SolderMask => (
                kd.unwrap_or_else(|| l.name.clone()),
                if l.row < first {
                    "Top Solder Mask"
                } else {
                    "Bottom Solder Mask"
                }
                .to_string(),
                thick(".layer_dielectric").map(|v| u.mm(v)),
            ),
            LayerType::SolderPaste if l.row < first || l.row > last => (
                kd.unwrap_or_else(|| l.name.clone()),
                if l.row < first {
                    "Top Solder Paste"
                } else {
                    "Bottom Solder Paste"
                }
                .to_string(),
                None,
            ),
            LayerType::SilkScreen if l.row < first || l.row > last => (
                kd.unwrap_or_else(|| l.name.clone()),
                if l.row < first {
                    "Top Silk Screen"
                } else {
                    "Bottom Silk Screen"
                }
                .to_string(),
                None,
            ),
            _ => continue,
        };
        layers.push(StackupLayer {
            name,
            kind,
            sublayer: 0,
            thickness,
            material: l.dielectric_name.clone(),
            epsilon_r: thick(".dielectric_constant").filter(|e| *e > 0.0),
            loss_tangent: None,
            color: None,
        });
    }
    Some(Stackup {
        layers,
        copper_finish: None,
        dielectric_constraints: None,
        edge_connector: None,
        castellated_pads: None,
        edge_plating: None,
    })
}

/// `.board_thickness`: the system attribute table (p. 210) gives
/// UNITS=MIL_MICRON with a range of 0.0 to 10.0, the attrlist example
/// (p. 97) writes 50 in a metric file, and the public Valor samples write
/// inches (0.09, 0.0547). kdraft reads the value in mils/microns as listed
/// and, when that is not a plausible board (0.1 to 12 mm) but the file's
/// main unit (inch/mm) is, in the main unit.
fn board_thickness(u: Units, v: f64) -> f64 {
    let plausible = |mm: f64| (0.1..=12.0).contains(&mm);
    let listed = u.size_mm(v);
    let main = u.mm(v);
    if !plausible(listed) && plausible(main) {
        main
    } else {
        listed
    }
}

/// A pin's outline as a pad shape: kind, size and offset of the outline's
/// centre from the pin centre (package frame).
fn pad_shape(o: &[PkgOutline], pin: Point) -> (String, Size, Point) {
    let Some(first) = o.first() else {
        return ("circle".into(), Size { w: 0.1, h: 0.1 }, Point::ORIGIN);
    };
    match first {
        PkgOutline::Circle { c, r } => (
            "circle".into(),
            Size {
                w: 2.0 * r,
                h: 2.0 * r,
            },
            *c - pin,
        ),
        PkgOutline::Square { c, half } => (
            "rect".into(),
            Size {
                w: 2.0 * half,
                h: 2.0 * half,
            },
            *c - pin,
        ),
        PkgOutline::Rect { min, w, h } => (
            "rect".into(),
            Size { w: *w, h: *h },
            Point::new(min.x + w / 2.0, min.y + h / 2.0) - pin,
        ),
        PkgOutline::Contours(cs) => {
            let b = crate::geom::bbox(cs).unwrap_or(BBox::from_point(pin));
            (
                "rect".into(),
                Size {
                    w: b.width(),
                    h: b.height(),
                },
                b.center() - pin,
            )
        }
    }
}

/// Outline shapes of a package in ODB++ package coordinates.
fn outline_contours(o: &PkgOutline) -> Vec<Contour> {
    match o {
        PkgOutline::Circle { c, r } => vec![Contour::circle(*c, *r)],
        PkgOutline::Square { c, half } => {
            vec![symbols::rect_shape(*c, 2.0 * half, 2.0 * half, None)]
        }
        PkgOutline::Rect { min, w, h } => vec![symbols::rect_shape(
            Point::new(min.x + w / 2.0, min.y + h / 2.0),
            *w,
            *h,
            None,
        )],
        PkgOutline::Contours(cs) => cs.clone(),
    }
}

fn footprint(c: &Component, pkg: Option<&Package>, eda: &EdaData, bottom: bool) -> Footprint {
    let side = if bottom { Side::Back } else { Side::Front };
    let cu = if bottom { "B.Cu" } else { "F.Cu" };
    let fab = if bottom { "B.Fab" } else { "F.Fab" };
    let rotation = normalize_deg(-c.rot);
    let net_name = |n: Option<usize>| {
        n.and_then(|i| eda.nets.get(i))
            .map(|n| n.name.clone())
            .filter(|n| !n.is_empty() && n != "$NONE$")
    };
    let mut pads = Vec::new();
    for t in &c.toeprints {
        let pin = pkg.and_then(|p| p.pins.get(t.pin));
        let (shape, size, _) = pin.map_or(
            ("circle".into(), Size { w: 0.2, h: 0.2 }, Point::ORIGIN),
            |p| pad_shape(&p.outlines, p.center),
        );
        let th = pin.is_some_and(|p| p.kind == 'T');
        let rel = Point::new(t.at.x - c.at.x, -(t.at.y - c.at.y));
        pads.push(Pad {
            number: pin.map_or_else(|| t.name.clone(), |p| p.name.clone()),
            kind: if th { PadType::ThruHole } else { PadType::Smd },
            shape,
            rel_position: rel.rotate_kicad(-rotation),
            rel_rotation: 0.0,
            position: to_board(t.at),
            rotation: normalize_deg(-t.rot),
            size,
            roundrect_rratio: None,
            chamfer_ratio: None,
            chamfer: Vec::new(),
            rect_delta: None,
            anchor: "rect".into(),
            primitives: Vec::new(),
            remove_unused_layers: false,
            keep_end_layers: false,
            drill: None,
            layers: if th {
                vec!["*.Cu".into()]
            } else {
                vec![cu.into()]
            },
            net: net_name(t.net),
            uuid: None,
        });
    }
    // Body: the package outline placed on the board.
    let mut graphics = Vec::new();
    let mut body: Option<BBox> = None;
    if let Some(p) = pkg {
        let f = |q: Point| to_board(place(c, bottom, q));
        for o in &p.outlines {
            for k in outline_contours(o) {
                let local_f = |q: Point| Point::new(q.x, -q.y);
                let pts: Vec<PolyItem> = k
                    .flatten(0.01)
                    .into_iter()
                    .map(|q| PolyItem::Point { at: f(q) })
                    .collect();
                let local: Vec<PolyItem> = k
                    .flatten(0.01)
                    .into_iter()
                    .map(|q| PolyItem::Point { at: local_f(q) })
                    .collect();
                let shape = EdgeShape::Poly { items: pts };
                body = kdraft_board::geom::union_opt(body, shape.bbox());
                graphics.push(FpGraphic {
                    layer: fab.into(),
                    kind: FpLayer::Fab,
                    side,
                    shape,
                    local: EdgeShape::Poly { items: local },
                    width: 0.1,
                    filled: false,
                });
            }
        }
        if body.is_none() {
            let b = [
                p.min,
                Point::new(p.max.x, p.min.y),
                p.max,
                Point::new(p.min.x, p.max.y),
            ];
            body = BBox::from_points(b.iter().map(|q| f(*q)));
        }
    }
    let mut properties: BTreeMap<String, String> = BTreeMap::new();
    properties.insert("Reference".into(), c.name.clone());
    let value = c
        .props
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("value"))
        .map(|(_, v)| v.clone());
    if let Some(v) = &value {
        properties.insert("Value".into(), v.clone());
    }
    for (k, v) in &c.props {
        if !k.eq_ignore_ascii_case("value") {
            properties.insert(k.clone(), v.clone());
        }
    }
    if !c.part.is_empty() && c.part != "???" {
        properties
            .entry("Part".into())
            .or_insert_with(|| c.part.clone());
    }
    for (k, v) in &c.bom {
        if k == "MPN" && !v.is_empty() {
            properties.entry("MPN".into()).or_insert_with(|| v.clone());
        }
        if k == "VND" && !v.is_empty() {
            properties
                .entry("Manufacturer".into())
                .or_insert_with(|| v.clone());
        }
        if k == "DSC" && !v.is_empty() {
            properties
                .entry("Description".into())
                .or_insert_with(|| v.clone());
        }
    }
    let mount = match c
        .attrs
        .iter()
        .find(|(n, _)| n == ".comp_mount_type")
        .and_then(|(_, v)| v.as_deref())
    {
        Some(v) if v == "1" || v.eq_ignore_ascii_case("smt") => MountType::Smd,
        Some(v)
            if ["2", "3"].contains(&v)
                || v.eq_ignore_ascii_case("thmt")
                || v.eq_ignore_ascii_case("pressfit") =>
        {
            MountType::ThroughHole
        }
        _ if pads.iter().any(|p| p.kind == PadType::ThruHole) => MountType::ThroughHole,
        _ if !pads.is_empty() => MountType::Smd,
        _ => MountType::Unspecified,
    };
    Footprint {
        lib_id: pkg.map_or_else(|| c.part.clone(), |p| p.name.clone()),
        uuid: None,
        reference: Some(c.name.clone()),
        value,
        layer: cu.into(),
        side,
        position: to_board(c.at),
        rotation,
        locked: false,
        attributes: Attributes {
            mount,
            dnp: c.not_populated(),
            ..Default::default()
        },
        properties,
        pads,
        courtyard: None,
        fab: body,
        graphics,
        texts: Vec::new(),
    }
}

/// Drill and rout holes of the step.
/// Who owns a hole according to `eda/data`.
type ToeKey = (bool, usize, usize);

#[derive(Debug, Clone, PartialEq)]
enum Owner {
    /// Toeprint subnets listing it: side (bottom), component and toeprint
    /// number.
    Toeprints(Vec<ToeKey>),
    /// Another subnet (a via, a trace).
    Other,
    /// No net lists it.
    Unknown,
}

/// Each hole comes with its [`Owner`].
fn drills(
    job: &Job,
    step: &str,
    names: &[(String, String, String)],
    warnings: &mut Vec<String>,
) -> Vec<(DrillHit, Owner)> {
    let m = &job.matrix;
    let cu = m.copper();
    let kname = |i: usize| -> String {
        let o = &cu[i].name;
        names
            .iter()
            .find(|(_, n, _)| n == o)
            .map_or_else(|| o.clone(), |(k, _, _)| k.clone())
    };
    let eda = job.eda(step).unwrap_or_default();
    let mut out = Vec::new();
    for l in m
        .layers
        .iter()
        .filter(|l| l.kind == LayerType::Drill && l.board)
    {
        let span = m
            .span(l)
            .filter(|(a, b)| !(*a == 0 && *b + 1 == cu.len()))
            .map(|(a, b)| (kname(a), kname(b)));
        let f = match job.features(step, &l.name) {
            Ok(f) => f,
            Err(e) => {
                warnings.push(e.to_string());
                continue;
            }
        };
        let tools = job.tools(step, &l.name).unwrap_or_default();
        let nets = eda.feature_nets(&l.name);
        let li = eda
            .layers
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&l.name));
        let mut in_toeprint: BTreeMap<usize, Vec<ToeKey>> = BTreeMap::new();
        for t in eda.nets.iter().flat_map(|n| &n.toeprints) {
            for r in t.features.iter().filter(|r| Some(r.layer) == li) {
                in_toeprint
                    .entry(r.feature)
                    .or_default()
                    .push((t.bottom, t.comp, t.toeprint));
            }
        }
        // Tool of a hole size: the tool whose finished or drill size is
        // closest (within 1.5 um), or the only tool of the layer.
        let gap = |t: &crate::step::Tool, d: f64| {
            [t.finish, t.drill]
                .into_iter()
                .flatten()
                .map(|s| (s - d).abs())
                .fold(f64::INFINITY, f64::min)
        };
        let tool_for = |d: f64| {
            tools
                .iter()
                .min_by(|a, b| gap(a, d).total_cmp(&gap(b, d)))
                .filter(|t| gap(t, d) < 0.0015 || tools.len() == 1)
        };
        let all_np = !tools.is_empty() && tools.iter().all(|t| t.kind == ToolType::NonPlated)
            || l.name.to_ascii_lowercase().contains("non-plated")
            || l.name.to_ascii_lowercase().contains("non_plated")
            || l.name.to_ascii_lowercase().ends_with("_np");
        for (fi, feat) in f.features.iter().enumerate() {
            let size_of = |sym: usize| -> Option<f64> {
                let s = f.symbols.get(sym)?;
                symbols::line_width(&s.name, s.units).or_else(|| {
                    let sh = symbols::shape(&s.name, s.units)?;
                    let b = crate::geom::bbox(&sh)?;
                    Some(b.width().min(b.height()))
                })
            };
            let (pos, shape, rotation) = match &feat.shape {
                Shape::Pad {
                    at, sym, orient, ..
                } => {
                    // Round symbols are holes; others (ovals, rectangles)
                    // are slots of their box.
                    let s = f.symbols.get(*sym);
                    let round = s
                        .and_then(|s| symbols::parse_name(&s.name))
                        .is_some_and(|n| matches!(n.prefix, "r" | "hole"));
                    // Exact sizes from the name for ovals and rectangles,
                    // else the box of the flattened shape.
                    let wh = s.filter(|_| !round).and_then(|s| {
                        let n = symbols::parse_name(&s.name)?;
                        match (n.prefix, n.nums.first(), n.nums.get(1)) {
                            ("oval" | "rect", Some(w), Some(h)) => {
                                Some((s.units.size_mm(*w), s.units.size_mm(*h)))
                            }
                            _ => {
                                let b = crate::geom::bbox(&symbols::shape(&s.name, s.units)?)?;
                                Some((b.width(), b.height()))
                            }
                        }
                    });
                    match wh {
                        Some((w, h)) if (w - h).abs() > 1e-6 => (
                            *at,
                            DrillShape::Oval {
                                width: w,
                                height: h,
                            },
                            // Clockwise in ODB++ is negative for kdraft.
                            -orient.angle,
                        ),
                        _ => {
                            let Some(d) = size_of(*sym) else { continue };
                            (*at, DrillShape::Round { diameter: d }, 0.0)
                        }
                    }
                }
                Shape::Line { start, end, sym } => {
                    let Some(d) = size_of(*sym) else { continue };
                    let len = start.dist(*end);
                    let c = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
                    let ang = (end.y - start.y).atan2(end.x - start.x).to_degrees();
                    // Slot: width along the line, as KiCad's oval drills.
                    (
                        c,
                        DrillShape::Oval {
                            width: len + d,
                            height: d,
                        },
                        ang,
                    )
                }
                _ => {
                    warnings.push(format!(
                        "drill layer {}: feature {} is not a hole or slot; skipped",
                        l.name, fi
                    ));
                    continue;
                }
            };
            let d = shape.tool_diameter();
            let tool = tool_for(d);
            let attr = f
                .attr(feat, ".drill")
                .flatten()
                .map(str::to_ascii_lowercase);
            let plated = match (attr.as_deref(), tool.map(|t| t.kind)) {
                (Some("non_plated"), _) => false,
                (Some("plated" | "via"), _) => true,
                (_, Some(ToolType::NonPlated)) => false,
                (_, Some(_)) => true,
                _ => !all_np,
            };
            let via =
                attr.as_deref() == Some("via") || tool.is_some_and(|t| t.kind == ToolType::Via);
            // The finished size, when the tool says.
            let shape = match (shape, tool.and_then(|t| t.finish)) {
                (DrillShape::Round { .. }, Some(fin)) if fin > 0.0 => {
                    DrillShape::Round { diameter: fin }
                }
                (s, _) => s,
            };
            let owner = match in_toeprint.remove(&fi) {
                Some(o) => Owner::Toeprints(o),
                None if nets.contains_key(&fi) => Owner::Other,
                None => Owner::Unknown,
            };
            out.push((
                DrillHit {
                    position: to_board(pos),
                    shape,
                    rotation: normalize_deg(rotation),
                    plated,
                    via,
                    span: span.clone(),
                    tool: tool.map(|t| t.num),
                    net: nets
                        .get(&fi)
                        .and_then(|n| eda.nets.get(*n))
                        .map(|n| n.name.clone())
                        .filter(|n| n != "$NONE$"),
                },
                owner,
            ));
        }
    }
    out
}

/// Gives through-hole pads the hole drilled at their centre: ODB++ keeps
/// holes on drill layers, KiCad (and kdraft's drill tables) with the pad.
/// A non-plated hole makes the pad an NPTH pad. Holes that meet no
/// through-hole pad, and holes that `eda/data` gives to a via subnet (a
/// via in a pad), stay [`DrillHit`]s.
/// When several toeprints list a hole (pads on each side and a
/// through-hole pad with one number), the one with copper on the most
/// layers gets it.
fn attach_pad_holes(
    footprints: &mut [Footprint],
    top: usize,
    toe_layers: &BTreeMap<ToeKey, Vec<String>>,
    hits: Vec<(DrillHit, Owner)>,
) -> Vec<DrillHit> {
    let key = |p: Point| ((p.x * 1e4).round() as i64, (p.y * 1e4).round() as i64);
    let mut at: BTreeMap<(i64, i64), (usize, usize)> = BTreeMap::new();
    for (fi, f) in footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if p.kind == PadType::ThruHole {
                at.entry(key(p.position)).or_insert((fi, pi));
            }
        }
    }
    let mut drills = Vec::new();
    for (d, owner) in hits {
        let done = match owner {
            Owner::Toeprints(keys) => {
                let best = keys
                    .iter()
                    .map(|&(bottom, comp, t)| {
                        (
                            (if bottom { top + comp } else { comp }),
                            t,
                            toe_layers.get(&(bottom, comp, t)).map_or(0, Vec::len),
                        )
                    })
                    .filter(|&(fi, t, _)| {
                        footprints
                            .get(fi)
                            .and_then(|f| f.pads.get(t))
                            .is_some_and(|p| {
                                p.drill.is_none() && p.position.approx_eq(d.position, 1e-4)
                            })
                    })
                    .max_by_key(|&(_, _, n)| n);
                let target = match best {
                    Some((fi, t, _)) => Some((fi, t)),
                    None => at.get(&key(d.position)).copied(),
                };
                target.is_some_and(|(fi, pi)| attach(footprints, fi, pi, &d))
            }
            Owner::Unknown => at
                .get(&key(d.position))
                .is_some_and(|&(fi, pi)| attach(footprints, fi, pi, &d)),
            Owner::Other => false,
        };
        if done {
            continue;
        }
        drills.push(d);
    }
    drills
}

/// Gives pad `pi` of footprint `fi` the hole `d`; false when it has a
/// hole already.
fn attach(footprints: &mut [Footprint], fi: usize, pi: usize, d: &DrillHit) -> bool {
    let Some(pad) = footprints.get_mut(fi).and_then(|f| f.pads.get_mut(pi)) else {
        return false;
    };
    if pad.drill.is_some() {
        return false;
    }
    // The slot's frame is the pad's.
    let shape = match d.shape {
        DrillShape::Oval { width, height } => {
            let r = normalize_deg(d.rotation - pad.rotation);
            if (r.abs() - 90.0).abs() < 1e-6 {
                DrillShape::Oval {
                    width: height,
                    height: width,
                }
            } else {
                DrillShape::Oval { width, height }
            }
        }
        s => s,
    };
    pad.drill = Some(Drill {
        shape,
        offset: Point::ORIGIN,
        tool: d.tool,
    });
    if !d.plated {
        pad.kind = PadType::NpThruHole;
    }
    true
}

/// Copper layers of each toeprint, from the features its subnet lists.
fn toeprint_layers(
    eda: &EdaData,
    names: &[(String, String, String)],
) -> BTreeMap<ToeKey, Vec<String>> {
    let mut layers: BTreeMap<ToeKey, Vec<String>> = BTreeMap::new();
    for n in &eda.nets {
        for t in &n.toeprints {
            let e = layers.entry((t.bottom, t.comp, t.toeprint)).or_default();
            for f in &t.features {
                let Some(odb) = eda.layers.get(f.layer) else {
                    continue;
                };
                let Some((k, _, _)) = names
                    .iter()
                    .find(|(k, o, _)| o.eq_ignore_ascii_case(odb) && k.ends_with(".Cu"))
                else {
                    continue;
                };
                if !e.contains(k) {
                    e.push(k.clone());
                }
            }
        }
    }
    layers
}

/// Pad layers from the toeprint subnets: an SMD pad goes on the outer
/// layer its subnet has features on (a pad on the far side of its part
/// exists in KiCad). Pins typed through-hole that got no hole become SMD
/// pads the same way (KiCad writes `T` for such pins).
fn pad_layers(layers: &BTreeMap<ToeKey, Vec<String>>, footprints: &mut [Footprint], top: usize) {
    for (i, f) in footprints.iter_mut().enumerate() {
        let (bottom, comp) = if i < top { (false, i) } else { (true, i - top) };
        for (ti, p) in f.pads.iter_mut().enumerate() {
            let smd = p.kind == PadType::Smd || (p.kind == PadType::ThruHole && p.drill.is_none());
            if !smd {
                continue;
            }
            let Some(l) = layers.get(&(bottom, comp, ti)) else {
                continue;
            };
            let outer: Vec<String> = l
                .iter()
                .filter(|l| *l == "F.Cu" || *l == "B.Cu")
                .cloned()
                .collect();
            if !outer.is_empty() && outer.len() == l.len() {
                p.kind = PadType::Smd;
                p.layers = outer;
            }
        }
    }
}

/// Artwork of every mapped layer (copper, mask, paste, silk, documents).
fn layer_art(
    job: &Job,
    step: &str,
    names: &[(String, String, String)],
    eda: &EdaData,
    profile: &[Contour],
    warnings: &mut Vec<String>,
) -> Vec<kdraft_board::LayerArt> {
    let syms = crate::shapes::JobSymbols::new(job);
    let user = |n: &str, d: usize| syms.get(n, d);
    let font = job.font().ok().flatten();
    let profile: crate::geom::Shape = profile.to_vec();
    let mut out = Vec::new();
    for (k, o, _) in names {
        let Some(ml) = job.matrix.layer(o) else {
            continue;
        };
        let f = match job.features(step, o) {
            Ok(f) => f,
            Err(e) => {
                warnings.push(e.to_string());
                continue;
            }
        };
        warnings.extend(f.warnings.iter().take(5).cloned());
        let nets = crate::art::feature_net_names(eda, o);
        out.push(crate::art::layer_art(
            k,
            &f,
            ml.negative,
            &nets,
            &profile,
            &user,
            font.as_ref(),
        ));
    }
    out
}

/// Part data of the step's BOM, in place of the components' BOM DATA:
/// CPN, IPN, the chosen (else first) manufacturer part and its vendor, the
/// descriptions joined.
fn apply_bom(footprints: &mut [Footprint], bom: &crate::bom::Bom) {
    for f in footprints {
        let Some(p) = f.reference.as_deref().and_then(|r| bom.part_of(r)) else {
            continue;
        };
        let mut set = |k: &str, v: &str| {
            if !v.is_empty() {
                f.properties.insert(k.to_string(), v.to_string());
            }
        };
        set("CPN", &p.cpn);
        set("IPN", &p.ipn);
        if let Some(m) = p.mfr_part() {
            set("MPN", &m.mpn);
            set("Manufacturer", &m.vendor);
        }
        set("Description", &p.descriptions.join("; "));
    }
}

/// Builds the board model of `step`.
pub fn board(job: &Job, step: &str) -> R<Board> {
    board_with(job, step, None)
}

/// [`board`] with the outline layer the user chose (see
/// [`crate::outline::choose`]).
pub fn board_with(job: &Job, step: &str, outline: Option<&str>) -> R<Board> {
    let mut warnings = Vec::new();
    let names = layer_names(job);
    let layers: Vec<Layer> = names
        .iter()
        .enumerate()
        .map(|(i, (k, o, kind))| Layer {
            ordinal: i as i64,
            name: k.clone(),
            kind: kind.clone(),
            user_name: Some(o.clone()),
        })
        .collect();
    let eda = job.eda(step)?;
    warnings.extend(eda.warnings.iter().cloned());
    let mut footprints = Vec::new();
    let mut top = 0;
    // Where the components are, in the job's own coordinates: the
    // evidence the profile is judged by.
    let mut parts: Vec<Point> = Vec::new();
    for bottom in [false, true] {
        if bottom {
            top = footprints.len();
        }
        let (comps, w) = job.components(step, bottom)?;
        warnings.extend(w);
        for c in &comps {
            parts.push(c.at);
            footprints.push(footprint(c, eda.packages.get(c.pkg), &eda, bottom));
        }
    }
    // The profile, unless the job says it cannot be this board.
    let choice = crate::outline::choose(job, step, job.profile(step)?, &parts, outline);
    let profile = choice.contours;
    warnings.extend(choice.notes.iter().cloned());
    let mut edges = Vec::new();
    for c in &profile {
        for e in contour_edges(c, &to_board) {
            edges.push(EdgePrimitive {
                shape: e,
                source: EdgeSource::Board,
                uuid: None,
            });
        }
    }
    if let Some((name, bom)) = job.bom(step)? {
        apply_bom(&mut footprints, &bom);
        warnings.extend(
            bom.warnings
                .iter()
                .take(5)
                .map(|w| format!("BOM {name}: {w}")),
        );
    }
    let hits = drills(job, step, &names, &mut warnings);
    let toe_layers = toeprint_layers(&eda, &names);
    let drills = attach_pad_holes(&mut footprints, top, &toe_layers, hits);
    pad_layers(&toe_layers, &mut footprints, top);
    let (su, sattrs) = job.step_attrs(step).unwrap_or_default();
    let (_, mattrs) = job
        .vfs
        .read_text("misc/attrlist")
        .ok()
        .flatten()
        .map(|t| crate::step::attrlist(&t))
        .unwrap_or_default();
    let thickness = sattrs
        .get(".board_thickness")
        .or_else(|| mattrs.get(".board_thickness"))
        .and_then(|v| crate::text::num(v))
        .filter(|v| *v > 0.0)
        .map(|v| board_thickness(su.unwrap_or(job.units()), v));
    let stackup = stackup(job, step, &names);
    let art = layer_art(job, step, &names, &eda, &profile, &mut warnings);
    let mut nets: Vec<String> = eda
        .nets
        .iter()
        .map(|n| n.name.clone())
        .filter(|n| !n.is_empty() && n != "$NONE$")
        .collect();
    nets.dedup();
    let mut comments = BTreeMap::new();
    comments.insert(1, format!("ODB++ step {step}"));
    Ok(Board {
        embedded: Vec::new(),
        version: 0,
        generator: Some(format!("ODB++ {}", job.info.version())),
        generator_version: job.info.save_app.clone(),
        thickness,
        paper: None,
        layers,
        title_block: TitleBlock {
            title: job.info.name.clone(),
            date: job
                .info
                .save_date
                .clone()
                .map(|d| d.chars().take(8).collect()),
            rev: None,
            company: None,
            comments,
        },
        stackup,
        footprints,
        vias: Vec::new(),
        tracks: Vec::new(),
        zones: Vec::new(),
        copper_graphics: Vec::new(),
        nets,
        drills,
        art,
        origin: Some(Origin {
            kind: "odb".into(),
            step: Some(step.to_string()),
            units: Some(match job.units() {
                Units::Mm => "mm".into(),
                Units::Inch => "inch".into(),
            }),
            version: Some(job.info.version()),
            source: job.info.source.clone(),
            layer_map: names
                .iter()
                .map(|(k, o, _)| (k.clone(), o.clone()))
                .collect(),
            outline_source: choice.source.clone(),
        }),
        outline: Outline::build(edges, DEFAULT_CHAIN_TOLERANCE),
        hash: BoardHash(job.hash),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fixture;

    fn minimal() -> Board {
        let j = Job::open(&fixture()).unwrap();
        board(&j, "PCB").unwrap()
    }

    #[test]
    fn outline_with_arc_and_cutout() {
        let b = minimal();
        assert!(b.outline.is_closed(), "{:?}", b.outline);
        let bb = b.outline.bbox.unwrap();
        assert!(
            bb.approx_eq(
                &BBox {
                    min: Point::new(0.0, -30.0),
                    max: Point::new(40.0, 0.0)
                },
                1e-9
            ),
            "{bb:?}"
        );
        assert!(b
            .outline
            .primitives
            .iter()
            .any(|p| matches!(p.shape, EdgeShape::Arc { .. })));
        assert_eq!(b.outline.contours.len(), 2, "outer and cutout");
    }

    #[test]
    fn bom_of_the_step_sets_part_data() {
        let b = minimal();
        let r1 = b.footprint_by_reference("R1").unwrap();
        let p = |k: &str| r1.properties.get(k).map(String::as_str);
        assert_eq!(p("CPN"), Some("CP-1001"));
        assert_eq!(p("IPN"), Some("IPN-10K"));
        assert_eq!(p("MPN"), Some("RC0603FR-0710KL"));
        assert_eq!(p("Manufacturer"), Some("YAGEO"));
        assert_eq!(p("Description"), Some("RES 10K 1% 0603; Thick film"));
        // J1 is not in the BOM: its BOM DATA stays.
        let j1 = b.footprint_by_reference("J1").unwrap();
        assert_eq!(
            j1.properties.get("Description").map(String::as_str),
            Some("Header 1x2")
        );
        let c1 = b.footprint_by_reference("C1").unwrap();
        assert_eq!(
            c1.properties.get("CPN").map(String::as_str),
            Some("CP-3001")
        );
        assert!(!c1.properties.contains_key("MPN"));
    }

    #[test]
    fn board_thickness_units() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        // As listed: mils and microns.
        assert!(near(board_thickness(Units::Inch, 62.0), 1.5748));
        assert!(near(board_thickness(Units::Mm, 1600.0), 1.6));
        // As the samples write it: inches, and millimetres.
        assert!(near(board_thickness(Units::Inch, 0.09), 2.286));
        assert!(near(board_thickness(Units::Inch, 0.0547402), 1.39040108));
        assert!(near(board_thickness(Units::Mm, 1.6), 1.6));
        // Neither reading plausible: as listed.
        assert!(near(board_thickness(Units::Mm, 50.0), 0.05));
    }

    #[test]
    fn layer_names_follow_kicad() {
        let b = minimal();
        let n: Vec<&str> = b.layers.iter().map(|l| l.name.as_str()).collect();
        for want in [
            "F.Cu", "In1.Cu", "B.Cu", "F.Mask", "B.Mask", "F.SilkS", "B.SilkS", "F.Paste",
        ] {
            assert!(n.contains(&want), "{want} in {n:?}");
        }
        assert_eq!(
            b.layers
                .iter()
                .find(|l| l.name == "In1.Cu")
                .unwrap()
                .user_name
                .as_deref(),
            Some("GND")
        );
        assert_eq!(b.copper_layers(), vec!["F.Cu", "In1.Cu", "B.Cu"]);
    }

    #[test]
    fn components_with_pads_rotation_and_sides() {
        let b = minimal();
        assert_eq!(b.footprints.len(), 4);
        let u1 = b.footprint_by_reference("U1").unwrap();
        // ODB++ 90 clockwise is KiCad -90.
        assert_eq!(u1.rotation, -90.0);
        assert_eq!(u1.position, Point::new(20.0, -15.0));
        assert_eq!(u1.pads.len(), 3);
        assert_eq!(u1.pads[0].number, "1");
        assert!(u1.pads[0]
            .position
            .approx_eq(Point::new(18.9, -15.95), 1e-9));
        // The package's pin 1 placed with the component's transform lands on
        // its toeprint.
        let j = Job::open(&fixture()).unwrap();
        let eda = j.eda("PCB").unwrap();
        let (comps, _) = j.components("PCB", false).unwrap();
        for c in &comps {
            let pkg = &eda.packages[c.pkg];
            for t in &c.toeprints {
                let p = place(c, false, pkg.pins[t.pin].center);
                assert!(
                    p.approx_eq(t.at, 1e-6),
                    "{} pin {}: {:?} vs {:?}",
                    c.name,
                    t.pin,
                    p,
                    t.at
                );
            }
        }
        let c1 = b.footprint_by_reference("C1").unwrap();
        assert_eq!(c1.side, Side::Back);
        assert!(c1.attributes.dnp);
        assert_eq!(c1.value.as_deref(), Some("100n"));
        let r1 = b.footprint_by_reference("R1").unwrap();
        assert_eq!(
            r1.properties.get("MPN").map(String::as_str),
            Some("RC0603FR-0710KL")
        );
        assert_eq!(r1.pads[1].net.as_deref(), Some("GND"));
        assert!(r1.fab.is_some());
        let j1 = b.footprint_by_reference("J1").unwrap();
        assert_eq!(j1.attributes.mount, MountType::ThroughHole);
        assert_eq!(j1.pads[0].kind, PadType::ThruHole);
    }

    #[test]
    fn bom_from_components_with_part_columns() {
        let b = minimal();
        let bom = kdraft_board::bom::from_board(&b);
        assert_eq!(bom.lines.iter().map(|l| l.qty).sum::<usize>(), 4);
        // The fields a BOM is read by first: the manufacturer's part
        // number before the job's own part name.
        assert_eq!(bom.extra_columns.first().map(String::as_str), Some("MPN"));
        assert!(
            bom.extra_columns.contains(&"Part".to_string()),
            "{:?}",
            bom.extra_columns
        );
        let r1 = bom.lines.iter().find(|l| l.refs == ["R1"]).unwrap();
        assert_eq!(
            r1.fields.get("MPN").map(String::as_str),
            Some("RC0603FR-0710KL")
        );
        assert!(bom.lines.iter().find(|l| l.refs == ["C1"]).unwrap().dnp);
    }

    #[test]
    fn holes_tools_spans_and_slots() {
        let b = minimal();
        let holes = b.holes();
        assert_eq!(holes.len(), 7);
        let blind = holes.iter().find(|h| h.span.is_some()).unwrap();
        assert_eq!(blind.span, Some(("F.Cu".to_string(), "In1.Cu".to_string())));
        let rows = b.drill_table();
        assert!(rows.iter().any(|r| r.tools == vec![3]), "{rows:?}");
        let np: Vec<_> = holes.iter().filter(|h| !h.plated).collect();
        assert_eq!(np.len(), 3);
        assert!(np
            .iter()
            .any(|h| matches!(h.shape, DrillShape::Oval { .. })));
        let pth = holes
            .iter()
            .find(|h| h.position.approx_eq(Point::new(5.0, -22.54), 1e-9))
            .unwrap();
        assert!(pth.plated);
        assert_eq!(pth.shape, DrillShape::Round { diameter: 1.0 });
        let via = holes
            .iter()
            .find(|h| h.position.approx_eq(Point::new(25.0, -20.0), 1e-9))
            .unwrap();
        assert_eq!(via.kind, kdraft_board::HoleKind::Via);
        assert_eq!(
            b.drills
                .iter()
                .find(|d| d.position == via.position)
                .unwrap()
                .net,
            None
        );
    }

    #[test]
    fn stackup_thickness_and_title() {
        let b = minimal();
        let st = b.stackup.as_ref().unwrap();
        let cu: Vec<_> = st.layers.iter().filter(|l| l.kind == "copper").collect();
        assert_eq!(cu.len(), 3);
        assert_eq!(cu[0].thickness, Some(0.035));
        let d: Vec<_> = st
            .layers
            .iter()
            .filter(|l| l.kind == "core" || l.kind == "prepreg")
            .collect();
        assert_eq!(d[0].thickness, Some(0.5));
        assert_eq!(d[0].material.as_deref(), Some("FR4"));
        assert_eq!(d[1].thickness, None, "not specified");
        assert_eq!(
            b.thickness,
            Some(1.6),
            "written in mm although listed as microns"
        );
        assert_eq!(b.title_block.title.as_deref(), Some("minimal"));
        assert_eq!(b.origin.as_ref().unwrap().step.as_deref(), Some("PCB"));
        assert!(b.nets.contains(&"GND".to_string()) && !b.nets.contains(&"$NONE$".to_string()));
    }
}

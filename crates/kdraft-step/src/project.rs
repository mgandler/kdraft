//! Views of a model and kdraft's own hidden-line removal on the mesh: the
//! B-rep edges (as polylines, circles kept where the view keeps them) and
//! the silhouettes of the tessellation, each tested for visibility against
//! the model's triangles through a bounding volume hierarchy.

use std::collections::HashMap;

use crate::model::{cross, dot, norm, sub, Curve, Model, V3};

/// Standard and free orientations. Model axes: x right, y back, z up (the
/// front view looks along +y).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Orientation {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Isometric,
    Dimetric,
    /// The isometric camera from underneath: the same azimuth, the
    /// elevation below the horizon, so the faces that face down are the
    /// ones seen. Not a mirrored top view -- hidden-line removal gives a
    /// different drawing.
    IsometricBelow,
    /// The dimetric camera from underneath.
    DimetricBelow,
    /// Azimuth (degrees, turning the model clockwise seen from above, 0 =
    /// front) and elevation (degrees above the horizon).
    Free {
        azimuth: f64,
        elevation: f64,
    },
}

impl Orientation {
    pub const NAMED: [(&'static str, Orientation); 10] = [
        ("front", Orientation::Front),
        ("back", Orientation::Back),
        ("left", Orientation::Left),
        ("right", Orientation::Right),
        ("top", Orientation::Top),
        ("bottom", Orientation::Bottom),
        ("isometric", Orientation::Isometric),
        ("dimetric", Orientation::Dimetric),
        ("isometric_below", Orientation::IsometricBelow),
        ("dimetric_below", Orientation::DimetricBelow),
    ];

    pub fn name(&self) -> &'static str {
        Orientation::NAMED
            .iter()
            .find(|(_, o)| o == self)
            .map_or("free", |(n, _)| n)
    }

    pub fn parse(s: &str) -> Option<Orientation> {
        Orientation::NAMED
            .iter()
            .find(|(n, _)| *n == s)
            .map(|(_, o)| *o)
    }
}

/// A view: `basis[0]` is the drawing's right, `basis[1]` its up and
/// `basis[2]` points towards the viewer (a right-handed frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub basis: [V3; 3],
}

fn from_az_el(az: f64, el: f64) -> View {
    let (a, e) = (az.to_radians(), el.to_radians());
    let w = norm([e.cos() * a.sin(), -e.cos() * a.cos(), e.sin()]);
    let up = if w[2].abs() > 0.999_999 {
        [0.0, if w[2] > 0.0 { 1.0 } else { -1.0 }, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let v = norm(sub(up, scale(w, dot(up, w))));
    View {
        basis: [cross(v, w), v, w],
    }
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Elevation of the isometric camera: atan(1/sqrt 2).
pub const ISO_ELEVATION: f64 = 35.264_389_682_754_654;
/// ISO 5456-3 dimetric camera (axis ratio 1 : 1/2 : 1).
pub const DIMETRIC_AZIMUTH: f64 = 20.704_811_054_635_43;
pub const DIMETRIC_ELEVATION: f64 = 19.471_220_634_490_695;

impl View {
    pub fn of(o: Orientation) -> View {
        let x = [1.0, 0.0, 0.0];
        let y = [0.0, 1.0, 0.0];
        let z = [0.0, 0.0, 1.0];
        let n = |a: V3| scale(a, -1.0);
        let b = match o {
            Orientation::Front => [x, z, n(y)],
            Orientation::Back => [n(x), z, y],
            Orientation::Right => [y, z, x],
            Orientation::Left => [n(y), z, n(x)],
            Orientation::Top => [x, y, z],
            Orientation::Bottom => [x, n(y), n(z)],
            // Seen from the front, right and above.
            Orientation::Isometric => return from_az_el(45.0, ISO_ELEVATION),
            // ISO 5456-3 dimetric (axis ratio 1 : 1/2 : 1).
            Orientation::Dimetric => return from_az_el(DIMETRIC_AZIMUTH, DIMETRIC_ELEVATION),
            // The same cameras from underneath: the same azimuth, the
            // elevation below the horizon.
            Orientation::IsometricBelow => return from_az_el(45.0, -ISO_ELEVATION),
            Orientation::DimetricBelow => return from_az_el(DIMETRIC_AZIMUTH, -DIMETRIC_ELEVATION),
            Orientation::Free { azimuth, elevation } => return from_az_el(azimuth, elevation),
        };
        View { basis: b }
    }

    /// Drawing coordinates (x right, y up, mm) and depth (larger is nearer).
    pub fn project(&self, p: V3) -> ([f64; 2], f64) {
        let [u, v, w] = self.basis;
        ([dot(p, u), dot(p, v)], dot(p, w))
    }
}

/// A line of a drawn view, in drawing coordinates (x right, y up, mm at
/// 1:1).
#[derive(Debug, Clone, PartialEq)]
pub enum Seg2 {
    Poly(Vec<[f64; 2]>),
    /// Arc of a circle; angles in radians, counter-clockwise from +x, from
    /// `a0` to `a1` (`a1 > a0`; a full circle spans 2 pi).
    Arc {
        c: [f64; 2],
        r: f64,
        a0: f64,
        a1: f64,
    },
}

impl Seg2 {
    /// Points along the line (arcs flattened to `tol`).
    pub fn points(&self, tol: f64) -> Vec<[f64; 2]> {
        match self {
            Seg2::Poly(p) => p.clone(),
            Seg2::Arc { c, r, a0, a1 } => {
                let span = a1 - a0;
                let step = 2.0 * (1.0 - tol / r.max(tol * 2.0)).clamp(-1.0, 1.0).acos();
                let n = ((span.abs() / step.max(1e-3)).ceil() as usize).clamp(2, 720);
                (0..=n)
                    .map(|i| {
                        let a = a0 + span * i as f64 / n as f64;
                        [c[0] + r * a.cos(), c[1] + r * a.sin()]
                    })
                    .collect()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line2 {
    pub seg: Seg2,
    pub visible: bool,
    /// An outline of a curved surface, not an edge of the model.
    pub silhouette: bool,
    /// The node (leaf) the line belongs to, when known.
    pub node: Option<usize>,
}

/// A cutting plane: a point on it and its normal, which points the way
/// the section is seen (from the removed material into the kept one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionPlane {
    pub origin: V3,
    pub normal: V3,
}

/// What to cut and how.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionRequest {
    pub plane: SectionPlane,
    /// Parts (indices into the model's parts) shown.
    pub parts: Vec<usize>,
    /// Parts drawn whole even where the plane crosses them (screws, pins,
    /// shafts).
    pub excluded: Vec<usize>,
    /// Parts whose cut is made to fail (tests of the failure path only).
    pub fail: Vec<usize>,
}

/// The cross-section of one part: closed outlines in the drawing plane
/// (even-odd: holes are loops inside loops).
#[derive(Debug, Clone, PartialEq)]
pub struct CutFace {
    pub part: usize,
    pub loops: Vec<Vec<[f64; 2]>>,
}

/// A section view's lines, cut faces and what went wrong.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SectionResult {
    pub lines: Vec<Line2>,
    pub faces: Vec<CutFace>,
    pub warnings: Vec<String>,
    /// Parts whose cut failed (drawn uncut).
    pub failed: Vec<usize>,
}

/// Joins polylines that share end points into one closed loop (the edges
/// of a wire, in any order and direction).
pub fn join_loop(mut pieces: Vec<Vec<[f64; 2]>>) -> Vec<[f64; 2]> {
    let close = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
    if pieces.is_empty() {
        return Vec::new();
    }
    let mut out = pieces.remove(0);
    while !pieces.is_empty() {
        let end = out[out.len() - 1];
        let Some(i) = pieces
            .iter()
            .position(|p| close(p[0], end) || close(p[p.len() - 1], end))
        else {
            // Not connected (should not happen in a wire): append anyway.
            let p = pieces.remove(0);
            out.extend(p);
            continue;
        };
        let mut p = pieces.remove(i);
        if !close(p[0], end) {
            p.reverse();
        }
        out.extend(p.into_iter().skip(1));
    }
    if out.len() > 1 && close(out[0], out[out.len() - 1]) {
        out.pop();
    }
    out
}

/// Area enclosed by a loop (positive counter-clockwise).
pub fn loop_area(l: &[[f64; 2]]) -> f64 {
    let n = l.len();
    (0..n)
        .map(|i| {
            let (a, b) = (l[i], l[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// The view a section is seen in: looking along the plane's normal, with
/// `up` (a direction in the plane) as the drawing's up.
pub fn section_view(plane: &SectionPlane, up: V3) -> View {
    let w = scale(norm(plane.normal), -1.0);
    let v = norm(sub(up, scale(w, dot(up, w))));
    View {
        basis: [cross(v, w), v, w],
    }
}

/// Which way a view was drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// kdraft's mesh-based removal.
    Mesh,
    /// OpenCascade's exact removal.
    Exact,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::Mesh => "mesh",
            Method::Exact => "exact",
        }
    }
}

/// Models up to this many edges in the shown parts use exact removal when
/// the choice is automatic; larger ones the mesh.
pub const EXACT_MAX_EDGES: usize = 4000;
pub const EXACT_MAX_PARTS: usize = 40;

/// The automatic choice for the shown parts.
pub fn auto_method(m: &Model, parts: &[usize]) -> Method {
    let edges: usize = parts
        .iter()
        .filter_map(|p| m.parts.get(*p))
        .map(|p| p.edges.len())
        .sum();
    if parts.len() <= EXACT_MAX_PARTS && edges <= EXACT_MAX_EDGES {
        Method::Exact
    } else {
        Method::Mesh
    }
}

// ------------------------------------------------------------ BVH

struct Tri {
    p: [[f64; 2]; 3],
    d: [f64; 3],
}

#[derive(Clone, Copy)]
struct Bb {
    min: [f64; 2],
    max: [f64; 2],
}

impl Bb {
    fn of(t: &Tri) -> Bb {
        let mut b = Bb {
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        };
        for q in &t.p {
            b.min = [b.min[0].min(q[0]), b.min[1].min(q[1])];
            b.max = [b.max[0].max(q[0]), b.max[1].max(q[1])];
        }
        b
    }
    fn join(a: Bb, b: Bb) -> Bb {
        Bb {
            min: [a.min[0].min(b.min[0]), a.min[1].min(b.min[1])],
            max: [a.max[0].max(b.max[0]), a.max[1].max(b.max[1])],
        }
    }
    fn has(&self, p: [f64; 2]) -> bool {
        p[0] >= self.min[0] && p[0] <= self.max[0] && p[1] >= self.min[1] && p[1] <= self.max[1]
    }
}

/// Node: box, then either children (`left`, `left + 1`) or a range of
/// triangles.
struct BvhNode {
    b: Bb,
    /// For leaves the first triangle, else the left child.
    first: u32,
    /// 0 for inner nodes.
    count: u32,
    /// Greatest depth of the triangles below (a point nearer than this
    /// cannot be hidden by them).
    zmax: f64,
}

pub struct Occluders {
    tris: Vec<Tri>,
    nodes: Vec<BvhNode>,
    pub eps: f64,
}

impl Occluders {
    fn build(mut tris: Vec<Tri>, eps: f64) -> Occluders {
        let mut boxes: Vec<Bb> = tris.iter().map(Bb::of).collect();
        let mut order: Vec<usize> = (0..tris.len()).collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            nodes.push(BvhNode {
                b: boxes[0],
                first: 0,
                count: 0,
                zmax: 0.0,
            });
            let mut stack = vec![(0usize, 0usize, tris.len())];
            while let Some((ni, lo, hi)) = stack.pop() {
                let mut b = boxes[order[lo]];
                let mut z = f64::NEG_INFINITY;
                for &i in &order[lo..hi] {
                    b = Bb::join(b, boxes[i]);
                    z = z.max(tris[i].d.iter().cloned().fold(f64::NEG_INFINITY, f64::max));
                }
                nodes[ni].b = b;
                nodes[ni].zmax = z;
                if hi - lo <= 4 {
                    nodes[ni].first = lo as u32;
                    nodes[ni].count = (hi - lo) as u32;
                    continue;
                }
                let axis = usize::from(b.max[1] - b.min[1] > b.max[0] - b.min[0]);
                let mid = (lo + hi) / 2;
                let c = |i: &usize| boxes[*i].min[axis] + boxes[*i].max[axis];
                order[lo..hi].select_nth_unstable_by(mid - lo, |a, b| c(a).total_cmp(&c(b)));
                let l = nodes.len();
                for _ in 0..2 {
                    nodes.push(BvhNode {
                        b,
                        first: 0,
                        count: 0,
                        zmax: 0.0,
                    });
                }
                nodes[ni].first = l as u32;
                stack.push((l, lo, mid));
                stack.push((l + 1, mid, hi));
            }
            // Triangles in leaf order.
            let mut sorted: Vec<Option<Tri>> = tris.drain(..).map(Some).collect();
            let t2: Vec<Tri> = order.iter().filter_map(|i| sorted[*i].take()).collect();
            tris = t2;
            boxes.clear();
        }
        Occluders { tris, nodes, eps }
    }

    /// Whether a triangle covers `p` nearer to the viewer than depth `z`.
    pub fn hidden(&self, p: [f64; 2], z: f64) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let zt = z + self.eps;
        let mut stack = [0u32; 64];
        let mut n = 1;
        while n > 0 {
            n -= 1;
            let node = &self.nodes[stack[n] as usize];
            if node.zmax <= zt || !node.b.has(p) {
                continue;
            }
            if node.count == 0 {
                if n + 2 > stack.len() {
                    return false;
                }
                stack[n] = node.first;
                stack[n + 1] = node.first + 1;
                n += 2;
                continue;
            }
            for t in &self.tris[node.first as usize..(node.first + node.count) as usize] {
                if let Some(d) = depth_in(t, p) {
                    if d > zt {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Depth of triangle `t` at `p` when `p` lies inside its projection.
fn depth_in(t: &Tri, p: [f64; 2]) -> Option<f64> {
    let [a, b, c] = t.p;
    let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if det.abs() < 1e-18 {
        return None;
    }
    let l1 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / det;
    let l2 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / det;
    let l3 = 1.0 - l1 - l2;
    let e = -1e-6;
    (l1 >= e && l2 >= e && l3 >= e).then(|| l1 * t.d[0] + l2 * t.d[1] + l3 * t.d[2])
}

/// The occluders of the shown parts in a view. `eps` is the depth margin:
/// at least the mesh's distance from the true surface.
pub fn occluders(m: &Model, parts: &[usize], view: &View, eps: f64) -> Occluders {
    let mut tris = Vec::new();
    for p in parts.iter().filter_map(|i| m.parts.get(*i)) {
        let pr: Vec<([f64; 2], f64)> = p
            .positions
            .iter()
            .map(|q| view.project([f64::from(q[0]), f64::from(q[1]), f64::from(q[2])]))
            .collect();
        for t in &p.triangles {
            let [a, b, c] = [pr[t[0] as usize], pr[t[1] as usize], pr[t[2] as usize]];
            tris.push(Tri {
                p: [a.0, b.0, c.0],
                d: [a.1, b.1, c.1],
            });
        }
    }
    Occluders::build(tris, eps)
}

// ------------------------------------------------------------ silhouettes

/// Silhouette polylines of a part's mesh in 3D: mesh edges between a
/// triangle facing the viewer and one facing away, where the surface is
/// smooth (sharp edges are B-rep edges and drawn as such).
fn silhouettes(p: &crate::model::Part, view: &View) -> Vec<Vec<V3>> {
    let w = view.basis[2];
    // Weld vertices that the tessellation duplicates along face borders.
    let q = |v: [f32; 3]| {
        let k = 1e5;
        (
            (f64::from(v[0]) * k).round() as i64,
            (f64::from(v[1]) * k).round() as i64,
            (f64::from(v[2]) * k).round() as i64,
        )
    };
    let mut ids: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let weld: Vec<u32> = p
        .positions
        .iter()
        .map(|v| {
            let n = ids.len() as u32;
            *ids.entry(q(*v)).or_insert(n)
        })
        .collect();
    let pos = |i: u32| {
        let v = p.positions[i as usize];
        [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
    };
    let normals: Vec<V3> = p
        .triangles
        .iter()
        .map(|t| norm(cross(sub(pos(t[1]), pos(t[0])), sub(pos(t[2]), pos(t[0])))))
        .collect();
    // Welded edge -> first triangle, second triangle, its vertices.
    type EdgeTris = (usize, Option<usize>, [u32; 2]);
    let mut edges: HashMap<(u32, u32), EdgeTris> = HashMap::new();
    for (ti, t) in p.triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (wa, wb) = (weld[a as usize], weld[b as usize]);
            if wa == wb {
                continue;
            }
            let key = (wa.min(wb), wa.max(wb));
            edges
                .entry(key)
                .and_modify(|e| {
                    if e.1.is_none() {
                        e.1 = Some(ti)
                    }
                })
                .or_insert((ti, None, [a, b]));
        }
    }
    let mut segs = Vec::new();
    for (t1, t2, ab) in edges.values() {
        let Some(t2) = t2 else { continue };
        let (n1, n2) = (normals[*t1], normals[*t2]);
        let (f1, f2) = (dot(n1, w), dot(n2, w));
        if (f1 > 0.0) != (f2 > 0.0) && dot(n1, n2) > 0.5 {
            segs.push([pos(ab[0]), pos(ab[1])]);
        }
    }
    chain(segs)
}

/// Joins segments that share end points into polylines.
fn chain(segs: Vec<[V3; 2]>) -> Vec<Vec<V3>> {
    let key = |p: V3| {
        (
            (p[0] * 1e5).round() as i64,
            (p[1] * 1e5).round() as i64,
            (p[2] * 1e5).round() as i64,
        )
    };
    let mut at: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        at.entry(key(s[0])).or_default().push(i);
        at.entry(key(s[1])).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut line = vec![segs[i][0], segs[i][1]];
        for forward in [true, false] {
            loop {
                let end = if forward {
                    line[line.len() - 1]
                } else {
                    line[0]
                };
                let next = at
                    .get(&key(end))
                    .and_then(|v| v.iter().find(|j| !used[**j]).copied());
                let Some(j) = next else { break };
                used[j] = true;
                let s = segs[j];
                let other = if key(s[0]) == key(end) { s[1] } else { s[0] };
                if forward {
                    line.push(other);
                } else {
                    line.insert(0, other);
                }
            }
        }
        out.push(line);
    }
    out
}

// ------------------------------------------------------------ removal

/// Splits a 3D polyline into visible and hidden 2D pieces.
fn classify(pts: &[V3], view: &View, occ: &Occluders, step: f64) -> Vec<(bool, Vec<[f64; 2]>)> {
    let mut out: Vec<(bool, Vec<[f64; 2]>)> = Vec::new();
    let mut push = |vis: bool, p: [f64; 2]| match out.last_mut() {
        Some((v, l)) if *v == vis => l.push(p),
        Some((_, l)) => {
            let last = l[l.len() - 1];
            out.push((vis, vec![last, p]));
        }
        None => out.push((vis, vec![p])),
    };
    let mut prev: Option<(V3, bool)> = None;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (pa, _) = view.project(a);
        let (pb, _) = view.project(b);
        let len = ((pb[0] - pa[0]).powi(2) + (pb[1] - pa[1]).powi(2)).sqrt();
        let n = ((len / step).ceil() as usize).clamp(1, 4000);
        let at = |t: f64| {
            [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ]
        };
        let vis = |p: V3| {
            let (q, z) = view.project(p);
            !occ.hidden(q, z)
        };
        let start = if prev.is_none() { 0 } else { 1 };
        for i in start..=n {
            let t = i as f64 / n as f64;
            let p = at(t);
            let v = vis(p);
            if let Some((pp, pv)) = prev {
                if pv != v {
                    // Find the change between the samples.
                    let (mut lo, mut hi) = (pp, p);
                    for _ in 0..10 {
                        let mid = [
                            (lo[0] + hi[0]) / 2.0,
                            (lo[1] + hi[1]) / 2.0,
                            (lo[2] + hi[2]) / 2.0,
                        ];
                        if vis(mid) == pv {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    push(pv, view.project(lo).0);
                    push(v, view.project(hi).0);
                }
            }
            push(v, view.project(p).0);
            prev = Some((p, v));
        }
    }
    out.retain(|(_, l)| l.len() >= 2);
    out
}

/// A circle edge kept as an arc when the view looks along its axis.
fn arc_of(c: &Curve, view: &View) -> Option<Seg2> {
    let Curve::Circle {
        center,
        axis,
        x_dir,
        radius,
        a0,
        a1,
    } = c
    else {
        return None;
    };
    let s = dot(norm(*axis), view.basis[2]);
    if s.abs() < 1.0 - 1e-9 {
        return None;
    }
    let (cc, _) = view.project(*center);
    let (xd, _) = view.project(*x_dir);
    let base = xd[1].atan2(xd[0]);
    let (b0, b1) = if s > 0.0 {
        (base + a0, base + a1)
    } else {
        (base - a1, base - a0)
    };
    Some(Seg2::Arc {
        c: cc,
        r: *radius,
        a0: b0,
        a1: b1,
    })
}

/// Lines of a view with kdraft's mesh-based removal: B-rep edges and
/// silhouettes of `nodes` (leaf nodes), visible and hidden.
pub fn mesh_lines(m: &Model, nodes: &[usize], view: &View) -> Vec<Line2> {
    let parts: Vec<usize> = nodes.iter().filter_map(|n| m.nodes.get(*n)?.part).collect();
    let mut bb = crate::model::Box3::EMPTY;
    for p in parts.iter().filter_map(|p| m.parts.get(*p)) {
        bb.union(&p.bbox);
    }
    let s = bb.size();
    let diag = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt().max(1e-6);
    // The mesh lies within its deflection of the surface; edges must not
    // hide behind their own faces.
    let eps = (diag * 2e-3).max(2e-3);
    let occ = occluders(m, &parts, view, eps);
    let step = diag / 1500.0;
    let mut out = Vec::new();
    for &n in nodes {
        let Some(p) = m
            .nodes
            .get(n)
            .and_then(|x| x.part)
            .and_then(|p| m.parts.get(p))
        else {
            continue;
        };
        for e in &p.edges {
            let pieces = classify(&e.points, view, &occ, step);
            if let (Some(arc), [(vis, _)]) = (arc_of(&e.curve, view), pieces.as_slice()) {
                out.push(Line2 {
                    seg: arc,
                    visible: *vis,
                    silhouette: false,
                    node: Some(n),
                });
                continue;
            }
            for (vis, l) in pieces {
                out.push(Line2 {
                    seg: Seg2::Poly(l),
                    visible: vis,
                    silhouette: false,
                    node: Some(n),
                });
            }
        }
        for s in silhouettes(p, view) {
            for (vis, l) in classify(&s, view, &occ, step) {
                out.push(Line2 {
                    seg: Seg2::Poly(l),
                    visible: vis,
                    silhouette: true,
                    node: Some(n),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_from_below_is_not_a_mirrored_view_from_above() {
        let above = View::of(Orientation::Isometric);
        let below = View::of(Orientation::IsometricBelow);
        // Towards the viewer: from above it points up, from below down.
        assert!(above.basis[2][2] > 0.0, "{:?}", above.basis[2]);
        assert!(below.basis[2][2] < 0.0, "{:?}", below.basis[2]);
        // So what is nearer swaps: a point on top of the model is the
        // near one from above and the far one from below.
        let top = [0.0, 0.0, 10.0];
        let bottom = [0.0, 0.0, -10.0];
        assert!(above.project(top).1 > above.project(bottom).1);
        assert!(below.project(top).1 < below.project(bottom).1);
        // And it is not the mirror of the view from above: a mirror
        // negates the drawing's x and keeps the depth order, while this
        // keeps x (the model is not turned over, world up is still up
        // on the sheet) and tilts the horizontal axes the other way.
        let x = [10.0, 0.0, 0.0];
        assert!((above.project(x).0[0] - below.project(x).0[0]).abs() < 1e-9);
        assert!((above.project(x).0[1] + below.project(x).0[1]).abs() < 1e-9);
        assert!(above.project(x).0[1].abs() > 1.0, "a tilt to see");
        // The same for the dimetric pair, and both have names.
        let d = View::of(Orientation::DimetricBelow);
        assert!(d.basis[2][2] < 0.0);
        for o in [Orientation::IsometricBelow, Orientation::DimetricBelow] {
            assert_eq!(Orientation::parse(o.name()), Some(o), "{}", o.name());
        }
        assert_eq!(Orientation::IsometricBelow.name(), "isometric_below");
    }

    #[test]
    fn standard_frames_are_right_handed() {
        for (_, o) in Orientation::NAMED {
            let [u, v, w] = View::of(o).basis;
            let c = cross(u, v);
            for i in 0..3 {
                assert!((c[i] - w[i]).abs() < 1e-9, "{o:?}");
            }
            assert!(dot(u, v).abs() < 1e-9);
        }
        let f = View::of(Orientation::Front);
        assert_eq!(f.project([1.0, 5.0, 2.0]).0, [1.0, 2.0]);
        // The front view sees the y = 0 side first.
        assert!(f.project([0.0, 0.0, 0.0]).1 > f.project([0.0, 9.0, 0.0]).1);
        let i = View::of(Orientation::Isometric);
        // Isometric: the three axes project to equal lengths.
        let l = |a: V3| {
            let p = i.project(a).0;
            (p[0] * p[0] + p[1] * p[1]).sqrt()
        };
        let (x, y, z) = (l([1.0, 0.0, 0.0]), l([0.0, 1.0, 0.0]), l([0.0, 0.0, 1.0]));
        assert!((x - y).abs() < 1e-6 && (y - z).abs() < 1e-6, "{x} {y} {z}");
        let d = View::of(Orientation::Dimetric);
        let l = |a: V3| {
            let p = d.project(a).0;
            (p[0] * p[0] + p[1] * p[1]).sqrt()
        };
        // Dimetric: x and z equal, y half.
        let (x, y, z) = (l([1.0, 0.0, 0.0]), l([0.0, 1.0, 0.0]), l([0.0, 0.0, 1.0]));
        assert!(
            (x - z).abs() < 0.02 && (y / x - 0.5).abs() < 0.02,
            "{x} {y} {z}"
        );
    }

    #[test]
    fn occlusion_by_a_triangle() {
        let t = Tri {
            p: [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]],
            d: [5.0, 5.0, 5.0],
        };
        let o = Occluders::build(vec![t], 0.01);
        assert!(o.hidden([1.0, 1.0], 0.0));
        assert!(!o.hidden([1.0, 1.0], 5.0));
        assert!(!o.hidden([9.0, 9.0], 0.0));
    }
}

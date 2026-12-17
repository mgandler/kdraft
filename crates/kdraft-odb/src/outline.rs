//! Where the board's outline comes from.
//!
//! ODB++ keeps the board shape in the step's `profile` file, and that is
//! what kdraft uses. Some writers put something else there: a job written
//! by Altium Designer carried a 10 mm circle as the profile of a
//! 213 x 137 mm board, with the real outline on a mechanical layer
//! (`BOARD_OUTLINE_M8`, CONTEXT=MISC TYPE=DOCUMENT).
//!
//! So the profile is judged by the job's own content before it is used:
//! the components say where the board is. When most of them lie outside
//! the profile, the profile does not describe this board, and the outline
//! is looked for on a layer instead — a rout layer first, then a document
//! layer whose name reads like an outline. Nothing is invented: when no
//! layer gives one closed loop around the components, the profile stays
//! and the warning says so.

use kdraft_board::geom::{BBox, Point};
use kdraft_board::OutlineSource;

use crate::features::Shape;
use crate::geom::{self, Contour, Seg};
use crate::job::Job;
use crate::matrix::LayerType;

/// Fewest components that can judge a profile. Below this the job says
/// too little and the profile is used whatever it looks like.
pub const MIN_PARTS: usize = 8;
/// More than this share of the components outside the profile means the
/// profile does not describe this board.
pub const OUTSIDE_SHARE: f64 = 0.5;
/// A layer may replace the profile only when its loop holds at least this
/// share of the components.
pub const INSIDE_SHARE: f64 = 0.9;
/// How far outside the profile's box a component may sit and still count
/// as on the board, mm (components overhang the edge).
pub const EDGE_TOL: f64 = 1.0;
/// End points this close are the same point when features are chained
/// into a loop, mm.
pub const CHAIN_TOL: f64 = 0.02;

/// The word `profile` as the outline setting: use the step profile, say
/// what it is.
pub const FORCE_PROFILE: &str = "profile";

/// Words a document layer's name may be built from to be taken for an
/// outline (Altium's `_m8` mechanical-layer suffix is stripped first).
const OUTLINE_WORDS: [&str; 6] = [
    "board_outline",
    "outline",
    "profile",
    "contour",
    "rout",
    "edge",
];

/// The outline to use, and where it came from.
pub struct Choice {
    pub contours: Vec<Contour>,
    pub source: OutlineSource,
    /// What the user should know about the choice.
    pub notes: Vec<String>,
}

/// Whether a layer name reads like an outline: `BOARD_OUTLINE_M8`,
/// `Outline`, `MECH-ROUT`, but not `KEEP-OUT_LAYER` or `TOP_OVERLAY`.
pub fn name_reads_like_outline(name: &str) -> bool {
    let n = name
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '-', '.'], "_");
    // Altium writes mechanical layers as <name>_m<N>.
    let n = match n.rsplit_once("_m") {
        Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) => {
            head.to_string()
        }
        _ => n,
    };
    let words: Vec<&str> = n.split('_').filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return false;
    }
    // A whole word must say outline; "keep_out" and "outline_keepout"
    // (which is a keep-out area) must not pass on "out".
    if words.iter().any(|w| *w == "keepout" || *w == "keep") {
        return false;
    }
    OUTLINE_WORDS
        .iter()
        .any(|k| n == *k || words.contains(k) || n.replace('_', "") == k.replace('_', ""))
}

/// Points that count as on the board: inside the profile, or within
/// [`EDGE_TOL`] of its box (a component may overhang the edge).
fn inside_share(profile: &[Contour], parts: &[Point]) -> f64 {
    if parts.is_empty() {
        return 1.0;
    }
    let shape: Vec<Contour> = profile.to_vec();
    let grown = geom::bbox(&shape).map(|b| BBox {
        min: Point::new(b.min.x - EDGE_TOL, b.min.y - EDGE_TOL),
        max: Point::new(b.max.x + EDGE_TOL, b.max.y + EDGE_TOL),
    });
    let holds =
        |b: &BBox, p: Point| p.x >= b.min.x && p.x <= b.max.x && p.y >= b.min.y && p.y <= b.max.y;
    let n = parts
        .iter()
        .filter(|p| grown.as_ref().is_some_and(|b| holds(b, **p)) || geom::contains(&shape, **p))
        .count();
    n as f64 / parts.len() as f64
}

/// One line or arc of a layer, while it is chained into a loop.
#[derive(Clone)]
struct Edge {
    a: Point,
    b: Point,
    /// Arc centre and direction (clockwise), for arcs.
    arc: Option<(Point, bool)>,
    used: bool,
}

impl Edge {
    /// The segment that walks this edge to its far end.
    fn seg(&self, reversed: bool) -> Seg {
        let to = if reversed { self.a } else { self.b };
        match self.arc {
            // Walking an arc backwards turns it the other way.
            Some((center, cw)) => Seg::Arc {
                to,
                center,
                cw: cw != reversed,
            },
            None => Seg::Line(to),
        }
    }
}

/// Chains line and arc features into closed loops; open ends are dropped.
/// Works in the job's own coordinates.
fn loops_of(features: &[crate::features::Feature]) -> Vec<Contour> {
    let mut edges: Vec<Edge> = Vec::new();
    let mut surfaces: Vec<Contour> = Vec::new();
    for f in features {
        match &f.shape {
            Shape::Line { start, end, .. } => edges.push(Edge {
                a: *start,
                b: *end,
                arc: None,
                used: false,
            }),
            Shape::Arc {
                start,
                end,
                center,
                cw,
                ..
            } => edges.push(Edge {
                a: *start,
                b: *end,
                arc: Some((*center, *cw)),
                used: false,
            }),
            Shape::Surface { contours } => surfaces.extend(contours.iter().cloned()),
            _ => {}
        }
    }
    // A layer that draws the outline as a filled surface gives its
    // contours directly.
    let mut out = surfaces;
    let near = |a: Point, b: Point| (a.x - b.x).hypot(a.y - b.y) <= CHAIN_TOL;
    while let Some(first) = edges.iter().position(|e| !e.used) {
        edges[first].used = true;
        let start = edges[first].a;
        let mut cur = edges[first].b;
        let mut segs = vec![edges[first].seg(false)];
        loop {
            if near(cur, start) {
                out.push(Contour {
                    island: true,
                    start,
                    segs,
                });
                break;
            }
            let next = edges
                .iter()
                .position(|e| !e.used && (near(e.a, cur) || near(e.b, cur)));
            let Some(i) = next else {
                // An open chain: not a loop, dropped.
                break;
            };
            edges[i].used = true;
            let reversed = !near(edges[i].a, cur);
            segs.push(edges[i].seg(reversed));
            cur = if reversed { edges[i].a } else { edges[i].b };
        }
    }
    out
}

/// The candidate layers, in the order they are tried: rout layers first
/// (ODB++ says what they are), then document layers whose name reads like
/// an outline.
pub fn candidates(job: &Job) -> Vec<String> {
    let mut rout = Vec::new();
    let mut named = Vec::new();
    for l in &job.matrix.layers {
        if l.kind == LayerType::Rout {
            rout.push(l.name.clone());
        } else if matches!(l.kind, LayerType::Document | LayerType::Other)
            && name_reads_like_outline(&l.name)
        {
            named.push(l.name.clone());
        }
    }
    rout.extend(named);
    rout
}

/// The loops a layer draws, when they are closed and hold `parts`.
fn layer_loops(job: &Job, step: &str, layer: &str, parts: &[Point]) -> Option<Vec<Contour>> {
    let f = job.features(step, layer).ok()?;
    let loops = loops_of(&f.features);
    if loops.is_empty() {
        return None;
    }
    (inside_share(&loops, parts) >= INSIDE_SHARE).then_some(loops)
}

/// Picks the outline: the profile unless the job says it cannot be this
/// board, then a layer that can. `forced` is the user's own choice: a
/// layer name, or [`FORCE_PROFILE`].
pub fn choose(
    job: &Job,
    step: &str,
    profile: Vec<Contour>,
    parts: &[Point],
    forced: Option<&str>,
) -> Choice {
    let mut notes = Vec::new();
    if let Some(f) = forced.map(str::trim).filter(|f| !f.is_empty()) {
        if f.eq_ignore_ascii_case(FORCE_PROFILE) {
            return Choice {
                contours: profile,
                source: OutlineSource::Profile,
                notes,
            };
        }
        let name = job
            .matrix
            .layers
            .iter()
            .map(|l| l.name.clone())
            .find(|n| n.eq_ignore_ascii_case(f))
            .unwrap_or_else(|| f.to_string());
        match job.features(step, &name).ok().map(|x| loops_of(&x.features)) {
            Some(l) if !l.is_empty() => {
                return Choice {
                    contours: l,
                    source: OutlineSource::Layer(name),
                    notes,
                }
            }
            _ => notes.push(format!(
                "the outline layer {name} chosen for this job draws no closed outline; the step profile is used"
            )),
        }
        return Choice {
            contours: profile,
            source: OutlineSource::Profile,
            notes,
        };
    }
    // Too few components to judge: the profile stands.
    if parts.len() < MIN_PARTS {
        return Choice {
            contours: profile,
            source: OutlineSource::Profile,
            notes,
        };
    }
    let share = inside_share(&profile, parts);
    if share > 1.0 - OUTSIDE_SHARE {
        return Choice {
            contours: profile,
            source: OutlineSource::Profile,
            notes,
        };
    }
    let outside = ((1.0 - share) * 100.0).round();
    for name in candidates(job) {
        if let Some(l) = layer_loops(job, step, &name, parts) {
            notes.push(format!(
                "the step profile is not this board ({outside:.0}% of the {} components lie outside it); the outline was taken from the layer {name}",
                parts.len()
            ));
            return Choice {
                contours: l,
                source: OutlineSource::Layer(name),
                notes,
            };
        }
    }
    notes.push(format!(
        "the step profile is not this board ({outside:.0}% of the {} components lie outside it) and no layer draws a closed outline around them; the profile is used as it is",
        parts.len()
    ));
    Choice {
        contours: profile,
        source: OutlineSource::Profile,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn job() -> Job {
        Job::open(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/altium-profile"),
        )
        .unwrap()
    }

    /// The components of a step, in the job's own coordinates.
    fn parts(job: &Job, step: &str) -> Vec<Point> {
        let mut v = Vec::new();
        for bottom in [false, true] {
            v.extend(job.components(step, bottom).unwrap().0.iter().map(|c| c.at));
        }
        v
    }

    #[test]
    fn names_that_read_like_an_outline() {
        for yes in [
            "BOARD_OUTLINE_M8",
            "board_outline",
            "Outline",
            "OUTLINE_M13",
            "mech-rout",
            "Board Profile",
            "edge_m1",
            "CONTOUR",
        ] {
            assert!(name_reads_like_outline(yes), "{yes}");
        }
        for no in [
            "KEEP-OUT_LAYER",
            "TOP_OVERLAY",
            "keepout_m9",
            "top_layer",
            "drill_guide",
            "assy",
            "",
            "outlook",
        ] {
            assert!(!name_reads_like_outline(no), "{no}");
        }
    }

    #[test]
    fn a_profile_that_is_not_the_board_is_replaced_by_the_right_layer() {
        let j = job();
        let step = j.board_step(None).unwrap();
        let profile = j.profile(&step).unwrap();
        // The fixture's profile is a 6 mm circle; the board is 60 x 40.
        let pb = crate::geom::bbox(&profile).unwrap();
        assert!(pb.width() < 7.0 && pb.height() < 7.0);
        let parts = parts(&j, &step);
        assert!(parts.len() >= MIN_PARTS);
        let c = choose(&j, &step, profile.clone(), &parts, None);
        assert_eq!(
            c.source,
            kdraft_board::OutlineSource::Layer("BOARD_OUTLINE_M8".into())
        );
        let b = crate::geom::bbox(&c.contours).unwrap();
        assert_eq!((b.width(), b.height()), (60.0, 40.0));
        assert_eq!(c.notes.len(), 1);
        assert!(
            c.notes[0].contains("the layer BOARD_OUTLINE_M8"),
            "{:?}",
            c.notes
        );
        // Rout layers are tried first (ODB++ says what they are); this
        // one draws an open line, so the named layer wins. The keep-out
        // layer is a closed loop around the board too and is not a
        // candidate at all.
        assert_eq!(
            candidates(&j),
            vec!["ROUT".to_string(), "BOARD_OUTLINE_M8".to_string()]
        );
    }

    #[test]
    fn the_user_can_force_the_profile_or_a_layer() {
        let j = job();
        let step = j.board_step(None).unwrap();
        let profile = j.profile(&step).unwrap();
        let parts = parts(&j, &step);
        let c = choose(&j, &step, profile.clone(), &parts, Some("profile"));
        assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
        assert!(c.notes.is_empty());
        assert!(crate::geom::bbox(&c.contours).unwrap().width() < 7.0);
        // A layer by name, whatever its name says: the keep-out loop is
        // 56 x 36 mm.
        let c = choose(&j, &step, profile.clone(), &parts, Some("KEEP-OUT_LAYER"));
        assert_eq!(
            c.source,
            kdraft_board::OutlineSource::Layer("KEEP-OUT_LAYER".into())
        );
        let b = crate::geom::bbox(&c.contours).unwrap();
        assert_eq!((b.width(), b.height()), (56.0, 36.0));
        // A layer that draws no closed loop, and one that is not there:
        // the profile, with a reason.
        for name in ["TOP_SILK", "NO_SUCH_LAYER"] {
            let c = choose(&j, &step, profile.clone(), &parts, Some(name));
            assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
            assert!(c.notes[0].contains(name), "{:?}", c.notes);
        }
    }

    #[test]
    fn a_small_board_keeps_its_profile() {
        let j = job();
        let step = j.board_step(None).unwrap();
        // A board of 20 x 15 mm at the origin, with a few components off
        // it (panel rails, a part on a carrier): the profile stands.
        let board = vec![crate::geom::Contour::polygon(&[
            Point::new(0.0, 0.0),
            Point::new(20.0, 0.0),
            Point::new(20.0, 15.0),
            Point::new(0.0, 15.0),
        ])];
        let mut parts: Vec<Point> = (0..9)
            .map(|i| Point::new(2.0 + f64::from(i), 2.0 + f64::from(i % 5)))
            .collect();
        parts.push(Point::new(-30.0, 40.0));
        parts.push(Point::new(50.0, -20.0));
        let c = choose(&j, &step, board.clone(), &parts, None);
        assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
        assert!(c.notes.is_empty());
        // Even when a majority sits off the board, the layer must hold
        // nearly all of them to replace the profile: here it does not.
        let far: Vec<Point> = (0..20)
            .map(|i| Point::new(-100.0 - f64::from(i), -100.0))
            .collect();
        let c = choose(&j, &step, board, &far, None);
        assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
        assert!(
            c.notes[0].contains("no layer draws a closed outline"),
            "{:?}",
            c.notes
        );
    }

    #[test]
    fn too_few_components_judge_nothing() {
        let j = job();
        let step = j.board_step(None).unwrap();
        let profile = j.profile(&step).unwrap();
        let parts: Vec<Point> = (0..MIN_PARTS - 1)
            .map(|i| Point::new(100.0 + i as f64, 100.0))
            .collect();
        let c = choose(&j, &step, profile, &parts, None);
        assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
        assert!(c.notes.is_empty());
    }

    #[test]
    fn a_component_overhanging_the_edge_is_still_on_the_board() {
        let j = job();
        let step = j.board_step(None).unwrap();
        let board = vec![crate::geom::Contour::polygon(&[
            Point::new(0.0, 0.0),
            Point::new(20.0, 0.0),
            Point::new(20.0, 15.0),
            Point::new(0.0, 15.0),
        ])];
        // Origins just outside the edge (a connector hanging over it).
        let parts: Vec<Point> = (0..10)
            .map(|i| Point::new(20.0 + EDGE_TOL * 0.9, f64::from(i)))
            .collect();
        let c = choose(&j, &step, board, &parts, None);
        assert_eq!(c.source, kdraft_board::OutlineSource::Profile);
    }
}

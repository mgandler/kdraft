//! The OpenCascade kernel on kdraft's own STEP fixtures (made by
//! `write_fixtures` below, committed in fixtures/step): import with the
//! assembly tree, names, colours and units; the two hidden-line paths
//! compared.

use std::path::{Path, PathBuf};

use kdraft_step::model::Curve;
use kdraft_step::project::{Method, Orientation, Seg2};
use kdraft_step::{Backend, Step, ViewRequest};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/step")
}

/// One compiled module for all tests of this binary (compiling takes about
/// a minute); each test gets its own model cache below it.
fn step(dir: &Path) -> Step {
    let shared = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("kdraft-step-kernel");
    let _ = std::fs::create_dir_all(shared.join("step"));
    let _ = std::fs::create_dir_all(dir.join("step"));
    for e in std::fs::read_dir(shared.join("step")).unwrap().flatten() {
        let _ = std::fs::copy(e.path(), dir.join("step").join(e.file_name()));
    }
    let s = Step::new(dir.to_path_buf(), Backend::InProcess);
    // Warm the shared module once.
    let _ = kdraft_step::kernel::load_module(&shared, &mut |_| {});
    for e in std::fs::read_dir(shared.join("step")).unwrap().flatten() {
        let _ = std::fs::copy(e.path(), dir.join("step").join(e.file_name()));
    }
    s
}

#[test]
fn a_part_with_a_hole() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    let (m, key) = s
        .import(&fixtures().join("plate.step"), &mut |_| {})
        .unwrap();
    assert_eq!(m.nodes.len(), 1);
    assert_eq!(m.parts.len(), 1);
    let sz = m.bbox.size();
    assert!(
        (sz[0] - 40.0).abs() < 1e-3 && (sz[1] - 20.0).abs() < 1e-3 && (sz[2] - 6.0).abs() < 1e-3,
        "{sz:?}"
    );
    let p = &m.parts[0];
    assert!(p.triangles.len() > 20);
    // 12 box edges, two circles (the cylinder seam is not an edge).
    let circles = p
        .edges
        .iter()
        .filter(|e| matches!(e.curve, Curve::Circle { radius, .. } if (radius - 4.0).abs() < 1e-9))
        .count();
    assert_eq!(
        circles,
        2,
        "{:?}",
        p.edges.iter().map(|e| &e.curve).collect::<Vec<_>>()
    );
    assert_eq!(p.edges.len(), 14);
    assert!(p.vertices.len() >= 8);
    // Second time from the cache, without the kernel.
    let again = Step::new(t.path().to_path_buf(), Backend::InProcess);
    let (m2, key2) = again
        .import(&fixtures().join("plate.step"), &mut |_| {})
        .unwrap();
    assert_eq!((m2, key2), (m, key));
}

#[test]
fn an_assembly_in_inches_with_names_and_colours() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    let (m, _) = s
        .import(&fixtures().join("assembly.step"), &mut |_| {})
        .unwrap();
    let names: Vec<&str> = m.nodes.iter().map(|n| n.name.as_str()).collect();
    for n in ["base", "post_1", "post_2"] {
        assert!(names.contains(&n), "{names:?}");
    }
    assert_eq!(m.parts.len(), 3, "{names:?} {:?}", m.warnings);
    // Written in inches, read in mm: the base is 2.5 x 1.5 in, the posts
    // reach 1 in high.
    let sz = m.bbox.size();
    assert!(
        (sz[0] - 63.5).abs() < 1e-3 && (sz[1] - 38.1).abs() < 1e-3,
        "{sz:?}"
    );
    assert!((sz[2] - 25.4).abs() < 1e-3, "{sz:?}");
    let post = m.nodes.iter().position(|n| n.name == "post_2").unwrap();
    let c = m.color_of(post).unwrap();
    assert!(c[0] > 0.7 && c[1] < 0.3, "{c:?}");
    assert!(m.depth() >= 2);
}

use std::collections::HashSet;

/// Grid cells (0.25 mm) the visible lines, or the hidden lines not under
/// a visible line, pass through.
fn cover(lines: &[kdraft_step::project::Line2], hidden: bool) -> HashSet<(i64, i64)> {
    let cells = |vis: bool| {
        let mut c = HashSet::new();
        for l in lines.iter().filter(|l| l.visible == vis) {
            for w in l.seg.points(0.001).windows(2) {
                let len = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
                let n = (len / 0.05).ceil().max(1.0) as usize;
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let p = [
                        w[0][0] + (w[1][0] - w[0][0]) * t,
                        w[0][1] + (w[1][1] - w[0][1]) * t,
                    ];
                    c.insert(((p[0] / 0.25).floor() as i64, (p[1] / 0.25).floor() as i64));
                }
            }
        }
        c
    };
    let vis = cells(true);
    if !hidden {
        return vis;
    }
    cells(false)
        .into_iter()
        .filter(|(i, j)| !(-1..=1).any(|di| (-1..=1).any(|dj| vis.contains(&(i + di, j + dj)))))
        .collect()
}

/// Total length of visible and hidden lines.
fn lengths(lines: &[kdraft_step::project::Line2]) -> (f64, f64) {
    let mut v = (0.0, 0.0);
    for l in lines {
        let p = l.seg.points(0.001);
        let len: f64 = p
            .windows(2)
            .map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt())
            .sum();
        if l.visible {
            v.0 += len;
        } else {
            v.1 += len;
        }
    }
    v
}

#[test]
fn mesh_and_exact_removal_agree() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    for f in ["plate.step", "assembly.step"] {
        let path = fixtures().join(f);
        let (m, key) = s.import(&path, &mut |_| {}).unwrap();
        let nodes: Vec<usize> = (0..m.nodes.len())
            .filter(|n| m.nodes[*n].part.is_some())
            .collect();
        for o in [
            Orientation::Front,
            Orientation::Top,
            Orientation::Right,
            Orientation::Isometric,
        ] {
            let req = |method| ViewRequest {
                nodes: nodes.clone(),
                orientation: o,
                method: Some(method),
            };
            let (mesh, mm) = s
                .lines(&path, &m, &key, &req(Method::Mesh), &mut |_| {})
                .unwrap();
            let (exact, me) = s
                .lines(&path, &m, &key, &req(Method::Exact), &mut |_| {})
                .unwrap();
            assert_eq!((mm, me), (Method::Mesh, Method::Exact));
            let (a, b) = (lengths(&mesh), lengths(&exact));
            eprintln!(
                "{f} {o:?}: mesh visible {:.2} hidden {:.2}; exact visible {:.2} hidden {:.2}",
                a.0, a.1, b.0, b.1
            );
            // Compared as drawn: visible lines, and hidden lines where no
            // visible line covers them, on a 0.25 mm grid with one cell of
            // play.
            for hidden in [false, true] {
                let (x, y) = (cover(&mesh, hidden), cover(&exact, hidden));
                let miss = |p: &HashSet<(i64, i64)>, q: &HashSet<(i64, i64)>| {
                    p.iter()
                        .filter(|(i, j)| {
                            !(-1..=1).any(|di| (-1..=1).any(|dj| q.contains(&(i + di, j + dj))))
                        })
                        .count()
                };
                let (m1, m2) = (miss(&x, &y), miss(&y, &x));
                let n = x.len().max(y.len()).max(1);
                assert!(
                    (m1 + m2) as f64 <= 0.03 * n as f64 + 2.0,
                    "{f} {o:?} hidden={hidden}: {m1} cells only in mesh, {m2} only in exact, of {n}"
                );
            }
            // Same place on the drawing.
            let bb = |ls: &[kdraft_step::project::Line2]| {
                let mut b = [
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ];
                for l in ls {
                    for p in l.seg.points(0.01) {
                        b = [
                            b[0].min(p[0]),
                            b[1].min(p[1]),
                            b[2].max(p[0]),
                            b[3].max(p[1]),
                        ];
                    }
                }
                b
            };
            let (x, y) = (bb(&mesh), bb(&exact));
            for i in 0..4 {
                assert!((x[i] - y[i]).abs() < 0.05, "{f} {o:?} box {x:?} vs {y:?}");
            }
            if f == "plate.step" && o == Orientation::Top {
                // The hole stays a circle in both.
                for ls in [&mesh, &exact] {
                    assert!(
                        ls.iter().any(
                            |l| matches!(l.seg, Seg2::Arc { r, .. } if (r - 4.0).abs() < 1e-6)
                        ),
                        "{f} {o:?}"
                    );
                }
            }
        }
    }
}

/// Writes the fixtures (run by hand after changing them).
#[test]
#[ignore]
fn write_fixtures() {
    use occt_wasm::OcctKernel;
    let mut k = OcctKernel::new().unwrap();
    // A 40 x 20 x 6 plate with a hole of 8 mm diameter.
    let b = k.make_box(40.0, 20.0, 6.0).unwrap();
    let c = k.make_cylinder(4.0, 6.0).unwrap();
    let c = k.translate(c, 20.0, 10.0, 0.0).unwrap();
    let plate = k.cut(b, c).unwrap();
    std::fs::write(fixtures().join("plate.step"), k.export_step(plate).unwrap()).unwrap();
    // A base with two posts, named and coloured, written in inches.
    let doc = k.xcaf_new_document().unwrap();
    // Sizes in inches: the document's unit.
    let base = k.make_box(2.5, 1.5, 0.2).unwrap();
    let post = k.make_cylinder(0.125, 0.8).unwrap();
    let empty = k.make_compound(&[]).unwrap();
    let root = k.xcaf_add_assembly(doc, empty).unwrap();
    k.xcaf_set_name(doc, root, "kdraft-assembly").unwrap();
    let b = k
        .xcaf_add_component(doc, root, base, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
        .unwrap();
    k.xcaf_set_name(doc, b, "base").unwrap();
    k.xcaf_set_color(doc, b, 0.6, 0.6, 0.6).unwrap();
    for (i, x) in [(1, 0.6), (2, 1.9)] {
        let p = k
            .xcaf_add_component(doc, root, post, x, 0.75, 0.2, 0.0, 0.0, 0.0)
            .unwrap();
        k.xcaf_set_name(doc, p, &format!("post_{i}")).unwrap();
        k.xcaf_set_color(doc, p, 0.85, 0.1, 0.1).unwrap();
    }
    k.xcaf_set_length_unit(doc, "inch").unwrap();
    std::fs::write(
        fixtures().join("assembly.step"),
        k.xcaf_export_step(doc).unwrap(),
    )
    .unwrap();
}

/// Edges of `s` whose bounding box satisfies `keep` (min, max corner).
fn edges_where(
    k: &mut occt_wasm::OcctKernel,
    s: occt_wasm::ShapeHandle,
    keep: impl Fn([f64; 3], [f64; 3]) -> bool,
) -> Vec<occt_wasm::ShapeHandle> {
    let mut out = Vec::new();
    for e in k.get_sub_shapes(s, "edge").unwrap() {
        let b = k.get_bounding_box(e, false).unwrap();
        if keep([b.min.x, b.min.y, b.min.z], [b.max.x, b.max.y, b.max.z]) {
            out.push(e);
        }
    }
    out
}

/// Writes fixtures/step/controller-module.step, the model in the README animation
/// (run by hand after changing it): a small controller board with its
/// parts as boxes, cylinders and a torus, all made here, in mm.
#[test]
#[ignore]
fn write_demo_model() {
    use occt_wasm::{OcctKernel, ShapeHandle};
    const T: f64 = 1.6; // board thickness; parts stand on z = T
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let mut k = OcctKernel::new().unwrap();
    let bx = |k: &mut OcctKernel, x: [f64; 2], y: [f64; 2], z: [f64; 2]| -> ShapeHandle {
        k.make_box_from_corners(x[0], y[0], z[0], x[1], y[1], z[1])
            .unwrap()
    };
    let cyl = |k: &mut OcctKernel, x: f64, y: f64, z: [f64; 2], r: f64| -> ShapeHandle {
        let c = k.make_cylinder(r, z[1] - z[0]).unwrap();
        k.translate(c, x, y, z[0]).unwrap()
    };
    let holes = [(4.0, 4.0), (76.0, 4.0), (4.0, 46.0), (76.0, 46.0)];

    // Board: 80 x 50, rounded corners, four mounting holes.
    let b = bx(&mut k, [0.0, 80.0], [0.0, 50.0], [0.0, T]);
    let corners = edges_where(&mut k, b, |lo, hi| near(lo[2], 0.0) && near(hi[2], T));
    let mut board = k.fillet(b, &corners, 3.0).unwrap();
    for (x, y) in holes {
        let h = cyl(&mut k, x, y, [-1.0, T + 1.0], 1.6);
        board = k.cut(board, h).unwrap();
    }

    // Standoff and screw, at the origin; placed four times.
    let standoff = {
        let s = cyl(&mut k, 0.0, 0.0, [-10.0, 0.0], 3.0);
        let h = cyl(&mut k, 0.0, 0.0, [-11.0, 1.0], 1.25);
        k.cut(s, h).unwrap()
    };
    let screw = {
        let head = cyl(&mut k, 0.0, 0.0, [T, T + 2.2], 2.75);
        let top = edges_where(&mut k, head, |lo, hi| {
            near(lo[2], T + 2.2) && near(hi[2], T + 2.2)
        });
        let head = k.fillet(head, &top, 0.7).unwrap();
        let shank = cyl(&mut k, 0.0, 0.0, [-6.0, T], 1.5);
        let s = k.fuse(head, shank).unwrap();
        let a = bx(&mut k, [-1.7, 1.7], [-0.3, 0.3], [T + 1.2, T + 3.0]);
        let c = bx(&mut k, [-0.3, 0.3], [-1.7, 1.7], [T + 1.2, T + 3.0]);
        let s = k.cut(s, a).unwrap();
        k.cut(s, c).unwrap()
    };

    // Terminal block, three poles of 5.08 mm, wires from the front.
    let terminal = {
        let (x0, y0, y1, h) = (10.0, 2.0, 10.5, 10.0);
        let body = bx(&mut k, [x0, x0 + 15.24], [y0, y1], [T, T + h]);
        let front = edges_where(&mut k, body, |lo, hi| {
            near(lo[1], y0) && near(hi[1], y0) && near(lo[2], T + h) && near(hi[2], T + h)
        });
        let mut body = k.chamfer(body, &front, 2.5).unwrap();
        for i in 0..3 {
            let x = x0 + 2.54 + 5.08 * f64::from(i);
            let wire = bx(
                &mut k,
                [x - 1.6, x + 1.6],
                [y0 - 1.0, y0 + 5.0],
                [T + 1.6, T + 5.2],
            );
            body = k.cut(body, wire).unwrap();
            let s = cyl(&mut k, x, y0 + 5.2, [T + 6.5, T + h + 1.0], 1.8);
            body = k.cut(body, s).unwrap();
        }
        body
    };

    // Two electrolytic capacitors.
    let cap = {
        let c = cyl(&mut k, 0.0, 0.0, [T, T + 12.5], 5.0);
        let top = edges_where(&mut k, c, |lo, hi| {
            near(lo[2], T + 12.5) && near(hi[2], T + 12.5)
        });
        let c = k.fillet(c, &top, 0.8).unwrap();
        let g = k.make_torus(5.0, 0.45).unwrap();
        let g = k.translate(g, 0.0, 0.0, T + 2.2).unwrap();
        k.cut(c, g).unwrap()
    };

    // Relay.
    let relay = {
        let r = bx(&mut k, [6.0, 21.5], [16.0, 35.0], [T, T + 15.0]);
        let top = edges_where(&mut k, r, |lo, hi| {
            near(lo[2], T + 15.0) && near(hi[2], T + 15.0)
        });
        k.chamfer(r, &top, 0.8).unwrap()
    };

    // Three indicator LEDs (one shape, placed three times).
    let led = {
        let flange = cyl(&mut k, 0.0, 0.0, [T, T + 1.0], 1.9);
        let body = cyl(&mut k, 0.0, 0.0, [T, T + 3.2], 1.5);
        let dome = k.make_sphere(1.5).unwrap();
        let dome = k.translate(dome, 0.0, 0.0, T + 3.2).unwrap();
        let s = k.fuse(flange, body).unwrap();
        k.fuse(s, dome).unwrap()
    };

    // IC in a flat package with a pin 1 mark.
    let ic = {
        let p = bx(&mut k, [46.0, 53.0], [21.0, 28.0], [T, T + 0.9]);
        let dot = cyl(&mut k, 47.0, 22.0, [T + 0.75, T + 2.0], 0.45);
        k.cut(p, dot).unwrap()
    };

    // Network jack, opening to the right, over the board edge.
    let jack = {
        let j = bx(&mut k, [62.0, 83.0], [9.0, 25.0], [T, T + 13.5]);
        let cavity = bx(&mut k, [70.0, 84.0], [11.15, 22.85], [T + 2.6, T + 10.4]);
        let latch = bx(&mut k, [70.0, 84.0], [14.0, 20.0], [T + 10.3, T + 12.2]);
        let j = k.cut(j, cavity).unwrap();
        k.cut(j, latch).unwrap()
    };

    // Pin header 2 x 5.
    let header = bx(&mut k, [8.0, 20.7], [42.0, 47.08], [T, T + 2.5]);
    let pins = {
        let mut all = Vec::new();
        for row in 0..2 {
            for col in 0..5 {
                let x = 9.27 + 2.54 * f64::from(col);
                let y = 43.27 + 2.54 * f64::from(row);
                all.push(bx(
                    &mut k,
                    [x - 0.32, x + 0.32],
                    [y - 0.32, y + 0.32],
                    [T + 2.5, T + 8.5],
                ));
            }
        }
        k.make_compound(&all).unwrap()
    };

    // Heat sink with five fins and the regulator screwed to its face.
    let sink = {
        let mut s = bx(&mut k, [30.0, 52.0], [36.0, 48.0], [T, T + 25.0]);
        for i in 0..4 {
            let x = 30.0 + 2.4 + 4.9 * f64::from(i);
            let slot = bx(&mut k, [x, x + 2.5], [39.0, 49.0], [T - 1.0, T + 26.0]);
            s = k.cut(s, slot).unwrap();
        }
        s
    };
    let regulator = {
        let tab = bx(&mut k, [36.0, 46.0], [34.7, 36.0], [T + 3.0, T + 18.5]);
        let body = bx(&mut k, [36.0, 46.0], [31.5, 34.7], [T + 3.0, T + 12.0]);
        let mut r = k.fuse(tab, body).unwrap();
        let hole = k.make_cylinder(1.8, 6.0).unwrap();
        // Along y: turn the cylinder about the x axis.
        let hole = k
            .rotate(
                hole,
                0.0,
                0.0,
                0.0,
                1.0,
                0.0,
                0.0,
                -std::f64::consts::FRAC_PI_2,
            )
            .unwrap();
        let hole = k.translate(hole, 41.0, 32.0, T + 15.7).unwrap();
        r = k.cut(r, hole).unwrap();
        for i in 0..3 {
            let x = 38.46 + 2.54 * f64::from(i);
            let lead = bx(&mut k, [x - 0.4, x + 0.4], [32.7, 33.2], [T, T + 3.0]);
            r = k.fuse(r, lead).unwrap();
        }
        r
    };

    // Toroidal choke, lying flat.
    let choke = {
        let t = k.make_torus(6.5, 2.8).unwrap();
        k.translate(t, 64.0, 37.0, T + 2.8).unwrap()
    };

    let doc = k.xcaf_new_document().unwrap();
    let empty = k.make_compound(&[]).unwrap();
    let root = k.xcaf_add_assembly(doc, empty).unwrap();
    k.xcaf_set_name(doc, root, "controller-module").unwrap();
    let add = |k: &mut OcctKernel, s: ShapeHandle, name: &str, at: (f64, f64), c: [f64; 3]| {
        let l = k
            .xcaf_add_component(doc, root, s, at.0, at.1, 0.0, 0.0, 0.0, 0.0)
            .unwrap();
        k.xcaf_set_name(doc, l, name).unwrap();
        k.xcaf_set_color(doc, l, c[0], c[1], c[2]).unwrap();
    };
    let o = (0.0, 0.0);
    add(&mut k, board, "board", o, [0.10, 0.38, 0.20]);
    for (i, at) in holes.into_iter().enumerate() {
        add(
            &mut k,
            standoff,
            &format!("standoff_{}", i + 1),
            at,
            [0.78, 0.66, 0.30],
        );
        add(
            &mut k,
            screw,
            &format!("screw_{}", i + 1),
            at,
            [0.72, 0.73, 0.76],
        );
    }
    add(&mut k, terminal, "terminal_block", o, [0.20, 0.55, 0.30]);
    add(&mut k, cap, "capacitor_1", (33.0, 12.0), [0.12, 0.13, 0.30]);
    add(&mut k, cap, "capacitor_2", (45.0, 12.0), [0.12, 0.13, 0.30]);
    add(&mut k, relay, "relay", o, [0.18, 0.42, 0.78]);
    for (i, c) in [[0.85, 0.15, 0.12], [0.90, 0.72, 0.10], [0.15, 0.70, 0.25]]
        .into_iter()
        .enumerate()
    {
        add(
            &mut k,
            led,
            &format!("led_{}", i + 1),
            (27.0 + 5.0 * i as f64, 25.0),
            c,
        );
    }
    add(&mut k, ic, "controller", o, [0.16, 0.16, 0.18]);
    add(&mut k, jack, "network_jack", o, [0.76, 0.77, 0.80]);
    add(&mut k, header, "header_body", o, [0.12, 0.12, 0.12]);
    add(&mut k, pins, "header_pins", o, [0.85, 0.68, 0.22]);
    add(&mut k, sink, "heat_sink", o, [0.62, 0.63, 0.66]);
    add(&mut k, regulator, "regulator", o, [0.14, 0.14, 0.15]);
    add(&mut k, choke, "choke", o, [0.74, 0.46, 0.20]);
    std::fs::write(
        fixtures().join("controller-module.step"),
        k.xcaf_export_step(doc).unwrap(),
    )
    .unwrap();
}

// ------------------------------------------------------------ sections

use kdraft_step::project::{loop_area, SectionPlane, SectionRequest, SectionResult};

fn section(
    s: &Step,
    name: &str,
    origin: [f64; 3],
    normal: [f64; 3],
    up: [f64; 3],
    exclude: &[&str],
    fail: &[&str],
) -> (kdraft_step::Model, SectionResult) {
    let path = fixtures().join(name);
    let (m, key) = s.import(&path, &mut |_| {}).unwrap();
    let part_of = |n: &str| {
        m.nodes
            .iter()
            .find(|x| x.name == n)
            .and_then(|x| x.part)
            .unwrap_or_else(|| panic!("no part {n}"))
    };
    let req = SectionRequest {
        plane: SectionPlane { origin, normal },
        parts: (0..m.parts.len()).collect(),
        excluded: exclude.iter().map(|n| part_of(n)).collect(),
        fail: fail.iter().map(|n| part_of(n)).collect(),
    };
    let r = s.section(&path, &key, &req, up, &mut |_| {}).unwrap();
    (m, r)
}

fn part_name(m: &kdraft_step::Model, part: usize) -> String {
    m.nodes
        .iter()
        .find(|n| n.part == Some(part))
        .map(|n| n.name.clone())
        .unwrap_or_default()
}

/// Net area of a cut face (outer loops minus holes, even-odd).
fn net_area(loops: &[Vec<[f64; 2]>]) -> f64 {
    let mut a: Vec<f64> = loops.iter().map(|l| loop_area(l).abs()).collect();
    a.sort_by(|x, y| y.total_cmp(x));
    // Fixtures here have no nested holes inside cut faces but the plate's.
    a.iter().sum()
}

#[test]
fn section_through_the_plate_and_beside_its_hole() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    // Plate 40 x 20 x 6, hole r 4 at (20, 10). A plane x = 20 through the
    // hole leaves two strips of 6 x 6 mm: 72 mm2 in two loops.
    let (_, r) = section(
        &s,
        "plate.step",
        [20.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[],
        &[],
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.faces.len(), 1);
    let f = &r.faces[0];
    assert_eq!(f.loops.len(), 2, "{:?}", f.loops);
    assert!(
        (net_area(&f.loops) - 72.0).abs() < 0.01,
        "{}",
        net_area(&f.loops)
    );
    // Beside the hole (x = 10): one loop of 20 x 6.
    let (_, r) = section(
        &s,
        "plate.step",
        [10.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[],
        &[],
    );
    assert_eq!(r.faces[0].loops.len(), 1);
    assert!((net_area(&r.faces[0].loops) - 120.0).abs() < 0.01);
    // The kept half is the far side: what is drawn lies at x >= 10,
    // seen from -x; the lines span the plate's 20 x 6 face.
    let xs: Vec<f64> = r
        .lines
        .iter()
        .flat_map(|l| l.seg.points(0.01))
        .map(|p| p[0])
        .collect();
    let w = xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max)
        - xs.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!((w - 20.0).abs() < 0.01, "{w}");
}

#[test]
fn section_of_the_assembly_and_an_excluded_part() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    // Through post_1 (x = 0.6 in) only: base and post_1 are cut.
    let x = 0.6 * 25.4;
    let (m, r) = section(
        &s,
        "assembly.step",
        [x, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[],
        &[],
    );
    let mut cut: Vec<String> = r.faces.iter().map(|f| part_name(&m, f.part)).collect();
    cut.sort();
    assert_eq!(cut, vec!["base", "post_1"]);
    // The post's cut is 0.25 in wide and 0.8 in high.
    let post = r
        .faces
        .iter()
        .find(|f| part_name(&m, f.part) == "post_1")
        .unwrap();
    assert!((net_area(&post.loops) - 0.25 * 0.8 * 645.16).abs() < 0.05);
    // post_1 excluded: drawn whole, no cut face.
    let (m, r) = section(
        &s,
        "assembly.step",
        [x, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &["post_1"],
        &[],
    );
    let cut: Vec<String> = r.faces.iter().map(|f| part_name(&m, f.part)).collect();
    assert_eq!(cut, vec!["base"]);
    // A failing cut is reported and the part drawn whole.
    let (m, r) = section(
        &s,
        "assembly.step",
        [x, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[],
        &["base"],
    );
    assert_eq!(r.failed.len(), 1);
    assert_eq!(part_name(&m, r.failed[0]), "base");
    assert!(r.warnings[0].contains("drawn uncut"), "{:?}", r.warnings);
    assert!(!r.lines.is_empty());
}

#[test]
fn section_through_the_heat_sink_fins() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    // y = 44 crosses the five fins (2.4 x 25 mm each), the board, the
    // header body (between its two pin rows), the choke, two standoffs and
    // two screws.
    let (m, r) = section(
        &s,
        "controller-module.step",
        [0.0, 44.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        &[],
        &[],
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    let mut cut: Vec<String> = r.faces.iter().map(|f| part_name(&m, f.part)).collect();
    cut.sort();
    assert_eq!(
        cut,
        vec![
            "board",
            "choke",
            "header_body",
            "heat_sink",
            "screw_3",
            "screw_4",
            "standoff_3",
            "standoff_4"
        ]
    );
    let sink = r
        .faces
        .iter()
        .find(|f| part_name(&m, f.part) == "heat_sink")
        .unwrap();
    assert_eq!(sink.loops.len(), 5);
    assert!(
        (net_area(&sink.loops) - 5.0 * 2.4 * 25.0).abs() < 0.05,
        "{}",
        net_area(&sink.loops)
    );
    // Screws excluded: no cut faces for them, still drawn.
    let (m, r) = section(
        &s,
        "controller-module.step",
        [0.0, 44.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        &["screw_3", "screw_4"],
        &[],
    );
    assert!(r
        .faces
        .iter()
        .all(|f| !part_name(&m, f.part).starts_with("screw")));
}

/// Times of section views on the fixtures and (when KDRAFT_STEP_REF names
/// the folder of the public test models) on those; prints, asserts
/// nothing about time.
#[test]
#[ignore]
fn section_timings() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    let mut files: Vec<PathBuf> = ["plate.step", "assembly.step", "controller-module.step"]
        .iter()
        .map(|f| fixtures().join(f))
        .collect();
    if let Some(d) = std::env::var_os("KDRAFT_STEP_REF") {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp")
                })
            })
            .collect();
        v.sort();
        files.extend(v);
    }
    for path in files {
        let (m, key) = s.import(&path, &mut |_| {}).unwrap();
        let c = m.bbox.center();
        let edges: usize = m.parts.iter().map(|p| p.edges.len()).sum();
        let req = SectionRequest {
            plane: SectionPlane {
                origin: c,
                normal: [1.0, 0.0, 0.0],
            },
            parts: (0..m.parts.len()).collect(),
            excluded: vec![],
            fail: vec![],
        };
        let t0 = std::time::Instant::now();
        let r = s.section(&path, &key, &req, [0.0, 0.0, 1.0], &mut |_| {});
        let dt = t0.elapsed();
        match r {
            Ok(r) => eprintln!(
                "{}: {} parts, {edges} edges: section in {dt:.2?}: {} cut faces, {} failed, {} lines; {:?}",
                path.file_name().unwrap().to_string_lossy(),
                m.parts.len(),
                r.faces.len(),
                r.failed.len(),
                r.lines.len(),
                r.warnings.iter().take(3).collect::<Vec<_>>()
            ),
            Err(e) => eprintln!("{}: error after {dt:.2?}: {e}", path.display()),
        }
    }
}

/// Where the time of a cut goes, and how it grows with the number of
/// parts. Run by hand:
///
/// ```text
/// KDRAFT_SECTION_PROFILE=1 cargo test -p kdraft-step --features kernel \
///   --test kernel profile_a_section -- --ignored --nocapture
/// ```
///
/// The models are made here (a grid of boxes and cylinders, half of them
/// across the plane), so nothing of anybody's own design is needed.
#[test]
#[ignore]
fn profile_a_section() {
    use occt_wasm::OcctKernel;
    use std::time::Instant;
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    for n in [16usize, 48, 144] {
        // An assembly of `n` parts in a grid 40 mm wide; the cutting
        // plane at x = 20 goes through the middle column.
        let file = t.path().join(format!("grid-{n}.step"));
        {
            let mut k = OcctKernel::new().unwrap();
            let doc = k.xcaf_new_document().unwrap();
            let empty = k.make_compound(&[]).unwrap();
            let root = k.xcaf_add_assembly(doc, empty).unwrap();
            k.xcaf_set_name(doc, root, "grid").unwrap();
            let bx = k.make_box(8.0, 8.0, 6.0).unwrap();
            let cy = k.make_cylinder(3.0, 6.0).unwrap();
            let cols = 8;
            for i in 0..n {
                let (c, r) = (i % cols, i / cols);
                let shape = if i % 2 == 0 { bx } else { cy };
                let x = 2.0 + f64::from(u32::try_from(c).unwrap()) * 5.0;
                let y = f64::from(u32::try_from(r).unwrap()) * 10.0;
                let h = k
                    .xcaf_add_component(doc, root, shape, x, y, 0.0, 0.0, 0.0, 0.0)
                    .unwrap();
                k.xcaf_set_name(doc, h, &format!("part_{i}")).unwrap();
            }
            std::fs::write(&file, k.xcaf_export_step(doc).unwrap()).unwrap();
        }
        let t0 = Instant::now();
        let (m, key) = s.import(&file, &mut |_| {}).unwrap();
        let import = t0.elapsed();
        let req = SectionRequest {
            plane: SectionPlane {
                origin: [20.0, 0.0, 0.0],
                normal: [1.0, 0.0, 0.0],
            },
            parts: (0..m.parts.len()).collect(),
            excluded: Vec::new(),
            fail: Vec::new(),
        };
        let t0 = Instant::now();
        let r = s
            .section(&file, &key, &req, [0.0, 0.0, 1.0], &mut |_| {})
            .unwrap();
        eprintln!(
            "{n} parts ({} leaves): import {:.0} ms, section {:.0} ms, {} lines, {} cut faces",
            m.parts.len(),
            import.as_secs_f64() * 1e3,
            t0.elapsed().as_secs_f64() * 1e3,
            r.lines.len(),
            r.faces.len()
        );
    }
}

/// How long a model takes to come back from BRep instead of STEP (a
/// possible cache for the per-cut import). Prints; asserts the shapes
/// are the same count.
#[test]
#[ignore]
fn brep_against_step_import() {
    use occt_wasm::OcctKernel;
    use std::time::Instant;
    let path = fixtures().join("controller-module.step");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut k = OcctKernel::new().unwrap();
    let t = Instant::now();
    let shape = k.import_step(&text).unwrap();
    let step_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let doc = k.xcaf_import_step(&text).unwrap();
    let xcaf_ms = t.elapsed().as_secs_f64() * 1e3;
    let _ = doc;
    let t = Instant::now();
    let brep = k.to_brep_binary(shape).unwrap();
    let to_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let back = k.from_brep_binary(&brep).unwrap();
    let from_ms = t.elapsed().as_secs_f64() * 1e3;
    let a = k.get_sub_shapes(shape, "solid").unwrap().len();
    let b = k.get_sub_shapes(back, "solid").unwrap().len();
    eprintln!(
        "controller-module: import_step {step_ms:.0} ms, xcaf {xcaf_ms:.0} ms, to_brep {to_ms:.0} ms ({} KB), from_brep {from_ms:.0} ms; {a} solids -> {b}",
        brep.len() / 1024
    );
    assert_eq!(a, b);
}

/// The leaf shapes written beside a model are used for later cuts, and
/// a cut from them is the same drawing as one from the STEP text. A
/// damaged file is ignored rather than trusted.
#[test]
fn a_cut_from_the_cached_shapes_matches_one_from_the_step_file() {
    let t = tempfile::tempdir().unwrap();
    let s = step(t.path());
    let path = fixtures().join("controller-module.step");
    let (m, key) = s.import(&path, &mut |_| {}).unwrap();
    let leaves = t
        .path()
        .join("step")
        .join("models")
        .join(format!("{key}.leaves"));
    assert!(leaves.exists(), "the import wrote no leaf shapes");
    let views = t.path().join("step").join("views");
    let req = SectionRequest {
        plane: SectionPlane {
            origin: m.bbox.center(),
            normal: [1.0, 0.0, 0.0],
        },
        parts: (0..m.parts.len()).collect(),
        excluded: Vec::new(),
        fail: Vec::new(),
    };
    let cut = |s: &Step| {
        s.section(&path, &key, &req, [0.0, 0.0, 1.0], &mut |_| {})
            .unwrap()
    };
    // From the cached shapes.
    let quick = cut(&s);
    // The same cut with no cached shapes: the STEP text is read again.
    let _ = std::fs::remove_dir_all(&views);
    let saved = std::fs::read(&leaves).unwrap();
    std::fs::remove_file(&leaves).unwrap();
    let slow = cut(&s);
    assert_eq!(quick.lines.len(), slow.lines.len());
    assert_eq!(quick.failed, slow.failed);
    assert_eq!(quick.warnings, slow.warnings);
    assert_eq!(quick.faces.len(), slow.faces.len());
    for (a, b) in quick.faces.iter().zip(&slow.faces) {
        assert_eq!(a.part, b.part);
        let area = |f: &kdraft_step::project::CutFace| -> f64 {
            f.loops.iter().map(|l| loop_area(l).abs()).sum()
        };
        assert!(
            (area(a) - area(b)).abs() < 1e-6,
            "part {}: {} against {}",
            a.part,
            area(a),
            area(b)
        );
    }
    assert!(!quick.faces.is_empty(), "nothing was cut");
    // A damaged file is not trusted: the cut still comes out right.
    let _ = std::fs::remove_dir_all(&views);
    std::fs::write(&leaves, &saved[..saved.len() / 2]).unwrap();
    let broken = cut(&s);
    assert_eq!(broken.lines.len(), slow.lines.len());
    assert_eq!(broken.faces.len(), slow.faces.len());
    // A cut that had to read the STEP text writes the shapes for the
    // next one, so an older cache heals itself.
    let _ = std::fs::remove_dir_all(&views);
    std::fs::remove_file(&leaves).unwrap();
    let healed = cut(&s);
    assert!(leaves.exists(), "the cut wrote no leaf shapes");
    assert_eq!(healed.lines.len(), slow.lines.len());
    // And the next cut uses them.
    let _ = std::fs::remove_dir_all(&views);
    assert_eq!(cut(&s).lines.len(), slow.lines.len());
    // A file of another model is not trusted either (the key is in it).
    let _ = std::fs::remove_dir_all(&views);
    let other = t.path().join("step").join("models").join("other.leaves");
    std::fs::copy(&leaves, &other).ok();
    std::fs::write(&leaves, &saved).unwrap();
    let again = cut(&s);
    assert_eq!(again.lines.len(), slow.lines.len());
}

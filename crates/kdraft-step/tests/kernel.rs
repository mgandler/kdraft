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

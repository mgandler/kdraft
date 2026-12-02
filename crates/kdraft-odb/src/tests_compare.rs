//! User board B: its ODB++ job (KDRAFT_ODB_SAMPLE) against its KiCad file
//! (KDRAFT_ODB_SAMPLE_PCB). Prints counts and differences only; nothing of
//! the board itself.

use std::collections::BTreeMap;
use std::path::PathBuf;

use kdraft_board::copper::CopperShape;
use kdraft_board::geom::{circle_through, Point};
use kdraft_board::outline::PolyItem;
use kdraft_board::{Board, DrillShape};

use crate::geom::{Contour, Seg, Shape};
use crate::job::Job;
use crate::shapes;

fn odb(p: Point) -> Point {
    Point::new(p.x, -p.y)
}

/// Arc through three points (board coordinates) in ODB++ orientation.
fn arc_seg(s: Point, m: Point, e: Point) -> Option<(Point, bool)> {
    let (s, m, e) = (odb(s), odb(m), odb(e));
    let (c, _) = circle_through(s, m, e)?;
    let cross = (m.x - s.x) * (e.y - m.y) - (m.y - s.y) * (e.x - m.x);
    Some((c, cross < 0.0))
}

fn ring(items: &[PolyItem]) -> Contour {
    let mut pts: Vec<(Point, Option<(Point, bool)>)> = Vec::new();
    for it in items {
        match it {
            PolyItem::Point { at } => pts.push((odb(*at), None)),
            PolyItem::Arc { start, mid, end } => {
                pts.push((odb(*start), None));
                pts.push((odb(*end), arc_seg(*start, *mid, *end)));
            }
        }
    }
    let start = pts.first().map_or(Point::ORIGIN, |p| p.0);
    let mut segs: Vec<Seg> = pts
        .iter()
        .skip(1)
        .map(|(p, a)| match a {
            Some((center, cw)) => Seg::Arc {
                to: *p,
                center: *center,
                cw: *cw,
            },
            None => Seg::Line(*p),
        })
        .collect();
    segs.push(Seg::Line(start));
    Contour {
        island: true,
        start,
        segs,
    }
}

fn kicad_shape(s: &CopperShape) -> Shape {
    match s {
        CopperShape::Segment { a, b, width } => vec![shapes::line(odb(*a), odb(*b), *width, true)],
        CopperShape::Arc {
            start,
            mid,
            end,
            width,
        } => match arc_seg(*start, *mid, *end) {
            Some((c, cw)) => shapes::arc(odb(*start), odb(*end), c, cw, *width),
            None => vec![shapes::line(odb(*start), odb(*end), *width, true)],
        },
        CopperShape::Disc { center, radius } => vec![Contour::circle(odb(*center), *radius)],
        CopperShape::Area { rings } => rings.iter().map(|r| ring(r)).collect(),
    }
}

/// Union of shapes as one non-zero image.
fn union_all(parts: Vec<Shape>) -> Shape {
    let feats = crate::features::Features {
        symbols: Vec::new(),
        features: parts
            .into_iter()
            .enumerate()
            .map(|(i, s)| crate::features::Feature {
                shape: crate::features::Shape::Surface { contours: s },
                negative: false,
                attrs: Vec::new(),
                id: None,
                index: i,
                line: 0,
            })
            .collect(),
        ..Default::default()
    };
    shapes::image(&feats, &|_: &str, _: usize| None, 0)
}

fn env(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

#[test]
#[ignore]
fn private_odb_matches_kicad() {
    let (Some(job), Some(pcb)) = (env("KDRAFT_ODB_SAMPLE"), env("KDRAFT_ODB_SAMPLE_PCB")) else {
        eprintln!("KDRAFT_ODB_SAMPLE and KDRAFT_ODB_SAMPLE_PCB not set");
        return;
    };
    let t = std::time::Instant::now();
    let j = Job::open(&job).unwrap();
    let crate::job::StepChoice::One(step) = j.choose_step() else {
        panic!("one step expected")
    };
    let ob = crate::board::board(&j, &step).unwrap();
    let t_odb = t.elapsed();
    let t = std::time::Instant::now();
    let kb = Board::load(&pcb).unwrap();
    eprintln!(
        "odb board {t_odb:?}, kicad board {:?}; {} odb warnings",
        t.elapsed(),
        ob.warnings.len()
    );
    for w in ob.warnings.iter().take(5) {
        eprintln!("  warning: {}", w.chars().take(60).collect::<String>());
    }

    // Outline.
    let (a, b) = (ob.outline.bbox.unwrap(), kb.outline.bbox.unwrap());
    eprintln!(
        "outline: {} vs {} contours, {} vs {} primitives, bbox difference {:.6} mm",
        ob.outline.contours.len(),
        kb.outline.contours.len(),
        ob.outline.primitives.len(),
        kb.outline.primitives.len(),
        (a.min.x - b.min.x)
            .abs()
            .max((a.min.y - b.min.y).abs())
            .max((a.max.x - b.max.x).abs())
            .max((a.max.y - b.max.y).abs())
    );
    assert_eq!(ob.outline.contours.len(), kb.outline.contours.len());
    assert!(a.approx_eq(&b, 1e-3));

    // Holes per size, plating and kind.
    let key = |h: &kdraft_board::Hole| {
        let (w, l) = match h.shape {
            DrillShape::Round { diameter } => (diameter, 0.0),
            DrillShape::Oval { width, height } => (width.min(height), width.max(height)),
        };
        (
            (w * 1000.0).round() as i64,
            (l * 1000.0).round() as i64,
            h.plated,
            format!("{:?}", h.kind),
        )
    };
    let count = |b: &Board| {
        let mut m: BTreeMap<_, usize> = BTreeMap::new();
        for h in b.holes() {
            *m.entry(key(&h)).or_default() += 1;
        }
        m
    };
    let (ho, hk) = (count(&ob), count(&kb));
    eprintln!("holes: {} vs {}", ob.holes().len(), kb.holes().len());
    for k in ho
        .keys()
        .chain(hk.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let (x, y) = (
            ho.get(k).copied().unwrap_or(0),
            hk.get(k).copied().unwrap_or(0),
        );
        if x != y {
            eprintln!("  hole {:?}: odb {x}, kicad {y}", k);
        }
    }
    // Same positions, whatever the grouping.
    let mut pos_o: Vec<(i64, i64)> = ob
        .holes()
        .iter()
        .map(|h| {
            (
                (h.position.x * 1e4).round() as i64,
                (h.position.y * 1e4).round() as i64,
            )
        })
        .collect();
    let mut pos_k: Vec<(i64, i64)> = kb
        .holes()
        .iter()
        .map(|h| {
            (
                (h.position.x * 1e4).round() as i64,
                (h.position.y * 1e4).round() as i64,
            )
        })
        .collect();
    pos_o.sort();
    pos_k.sort();
    assert_eq!(pos_o, pos_k, "hole positions");
    assert_eq!(ho, hk, "holes per size, plating and kind");
    // Slots point the same way (a slot turned by 180 degrees is the same).
    let slots = |b: &Board| -> Vec<((i64, i64), i64)> {
        let mut v: Vec<_> = b
            .holes()
            .iter()
            .filter_map(|h| match h.shape {
                DrillShape::Oval { width, height } => {
                    let along = if width >= height {
                        h.rotation
                    } else {
                        h.rotation + 90.0
                    };
                    Some((
                        (
                            (h.position.x * 1e4).round() as i64,
                            (h.position.y * 1e4).round() as i64,
                        ),
                        (along.rem_euclid(180.0) * 100.0).round() as i64 % 18000,
                    ))
                }
                DrillShape::Round { .. } => None,
            })
            .collect();
        v.sort();
        v
    };
    eprintln!("slots: {} vs {}", slots(&ob).len(), slots(&kb).len());
    assert_eq!(slots(&ob), slots(&kb), "slot directions");

    // Components.
    let by_ref = |b: &Board| -> BTreeMap<String, kdraft_board::Footprint> {
        b.footprints
            .iter()
            .filter_map(|f| Some((f.reference.clone()?, f.clone())))
            .collect()
    };
    let (fo, fk) = (by_ref(&ob), by_ref(&kb));
    let missing = fk.keys().filter(|r| !fo.contains_key(*r)).count();
    let extra = fo.keys().filter(|r| !fk.contains_key(*r)).count();
    eprintln!(
        "components: {} vs {}; {missing} only in kicad, {extra} only in odb",
        fo.len(),
        fk.len()
    );
    assert_eq!((missing, extra), (0, 0));
    let (mut dpos, mut drot, mut sides, mut dnp, mut dpad, mut by_position) =
        (0f64, 0, 0, 0, 0f64, 0);
    let (mut pads_missing, mut net_renamed, mut net_other, mut kinds) = (0, 0, 0, 0);
    let norm = |n: &str| n.replace(['/', ' '], "_").to_ascii_lowercase();
    for (r, k) in &fk {
        let Some(o) = fo.get(r) else { continue };
        dpos = dpos.max(o.position.dist(k.position));
        let dr = (o.rotation - k.rotation).rem_euclid(360.0);
        if dr > 1e-6 && dr < 360.0 - 1e-6 {
            drot += 1;
        }
        sides += usize::from(o.side != k.side);
        dnp += usize::from(o.attributes.dnp != k.attributes.dnp);
        for kp in k
            .pads
            .iter()
            .filter(|p| p.layers.iter().any(|l| l.ends_with(".Cu")))
        {
            // Several pads may share number and position (a pad on each
            // side and a hole): prefer the one on the same layers.
            let named = o
                .pads
                .iter()
                .filter(|p| p.number == kp.number && !kp.number.is_empty());
            let near = |p: &&kdraft_board::Pad| {
                let cu = |q: &kdraft_board::Pad| {
                    q.layers
                        .iter()
                        .filter(|l| l.ends_with(".Cu"))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                p.position.dist(kp.position) + if cu(p) == cu(kp) { 0.0 } else { 1e-3 }
            };
            let op = match named.min_by(|a, b| near(a).total_cmp(&near(b))) {
                Some(p) => Some(p),
                None => {
                    // KiCad's exporter names unnamed pads NPTH<n> or PAD<n>.
                    by_position += 1;
                    o.pads.iter().find(|p| p.position.dist(kp.position) < 1e-6)
                }
            };
            let Some(op) = op else {
                pads_missing += 1;
                continue;
            };
            dpad = dpad.max(op.position.dist(kp.position));
            if op.kind != kp.kind {
                kinds += 1;
            }
            match (op.net.as_deref(), kp.net.as_deref()) {
                (a, b) if a == b => {}
                (Some(a), Some(b)) if norm(a) == norm(b) => net_renamed += 1,
                _ => net_other += 1,
            }
        }
    }
    eprintln!(
        "  max position difference {dpos:.6} mm; {drot} rotations, {sides} sides, {dnp} DNP flags differ; max pad difference {dpad:.6} mm; {by_position} unnamed pads matched by position, {pads_missing} missing, {kinds} pad types differ"
    );
    eprintln!(
        "  pad nets: {net_renamed} renamed by the exporter ('/', ' ' to '_'), {net_other} other"
    );
    assert!(dpos < 1e-6 && dpad < 1e-6);
    assert_eq!(
        (drot, sides, dnp, pads_missing, net_other, kinds),
        (0, 0, 0, 0, 0, 0)
    );

    // Stack-up.
    eprintln!(
        "stackup: odb {:?} layers / thickness {:?}; kicad {:?} layers / thickness {:?}",
        ob.stackup.as_ref().map(|s| s.layers.len()),
        ob.thickness,
        kb.stackup.as_ref().map(|s| s.layers.len()),
        kb.thickness
    );
    let kinds = |b: &Board| {
        b.stackup.as_ref().map(|s| {
            s.layers
                .iter()
                .map(|l| format!("{}{}", l.kind, if l.thickness.is_some() { "" } else { "?" }))
                .collect::<Vec<_>>()
        })
    };
    eprintln!("  odb {:?}\n  kicad {:?}", kinds(&ob), kinds(&kb));

    // Copper per layer.
    let syms = shapes::JobSymbols::new(&j);
    let map = ob.origin.as_ref().unwrap().layer_map.clone();
    for name in kb.copper_layers() {
        let Some((_, odb_name)) = map.iter().find(|(k, _)| *k == name) else {
            eprintln!("copper {name}: not in the job");
            continue;
        };
        let t = std::time::Instant::now();
        let f = j.features(&step, odb_name).unwrap();
        let img = shapes::image(&f, &|n: &str, d: usize| syms.get(n, d), 0);
        let t_odb = t.elapsed();
        let t = std::time::Instant::now();
        let items = kb.copper(&name);
        let kimg = union_all(
            items
                .iter()
                .flat_map(|i| i.shapes.iter().map(kicad_shape))
                .collect(),
        );
        let t_k = t.elapsed();
        let (ao, ak) = (shapes::signed_area(&img), shapes::signed_area(&kimg));
        let tol = 1e-5 * ak.abs() + 0.01;
        let only_o = shapes::area_minus(&img, &kimg);
        let only_k = shapes::area_minus(&kimg, &img);
        let counts = f.features.iter().fold([0usize; 4], |mut c, x| {
            match x.shape {
                crate::features::Shape::Line { .. } => c[0] += 1,
                crate::features::Shape::Arc { .. } => c[1] += 1,
                crate::features::Shape::Pad { .. } => c[2] += 1,
                crate::features::Shape::Surface { .. } => c[3] += 1,
                _ => {}
            }
            c
        });
        let kc = items
            .iter()
            .fold(BTreeMap::new(), |mut m: BTreeMap<String, usize>, i| {
                *m.entry(format!("{:?}", i.kind)).or_default() += 1;
                m
            });
        eprintln!(
            "copper {name}: odb L/A/P/S {:?} ({t_odb:?}), kicad {:?} ({t_k:?}); area {ao:.3} vs {ak:.3} mm2; only odb {only_o:.4}, only kicad {only_k:.4}",
            counts, kc
        );
        assert!(only_o.abs() < tol && only_k.abs() < tol, "{name}");
    }
}

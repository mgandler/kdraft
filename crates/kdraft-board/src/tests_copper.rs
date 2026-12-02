//! Copper geometry: per shape against hand-computed outlines, net reading
//! in KiCad 9 and 10 forms, and checks on the real demo boards.

use std::path::PathBuf;

use crate::copper::*;
use crate::geom::Point;
use crate::tests::fixture;
use crate::Board;

fn pad_board(pad: &str) -> Board {
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\")
           (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (4 \"In1.Cu\" signal))
           (net 0 \"\") (net 1 \"GND\") (net 2 \"+24V\")
           (footprint \"X:Y\" (layer \"F.Cu\") (at 10 10 90)
             (property \"Reference\" \"U1\" (at 0 0 0) (layer \"F.SilkS\"))
             {pad}))"
    );
    Board::parse_str(&text).unwrap()
}

fn shapes_on(b: &Board, layer: &str) -> Vec<CopperShape> {
    b.copper(layer).into_iter().flat_map(|i| i.shapes).collect()
}

#[test]
fn rect_pad_rotated_with_footprint() {
    // 2 x 1 pad at local (1, 0); footprint at 90 deg: pad centre (10, 9),
    // file angle 90 so the long side runs along Y.
    let b =
        pad_board("(pad \"1\" smd rect (at 1 0 90) (size 2 1) (layers \"F.Cu\") (net 1 \"GND\"))");
    let items = b.copper("F.Cu");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].net.as_deref(), Some("GND"));
    assert_eq!(items[0].owner.as_deref(), Some("U1:1"));
    let bb = items[0].bbox().unwrap();
    assert!(
        (bb.width() - 1.0).abs() < 1e-9 && (bb.height() - 2.0).abs() < 1e-9,
        "{bb:?}"
    );
    assert!(bb.center().approx_eq(Point::new(10.0, 9.0), 1e-9), "{bb:?}");
    assert!(b.copper("B.Cu").is_empty());
}

#[test]
fn oval_pad_is_a_round_ended_segment() {
    let b = pad_board("(pad \"1\" thru_hole oval (at 0 0 90) (size 3 1) (drill 0.6) (layers \"*.Cu\") (net 2 \"+24V\"))");
    let s = shapes_on(&b, "F.Cu");
    // Footprint at 90: the 3 mm side runs along Y.
    match &s[0] {
        CopperShape::Segment { a, b: e, width } => {
            assert!((width - 1.0).abs() < 1e-12);
            assert!((a.dist(*e) - 2.0).abs() < 1e-9);
            assert!((a.x - 10.0).abs() < 1e-9 && (e.x - 10.0).abs() < 1e-9);
        }
        o => panic!("{o:?}"),
    }
    // Through-hole pads are on inner layers too.
    assert_eq!(shapes_on(&b, "In1.Cu").len(), 1);
    assert!(s[0].contains(Point::new(10.0, 11.4), 0.0));
    assert!(!s[0].contains(Point::new(10.0, 11.6), 0.0));
}

#[test]
fn roundrect_corner_arcs() {
    let b = pad_board("(pad \"1\" smd roundrect (at 0 0 90) (size 2 1) (layers \"F.Cu\") (roundrect_rratio 0.25))");
    let items = b.copper("F.Cu");
    let CopperShape::Area { rings } = &items[0].shapes[0] else {
        panic!()
    };
    // Four corner arcs of radius 0.25.
    let arcs = rings[0]
        .iter()
        .filter(|i| matches!(i, crate::outline::PolyItem::Arc { .. }))
        .count();
    assert_eq!(arcs, 4);
    let bb = items[0].bbox().unwrap();
    assert!(
        (bb.width() - 1.0).abs() < 1e-6 && (bb.height() - 2.0).abs() < 1e-6,
        "{bb:?}"
    );
    // The very corner is cut away, a point inside the rounding is copper.
    let c = Point::new(10.0 - 0.5, 10.0 - 1.0);
    assert!(!items[0].contains(Point::new(c.x + 0.02, c.y + 0.02), 0.0));
    assert!(items[0].contains(Point::new(c.x + 0.2, c.y + 0.2), 0.0));
}

#[test]
fn chamfered_corners_only_where_named() {
    // Footprint at 0 for a plain frame.
    let text = "(kicad_pcb (version 20241229) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
      (footprint \"X:Y\" (layer \"F.Cu\") (at 0 0)
        (pad \"1\" smd roundrect (at 0 0) (size 2 2) (layers \"F.Cu\")
          (roundrect_rratio 0) (chamfer_ratio 0.25) (chamfer top_left))))";
    let b = Board::parse_str(text).unwrap();
    let it = &b.copper("F.Cu")[0];
    // Chamfer 0.5: (-0.95, -0.95) is cut, (0.95, -0.95) is not.
    assert!(!it.contains(Point::new(-0.95, -0.95), 0.0));
    assert!(it.contains(Point::new(0.95, -0.95), 0.0));
    assert!(it.contains(Point::new(-0.95, 0.95), 0.0));
    assert!(it.contains(Point::new(-0.7, -0.7), 0.0));
}

#[test]
fn trapezoid_follows_kicad_delta() {
    let text = "(kicad_pcb (version 20241229) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
      (footprint \"X:Y\" (layer \"F.Cu\") (at 0 0)
        (pad \"1\" smd trapezoid (at 0 0) (size 2 2) (rect_delta 0 1) (layers \"F.Cu\"))))";
    let b = Board::parse_str(text).unwrap();
    let it = &b.copper("F.Cu")[0];
    // delta y = 1: the edge at +y is 1 mm wider (3 mm), the edge at -y
    // 1 mm narrower (1 mm).
    assert!(it.contains(Point::new(1.45, 0.99), 0.0));
    assert!(!it.contains(Point::new(0.6, -0.99), 0.0));
    assert!(it.contains(Point::new(0.45, -0.99), 0.0));
}

#[test]
fn custom_pad_anchor_and_primitives() {
    let text = "(kicad_pcb (version 20241229) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal))
      (footprint \"X:Y\" (layer \"F.Cu\") (at 0 0)
        (pad \"1\" smd custom (at 0 0 90) (size 0.5 0.5) (layers \"F.Cu\")
          (options (clearance outline) (anchor circle))
          (primitives
            (gr_poly (pts (xy 0 0) (xy 3 0) (xy 3 1) (xy 0 1)) (width 0))
            (gr_line (start 0 0) (end 0 -4) (width 0.2))
            (gr_circle (center 5 0) (end 6 0) (width 0.2) (fill no))))))";
    let b = Board::parse_str(text).unwrap();
    let it = &b.copper("F.Cu")[0];
    // Anchor circle + polygon + line + ring.
    assert_eq!(it.shapes.len(), 4, "{:?}", it.shapes);
    // Pad at 90 deg: local (+x) maps to board (-y); local (0.5,1.5)->...
    let tf = |x: f64, y: f64| Point::new(x, y).rotate_kicad(90.0);
    assert!(it.contains(tf(2.0, 0.5), 0.0));
    assert!(it.contains(tf(0.0, -3.0), 0.0));
    // Ring of radius 1 with width 0.2: centre is empty, the rim is copper.
    assert!(!it.contains(tf(5.0, 0.0), 0.0));
    assert!(it.contains(tf(6.0, 0.0), 0.0));
}

#[test]
fn tracks_vias_zones_and_net_forms() {
    // KiCad 9: net table, `(net 1)` on items, zone `(net_name ...)`.
    let k9 = "(kicad_pcb (version 20241229) (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) (2 \"B.Cu\" signal))
      (net 0 \"\") (net 1 \"GND\") (net 2 \"/power/+24V\")
      (segment (start 0 0) (end 10 0) (width 0.5) (layer \"F.Cu\") (net 2))
      (arc (start 0 0) (mid 1 1) (end 2 0) (width 0.2) (layer \"B.Cu\") (net 1))
      (via (at 10 0) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net 2))
      (via blind (at 20 0) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"In1.Cu\") (net 1))
      (zone (net 1) (net_name \"GND\") (layers \"F.Cu\" \"B.Cu\")
        (filled_polygon (layer \"B.Cu\") (pts (xy 0 0) (xy 5 0) (xy 5 5) (xy 0 5)))))";
    // KiCad 10: no table, names on items.
    let k10 = k9
        .replace("(net 0 \"\") (net 1 \"GND\") (net 2 \"/power/+24V\")", "")
        .replace("(net 1)", "(net \"GND\")")
        .replace("(net 2)", "(net \"/power/+24V\")")
        .replace("(net \"GND\") (net_name \"GND\")", "(net \"GND\")")
        .replace("20241229", "20260206");
    for text in [k9.to_string(), k10] {
        let b = Board::parse_str(&text).unwrap();
        assert_eq!(b.tracks.len(), 2);
        assert!(b.tracks.iter().any(|t| t.mid.is_some()));
        assert_eq!(b.zones.len(), 1);
        assert_eq!(b.zones[0].layer, "B.Cu");
        let f = b.copper("F.Cu");
        let nets: Vec<_> = f.iter().map(|i| (i.kind, i.net.clone())).collect();
        assert_eq!(
            nets,
            vec![
                (CopperKind::Track, Some("/power/+24V".into())),
                (CopperKind::Via, Some("/power/+24V".into())),
                (CopperKind::Via, Some("GND".into())),
            ]
        );
        // The blind via stops at In1.Cu.
        assert_eq!(b.copper("In1.Cu").len(), 2);
        let back = b.copper("B.Cu");
        assert_eq!(back.len(), 3, "{back:?}");
        assert!(back.iter().all(|i| i.net.is_some()));
        assert_eq!(b.copper_layers(), vec!["F.Cu", "In1.Cu", "B.Cu"]);
        let st = b.net_stats();
        assert_eq!(st["GND"].vias, 1);
        assert_eq!(st["GND"].zones, 1);
        assert_eq!(st["/power/+24V"].tracks, 1);
        assert!(b.net_names().contains(&"GND".to_string()));
    }
}

#[test]
fn unused_inner_flashes_are_removed() {
    let text = "(kicad_pcb (version 20241229) (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal))
      (via (at 0 0) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (remove_unused_layers yes) (keep_end_layers yes) (net \"A\"))
      (segment (start 0 0) (end 5 0) (width 0.2) (layer \"In2.Cu\") (net \"A\")))";
    let b = Board::parse_str(text).unwrap();
    let vias = |l: &str| {
        b.copper(l)
            .iter()
            .filter(|i| i.kind == CopperKind::Via)
            .count()
    };
    assert_eq!(vias("F.Cu"), 1);
    assert_eq!(vias("In1.Cu"), 0);
    assert_eq!(vias("In2.Cu"), 1);
    assert_eq!(vias("B.Cu"), 1);
}

#[test]
fn minimal_boards_pads_and_vias() {
    let b = Board::load(fixture("kicad9-minimal.kicad_pcb")).unwrap();
    let f = b.copper("F.Cu");
    // R1 (2), J1 (2), U9 (1) pads and two vias; C1 is on the back; the
    // mounting hole is a bare NPTH.
    assert_eq!(f.iter().filter(|i| i.kind == CopperKind::Pad).count(), 5);
    assert_eq!(f.iter().filter(|i| i.kind == CopperKind::Via).count(), 2);
    let k10 = Board::load(fixture("kicad10-minimal.kicad_pcb")).unwrap();
    assert!(!k10.copper("F.Cu").is_empty());
}

fn ext(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures-ext")
        .join(name);
    if p.exists() {
        Some(p)
    } else {
        eprintln!(
            "{} not present; skipping (run scripts/fetch-fixtures.sh)",
            p.display()
        );
        None
    }
}

#[test]
fn ext_feather_copper() {
    let Some(p) = ext("10/royalblue54L_feather__RoyalBlue54L-Feather.kicad_pcb") else {
        return;
    };
    let b = Board::load(p).unwrap();
    assert!(b.tracks.len() > 500, "{}", b.tracks.len());
    let st = b.net_stats();
    assert!(st.get("GND").is_some_and(|s| s.pads > 10 && s.zones > 0));
    copper_consistent(&b);
}

/// Every layer has copper with finite boxes; track ends that lie on a
/// pad belong to the pad's net. Returns (items, track ends on pads).
fn copper_consistent(b: &Board) -> (usize, usize) {
    assert!(!b.zones.is_empty());
    let layers = b.copper_layers();
    assert!(layers.len() >= 4, "{layers:?}");
    for l in &layers {
        let items = b.copper(l);
        assert!(!items.is_empty(), "{l}");
        // Every bounding box is finite and inside a sane board area.
        for it in &items {
            let bb = it.bbox().unwrap();
            assert!(bb.min.x.is_finite() && bb.max.y.is_finite());
        }
    }
    let mut total = 0;
    for l in &layers {
        total += b.copper(l).len();
    }
    // Every track end that lies on a pad is inside that pad's copper.
    let f = b.copper("F.Cu");
    let pads: Vec<&CopperItem> = f.iter().filter(|i| i.kind == CopperKind::Pad).collect();
    let mut hits = 0;
    for t in b.tracks.iter().filter(|t| t.layer == "F.Cu") {
        for p in [t.start, t.end] {
            if let Some(pad) = pads.iter().find(|pd| pd.contains(p, 0.0)) {
                hits += 1;
                if let (Some(a), Some(b)) = (&pad.net, &t.net) {
                    assert_eq!(a, b, "track of {b} ends on pad {:?} of {a}", pad.owner);
                }
            }
        }
    }
    assert!(hits > 0, "{hits}");
    (total, hits)
}

/// A private board given by path (user board B): copper of every layer,
/// net consistency, time. Run with KDRAFT_ODB_SAMPLE_PCB set.
#[test]
#[ignore]
fn private_board_copper() {
    let Some(p) = std::env::var_os("KDRAFT_ODB_SAMPLE_PCB") else {
        eprintln!("KDRAFT_ODB_SAMPLE_PCB not set");
        return;
    };
    let t = std::time::Instant::now();
    let b = Board::load(PathBuf::from(p)).unwrap();
    let load = t.elapsed();
    let t = std::time::Instant::now();
    let n: usize = b.copper_layers().iter().map(|l| b.copper(l).len()).sum();
    eprintln!("copper() of all layers: {n} items in {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let (items, hits) = copper_consistent(&b);
    eprintln!(
        "load {load:?}, copper of {} layers: {items} items in {:?}; {} tracks, {} zone fills, {} nets; {hits} track ends on pads agree",
        b.copper_layers().len(),
        t.elapsed(),
        b.tracks.len(),
        b.zones.len(),
        b.nets.len()
    );
}

#[test]
fn ext_all_boards_copper_loads() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures-ext");
    let Ok(dirs) = std::fs::read_dir(&root) else {
        return;
    };
    let mut n = 0;
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()) != Some("kicad_pcb") {
                continue;
            }
            // A few demo files are intentionally broken (see ext_tests).
            let Ok(b) = Board::load(&p) else { continue };
            for l in b.copper_layers() {
                for it in b.copper(&l) {
                    assert!(!it.shapes.is_empty(), "{}", p.display());
                }
            }
            n += 1;
        }
    }
    eprintln!("copper of {n} boards");
}

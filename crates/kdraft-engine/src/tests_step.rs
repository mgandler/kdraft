//! STEP models in documents: the drawing set of a model without a board,
//! model view options, export as vectors, the projection group's links.

use std::path::PathBuf;

use kdraft_doc::{Item, ViewKind};
use serde_json::json;

use crate::{Registry, Session};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/step")
        .join(name)
}

fn model_views(s: &Session) -> Vec<kdraft_doc::View> {
    s.doc().pages[0]
        .views()
        .filter(|v| v.kind == ViewKind::Model)
        .cloned()
        .collect()
}

#[test]
fn drawing_set_of_a_model() {
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let doc = t.path().join("plate.kdraft");
    let mut s = Session::new_for_model(&step, Some(&doc), &Default::default()).unwrap();
    assert!(s.board().is_none());
    assert_eq!(s.doc().models().len(), 1);
    let vs = model_views(&s);
    let names: Vec<String> = vs
        .iter()
        .map(|v| v.model_view().unwrap().orientation)
        .collect();
    assert_eq!(names, vec!["front", "top", "right", "isometric"]);
    // Top and right follow the front view (projection group).
    assert_eq!(Item::View(vs[1].clone()).link().unwrap().to, vs[0].id);
    assert_eq!(Item::View(vs[2].clone()).link().unwrap().to, vs[0].id);
    // First angle: top below the front view, right view on its left.
    assert!(vs[1].at.y > vs[0].at.y && vs[2].at.x < vs[0].at.x);
    // Overall dimensions: 40 wide (front), 6 high, 20 deep (top).
    let mut values: Vec<String> = s.doc().pages[0]
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Dimension(d) => s.dimension_geometry(d).map(|g| g.text),
            _ => None,
        })
        .collect();
    values.sort();
    assert_eq!(values, vec!["20.00", "40.00", "6.00"], "{values:?}");
    // A document of models only is not reported as missing its board.
    let rep = crate::check::check(&mut s);
    assert!(rep.findings.is_empty(), "{}", rep.text());
    // Saved and opened again: the model comes back from the file.
    let r = Registry::new();
    r.execute(&mut s, "document.save", json!({})).unwrap();
    let o = Session::open(&doc).unwrap();
    assert!(o.models.errors.is_empty(), "{:?}", o.models.errors);
    assert_eq!(o.models.loaded.len(), 1);
    // Export: the hole is drawn as arcs (curves) in the top view, as
    // vectors, and hidden lines appear dashed when asked for.
    let mut o = o;
    let top = model_views(&o)[1].id.0.clone();
    r.execute(
        &mut o,
        "view.set_model",
        json!({ "ids": [top], "style": "hidden" }),
    )
    .unwrap();
    let ex = crate::pipeline::export(
        &mut o,
        &crate::pipeline::ExportOptions {
            out: t.path().join("p.svg"),
            format: crate::pipeline::Format::Svg,
            kicad: None,
            cache: t.path().join("cache"),
            sheet_from_kicad: false,
        },
    )
    .unwrap();
    let svg = std::fs::read_to_string(&ex.files[0]).unwrap();
    assert!(svg.contains("stroke-dasharray"), "hidden lines dashed");
    let curves = svg
        .split("d=\"M")
        .skip(1)
        .filter(|d| d.split('"').next().is_some_and(|p| p.contains('C')))
        .count();
    assert!(curves >= 2, "arcs as curves: {curves}");
    assert!(!svg.contains("<image"), "line views are vectors");
    assert!(svg.contains("exact hidden lines"));
}

#[test]
fn model_view_commands_in_a_board_document() {
    let t = tempfile::tempdir().unwrap();
    let board = t.path().join("b.kicad_pcb");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        &board,
    )
    .unwrap();
    let mut s = Session::new_for_board(&board, Some(&t.path().join("b.kdraft"))).unwrap();
    let r = Registry::new();
    let step = t.path().join("assembly.step");
    std::fs::copy(fixture("assembly.step"), &step).unwrap();
    r.execute(
        &mut s,
        "model.add",
        json!({ "path": step.display().to_string() }),
    )
    .unwrap();
    let o = r
        .execute(
            &mut s,
            "item.add_model_view",
            json!({ "orientation": "top", "style": "shaded" }),
        )
        .unwrap();
    let id = o.created[0].clone();
    let v = match s.find_item(&kdraft_doc::Id(id.clone())).unwrap().1 {
        Item::View(v) => v.clone(),
        _ => unreachable!(),
    };
    let crop = v.crop.unwrap();
    assert!(
        (crop.width() - 63.5).abs() < 0.01 && (crop.height() - 38.1).abs() < 0.01,
        "{crop:?}"
    );
    // The board is still there; the model view is drawn as a picture.
    assert!(s.board().is_some());
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let (items, _) = inputs.render_item(&Item::View(v));
    assert!(items
        .iter()
        .any(|i| matches!(i, kdraft_render::dl::Item::Image(_))));
    // Free orientation and a subset of the nodes.
    r.execute(
        &mut s,
        "view.set_model",
        json!({ "ids": [id], "azimuth": 30, "elevation": 20, "nodes": ["kdraft-assembly/base"] }),
    )
    .unwrap();
    let mv = match s.find_item(&kdraft_doc::Id(id.clone())).unwrap().1 {
        Item::View(v) => v.model_view().unwrap(),
        _ => unreachable!(),
    };
    assert_eq!(mv.orientation, "free");
    assert_eq!(
        mv.nodes.as_deref(),
        Some(&["kdraft-assembly/base".to_string()][..])
    );
    // Errors name the problem.
    assert!(r
        .execute(
            &mut s,
            "view.set_model",
            json!({ "ids": [id], "style": "wire" })
        )
        .is_err());
    let e = r
        .execute(
            &mut s,
            "model.add",
            json!({ "path": t.path().join("none.step").display().to_string() }),
        )
        .unwrap_err();
    assert!(e.to_string().contains("none.step"), "{e}");
}

fn golden_png(name: &str, actual: &tiny_skia::Pixmap) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var_os("KDRAFT_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        actual.save_png(&path).unwrap();
        return;
    }
    let expected = tiny_skia::Pixmap::load_png(&path).unwrap_or_else(|_| {
        panic!(
            "missing golden {}; run with KDRAFT_UPDATE_GOLDEN=1",
            path.display()
        )
    });
    assert_eq!(
        (expected.width(), expected.height()),
        (actual.width(), actual.height()),
        "{name}: size"
    );
    let (mut sum, mut big) = (0u64, 0usize);
    for (a, b) in expected.data().iter().zip(actual.data()) {
        let d = a.abs_diff(*b);
        sum += u64::from(d);
        if d > 48 {
            big += 1;
        }
    }
    let n = expected.data().len();
    let (mean, frac) = (sum as f64 / n as f64, big as f64 / n as f64);
    assert!(
        mean < 0.5 && frac < 0.003,
        "{name} differs from golden: mean {mean:.3}, {:.3}% off (KDRAFT_UPDATE_GOLDEN=1 to accept)",
        frac * 100.0
    );
}

/// The assembly fixture in an isometric view in each style, rasterised:
/// lines, lines with hidden lines, shaded, shaded with lines; and the
/// mesh path's lines.
#[test]
fn golden_model_view_styles() {
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("assembly.step");
    std::fs::copy(fixture("assembly.step"), &step).unwrap();
    let mut s =
        Session::new_for_model(&step, Some(&t.path().join("a.kdraft")), &Default::default())
            .unwrap();
    let r = Registry::new();
    let iso = model_views(&s)[3].id.0.clone();
    for (style, method) in [
        ("visible", "auto"),
        ("hidden", "auto"),
        ("shaded", "auto"),
        ("shaded_edges", "auto"),
        ("hidden", "mesh"),
    ] {
        r.execute(
            &mut s,
            "view.set_model",
            json!({ "ids": [iso], "style": style, "method": method }),
        )
        .unwrap();
        let v = model_views(&s)[3].clone();
        let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
        let (items, w) = inputs.render_item(&Item::View(v.clone()));
        assert!(w.is_empty(), "{w:?}");
        let c = v.crop.unwrap();
        let region = kdraft_board::geom::BBox {
            min: kdraft_board::geom::Point::new(
                v.at.x - c.width() * v.scale / 2.0 - 3.0,
                v.at.y - c.height() * v.scale / 2.0 - 3.0,
            ),
            max: kdraft_board::geom::Point::new(
                v.at.x + c.width() * v.scale / 2.0 + 3.0,
                v.at.y + c.height() * v.scale / 2.0 + 8.0,
            ),
        };
        let px = kdraft_render::raster::render(
            &items,
            &kdraft_render::raster::Target {
                region,
                px_per_mm: 6.0,
                background: Some(kdraft_render::dl::Color::WHITE),
            },
            s.fonts(),
        )
        .unwrap();
        golden_png(&format!("step-iso-{style}-{method}.png"), &px);
    }
}

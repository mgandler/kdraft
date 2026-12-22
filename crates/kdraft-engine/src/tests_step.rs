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

/// A section with no room in projection (another view sits there and the
/// sheet ends behind it) is placed on a free spot: not on its parent and
/// not on any other item.
#[test]
fn a_section_without_room_in_projection_is_not_put_on_its_parent() {
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("controller-module.step");
    std::fs::copy(fixture("controller-module.step"), &step).unwrap();
    let mut s =
        Session::new_for_model(&step, Some(&t.path().join("c.kdraft")), &Default::default())
            .unwrap();
    let r = Registry::new();
    let top = model_views(&s)
        .into_iter()
        .find(|v| v.model_view().unwrap().orientation == "top")
        .unwrap();
    // Top view: a line along x, seen towards +y. In first angle the view
    // goes to where the front view is, with the sheet's edge behind it.
    let o = r
        .execute(
            &mut s,
            "view.add_section",
            json!({ "view": top.id.0, "from": [-4.0, 33.0], "to": [87.0, 33.0] }),
        )
        .unwrap();
    let sid = kdraft_doc::Id(o.created[0].clone());
    let own = s.item_bounds(s.find_item(&sid).unwrap().1).unwrap();
    let page = &s.doc().pages[0];
    for i in &page.items {
        if i.id() == Some(&sid) {
            continue;
        }
        let Some(b) = s.item_bounds(i) else { continue };
        let apart = b.max.x <= own.min.x
            || b.min.x >= own.max.x
            || b.max.y <= own.min.y
            || b.min.y >= own.max.y;
        assert!(apart, "the section lies on {:?}: {own:?} / {b:?}", i.id());
    }
    // Shaded: one picture, of what lies beyond the plane only (the whole
    // model's picture used to lie under it and show the parts in front).
    r.execute(
        &mut s,
        "view.set_model",
        json!({ "ids": [sid.0], "style": "shaded_edges" }),
    )
    .unwrap();
    let item = s.find_item(&sid).unwrap().1.clone();
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let (items, w) = inputs.render_item(&item);
    assert!(w.is_empty(), "{w:?}");
    let pictures = items
        .iter()
        .filter(|i| matches!(i, kdraft_render::dl::Item::Image(_)))
        .count();
    assert_eq!(pictures, 1);
}

/// A section A-A of the plate through its hole, from the front view.
#[test]
fn section_views_commands_drawing_undo_and_delete() {
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut s =
        Session::new_for_model(&step, Some(&t.path().join("p.kdraft")), &Default::default())
            .unwrap();
    let r = Registry::new();
    let front = model_views(&s)[0].clone();
    assert_eq!(front.model_view().unwrap().orientation, "front");
    // Front view: x right, z up. A vertical line at x = 20 through the
    // hole, seen to the left (towards -x).
    let o = r
        .execute(
            &mut s,
            "view.add_section",
            json!({ "view": front.id.0, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
        )
        .unwrap();
    let sid = o.created[0].clone();
    let sv = |s: &Session| match s.find_item(&kdraft_doc::Id(sid.clone())).unwrap().1 {
        Item::View(v) => v.clone(),
        _ => unreachable!(),
    };
    let v = sv(&s);
    let sec = v.section().unwrap();
    assert_eq!(sec.letter, "A");
    assert_eq!(sec.parent, front.id.0);
    // Seen along -x: the cut shows the plate's depth (20) and height (6).
    let c = v.crop.unwrap();
    assert!(
        (c.width() - 20.0).abs() < 0.01 && (c.height() - 6.0).abs() < 0.01,
        "{c:?}"
    );
    // First angle: the section belongs on the left, where the drawing set
    // already has the right view; it goes to a free place on the sheet
    // instead, clear of every other item.
    let vb = s.item_bounds(&Item::View(v.clone())).unwrap();
    let area = s.drawing_area(0).unwrap();
    assert!(
        vb.min.x >= area.min.x
            && vb.max.x <= area.max.x
            && vb.min.y >= area.min.y
            && vb.max.y <= area.max.y,
        "{vb:?}"
    );
    for it in &s.doc().pages[0].items {
        if it.id() == Some(&v.id) {
            continue;
        }
        if let Some(o) = s.item_bounds(it) {
            let hit = o.min.x < vb.max.x
                && o.max.x > vb.min.x
                && o.min.y < vb.max.y
                && o.max.y > vb.min.y;
            assert!(!hit, "{vb:?} overlaps {o:?}");
        }
    }
    // Drawn: label, hatch, cut outline; the parent shows the cutting line.
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let (items, w) = inputs.render_item(&Item::View(v.clone()));
    assert!(w.is_empty(), "{w:?}");
    let texts = |items: &[kdraft_render::dl::Item]| -> Vec<String> {
        items
            .iter()
            .filter_map(|i| match i {
                kdraft_render::dl::Item::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    };
    assert!(
        texts(&items).iter().any(|t| t.starts_with("SECTION A-A")),
        "{:?}",
        texts(&items)
    );
    let thin = items
        .iter()
        .filter(|i| matches!(i, kdraft_render::dl::Item::Path(p) if p.stroke.as_ref().is_some_and(|st| st.width < 0.2)))
        .count();
    // Two strips of 6 x 6 mm at 2.5 mm spacing (45 degrees): a few lines each.
    assert!(thin >= 4, "{thin} hatch lines");
    let (pitems, _) = inputs.render_item(&Item::View(front.clone()));
    assert_eq!(texts(&pitems).iter().filter(|t| *t == "A").count(), 2);
    assert!(pitems.iter().any(|i| matches!(i, kdraft_render::dl::Item::Path(p) if p.stroke.as_ref().is_some_and(|st| st.dash.is_some()))));
    // ISO 128: wide strokes at both ends, an arrow head at each end.
    let wide = pitems
        .iter()
        .filter(|i| matches!(i, kdraft_render::dl::Item::Path(p) if p.stroke.as_ref().is_some_and(|st| st.width > 0.6)))
        .count();
    assert_eq!(wide, 2);
    let heads = pitems
        .iter()
        .filter(|i| matches!(i, kdraft_render::dl::Item::Path(p) if p.stroke.is_none() && p.fill.is_some()))
        .count();
    assert!(heads >= 2, "{heads}");
    // Flip: seen towards +x, placed... the plane is the same, the crop too.
    r.execute(
        &mut s,
        "view.set_section",
        json!({ "ids": [sid], "flip": true, "offset": 5.0, "hatch": 1.5, "letter": "b" }),
    )
    .unwrap();
    let v2 = sv(&s);
    let sec2 = v2.section().unwrap();
    assert!(sec2.flip && sec2.offset == 5.0 && sec2.hatch == 1.5 && sec2.letter == "B");
    // Flipped and moved to x = 25: beside the hole, one loop of 20 x 6.
    let rs = s.models.section_of(&v2).unwrap();
    assert!((rs.plane.origin[0] - 25.0).abs() < 1e-9, "{:?}", rs.plane);
    assert!(rs.plane.normal[0] > 0.99);
    // Undo restores the section.
    assert!(s.undo().is_some());
    assert_eq!(sv(&s).section().unwrap(), sec);
    assert_eq!(s.models.section_of(&sv(&s)).unwrap().plane.normal[0], -1.0);
    // Round trip of the document.
    let text = s.doc().to_text().unwrap();
    assert_eq!(
        kdraft_doc::Document::parse(&text)
            .unwrap()
            .to_text()
            .unwrap(),
        text
    );
    // A hand-edited file without the parent: check reports it.
    let mut d = (*s.doc_arc()).clone();
    d.pages[0].items.retain(|i| i.id() != Some(&front.id));
    let mut o2 = Session::from_document(d, Some(t.path().join("p.kdraft")), None).unwrap();
    let rep = crate::check::check(&mut o2);
    assert!(
        rep.findings.iter().any(|f| f.code == "section-parent"),
        "{:?}",
        rep.findings
    );
    // Deleting the parent deletes its section with it.
    r.execute(&mut s, "item.remove", json!({ "ids": [front.id.0] }))
        .unwrap();
    assert!(s.find_item(&kdraft_doc::Id(sid.clone())).is_none());
    assert!(s.undo().is_some());
    assert!(s.find_item(&kdraft_doc::Id(sid)).is_some());
}

/// A model view can be turned and mirrored, and seen from underneath;
/// the view's name says which.
#[test]
fn a_model_view_turns_mirrors_and_looks_from_below() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("assembly.step");
    std::fs::copy(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/step/assembly.step"),
        &f,
    )
    .unwrap();
    let reg = Registry::new();
    let mut s = Session::new_for_model(&f, None, &Default::default()).unwrap();
    let id = s
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::View(v) if v.model_view().is_some() => Some(v.id.0.clone()),
            _ => None,
        })
        .unwrap();
    // The two new orientations are offered and accepted.
    assert!(kdraft_doc::modelview::ORIENTATIONS.contains(&"isometric_below"));
    assert!(kdraft_doc::modelview::ORIENTATIONS.contains(&"dimetric_below"));
    reg.execute(
        &mut s,
        "view.set_model",
        serde_json::json!({ "ids": [id], "orientation": "isometric_below" }),
    )
    .unwrap();
    let view = |s: &Session| {
        s.doc()
            .pages
            .iter()
            .flat_map(|p| p.items.iter())
            .find_map(|i| match i {
                Item::View(v) if v.id.0 == id => Some(v.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        view(&s).model_view().unwrap().orientation,
        "isometric_below"
    );
    // Turning and mirroring are the view's own, as for a board view.
    reg.execute(
        &mut s,
        "item.set_rotation",
        serde_json::json!({ "ids": [id], "rotation": 180 }),
    )
    .unwrap();
    reg.execute(
        &mut s,
        "item.set_side",
        serde_json::json!({ "ids": [id], "side": "back" }),
    )
    .unwrap();
    assert_eq!(view(&s).rotation, 180.0);
    assert_eq!(view(&s).side, kdraft_doc::ViewSide::Back);
    // Written and read back.
    let p = dir.path().join("d.kdraft");
    s.save(Some(&p)).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("(orientation isometric_below)"), "{text}");
    let o = Session::open(&p).unwrap();
    let v = o
        .doc()
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .find_map(|i| match i {
            Item::View(v) if v.id.0 == id => Some(v.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(v.model_view().unwrap().orientation, "isometric_below");
    assert_eq!(v.side, kdraft_doc::ViewSide::Back);
    // The name says what the drawing is.
    assert_eq!(
        kdraft_doc::modelview::orientation_label("isometric_below"),
        "ISOMETRIC BELOW"
    );
    // An orientation that does not exist is refused.
    assert!(reg
        .execute(
            &mut s,
            "view.set_model",
            serde_json::json!({ "ids": [id], "orientation": "isometric_upside" })
        )
        .is_err());
    s.undo().unwrap();
}

/// The cutting-line mark can be recoloured to pick it out: a default in
/// the document's styles and an override on one section view, both
/// covering the whole mark (line, wide ends, arrows and letters).
/// Reported by the user: "allow recoloring the section line to highlight
/// it".
#[test]
fn a_cutting_line_can_be_recoloured() {
    use kdraft_render::dl::{Color, Item as DlItem};
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut s =
        Session::new_for_model(&step, Some(&t.path().join("p.kdraft")), &Default::default())
            .unwrap();
    let r = Registry::new();
    let front = model_views(&s)[0].clone();
    let o = r
        .execute(
            &mut s,
            "view.add_section",
            json!({ "view": front.id.0, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
        )
        .unwrap();
    let sid = o.created[0].clone();

    /// The colours of the cutting-line mark drawn on the parent: the
    /// dashed line, the arrow heads and the letters.
    fn mark_colors(s: &mut Session, parent: &kdraft_doc::View) -> Vec<Color> {
        let (inputs, _) = crate::pipeline::RenderInputs::from_session(s, None).unwrap();
        let (items, _) = inputs.render_item(&Item::View(parent.clone()));
        let mut out = Vec::new();
        for i in &items {
            match i {
                DlItem::Path(p) => {
                    if let Some(st) = &p.stroke {
                        if st.dash.is_some() || st.width > 0.6 {
                            out.push(st.color);
                        }
                    }
                    if p.stroke.is_none() {
                        if let Some(f) = &p.fill {
                            out.push(f.color);
                        }
                    }
                }
                DlItem::Text(x) if x.text == "A" => out.push(x.color),
                _ => {}
            }
        }
        out
    }

    let black = mark_colors(&mut s, &front);
    assert!(black.len() >= 7, "{black:?}");
    assert!(black.iter().all(|c| *c == Color::BLACK), "{black:?}");

    // The document's default: every mark follows it.
    let green = Color::rgb(0x2E, 0x7D, 0x32);
    r.execute(
        &mut s,
        "document.set_section_color",
        json!({ "color": "#2E7D32" }),
    )
    .unwrap();
    let cs = mark_colors(&mut s, &front);
    assert!(cs.iter().all(|c| *c == green), "{cs:?}");
    assert_eq!(cs.len(), black.len());
    // The model's own lines stay black.
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    let (items, _) = inputs.render_item(&Item::View(front.clone()));
    assert!(
        items.iter().any(|i| matches!(i, DlItem::Path(p)
            if p.stroke.as_ref().is_some_and(|st| st.color == Color::BLACK && st.dash.is_none()))),
        "the view's own lines should stay black"
    );

    // One section's own colour wins over the document's.
    let red = Color::rgb(0xC6, 0x28, 0x28);
    r.execute(
        &mut s,
        "view.set_section",
        json!({ "ids": [sid], "color": "#C62828" }),
    )
    .unwrap();
    let cs = mark_colors(&mut s, &front);
    assert!(cs.iter().all(|c| *c == red), "{cs:?}");

    // It is in the file and comes back.
    let text = s.doc().to_text().unwrap();
    assert!(
        text.contains("#C62828") && text.contains("#2E7D32"),
        "{text}"
    );
    let back = kdraft_doc::Document::parse(&text).unwrap();
    assert_eq!(back.styles.section_color.to_string(), "#2E7D32");
    let sec = back
        .pages
        .iter()
        .flat_map(|p| p.views())
        .find_map(|v| v.section())
        .unwrap();
    assert_eq!(sec.color.map(|c| c.to_string()).as_deref(), Some("#C62828"));
    assert_eq!(back.to_text().unwrap(), text);

    // Undo gives the document's colour back, and null does too.
    assert!(s.undo().is_some());
    let cs = mark_colors(&mut s, &front);
    assert!(cs.iter().all(|c| *c == green), "{cs:?}");
    r.execute(
        &mut s,
        "view.set_section",
        json!({ "ids": [sid], "color": "#C62828" }),
    )
    .unwrap();
    r.execute(
        &mut s,
        "view.set_section",
        json!({ "ids": [sid], "color": null }),
    )
    .unwrap();
    let cs = mark_colors(&mut s, &front);
    assert!(cs.iter().all(|c| *c == green), "{cs:?}");
    // A colour that is not one is refused, and nothing changes.
    assert!(r
        .execute(
            &mut s,
            "view.set_section",
            json!({ "ids": [sid], "color": "bright red" }),
        )
        .is_err());
    // Back to black through the document command with no colour.
    r.execute(&mut s, "document.set_section_color", json!({}))
        .unwrap();
    let cs = mark_colors(&mut s, &front);
    assert!(cs.iter().all(|c| *c == Color::BLACK), "{cs:?}");
}

//! A view's name: hidden, moved, back in its place — in the drawing, in
//! the view's measured geometry, through the command with undo, and in
//! the check.

use std::path::PathBuf;

use kdraft_board::geom::Point;
use kdraft_doc::{Id, Item};
use serde_json::json;

use crate::bounds::BoundsMode;
use crate::{Registry, Session};

fn session() -> Session {
    Session::new_for_board(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        None,
    )
    .unwrap()
}

fn first_view(s: &Session) -> kdraft_doc::View {
    s.doc().pages[0].views().next().unwrap().clone()
}

/// The texts of a view's drawing, with where they sit.
fn texts(s: &mut Session, v: &kdraft_doc::View) -> Vec<(String, Point)> {
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(s, None).unwrap();
    let (items, _) = inputs.render_item(&Item::View(v.clone()));
    kdraft_render::dl::texts(&items)
        .iter()
        .map(|t| (t.text.clone(), t.at))
        .collect()
}

fn name_at(s: &mut Session, v: &kdraft_doc::View) -> Option<Point> {
    texts(s, v)
        .into_iter()
        .find(|(t, _)| t.starts_with("FABRICATION"))
        .map(|(_, p)| p)
}

#[test]
fn the_name_is_drawn_hidden_and_moved() {
    let mut s = session();
    let v = first_view(&s);
    let r = Registry::new();
    let before = name_at(&mut s, &v).expect("the name is drawn");

    // Hidden: the text is gone and nothing takes its place.
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "show": false }),
    )
    .unwrap();
    let v2 = first_view(&s);
    assert_eq!(name_at(&mut s, &v2), None);
    let rest = texts(&mut s, &v2);
    assert!(!rest.iter().any(|(t, _)| t.contains("SCALE")), "{rest:?}");

    // Shown again and moved: the same text, 10 mm right and 20 mm down.
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "show": true, "offset": [10.0, 20.0] }),
    )
    .unwrap();
    let v3 = first_view(&s);
    let moved = name_at(&mut s, &v3).expect("the name is drawn again");
    assert!(
        (moved.x - before.x - 10.0).abs() < 1e-9,
        "{moved:?} {before:?}"
    );
    assert!(
        (moved.y - before.y - 20.0).abs() < 1e-9,
        "{moved:?} {before:?}"
    );

    // `by` adds to what is there, `reset` puts it back.
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "by": [-4.0, 0.0] }),
    )
    .unwrap();
    assert_eq!(first_view(&s).label.offset, Point::new(6.0, 20.0));
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "reset": true }),
    )
    .unwrap();
    assert_eq!(first_view(&s).label.offset, Point::ORIGIN);
    let back = first_view(&s);
    assert_eq!(name_at(&mut s, &back), Some(before));

    // Every step is one undo step, in order.
    for want in [
        Point::new(6.0, 20.0),
        Point::new(10.0, 20.0),
        Point::ORIGIN,
        Point::ORIGIN,
    ] {
        assert!(s.undo().is_some());
        assert_eq!(first_view(&s).label.offset, want);
    }
    assert!(first_view(&s).label.show);
    assert!(first_view(&s).label.is_default());
}

#[test]
fn set_label_needs_something_to_do() {
    let mut s = session();
    let v = first_view(&s);
    let r = Registry::new();
    assert!(r
        .execute(&mut s, "view.set_label", json!({ "ids": [v.id.0] }))
        .is_err());
    assert!(r
        .execute(
            &mut s,
            "view.set_label",
            json!({ "ids": [v.id.0], "offset": [1.0, 1.0], "by": [1.0, 1.0] }),
        )
        .is_err());
    // Not a view.
    let o = r
        .execute(
            &mut s,
            "item.add_text",
            json!({ "text": "x", "at": [10, 10] }),
        )
        .unwrap();
    assert!(r
        .execute(
            &mut s,
            "view.set_label",
            json!({ "ids": [o.created[0]], "show": false }),
        )
        .is_err());
}

#[test]
fn the_measured_name_follows_the_drawn_one() {
    let mut s = session();
    let v = first_view(&s);
    let ctx = s.bounds_ctx(BoundsMode::Frame);
    let l = crate::bounds::view_label(&v, &ctx).expect("a name");
    assert!(l.text.starts_with("FABRICATION   SCALE"), "{}", l.text);
    let drawn = name_at(&mut s, &v).unwrap();
    assert!(l.at.dist(drawn) < 0.01, "{:?} vs {drawn:?}", l.at);
    assert!(l.bbox.width() > 10.0 && l.bbox.height() > 0.5);
    assert!(l.hit(l.bbox.center(), 0.0));
    assert!(!l.hit(Point::new(l.bbox.min.x - 5.0, l.bbox.min.y), 1.0));

    // Hidden: no geometry, and the view's own bounds do not change (the
    // name was never part of them).
    let before = s.item_bounds(&Item::View(v.clone())).unwrap();
    let r = Registry::new();
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "show": false }),
    )
    .unwrap();
    let v2 = first_view(&s);
    let ctx = s.bounds_ctx(BoundsMode::Frame);
    assert_eq!(crate::bounds::view_label(&v2, &ctx), None);
    assert_eq!(s.item_bounds(&Item::View(v2.clone())).unwrap(), before);
    // Moved: the geometry moves with it, the view's bounds stay put.
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "show": true, "offset": [0.0, 12.0] }),
    )
    .unwrap();
    let v3 = first_view(&s);
    let ctx = s.bounds_ctx(BoundsMode::Frame);
    let l3 = crate::bounds::view_label(&v3, &ctx).unwrap();
    assert!((l3.at.y - l.at.y - 12.0).abs() < 1e-9);
    assert_eq!(s.item_bounds(&Item::View(v3)).unwrap(), before);
}

#[test]
fn a_name_moved_off_the_sheet_is_reported() {
    let mut s = session();
    let v = first_view(&s);
    let r = Registry::new();
    assert!(!crate::check::check(&mut s)
        .findings
        .iter()
        .any(|f| f.code == "view-name-outside"));
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "by": [0.0, 400.0] }),
    )
    .unwrap();
    let rep = crate::check::check(&mut s);
    let f = rep
        .findings
        .iter()
        .find(|f| f.code == "view-name-outside")
        .expect("a finding");
    assert_eq!(f.item.as_deref(), Some(v.id.0.as_str()));
    assert!(
        f.message.contains("outside the drawing area"),
        "{}",
        f.message
    );
    // The view itself is not reported: only its name left the area.
    assert!(!rep
        .findings
        .iter()
        .any(|x| x.code == "outside-area" && x.item == Some(v.id.0.clone())));
    // Hidden again: nothing to report.
    r.execute(
        &mut s,
        "view.set_label",
        json!({ "ids": [v.id.0], "show": false }),
    )
    .unwrap();
    assert!(!crate::check::check(&mut s)
        .findings
        .iter()
        .any(|f| f.code == "view-name-outside"));
}

#[test]
fn names_of_model_and_section_views() {
    // Model and section views name themselves; the measured text matches
    // what they draw.
    let t = tempfile::tempdir().unwrap();
    let step = t.path().join("plate.step");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/step/plate.step"),
        &step,
    )
    .unwrap();
    let mut s =
        Session::new_for_model(&step, Some(&t.path().join("p.kdraft")), &Default::default())
            .unwrap();
    let r = Registry::new();
    let front = s.doc().pages[0]
        .views()
        .find(|v| v.model_view().is_some_and(|m| m.orientation == "front"))
        .unwrap()
        .clone();
    let o = r
        .execute(
            &mut s,
            "view.add_section",
            json!({ "view": front.id.0, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
        )
        .unwrap();
    let sid = Id(o.created[0].clone());
    let section = match s.find_item(&sid).unwrap().1 {
        Item::View(v) => v.clone(),
        _ => unreachable!(),
    };
    let ctx = s.bounds_ctx(BoundsMode::Frame);
    assert!(crate::bounds::view_label(&front, &ctx)
        .unwrap()
        .text
        .starts_with("FRONT  SCALE"));
    assert!(crate::bounds::view_label(&section, &ctx)
        .unwrap()
        .text
        .starts_with("SECTION A-A  SCALE"));
    // Both obey hiding.
    for id in [front.id.0.clone(), sid.0.clone()] {
        r.execute(
            &mut s,
            "view.set_label",
            json!({ "ids": [id], "show": false }),
        )
        .unwrap();
    }
    let (inputs, _) = crate::pipeline::RenderInputs::from_session(&mut s, None).unwrap();
    for id in [&front.id, &sid] {
        let it = s.find_item(id).unwrap().1.clone();
        let (items, _) = inputs.render_item(&it);
        let names = kdraft_render::dl::texts(&items);
        assert!(
            !names.iter().any(|t| t.text.contains("SCALE")),
            "{:?}",
            names.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
    }
}

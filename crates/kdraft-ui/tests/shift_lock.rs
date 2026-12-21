//! Shift locks a gesture to one axis: moving items on the canvas and
//! drawing a line or a polyline. The axis follows the larger
//! displacement since the gesture started and changes while it runs;
//! letting Shift go frees the gesture again.

use std::path::PathBuf;

use eframe::egui;
use egui_kittest::Harness;
use kdraft_board::geom::Point;
use kdraft_doc::{GraphicShape, Id, Item};
use kdraft_engine::Session;
use kdraft_ui::App;
use serde_json::json;

fn harness() -> Harness<'static, App> {
    let ctx = egui::Context::default();
    let s = Session::new_for_board(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        None,
    )
    .unwrap();
    Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1000.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(&ctx, s, false))
}

fn screen(app: &App, p: Point) -> egui::Pos2 {
    let s = app.camera.to_screen(p);
    let o = app.canvas_origin;
    egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
}

/// A drag from `a` to `b` in sheet mm, Shift held throughout or not.
fn drag(h: &mut Harness<'_, App>, a: Point, b: Point, shift: bool) {
    let mods = if shift {
        egui::Modifiers::SHIFT
    } else {
        egui::Modifiers::NONE
    };
    let (from, to) = (screen(h.state(), a), screen(h.state(), b));
    h.event(egui::Event::ModifiersChanged(mods));
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: mods,
    });
    h.step();
    for k in 1..=6 {
        h.event(egui::Event::ModifiersChanged(mods));
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 6.0),
        ));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: mods,
    });
    h.run_steps(2);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
}

/// A click at a sheet point with Shift held or not (drawing tools).
fn click(h: &mut Harness<'_, App>, p: Point, shift: bool) {
    let mods = if shift {
        egui::Modifiers::SHIFT
    } else {
        egui::Modifiers::NONE
    };
    let pos = screen(h.state(), p);
    h.event(egui::Event::ModifiersChanged(mods));
    h.hover_at(pos);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::ModifiersChanged(mods));
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: mods,
        });
        h.step();
    }
    h.run_steps(2);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
}

/// A rectangle to drag about, as the only item of a fresh page.
fn rect(h: &mut Harness<'_, App>, at: Point) -> Id {
    assert!(h.state_mut().cmd(
        "item.add_rect",
        json!({ "start": [at.x, at.y], "end": [at.x + 20.0, at.y + 12.0] }),
    ));
    h.run_steps(2);
    h.state().s.selection.items[0].clone()
}

fn shape(app: &App, id: &Id) -> GraphicShape {
    match app.s.find_item(id).map(|(_, i)| i.clone()) {
        Some(Item::Graphic(g)) => g.shape,
        o => panic!("{o:?}"),
    }
}

fn corner(app: &App, id: &Id) -> Point {
    match shape(app, id) {
        GraphicShape::Rect { start, .. } => start,
        o => panic!("{o:?}"),
    }
}

#[test]
fn shift_locks_a_move_to_one_axis() {
    let mut h = harness();
    h.run_steps(3);
    let at = Point::new(60.0, 160.0);
    let id = rect(&mut h, at);
    let grab = Point::new(at.x + 5.0, at.y);
    // Mostly sideways with Shift: the y of the rectangle does not change.
    drag(&mut h, grab, Point::new(grab.x + 30.0, grab.y + 11.0), true);
    let p = corner(h.state(), &id);
    assert!((p.y - at.y).abs() < 1e-6, "{p:?} should keep y {}", at.y);
    assert!(p.x > at.x + 25.0, "{p:?} should have moved right");
    // Mostly up with Shift: the x does not change.
    let at2 = p;
    let grab = Point::new(at2.x + 5.0, at2.y);
    drag(&mut h, grab, Point::new(grab.x - 9.0, grab.y - 40.0), true);
    let q = corner(h.state(), &id);
    assert!((q.x - at2.x).abs() < 1e-6, "{q:?} should keep x {}", at2.x);
    assert!(q.y < at2.y - 30.0, "{q:?} should have moved up");
    // Without Shift the same drag moves in both directions.
    let at3 = q;
    let grab = Point::new(at3.x + 5.0, at3.y);
    drag(
        &mut h,
        grab,
        Point::new(grab.x + 30.0, grab.y + 11.0),
        false,
    );
    let r = corner(h.state(), &id);
    assert!(
        (r.x - at3.x).abs() > 1.0 && (r.y - at3.y).abs() > 1.0,
        "{r:?} should have moved in both directions from {at3:?}"
    );
}

/// The lock follows the pointer: the same gesture swung from sideways to
/// upwards ends up vertical, and the status bar says which axis holds.
#[test]
fn the_locked_axis_follows_the_pointer_within_one_gesture() {
    let mut h = harness();
    h.run_steps(3);
    let at = Point::new(60.0, 160.0);
    let id = rect(&mut h, at);
    let grab = Point::new(at.x + 5.0, at.y);
    let from = screen(h.state(), grab);
    let m = egui::Modifiers::SHIFT;
    h.event(egui::Event::ModifiersChanged(m));
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: m,
    });
    h.step();
    // Sideways first.
    let side = screen(h.state(), Point::new(grab.x + 25.0, grab.y + 4.0));
    h.event(egui::Event::ModifiersChanged(m));
    h.event(egui::Event::PointerMoved(side));
    h.run_steps(2);
    assert_eq!(
        h.state().axis_lock,
        Some(kdraft_ui::drag::Axis::Horizontal),
        "{:?}",
        h.state().axis_lock
    );
    // Then mostly up, without letting go.
    let up = screen(h.state(), Point::new(grab.x + 6.0, grab.y - 35.0));
    h.event(egui::Event::ModifiersChanged(m));
    h.event(egui::Event::PointerMoved(up));
    h.run_steps(2);
    assert_eq!(h.state().axis_lock, Some(kdraft_ui::drag::Axis::Vertical));
    assert!(h.state().cursor_text().len() > 4);
    h.event(egui::Event::PointerButton {
        pos: up,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: m,
    });
    h.run_steps(2);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
    // The lock is forgotten once the gesture is over.
    assert_eq!(h.state().axis_lock, None);
    let p = corner(h.state(), &id);
    assert!((p.x - at.x).abs() < 1e-6, "{p:?} should keep x {}", at.x);
    assert!(p.y < at.y - 25.0, "{p:?} should have moved up");
}

#[test]
fn shift_draws_a_horizontal_or_vertical_line() {
    let mut h = harness();
    h.run_steps(3);
    h.state_mut().set_tool(kdraft_ui::tools::ToolKind::Line);
    h.run_steps(2);
    let a = Point::new(70.0, 150.0);
    click(&mut h, a, false);
    click(&mut h, Point::new(a.x + 40.0, a.y + 9.0), true);
    h.run_steps(2);
    let line = h
        .state()
        .s
        .current_page()
        .unwrap()
        .items
        .iter()
        .find_map(|i| match i {
            Item::Graphic(g) => match g.shape {
                GraphicShape::Line { start, end } => Some((start, end)),
                _ => None,
            },
            _ => None,
        })
        .expect("a line");
    assert!(
        (line.1.y - line.0.y).abs() < 1e-6,
        "the line is not horizontal: {line:?}"
    );
    assert!(line.1.x > line.0.x + 30.0, "{line:?}");
}

/// A polyline: the Shift lock applies to each segment from the point
/// before it, and letting Shift go frees the next one.
#[test]
fn shift_locks_one_polyline_segment_at_a_time() {
    let mut h = harness();
    h.run_steps(3);
    h.state_mut().set_tool(kdraft_ui::tools::ToolKind::Polyline);
    h.run_steps(2);
    let a = Point::new(70.0, 150.0);
    click(&mut h, a, false);
    // Second point mostly below: locked to the vertical through the first.
    click(&mut h, Point::new(a.x + 7.0, a.y + 40.0), true);
    // Third point free, so the polyline bends.
    click(&mut h, Point::new(a.x + 35.0, a.y + 60.0), false);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let pts = h
        .state()
        .s
        .current_page()
        .unwrap()
        .items
        .iter()
        .find_map(|i| match i {
            Item::Graphic(g) => match &g.shape {
                GraphicShape::Polyline { points, .. } => Some(points.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("a polyline");
    assert_eq!(pts.len(), 3, "{pts:?}");
    assert!(
        (pts[1].x - pts[0].x).abs() < 1e-6,
        "the second point is not straight below the first: {pts:?}"
    );
    assert!(pts[1].y > pts[0].y + 30.0, "{pts:?}");
    assert!(
        (pts[2].x - pts[1].x).abs() > 1.0 && (pts[2].y - pts[1].y).abs() > 1.0,
        "the third point should be free: {pts:?}"
    );
}

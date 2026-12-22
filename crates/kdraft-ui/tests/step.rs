//! The editor with STEP models: opening a STEP file makes a drawing set,
//! the inspector's model view section changes a view, a dimension tool
//! snaps to a circle's centre, Insert > Model view adds a model to a
//! board document, a changed STEP file is read again, and the section
//! view tool draws a cutting line, places the section and the inspector
//! and the cutting-line handles change it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use kdraft_doc::{Anchor, Item, ViewKind};
use kdraft_engine::Session;
use kdraft_ui::App;
use serde_json::json;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/step")
        .join(name)
}

fn harness(s: Session) -> Harness<'static, App> {
    let ctx = egui::Context::default();
    Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1100.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(|ui, app: &mut App| app.show(ui), App::new(&ctx, s, true))
}

fn wait(h: &mut Harness<'_, App>, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(h.state()) && t.elapsed() < Duration::from_secs(180) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(f(h.state()), "{what}: not reached");
}

fn model_views(a: &App) -> Vec<kdraft_doc::View> {
    a.s.doc()
        .pages
        .iter()
        .flat_map(|p| p.views())
        .filter(|v| v.kind == ViewKind::Model)
        .cloned()
        .collect()
}

fn click(h: &mut Harness<'_, App>, p: egui::Pos2) {
    h.hover_at(p);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(2);
}

/// A click with Shift held (axis locks of the section tool).
fn click_shift(h: &mut Harness<'_, App>, p: egui::Pos2) {
    let m = egui::Modifiers::SHIFT;
    h.event(egui::Event::ModifiersChanged(m));
    h.hover_at(p);
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::ModifiersChanged(m));
        h.event(egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: m,
        });
        h.step();
    }
    h.run_steps(2);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
}

/// A drag with Shift held throughout.
fn drag_shift(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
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
    for k in 1..=6 {
        h.event(egui::Event::ModifiersChanged(m));
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 6.0),
        ));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: m,
    });
    h.run_steps(3);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
}

#[test]
fn a_step_file_opens_as_a_drawing_set() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    assert_eq!(
        h.state().s.doc_path(),
        Some(dir.path().join("plate.kdraft").as_path())
    );
    let vs = model_views(h.state());
    assert_eq!(vs.len(), 4);
    // The rasters of the views arrive.
    let top = vs[1].id.0.clone();
    wait(&mut h, "textures", |a| {
        a.textures.contains_key(&format!("item:{top}"))
    });

    // The inspector of the top view; switching to hidden lines.
    h.state_mut().cmd("select.set", json!({ "ids": [top] }));
    h.run_steps(3);
    h.get_by_label("Model view");
    h.get_by_label("Dashed").click();
    h.run_steps(3);
    let mv = model_views(h.state())[1].model_view().unwrap();
    assert_eq!(mv.style, "hidden");
    h.get_by_label("Visible parts");

    // A diameter dimension snapped to the hole's centre in the top view.
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    let v = model_views(h.state())[1].clone();
    let map = h.state().s.models.transform(&v).unwrap();
    // The hole's axis is z: its centre at (20, 10) in the top view.
    let c = map.to_sheet([20.0, 10.0]);
    let at = |p: kdraft_board::geom::Point| {
        let s = h.state().camera.to_screen(p);
        let o = h.state().canvas_origin;
        egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
    };
    let (p0, p1) = (
        at(c),
        at(kdraft_board::geom::Point::new(c.x + 15.0, c.y - 10.0)),
    );
    h.state_mut().run_id("tool.dim_diameter");
    h.run_steps(2);
    click(&mut h, p0);
    click(&mut h, p1);
    let d = h.state().s.doc().pages[0]
        .items
        .iter()
        .rev()
        .find_map(|i| match i {
            Item::Dimension(d) => Some(d.clone()),
            _ => None,
        })
        .unwrap();
    match &d.from {
        Some(Anchor::ViewCircle(_, r)) => assert!((r - 4.0).abs() < 1e-6, "{r}"),
        o => panic!("{o:?}"),
    }
    let g = h.state().s.dimension_geometry(&d).unwrap();
    assert!(g.text.contains("8.00"), "{}", g.text);

    // The STEP file changes on disk: the banner, then the model again.
    std::thread::sleep(Duration::from_millis(1100));
    std::fs::copy(fixture("assembly.step"), &step).unwrap();
    wait(&mut h, "banner", |a| {
        a.banner.as_deref().is_some_and(|b| b.contains("STEP"))
    });
    wait(&mut h, "reloaded", |a| {
        a.s.models
            .loaded
            .values()
            .next()
            .is_some_and(|l| l.model.parts.len() == 3)
    });
}

#[test]
fn insert_model_view_in_a_board_document() {
    let dir = tempfile::tempdir().unwrap();
    let board = dir.path().join("b.kicad_pcb");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kicad9-minimal.kicad_pcb"),
        &board,
    )
    .unwrap();
    let s = Session::new_for_board(&board, Some(&dir.path().join("b.kdraft"))).unwrap();
    let mut h = harness(s);
    h.run_steps(2);
    let e = h.state().entry("app.insert_model_view").unwrap();
    assert!(h.state().enabled(&e));
    let step = dir.path().join("assembly.step");
    std::fs::copy(fixture("assembly.step"), &step).unwrap();
    h.state_mut().insert_model_view(step);
    wait(&mut h, "model view", |a| !model_views(a).is_empty());
    assert!(h.state().s.board().is_some());
    assert_eq!(h.state().s.doc().models().len(), 1);
    let v = model_views(h.state())[0].clone();
    assert!(v.crop.is_some());
}

fn screen(a: &App, p: kdraft_board::geom::Point) -> egui::Pos2 {
    let s = a.camera.to_screen(p);
    let o = a.canvas_origin;
    egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
}

fn section_view(a: &App) -> Option<kdraft_doc::View> {
    model_views(a).into_iter().find(|v| v.section().is_some())
}

#[test]
fn section_tool_inspector_and_cutting_line_handles() {
    use kdraft_board::geom::Point;
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step);
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    let front = model_views(h.state())[0].clone();
    assert_eq!(front.model_view().unwrap().orientation, "front");
    let map = h.state().s.models.transform(&front).unwrap();

    // The tool is enabled with a model view on the page.
    let e = h.state().entry("tool.section").unwrap();
    assert!(h.state().enabled(&e));
    h.state_mut().run_id("tool.section");
    h.run_steps(2);
    // A cutting line through the hole (x = 20), drawn slightly off
    // vertical: it snaps to vertical. The section placed to the left.
    let (a, b) = (map.to_sheet([20.0, -2.0]), map.to_sheet([20.3, 8.0]));
    let p0 = screen(h.state(), a);
    click(&mut h, p0);
    let p1 = screen(h.state(), b);
    click(&mut h, p1);
    let at = Point::new(a.x - 40.0, (a.y + b.y) / 2.0);
    let p2 = screen(h.state(), at);
    click(&mut h, p2);
    let sv = section_view(h.state()).expect("a section view");
    let sec = sv.section().unwrap();
    assert_eq!(sec.parent, front.id.0);
    assert_eq!(sec.letter, "A");
    assert!(
        (sec.from[0] - 20.0).abs() < 0.2 && (sec.to[0] - sec.from[0]).abs() < 1e-9,
        "{sec:?}"
    );
    // Seen to the left (first angle: placed on that side).
    assert!(sv.at.x < front.at.x);
    let n = sec.normal2();
    assert!(n[0] < -0.99, "{n:?}");
    assert_eq!(h.state().s.selection.items, vec![sv.id.clone()]);

    // The inspector: flip, offset, letter.
    h.run_steps(3);
    h.get_by_label("Section");
    h.get_by_label("Parts not cut");
    // The cutting line's colour: a swatch, and "Document" is dead until
    // the section has a colour of its own.
    h.get_by_label("Cutting line colour");
    assert!(h.get_by_label("Document").accesskit_node().is_disabled());
    let svid = section_view(h.state()).unwrap().id.0;
    h.state_mut().cmd(
        "view.set_section",
        json!({ "ids": [svid], "color": "#C62828" }),
    );
    h.run_steps(3);
    assert!(!h.get_by_label("Document").accesskit_node().is_disabled());
    h.get_by_label("Document").click();
    h.run_steps(3);
    assert_eq!(
        section_view(h.state()).unwrap().section().unwrap().color,
        None
    );
    h.get_by_label("Flip side").click();
    h.run_steps(3);
    assert!(section_view(h.state()).unwrap().section().unwrap().flip);
    h.get_by_label("sec-offset").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("3".into()));
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let sec = section_view(h.state()).unwrap().section().unwrap();
    assert!((sec.offset - 3.0).abs() < 1e-9, "{sec:?}");
    let r = h.state().s.models.section_of(&sv).unwrap();
    // Flipped (seen towards +x) and moved 3 mm along that direction.
    assert!((r.plane.origin[0] - 23.0).abs() < 1e-6, "{:?}", r.plane);

    // Undo goes back one step at a time.
    h.state_mut().run_named("undo");
    h.run_steps(2);
    assert_eq!(
        section_view(h.state()).unwrap().section().unwrap().offset,
        0.0
    );

    // The cutting-line handle: drag the whole line 5 mm to the right
    // (in the parent's drawing plane).
    h.state_mut()
        .cmd("select.set", json!({ "ids": [front.id.0] }));
    h.run_steps(3);
    let sec = section_view(h.state()).unwrap().section().unwrap();
    let (la, lb) = sec.line();
    let mid = map.to_sheet([(la[0] + lb[0]) / 2.0, (la[1] + lb[1]) / 2.0]);
    let to = map.to_sheet([(la[0] + lb[0]) / 2.0 + 5.0, (la[1] + lb[1]) / 2.0]);
    let (m0, m1) = (screen(h.state(), mid), screen(h.state(), to));
    h.hover_at(m0);
    h.step();
    h.drag_at(m0);
    h.step();
    for k in 1..=6 {
        h.hover_at(m0 + (m1 - m0) * (k as f32 / 6.0));
        h.step();
    }
    h.drop_at(m1);
    h.run_steps(2);
    let s2 = section_view(h.state()).unwrap().section().unwrap();
    assert!(
        (s2.from[0] - sec.from[0] - 5.0).abs() < 0.3,
        "{s2:?} {sec:?}"
    );
    assert!((s2.to[0] - s2.from[0]).abs() < 1e-6);
    // One undo step for the drag.
    h.state_mut().run_named("undo");
    h.run_steps(2);
    let s3 = section_view(h.state()).unwrap().section().unwrap();
    assert!((s3.from[0] - sec.from[0]).abs() < 1e-9);
}

/// While a view's picture is being made its frame shows a wheel and what
/// is being done, after a short delay; the mark goes when the picture is
/// there. Moving the view asks for no new picture and shows no mark.
#[test]
fn a_view_shows_a_progress_mark_until_its_picture_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    let front = model_views(h.state())[0].id.0.clone();
    let slot = format!("item:{front}");
    wait(&mut h, "pictures", |a| {
        a.idle() && a.textures.contains_key(&slot) && a.progress_marks.is_empty()
    });

    // As if the worker were busy: the change's picture does not come.
    h.state_mut().hold_renders = true;
    h.state_mut().cmd(
        "view.set_model",
        json!({ "ids": [front], "style": "hidden" }),
    );
    h.run_steps(3);
    assert!(
        h.state().progress_marks.is_empty(),
        "no mark in the first moments: {:?}",
        h.state().progress_marks
    );
    // Half a second later (30 frames of 1/60 s) it is there.
    h.run_steps(30);
    let marks = h.state().progress_marks.clone();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].0, slot);
    assert_eq!(marks[0].1, "Working out the lines");
    // After a few seconds it says how long it has been.
    h.run_steps(200);
    let text = h.state().progress_marks[0].1.clone();
    assert!(
        text.starts_with("Working out the lines \u{b7} ") && text.ends_with(" s"),
        "{text}"
    );
    // A section view says which one.
    h.state_mut().hold_renders = false;
    wait(&mut h, "the picture", |a| {
        a.idle() && a.progress_marks.is_empty()
    });
    h.state_mut().hold_renders = true;
    assert!(h.state_mut().cmd(
        "view.add_section",
        json!({ "view": front, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
    ));
    let section = format!("item:{}", section_view(h.state()).unwrap().id.0);
    h.run_steps(40);
    let marks = h.state().progress_marks.clone();
    let m = marks
        .iter()
        .find(|(s, _)| *s == section)
        .unwrap_or_else(|| panic!("{marks:?}"));
    assert!(m.1.starts_with("Section A-A: "), "{}", m.1);
    h.state_mut().hold_renders = false;
    wait(&mut h, "the section's picture", |a| {
        a.idle() && a.progress_marks.is_empty() && a.textures.contains_key(&section)
    });
    // Moving an item needs no new picture: no mark.
    h.state_mut().hold_renders = true;
    assert!(h
        .state_mut()
        .cmd("item.move", json!({ "ids": [front], "delta": [3.0, 0.0] })));
    h.run_steps(40);
    assert!(
        h.state().progress_marks.is_empty(),
        "{:?}",
        h.state().progress_marks
    );
}

/// The parent's picture holds the cutting line: it is drawn again when a
/// section is added and when it is deleted (reported by the user: the
/// line stayed after the section was deleted, until something else made
/// the parent be drawn again).
#[test]
fn the_parent_is_drawn_again_when_a_section_comes_and_goes() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    let front = model_views(h.state())[0].id.0.clone();
    let slot = format!("item:{front}");
    wait(&mut h, "pictures", |a| {
        a.idle() && a.textures.contains_key(&slot)
    });
    let plain = h.state().textures[&slot].key;
    assert!(h.state_mut().cmd(
        "view.add_section",
        json!({ "view": front, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
    ));
    wait(&mut h, "the parent with its cutting line", |a| {
        a.idle() && a.textures.get(&slot).is_some_and(|t| t.key != plain)
    });
    let section = section_view(h.state()).unwrap().id.0;
    assert!(h
        .state_mut()
        .cmd("item.remove", json!({ "ids": [section] })));
    assert!(section_view(h.state()).is_none());
    wait(&mut h, "the parent without the line", |a| {
        a.idle() && a.textures.get(&slot).is_some_and(|t| t.key == plain)
    });
}

/// A section view moves alone when it is dragged or nudged (the user had
/// to unlink one to get it off another view); moving its parent still
/// moves both.
#[test]
fn a_section_view_moves_alone_and_with_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    let front = model_views(h.state())[0].clone();
    assert!(h.state_mut().cmd(
        "view.add_section",
        json!({ "view": front.id.0, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
    ));
    let sid = section_view(h.state()).unwrap().id.0;
    wait(&mut h, "pictures", |a| {
        a.idle() && a.textures.contains_key(&format!("item:{sid}"))
    });
    let at = |a: &App, id: &str| {
        model_views(a)
            .into_iter()
            .find(|v| v.id.0 == id)
            .unwrap()
            .at
    };
    let (s0, p0) = (at(h.state(), &sid), at(h.state(), &front.id.0));
    // Drag the section 12 mm to the right and 8 mm down.
    h.state_mut().cmd("select.set", json!({ "ids": [sid] }));
    h.run_steps(3);
    let from = screen(h.state(), s0);
    let to = screen(
        h.state(),
        kdraft_board::geom::Point::new(s0.x + 12.0, s0.y + 8.0),
    );
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=6 {
        h.hover_at(from + (to - from) * (k as f32 / 6.0));
        h.step();
    }
    h.drop_at(to);
    h.run_steps(3);
    let (s1, p1) = (at(h.state(), &sid), at(h.state(), &front.id.0));
    assert!(
        (s1.x - s0.x - 12.0).abs() < 1.0 && (s1.y - s0.y - 8.0).abs() < 1.0,
        "{s0:?} -> {s1:?}"
    );
    assert_eq!(p1, p0, "the parent stays");
    // Arrow keys nudge it alone too.
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(3);
    let (s2, p2) = (at(h.state(), &sid), at(h.state(), &front.id.0));
    assert!(s2.x > s1.x && s2.y == s1.y, "{s1:?} -> {s2:?}");
    assert_eq!(p2, p0);
    // The parent takes its section along.
    assert!(h.state_mut().cmd(
        "item.move",
        json!({ "ids": [front.id.0], "delta": [5.0, 0.0] })
    ));
    h.run_steps(3);
    let (s3, p3) = (at(h.state(), &sid), at(h.state(), &front.id.0));
    assert!((p3.x - p0.x - 5.0).abs() < 1e-6);
    assert!((s3.x - s2.x - 5.0).abs() < 1e-6, "{s2:?} -> {s3:?}");
}

/// A model view's inspector offers what applies to it: scale, rotation,
/// mirroring, the view's name and the model options -- and the two
/// orientations that look at the model from underneath.
#[test]
fn a_model_view_can_be_turned_mirrored_and_seen_from_below() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    let vs = model_views(h.state());
    let id = vs[0].id.0.clone();
    h.state_mut().cmd("select.set", json!({ "ids": [id] }));
    h.run_steps(3);
    // The rows a model view has: scale and rotation, mirror, name.
    h.get_by_label("Scale and rotation");
    h.get_by_label("Rotation");
    h.get_by_label(kdraft_ui::strings::MIRROR);
    h.get_by_label("Model view");
    // Turning it by half a turn, from the quarter-turn buttons.
    h.get_by_label("180").click();
    h.run_steps(3);
    assert_eq!(model_views(h.state())[0].rotation, 180.0);
    // Mirroring it.
    h.get_by_label(kdraft_ui::strings::MIRROR_ON).click();
    h.run_steps(3);
    assert_eq!(model_views(h.state())[0].side, kdraft_doc::ViewSide::Back);
    // And the orientation from underneath, which is a different camera.
    h.state_mut().cmd(
        "view.set_model",
        json!({ "ids": [id], "orientation": "isometric_below" }),
    );
    h.run_steps(3);
    assert_eq!(
        model_views(h.state())[0].model_view().unwrap().orientation,
        "isometric_below"
    );
}

/// Shift at the third click of the section tool: the section is placed
/// on the perpendicular through the middle of the cutting line, and the
/// status bar says so. Shift while dragging the whole cutting line locks
/// that move to one axis. (Reported by the user: "positioning a section
/// view, the arrow cannot be locked by pressing shift".)
#[test]
fn shift_squares_the_section_placement_and_locks_the_line_drag() {
    use kdraft_board::geom::Point;
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step);
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    let front = model_views(h.state())[0].clone();
    let map = h.state().s.models.transform(&front).unwrap();
    h.state_mut().run_id("tool.section");
    h.run_steps(2);

    // A vertical cutting line through the hole.
    let (a, b) = (map.to_sheet([20.0, -2.0]), map.to_sheet([20.0, 8.0]));
    let p0 = screen(h.state(), a);
    click(&mut h, p0);
    let p1 = screen(h.state(), b);
    click(&mut h, p1);
    let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    // Third click well off the perpendicular: 40 mm to the left and
    // 25 mm down. With Shift it is pulled back onto it.
    let off = Point::new(mid.x - 40.0, mid.y + 25.0);
    let p2 = screen(h.state(), off);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.hover_at(p2);
    h.run_steps(2);
    assert_eq!(
        h.state().tool.lock_label(),
        Some("square to the cutting line (Shift)"),
        "the status bar says nothing about the lock"
    );
    click_shift(&mut h, p2);
    let sv = section_view(h.state()).expect("a section view");
    assert!(
        (sv.at.y - mid.y).abs() < 0.3,
        "the section is not square to the cut: {:?} mid {mid:?}",
        sv.at
    );
    assert!(sv.at.x < mid.x - 30.0, "{:?}", sv.at);

    // The whole cutting line, dragged with Shift: one axis only.
    h.state_mut()
        .cmd("select.set", json!({ "ids": [front.id.0] }));
    h.run_steps(3);
    let sec = section_view(h.state()).unwrap().section().unwrap();
    let (la, lb) = sec.line();
    let c = [(la[0] + lb[0]) / 2.0, (la[1] + lb[1]) / 2.0];
    let m0 = screen(h.state(), map.to_sheet(c));
    let m1 = screen(h.state(), map.to_sheet([c[0] + 6.0, c[1] + 2.0]));
    drag_shift(&mut h, m0, m1);
    let s2 = section_view(h.state()).unwrap().section().unwrap();
    assert!(
        (s2.from[0] - sec.from[0] - 6.0).abs() < 0.4,
        "{s2:?} {sec:?}"
    );
    assert!(
        (s2.from[1] - sec.from[1]).abs() < 0.05,
        "the drag was not locked: {s2:?} {sec:?}"
    );
}

/// While the cutting line is being dragged no cut is asked for: the
/// plane changes every frame and a cut takes about a second on a real
/// assembly, so the picture that is there stays and one cut is made
/// when the gesture ends.
#[test]
fn no_cut_is_asked_for_while_the_cutting_line_is_dragged() {
    let dir = tempfile::tempdir().unwrap();
    let step = dir.path().join("plate.step");
    std::fs::copy(fixture("plate.step"), &step).unwrap();
    let mut h = harness(Session::empty().unwrap());
    h.run_steps(2);
    h.state_mut().open_at_start(step);
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    let front = model_views(h.state())[0].clone();
    let map = h.state().s.models.transform(&front).unwrap();
    assert!(h.state_mut().cmd(
        "view.add_section",
        json!({ "view": front.id.0, "from": [20.0, -1.0], "to": [20.0, 7.0] }),
    ));
    let sv = section_view(h.state()).unwrap();
    let slot = format!("item:{}", sv.id.0);
    wait(&mut h, "the section's picture", |a| {
        a.idle() && a.textures.contains_key(&slot)
    });

    // Drag the cutting line's middle handle, holding the button.
    h.state_mut()
        .cmd("select.set", json!({ "ids": [front.id.0] }));
    h.run_steps(3);
    let sec = section_view(h.state()).unwrap().section().unwrap();
    let (la, lb) = sec.line();
    let c = [(la[0] + lb[0]) / 2.0, (la[1] + lb[1]) / 2.0];
    let from = screen(h.state(), map.to_sheet(c));
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.run_steps(2);
    for k in 1..=5 {
        let to = screen(h.state(), map.to_sheet([c[0] + f64::from(k) * 0.8, c[1]]));
        h.hover_at(to);
        h.run_steps(2);
        assert!(
            !h.state().rendering(&slot),
            "a cut was asked for in the middle of the drag"
        );
    }
    let end = screen(h.state(), map.to_sheet([c[0] + 4.0, c[1]]));
    h.drop_at(end);
    h.run_steps(3);
    // Now the cut is made, of where things ended up.
    wait(&mut h, "the new picture", |a| {
        a.idle() && a.textures.contains_key(&slot)
    });
    let moved = section_view(h.state()).unwrap().section().unwrap();
    assert!(
        (moved.from[0] - sec.from[0]).abs() > 1.0,
        "{moved:?} {sec:?}"
    );
}

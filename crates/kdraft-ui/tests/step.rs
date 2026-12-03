//! The editor with STEP models: opening a STEP file makes a drawing set,
//! the inspector's model view section changes a view, a dimension tool
//! snaps to a circle's centre, Insert > Model view adds a model to a
//! board document, a changed STEP file is read again, and the section
//! view tool draws a cutting line, places the section and the inspector
//! and the cutting-line handles change it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable;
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

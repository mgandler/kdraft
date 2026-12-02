//! The editor with STEP models: opening a STEP file makes a drawing set,
//! the inspector's model view section changes a view, a dimension tool
//! snaps to a circle's centre, Insert > Model view adds a model to a
//! board document, and a changed STEP file is read again.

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

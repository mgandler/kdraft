//! The editor with ODB++ jobs: opening the committed fixture job, the
//! default set, the board section of the inspector, a copper layer page
//! with the job's features, a dimension snapped to a pad and a hole, the
//! change banner after the job changed, KiCad-only features disabled, and
//! the step dialog for a job with several candidate board steps.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use kdraft_board::geom::Point;
use kdraft_doc::{Anchor, BoardFormat, Item};
use kdraft_engine::Session;
use kdraft_render::view::ViewMap;
use kdraft_ui::App;
use serde_json::json;

fn job() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/minimal")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let d = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &d);
        } else {
            std::fs::copy(e.path(), d).unwrap();
        }
    }
}

fn harness() -> Harness<'static, App> {
    let ctx = egui::Context::default();
    Harness::builder()
        .with_size(egui::Vec2::new(1600.0, 1100.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(kdraft_ui::app::install_fonts)
        .build_ui_state(
            |ui, app: &mut App| app.show(ui),
            App::new(&ctx, Session::empty().unwrap(), false),
        )
}

fn wait(h: &mut Harness<'_, App>, what: &str, f: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while !f(h.state()) && t.elapsed() < Duration::from_secs(30) {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(f(h.state()), "{what}: not reached");
}

fn screen(app: &App, p: Point) -> egui::Pos2 {
    let s = app.camera.to_screen(p);
    let o = app.canvas_origin;
    egui::pos2((o.x + s.x) as f32, (o.y + s.y) as f32)
}

fn click(h: &mut Harness<'_, App>, p: egui::Pos2) {
    h.hover_at(p);
    h.step();
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(2);
}

#[test]
fn a_job_opens_draws_snaps_and_reloads() {
    let dir = tempfile::tempdir().unwrap();
    let j = dir.path().join("job");
    copy_dir(&job(), &j);
    let mut h = harness();
    h.run_steps(2);
    // The start screen offers job folders.
    h.get_by_label("ODB++ folder…");
    h.state_mut().open_at_start(j.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    h.run_steps(3);
    let app = h.state();
    assert_eq!(
        app.s.doc_path(),
        Some(dir.path().join("job.kdraft").as_path())
    );
    assert_eq!(
        app.s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB".into()),
            outline: None,
        }
    );
    // The default set: fabrication, assembly, drill and stack-up pages.
    assert!(app.s.doc().pages.len() >= 4);
    assert!(app.s.doc().pages[0].views().next().is_some());

    // The inspector's board section names the source, step and units.
    h.get_by_label("ODB++ job");
    h.get_by_label("PCB");
    h.get_by_label("ODB++ 8.1");

    // KiCad-only: no 3D view, no plot mode, no schematic BOM.
    let e = h.state().entry("item.add_view:render3d").unwrap();
    assert!(!h.state().enabled(&e));
    assert!(h.state().unavailable(&e).unwrap().contains("ODB++"));
    let v0 = h.state().s.doc().pages[0]
        .views()
        .next()
        .unwrap()
        .id
        .0
        .clone();
    h.state_mut().cmd("select.set", json!({ "ids": [v0] }));
    h.run_steps(3);
    h.get_by_label(kdraft_ui::strings::PLOT_ODB_SHORT);
    assert!(h.query_by_label("Plot").is_none());

    // A copper layer page draws the job's features.
    h.state_mut().cmd(
        "view.pages_per_layer",
        json!({ "reference": "new", "layers": ["F.Cu"] }),
    );
    h.run_steps(2);
    let page = h.state().s.current_page().unwrap().clone();
    let cu = page.views().next().unwrap().clone();
    assert_eq!(cu.layers[0], "F.Cu");
    wait(&mut h, "layer texture", |a| {
        a.textures.contains_key(&format!("item:{}", cu.id.0))
    });
    let (inputs, _) =
        kdraft_engine::pipeline::RenderInputs::from_session(&mut h.state_mut().s, None).unwrap();
    let (items, _) = inputs.render_item(&Item::View(cu.clone()));
    fn filled(items: &[kdraft_render::dl::Item]) -> usize {
        items
            .iter()
            .map(|i| match i {
                kdraft_render::dl::Item::Path(p) => usize::from(p.fill.is_some()),
                kdraft_render::dl::Item::Group(g) => filled(&g.items),
                _ => 0,
            })
            .sum()
    }
    assert!(filled(&items) > 10, "{} filled shapes", filled(&items));

    // Dimension from a pad to a hole, both snapped, on the fabrication page.
    let p0 = h.state().s.doc().pages[0].id.0.clone();
    h.state_mut().cmd("page.select", json!({ "page": p0 }));
    h.run_steps(3);
    h.state_mut().run_named("fit_page");
    h.run_steps(3);
    let fab = h.state().s.doc().pages[0].views().next().unwrap().clone();
    let board = h.state().s.board().unwrap().clone();
    let map = ViewMap::new(&fab, kdraft_engine::bounds::board_box(Some(&board)));
    let r1 = board.footprint_by_reference("R1").unwrap();
    let pad = map.point(r1.pads[0].position);
    let (hi, hole) = board
        .holes()
        .iter()
        .enumerate()
        .find(|(_, x)| x.kind != kdraft_board::HoleKind::Pad)
        .map(|(i, x)| (i, x.position))
        .unwrap();
    let hole = map.point(hole);
    h.state_mut().run_id("tool.dim_aligned");
    h.run_steps(2);
    let a = screen(h.state(), pad + Point::new(0.15, 0.1));
    let b = screen(h.state(), hole + Point::new(0.1, -0.1));
    let off = screen(h.state(), Point::new(hole.x + 8.0, hole.y + 8.0));
    click(&mut h, a);
    click(&mut h, b);
    click(&mut h, off);
    // The last one: the default set has the board's size dimensions.
    let d = h.state().s.doc().pages[0]
        .items
        .iter()
        .rev()
        .find_map(|i| match i {
            Item::Dimension(d) => Some(d.clone()),
            _ => None,
        })
        .expect("a dimension");
    assert_eq!(
        d.from,
        Some(Anchor::Pad {
            reference: "R1".into(),
            number: r1.pads[0].number.clone()
        })
    );
    assert_eq!(d.to, Some(Anchor::Hole(hi)), "{:?}", d.to);

    // The job changes on disk: the banner says so.
    let comps = j.join("steps/pcb/layers/comp_+_top/components");
    let c = std::fs::read_to_string(&comps).unwrap();
    std::fs::write(
        &comps,
        c.replace("CMP 0 10 10 0 N R1", "CMP 0 12 10 0 N R1"),
    )
    .unwrap();
    h.state_mut().run_id("app.reload_board");
    wait(&mut h, "banner", |a| a.banner.is_some());
    assert!(
        h.state()
            .banner
            .as_deref()
            .unwrap()
            .contains("footprint moved"),
        "{:?}",
        h.state().banner
    );
}

/// A job with two steps that both could be the board: the dialog lists
/// them, the choice is read and stored in the document.
#[test]
fn step_dialog_for_an_ambiguous_job() {
    let dir = tempfile::tempdir().unwrap();
    let j = dir.path().join("two");
    copy_dir(&job(), &j);
    // A second board step, PCB2, a copy of PCB; the panel is dropped so
    // that nothing decides between them.
    copy_dir(&j.join("steps/pcb"), &j.join("steps/pcb2"));
    std::fs::remove_dir_all(j.join("steps/panel")).unwrap();
    let m = std::fs::read_to_string(j.join("matrix/matrix")).unwrap();
    std::fs::write(
        j.join("matrix/matrix"),
        m.replace("COL=2\nNAME=PANEL", "COL=2\nNAME=PCB2"),
    )
    .unwrap();
    let mut h = harness();
    h.run_steps(2);
    h.state_mut().open_at_start(j.clone());
    wait(&mut h, "step dialog", |a| a.step_choice.is_some());
    h.run_steps(2);
    let (_, steps, _) = h.state().step_choice.clone().unwrap();
    assert_eq!(steps.len(), 2, "{steps:?}");
    h.get_by_label(kdraft_ui::strings::STEP_TITLE);
    h.get_by_label("PCB2").click();
    h.run_steps(2);
    h.get_by_label("Open").click();
    h.run_steps(2);
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    assert!(h.state().step_choice.is_none());
    assert_eq!(
        h.state().s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB2".into()),
            outline: None,
        }
    );
    // Saved and reopened, the step stays.
    let doc = h.state().s.doc_path().unwrap().to_path_buf();
    h.state_mut().run_id("app.save");
    wait(&mut h, "saved", |a| !a.s.dirty() && doc.exists());
    let s = Session::open(&doc).unwrap();
    assert!(
        s.board_state().error.is_none(),
        "{:?}",
        s.board_state().error
    );
    assert_eq!(
        s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB2".into()),
            outline: None,
        }
    );
}

#[test]
fn the_outline_row_says_where_the_outline_came_from_and_chooses_another() {
    let dir = tempfile::tempdir().unwrap();
    let j = dir.path().join("job");
    copy_dir(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/odb/altium-profile"),
        &j,
    );
    let mut h = harness();
    h.run_steps(2);
    h.state_mut().open_at_start(j.clone());
    wait(&mut h, "document", |a| a.s.doc_path().is_some());
    h.run_steps(3);
    let size = |a: &App| {
        let b = a.s.board().unwrap().outline.bbox.unwrap();
        (b.width(), b.height())
    };
    assert_eq!(size(h.state()), (60.0, 40.0));
    // The Document section says it, in the warning colour.
    h.get_by_label("Outline");
    h.get_by_label(
        "The step profile does not hold this board, so the outline was taken from a layer (the layer BOARD_OUTLINE_M8)",
    );
    // And the row chooses another: the step profile, whatever it holds.
    h.state_mut().cmd(
        "document.set_odb_outline",
        serde_json::json!({ "outline": "profile" }),
    );
    h.state_mut().run(kdraft_ui::app::UiAction::ReloadBoard);
    wait(&mut h, "the profile", |a| size(a).0 < 7.0);
    h.run_steps(3);
    h.get_by_label("Taken from the step profile");
    assert_eq!(
        h.state().s.doc().source.format,
        BoardFormat::Odb {
            step: Some("PCB".into()),
            outline: Some("profile".into()),
        }
    );
}
